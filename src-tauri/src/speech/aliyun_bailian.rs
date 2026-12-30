use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::time::{timeout, Duration};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

pub async fn transcribe_pcm_16k(
    pcm_16k: &[i16],
    api_key: &str,
    endpoint: &str,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("请先在「设置」里填写阿里云百炼 API Key".to_string());
    }

    let url = if endpoint.trim().is_empty() {
        "wss://dashscope.aliyuncs.com/api-ws/v1/inference"
    } else {
        endpoint.trim()
    };

    let mut request = url
        .into_client_request()
        .map_err(|e| format!("阿里云接口地址无效：{e}"))?;
    let auth_val = HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| "API Key 格式包含非法字符".to_string())?;
    request.headers_mut().insert("Authorization", auth_val);

    let (ws_stream, _) = timeout(Duration::from_secs(10), connect_async(request))
        .await
        .map_err(|_| "连接阿里云语音服务超时，请检查网络".to_string())?
        .map_err(|e| format!("连接阿里云失败，请检查 API Key 是否正确：{e}"))?;

    let (mut write, mut read) = ws_stream.split();
    let task_id = Uuid::new_v4().to_string();

    let run_task = json!({
        "header": {
            "action": "run-task",
            "task_id": task_id,
            "streaming": "duplex"
        },
        "payload": {
            "task_group": "audio",
            "task": "asr",
            "function": "recognition",
            "model": "paraformer-realtime-v2",
            "input": {},
            "parameters": {
                "format": "pcm",
                "sample_rate": 16000,
                "language_hints": ["zh", "en"],
                "disfluency_removal_enabled": true
            }
        }
    });

    write
        .send(Message::Text(run_task.to_string()))
        .await
        .map_err(|e| format!("发送语音任务失败：{e}"))?;

    // Wait for task-started
    let wait_started = timeout(Duration::from_secs(8), async {
        while let Some(msg) = read.next().await {
            let msg = msg.map_err(|e| format!("接收阿里云响应失败：{e}"))?;
            if let Message::Text(txt) = msg {
                if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                    let event = v
                        .pointer("/header/event")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    if event == "task-started" {
                        return Ok(());
                    }
                    if event == "task-failed" {
                        let emsg = v
                            .pointer("/header/error_message")
                            .and_then(|x| x.as_str())
                            .unwrap_or("任务启动被拒绝");
                        return Err(format!("阿里云识别失败：{emsg}"));
                    }
                }
            }
        }
        Err("阿里云连接意外断开".to_string())
    })
    .await;

    match wait_started {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("等待阿里云语音服务响应超时".to_string()),
    }

    // Stream raw PCM in 3200-byte chunks (100ms at 16kHz mono i16)
    let mut pcm_bytes = Vec::with_capacity(pcm_16k.len() * 2);
    for &sample in pcm_16k {
        pcm_bytes.extend_from_slice(&sample.to_le_bytes());
    }
    for chunk in pcm_bytes.chunks(3200) {
        write
            .send(Message::Binary(chunk.to_vec()))
            .await
            .map_err(|e| format!("上传语音数据失败：{e}"))?;
    }

    let finish_task = json!({
        "header": {
            "action": "finish-task",
            "task_id": task_id,
            "streaming": "duplex"
        },
        "payload": {
            "input": {}
        }
    });
    write
        .send(Message::Text(finish_task.to_string()))
        .await
        .map_err(|e| format!("结束语音任务失败：{e}"))?;

    let mut final_parts: Vec<String> = Vec::new();
    let mut latest_partial = String::new();

    let wait_done = timeout(Duration::from_secs(12), async {
        while let Some(msg) = read.next().await {
            let msg = msg.map_err(|e| format!("接收识别结果失败：{e}"))?;
            if let Message::Text(txt) = msg {
                if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                    let event = v
                        .pointer("/header/event")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    if event == "result-generated" {
                        let text = v
                            .pointer("/payload/output/sentence/text")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .trim();
                        let sentence_end = v
                            .pointer("/payload/output/sentence/sentence_end")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(false);
                        if !text.is_empty() {
                            if sentence_end {
                                final_parts.push(text.to_string());
                                latest_partial.clear();
                            } else {
                                latest_partial = text.to_string();
                            }
                        }
                    } else if event == "task-finished" {
                        break;
                    } else if event == "task-failed" {
                        let emsg = v
                            .pointer("/header/error_message")
                            .and_then(|x| x.as_str())
                            .unwrap_or("识别出错");
                        return Err(format!("阿里云识别失败：{emsg}"));
                    }
                }
            }
        }
        Ok(())
    })
    .await;

    let _ = write.close().await;

    match wait_done {
        Ok(Ok(())) => {
            if !latest_partial.is_empty() {
                final_parts.push(latest_partial);
            }
            Ok(final_parts.join(""))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err("等待阿里云识别结果超时".to_string()),
    }
}
