import { useEffect, useState } from 'react';
import { Moon, Sparkles } from 'lucide-react';

interface SplashScreenProps {
  exiting: boolean;
  ready: boolean;
  appCount: number;
}

export function SplashScreen({ exiting, ready, appCount }: SplashScreenProps) {
  const [progress, setProgress] = useState(14);
  const [stageText, setStageText] = useState('正在唤醒月夜空间…');

  useEffect(() => {
    if (ready) {
      setProgress(100);
      setStageText(appCount > 0 ? `已收录 ${appCount} 项软件，欢迎回来 ✦` : '月夜空间已就绪 ✦');
      return;
    }
    const t1 = window.setTimeout(() => {
      setProgress(48);
      setStageText('正在整理电脑里的软件与快捷方式…');
    }, 260);
    const t2 = window.setTimeout(() => {
      setProgress(78);
    }, 760);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
    };
  }, [ready, appCount]);

  return (
    <div className={`ml-splash ${exiting ? 'is-exiting' : ''}`} aria-label="正在启动 Soyoo Launch">
      <div className="ml-splash-center">
        <div className="ml-splash-crest">
          <div className="ml-splash-ring r1" />
          <div className="ml-splash-ring r2" />
          <div className="ml-splash-orbit">
            <span className="ml-splash-orb" />
          </div>
          <div className="ml-splash-emblem">
            <Moon size={36} strokeWidth={1.7} />
            <span className="ml-splash-sparkle">
              <Sparkles size={15} />
            </span>
          </div>
        </div>

        <h1 className="ml-splash-title">Soyoo Launch</h1>
        <p className="ml-splash-tagline">月夜桌面 · 一句话，瞬启万物</p>

        <div className="ml-splash-progress-wrap">
          <div className="ml-splash-progress-track">
            <div className="ml-splash-progress-fill" style={{ width: `${progress}%` }} />
          </div>
          <div className="ml-splash-status">{stageText}</div>
        </div>
      </div>
    </div>
  );
}
