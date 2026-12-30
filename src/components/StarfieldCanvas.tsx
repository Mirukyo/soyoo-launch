import { useEffect, useRef } from 'react';

interface Star {
  x: number;
  y: number;
  r: number;
  a: number;
  speed: number;
  phase: number;
  tint: string;
}

interface Meteor {
  x: number;
  y: number;
  vx: number;
  vy: number;
  life: number;
  maxLife: number;
}

const TINTS = ['#fff6fa', '#ff9ecb', '#ffd76a', '#d7b2ff'];

export function StarfieldCanvas({ enabled }: { enabled: boolean }) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !enabled) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let raf = 0;
    let width = 0;
    let height = 0;
    let running = !document.hidden;

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      width = rect.width;
      height = rect.height;
      canvas.width = Math.max(1, Math.floor(width * dpr));
      canvas.height = Math.max(1, Math.floor(height * dpr));
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };

    resize();
    window.addEventListener('resize', resize);

    const stars: Star[] = Array.from({ length: 34 }, () => ({
      x: Math.random() * width,
      y: Math.random() * height,
      r: 0.7 + Math.random() * 1.35,
      a: 0.25 + Math.random() * 0.55,
      speed: 0.008 + Math.random() * 0.018,
      phase: Math.random() * Math.PI * 2,
      tint: TINTS[Math.floor(Math.random() * TINTS.length)],
    }));

    let meteor: Meteor | null = null;
    let nextMeteorAt = performance.now() + 2600 + Math.random() * 3500;

    const tick = (now: number) => {
      ctx.clearRect(0, 0, width, height);

      for (const s of stars) {
        const twinkle = 0.45 + 0.55 * Math.sin(now * 0.0014 * (s.speed * 100) + s.phase);
        ctx.globalAlpha = s.a * twinkle;
        ctx.fillStyle = s.tint;
        ctx.beginPath();
        ctx.arc(s.x, s.y, s.r, 0, Math.PI * 2);
        ctx.fill();
      }

      if (!meteor && now >= nextMeteorAt) {
        meteor = {
          x: Math.random() * width * 0.7 + width * 0.25,
          y: Math.random() * height * 0.22,
          vx: -5.2,
          vy: 2.3,
          life: 0,
          maxLife: 48,
        };
        nextMeteorAt = now + 5200 + Math.random() * 5500;
      }

      if (meteor) {
        meteor.x += meteor.vx;
        meteor.y += meteor.vy;
        meteor.life += 1;
        const p = 1 - meteor.life / meteor.maxLife;
        const grad = ctx.createLinearGradient(
          meteor.x,
          meteor.y,
          meteor.x - meteor.vx * 14,
          meteor.y - meteor.vy * 14
        );
        grad.addColorStop(0, `rgba(255, 240, 210, ${Math.max(0, p * 0.8)})`);
        grad.addColorStop(0.45, `rgba(255, 158, 203, ${Math.max(0, p * 0.35)})`);
        grad.addColorStop(1, 'rgba(255, 158, 203, 0)');
        ctx.globalAlpha = 1;
        ctx.strokeStyle = grad;
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.moveTo(meteor.x, meteor.y);
        ctx.lineTo(meteor.x - meteor.vx * 14, meteor.y - meteor.vy * 14);
        ctx.stroke();

        if (meteor.life >= meteor.maxLife) {
          meteor = null;
        }
      }

      ctx.globalAlpha = 1;
      if (running) {
        raf = requestAnimationFrame(tick);
      } else {
        raf = 0;
      }
    };

    const handleVisibility = () => {
      running = !document.hidden;
      if (running && !raf) {
        raf = requestAnimationFrame(tick);
      } else if (!running && raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
    };

    document.addEventListener('visibilitychange', handleVisibility);
    if (running) {
      raf = requestAnimationFrame(tick);
    }
    return () => {
      running = false;
      if (raf) cancelAnimationFrame(raf);
      window.removeEventListener('resize', resize);
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  }, [enabled]);

  if (!enabled) return null;
  return <canvas ref={canvasRef} className="ml-starfield" aria-hidden="true" />;
}
