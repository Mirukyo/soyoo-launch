import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Check } from 'lucide-react';
import type { VoicePillState } from '../types';

const BAR_COUNT = 18;
// Symmetric center-weighted profile for organic speech waveform
const BAR_WEIGHTS = Array.from({ length: BAR_COUNT }, (_, i) => {
  const center = (BAR_COUNT - 1) / 2;
  const dist = Math.abs(i - center) / center;
  return 0.42 + (1 - dist * dist) * 0.72;
});

// Smooth Moonlit Kaguya gradient from sakura-pink -> moonlight-gold -> lilac
function barColor(index: number): string {
  const t = index / (BAR_COUNT - 1);
  if (t < 0.5) {
    const k = t * 2;
    const r = 255;
    const g = Math.round(158 + (215 - 158) * k);
    const b = Math.round(203 + (106 - 203) * k);
    return `rgb(${r}, ${g}, ${b})`;
  }
  const k = (t - 0.5) * 2;
  const r = Math.round(255 + (215 - 255) * k);
  const g = Math.round(215 + (178 - 215) * k);
  const b = Math.round(106 + (255 - 106) * k);
  return `rgb(${r}, ${g}, ${b})`;
}

export function VoicePillOverlay() {
  const [displayPhase, setDisplayPhase] =
    useState<Exclude<VoicePillState['phase'], 'hiding'>>('listening');
  const [displayText, setDisplayText] = useState('');
  const [hiding, setHiding] = useState(false);
  const [popKey, setPopKey] = useState(0);
  const [level, setLevel] = useState(0.08);
  const [tick, setTick] = useState(0);

  useEffect(() => {
    let disposed = false;
    const unsubs: (() => void)[] = [];
    const register = (p: Promise<() => void>) => {
      p.then((fn) => {
        if (disposed) {
          fn();
        } else {
          unsubs.push(fn);
        }
      }).catch(() => {});
    };

    register(
      listen<VoicePillState>('voice-pill-state', (ev) => {
        const p = ev.payload;
        if (p.phase === 'hiding') {
          if (p.text) setDisplayText(p.text);
          setHiding(true);
          return;
        }
        setHiding(false);
        setDisplayPhase(p.phase);
        setDisplayText(p.text);
        if (p.phase === 'listening') {
          setPopKey((k) => k + 1);
        }
      })
    );

    register(
      listen<number>('voice-level', (ev) => {
        setLevel(ev.payload);
      })
    );

    return () => {
      disposed = true;
      unsubs.forEach((fn) => fn());
    };
  }, []);

  // Gentle alive breathing ripple when listening
  useEffect(() => {
    if (displayPhase !== 'listening' || hiding) return;
    const id = window.setInterval(() => setTick((t) => t + 1), 65);
    return () => window.clearInterval(id);
  }, [displayPhase, hiding]);

  return (
    <div className="vp-root">
      <div
        key={popKey}
        className={`vp-capsule vp-phase-${displayPhase} ${hiding ? 'vp-phase-hiding' : ''}`}
      >
        {displayPhase === 'listening' && (
          <div className="vp-bars" aria-label="正在聆听">
            {BAR_WEIGHTS.map((weight, i) => {
              const ripple = 0.72 + 0.28 * Math.sin(tick * 0.45 + i * 0.62);
              const raw = 5 + level * 22 * weight * ripple;
              const h = Math.max(4, Math.min(26, Math.round(raw)));
              return (
                <span
                  key={i}
                  className="vp-bar"
                  style={{
                    height: `${h}px`,
                    backgroundColor: barColor(i),
                  }}
                />
              );
            })}
          </div>
        )}

        {displayPhase === 'processing' && (
          <div className="vp-proc">
            <svg className="vp-stars" width="18" height="18" viewBox="0 0 24 24" fill="none">
              <path
                className="vp-star-a"
                d="M10 3l1.4 3.6L15 8l-3.6 1.4L10 13l-1.4-3.6L5 8l3.6-1.4L10 3z"
                fill="#ff9ecb"
              />
              <path
                className="vp-star-b"
                d="M18 11l.9 2.1L21 14l-2.1.9L18 17l-.9-2.1L15 14l2.1-.9L18 11z"
                fill="#ffd76a"
              />
              <path
                className="vp-star-c"
                d="M8.5 16l.7 1.6L10.8 18.3l-1.6.7-.7 1.6-.7-1.6-1.6-.7 1.6-.7.7-1.6z"
                fill="#d7b2ff"
              />
            </svg>
            <span className="vp-proc-text">{displayText || '识别优化中'}</span>
          </div>
        )}

        {displayPhase === 'success' && (
          <div className="vp-proc">
            <span className="vp-ok-ico">
              <Check size={14} strokeWidth={2.8} />
            </span>
            <span className="vp-status-text">{displayText}</span>
          </div>
        )}

        {displayPhase === 'error' && (
          <div className="vp-proc">
            <span className="vp-err-dot" />
            <span className="vp-status-text">{displayText}</span>
          </div>
        )}
      </div>
    </div>
  );
}
