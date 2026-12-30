use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use hound::{SampleFormat as HoundFormat, WavSpec, WavWriter};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const TARGET_SAMPLE_RATE: u32 = 16_000;

pub struct AudioCaptureResult {
    pub pcm_16k: Vec<i16>,
    pub wav_bytes: Vec<u8>,
}

struct RecordingSession {
    stop_flag: Arc<AtomicBool>,
    result_rx: mpsc::Receiver<Result<Vec<i16>, String>>,
    join_handle: Option<thread::JoinHandle<()>>,
}

pub struct AudioRecorder {
    session: Mutex<Option<RecordingSession>>,
}

impl Default for AudioRecorder {
    fn default() -> Self {
        Self {
            session: Mutex::new(None),
        }
    }
}

fn resample_linear(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<i16> {
    if input.is_empty() {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .collect();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let s0 = input.get(idx).copied().unwrap_or(0.0);
        let s1 = input.get(idx + 1).copied().unwrap_or(s0);
        let val = s0 + (s1 - s0) * frac;
        out.push((val.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
    }
    out
}

pub fn encode_wav_16k(pcm: &[i16]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let spec = WavSpec {
        channels: 1,
        sample_rate: TARGET_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: HoundFormat::Int,
    };
    {
        let cursor = Cursor::new(&mut buf);
        let mut writer = WavWriter::new(cursor, spec).map_err(|e| format!("音频封装失败：{e}"))?;
        for &sample in pcm {
            writer
                .write_sample(sample)
                .map_err(|e| format!("音频写入失败：{e}"))?;
        }
        writer
            .finalize()
            .map_err(|e| format!("音频完成封装失败：{e}"))?;
    }
    Ok(buf)
}

impl AudioRecorder {
    pub fn start<F>(&self, on_level: F) -> Result<(), String>
    where
        F: Fn(f32) + Send + 'static,
    {
        // Stop any previous dangling session first
        self.cancel();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = stop_flag.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (result_tx, result_rx) = mpsc::channel::<Result<Vec<i16>, String>>();

        // Spawn dedicated thread so non-Send cpal::Stream stays strictly on one thread
        let handle = thread::spawn(move || {
            let host = cpal::default_host();
            let Some(device) = host.default_input_device() else {
                let _ = ready_tx.send(Err("没有检测到麦克风设备，请确认已插好或开启麦克风".to_string()));
                return;
            };
            let config = match device.default_input_config() {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("无法读取麦克风配置：{e}")));
                    return;
                }
            };

            let sample_rate = config.sample_rate().0;
            let channels = config.channels() as usize;
            let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(sample_rate as usize * 6)));
            let last_emit = Arc::new(Mutex::new(Instant::now()));

            let err_fn = |_err| {};

            let stream_result = match config.sample_format() {
                SampleFormat::F32 => {
                    let buf = samples.clone();
                    let le = last_emit.clone();
                    device.build_input_stream(
                        &config.into(),
                        move |data: &[f32], _| {
                            push_mono_samples(data, channels, &buf, &le, &on_level);
                        },
                        err_fn,
                        None,
                    )
                }
                SampleFormat::I16 => {
                    let buf = samples.clone();
                    let le = last_emit.clone();
                    device.build_input_stream(
                        &config.into(),
                        move |data: &[i16], _| {
                            push_mono_i16(data, channels, &buf, &le, &on_level);
                        },
                        err_fn,
                        None,
                    )
                }
                SampleFormat::U16 => {
                    let buf = samples.clone();
                    let le = last_emit.clone();
                    device.build_input_stream(
                        &config.into(),
                        move |data: &[u16], _| {
                            push_mono_u16(data, channels, &buf, &le, &on_level);
                        },
                        err_fn,
                        None,
                    )
                }
                other => {
                    let _ = ready_tx.send(Err(format!("暂不支持的麦克风采样格式：{other:?}")));
                    return;
                }
            };

            let stream = match stream_result {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("开启麦克风失败：{e}")));
                    return;
                }
            };

            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(format!("启动录音失败：{e}")));
                return;
            }

            let _ = ready_tx.send(Ok(()));

            let started = Instant::now();
            // Hard safety cap of 15 seconds per command
            while !stop_worker.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(15) {
                thread::sleep(Duration::from_millis(25));
            }
            drop(stream);

            let captured = samples
                .lock()
                .map(|mut v| std::mem::take(&mut *v))
                .unwrap_or_default();
            let pcm_16k = resample_linear(&captured, sample_rate, TARGET_SAMPLE_RATE);
            let _ = result_tx.send(Ok(pcm_16k));
        });

        match ready_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(Ok(())) => {
                if let Ok(mut guard) = self.session.lock() {
                    *guard = Some(RecordingSession {
                        stop_flag,
                        result_rx,
                        join_handle: Some(handle),
                    });
                }
                Ok(())
            }
            Ok(Err(e)) => {
                stop_flag.store(true, Ordering::Relaxed);
                Err(e)
            }
            Err(_) => {
                stop_flag.store(true, Ordering::Relaxed);
                Err("打开麦克风超时，请重试".to_string())
            }
        }
    }

    pub fn stop(&self) -> Result<AudioCaptureResult, String> {
        let mut session = {
            let mut guard = self.session.lock().map_err(|_| "录音状态锁异常".to_string())?;
            guard.take()
        }
        .ok_or_else(|| "当前没有正在进行的录音".to_string())?;

        session.stop_flag.store(true, Ordering::Relaxed);
        let pcm_16k = session
            .result_rx
            .recv_timeout(Duration::from_secs(4))
            .map_err(|_| "结束录音超时".to_string())??;
        if let Some(h) = session.join_handle.take() {
            let _ = h.join();
        }
        if pcm_16k.len() < 2400 {
            return Err("说话时间太短啦，再说一次试试".to_string());
        }
        let wav_bytes = encode_wav_16k(&pcm_16k)?;
        Ok(AudioCaptureResult { pcm_16k, wav_bytes })
    }

    pub fn is_recording(&self) -> bool {
        self.session.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn cancel(&self) {
        if let Ok(mut guard) = self.session.lock() {
            if let Some(mut session) = guard.take() {
                session.stop_flag.store(true, Ordering::Relaxed);
                if let Some(h) = session.join_handle.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

fn emit_level_if_due<F>(
    sum_sq: f32,
    count: usize,
    last_emit: &Arc<Mutex<Instant>>,
    on_level: &F,
) where
    F: Fn(f32),
{
    if count > 0 {
        if let Ok(mut t) = last_emit.lock() {
            if t.elapsed() >= Duration::from_millis(55) {
                *t = Instant::now();
                let rms = (sum_sq / count as f32).sqrt();
                let level = (rms * 5.2).clamp(0.0, 1.0);
                on_level(level);
            }
        }
    }
}

fn push_mono_samples<F>(
    data: &[f32],
    channels: usize,
    buf: &Arc<Mutex<Vec<f32>>>,
    last_emit: &Arc<Mutex<Instant>>,
    on_level: &F,
) where
    F: Fn(f32),
{
    let ch = channels.max(1);
    let mut sum_sq = 0.0f32;
    let mut count = 0usize;
    if let Ok(mut locked) = buf.lock() {
        for frame in data.chunks(ch) {
            let mono = frame.iter().copied().sum::<f32>() / frame.len() as f32;
            locked.push(mono);
            sum_sq += mono * mono;
            count += 1;
        }
    }
    emit_level_if_due(sum_sq, count, last_emit, on_level);
}

fn push_mono_i16<F>(
    data: &[i16],
    channels: usize,
    buf: &Arc<Mutex<Vec<f32>>>,
    last_emit: &Arc<Mutex<Instant>>,
    on_level: &F,
) where
    F: Fn(f32),
{
    let ch = channels.max(1);
    let mut sum_sq = 0.0f32;
    let mut count = 0usize;
    if let Ok(mut locked) = buf.lock() {
        for frame in data.chunks(ch) {
            let mono = frame.iter().map(|&s| s as f32 / i16::MAX as f32).sum::<f32>()
                / frame.len() as f32;
            locked.push(mono);
            sum_sq += mono * mono;
            count += 1;
        }
    }
    emit_level_if_due(sum_sq, count, last_emit, on_level);
}

fn push_mono_u16<F>(
    data: &[u16],
    channels: usize,
    buf: &Arc<Mutex<Vec<f32>>>,
    last_emit: &Arc<Mutex<Instant>>,
    on_level: &F,
) where
    F: Fn(f32),
{
    let ch = channels.max(1);
    let mut sum_sq = 0.0f32;
    let mut count = 0usize;
    if let Ok(mut locked) = buf.lock() {
        for frame in data.chunks(ch) {
            let mono = frame
                .iter()
                .map(|&s| (s as f32 - 32768.0) / 32768.0)
                .sum::<f32>()
                / frame.len() as f32;
            locked.push(mono);
            sum_sq += mono * mono;
            count += 1;
        }
    }
    emit_level_if_due(sum_sq, count, last_emit, on_level);
}
