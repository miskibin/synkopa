// Same 1080-unit composition and transport clock as crates/video/src/scenes/train.rs.
import { T } from '../ui/theme';
import type { SceneLive, SceneOpts } from './backdropScenes';

const ink = '#120e1e', light = '#ffde96';
export const noise = (i: number) => ((Math.imul(i, 2654435761) ^ Math.imul(i, 17431)) >>> 16) / 65536;

export function disc(g: CanvasRenderingContext2D, x: number, y: number, r: number) {
  g.beginPath();
  g.arc(x, y, r, 0, Math.PI * 2);
  g.fill();
}

// Sky, buildings, windows and bridge are cached by the backdrop layer.
export function trainStatic(g: CanvasRenderingContext2D, width: number, h: number, o: SceneOpts) {
  const scale = h / 1080, w = width / scale, tint = o.trackColors ? '#ff5b2f' : T.blue;
  g.save();
  g.scale(scale, scale);
  const sky = g.createLinearGradient(0, 0, 0, 1080);
  sky.addColorStop(0, '#14112cc8');
  sky.addColorStop(0.42, tint + '64');
  sky.addColorStop(0.69, tint + 'f0');
  g.fillStyle = sky;
  g.fillRect(0, 0, w, 1080);
  const xSun = w * 0.69;
  const halo = g.createRadialGradient(xSun, 427, 0, xSun, 427, 650);
  halo.addColorStop(0, tint + '7e');
  halo.addColorStop(1, tint + '00');
  g.fillStyle = halo;
  disc(g, xSun, 427, 650);
  g.fillStyle = o.trackColors ? '#e0a44a' : T.blueHi;
  disc(g, xSun, 427, Math.min(w * 0.25, 186));
  g.globalAlpha = 0.5;
  g.fillStyle = light;
  for (let i = 0; i < 150; i++) disc(g, noise(i) * w, noise(i * 31) * 355, 1.3);
  g.globalAlpha = 0.2;
  g.fillStyle = ink;
  for (let i = 0; i < 20; i++) g.fillRect(noise(i * 57) * w, 260 + noise(i * 27) * 310, noise(i * 41) * 430, 6);
  for (const [layer, step] of [54, 93, 137].entries()) {
    for (let j = 0; j * step < w; j++) {
      const seed = 73 * layer + j, x = j * step, y = 538 + layer * 78 - noise(seed * 13 + 1) ** 3 * 235;
      g.globalAlpha = [0.58, 0.81, 1][layer];
      g.fillStyle = ink;
      g.fillRect(x, y, step + 1, 930 - y);
      g.fillRect(x + 8, y - 16, step * 0.6, 16);
      if (noise(seed + 8) > 0.55) {
        g.fillRect(x + 21, y - 86, 3, 70);
        g.fillStyle = tint;
        disc(g, x + 22, y - 86, 3);
      }
      g.globalAlpha = 0.66;
      for (let col = 0; col < Math.floor(step / 16); col++) {
        for (let row = 0; row < 22; row++) {
          const lit = noise(seed * 187 + col * 13 + row * 19);
          if (lit <= 0.71) continue;
          g.fillStyle = lit > 0.94 ? light : tint;
          g.fillRect(x + 8 + col * 16, y + 10 + row * 17, 8, 5);
        }
      }
    }
  }
  g.globalAlpha = 1;
  g.fillStyle = ink;
  g.fillRect(0, 776, w, 45);
  g.fillRect(0, 925, w, 155);
  g.strokeStyle = ink;
  g.lineWidth = 27;
  for (let x = 55; x < w; x += 480) {
    g.fillRect(x, 820, 57, 110);
    g.beginPath(); g.moveTo(x + 32, 911); g.lineTo(x + 175, 810); g.stroke();
  }
  g.fillStyle = tint;
  g.fillRect(0, 776, w, 4);
  g.restore();
}

export function trainOverlay(g: CanvasRenderingContext2D, width: number, h: number, live: SceneLive, o: SceneOpts) {
  const scale = h / 1080, w = width / scale, tint = o.trackColors ? '#ff5b2f' : T.blue;
  const sec = Math.max(0, live.sec) * (o.calm ? 0.35 : 1);
  const low = Math.min(1, live.low * o.intensity), lamp = o.trackColors ? light : T.blueHi;
  const front = w - (sec * 432 + w * 0.72) % (w + 7 * 546 + 160);
  g.save();
  g.scale(scale, scale);
  for (let j = 0; j < 7; j++) {
    const x = front + j * 546;
    if (x > w || x < -546) continue;
    g.fillStyle = '#271e30'; g.fillRect(x, 630, 538, 135);
    g.fillStyle = '#342239'; g.fillRect(x + 10, 620, 516, 12);
    g.fillStyle = tint;
    g.fillRect(x, 720, 538, 14);
    g.fillRect(x, 633, 538, 5);
    for (let m = 0; m < 8; m++) {
      const q = x + 19 + 64 * m;
      g.fillStyle = lamp;
      g.globalAlpha = 0.65 + 0.35 * low;
      g.fillRect(q, 651, 49, 53);
      g.globalAlpha = 1;
      g.fillStyle = ink;
      if (noise(j * 8 + m) > 0.45) {
        disc(g, q + 22, 687, 8);
        g.fillRect(q + 10, 695, 22, 10);
      }
      if (m % 4 === 0) g.fillRect(q + 22, 644, 4, 107);
    }
  }
  g.fillStyle = lamp;
  g.fillRect(front - 5, 714, 16, 16);
  for (let x = -(sec * 810 % 1260); x < w + 170; x += 1260) {
    g.fillStyle = ink;
    g.fillRect(x, 260, 22, 820);
    g.fillRect(x - 170, 260, 175, 14);
    g.fillStyle = lamp;
    g.fillRect(x - 170, 274, 110, 8);
    g.globalAlpha = 0.08 + 0.17 * low;
    disc(g, x - 115, 278, 75);
    g.globalAlpha = 1;
  }
  g.fillStyle = tint;
  g.globalAlpha = 0.34;
  for (let j = 0; j < 80; j++) {
    const x = (noise(j + 9) * (w + 230) - sec * 820 % (w + 230) + w + 230) % (w + 230) - 230;
    g.fillRect(x, 946 + noise(j * 31) * 125, noise(j + 97) * 220, 4);
  }
  g.restore();
}
