// The Synkopa Guitar's picture: a classical guitar from nut to bridge, its frets where they are on
// a real one, the highest string on top as in a tablature. What moves comes from the engine.
import { FRETS, STRINGS, stringAt } from './guitar';

type G = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;
export interface Neck { w: number; h: number; nut: number; bridge: number; mid: number; atNut: number; atBridge: number }

export function neck(w: number, h: number): Neck {
  return { w, h, nut: Math.round(w * 0.055), bridge: Math.round(w * 0.925), mid: h * 0.56, atNut: h * 0.067, atBridge: h * 0.081 };
}
/** A fret's place (0 the nut). */
export const xOf = (n: Neck, fret: number) => n.nut + (n.bridge - n.nut) * (1 - Math.pow(2, -fret / 12));
/** String `s` (0 = the thickest, lowest in the picture) at `x`. */
export const yOf = (n: Neck, s: number, x: number) => n.mid + (s - 2.5) * -(n.atNut + (n.atBridge - n.atNut) * (x - n.nut) / (n.bridge - n.nut));
/** Where the right hand plucks (`guitar/mod.rs` `pick_point`). */
export const pluckAt = (n: Neck, percent: number) => n.bridge - (n.bridge - n.nut) * (0.035 + 0.0021 * percent);
export const pluckOf = (n: Neck, x: number) => ((n.bridge - x) / (n.bridge - n.nut) - 0.035) / 0.0021;

/** String and fret under a point; past the last fret, the open string. */
export function fretAt(n: Neck, x: number, y: number): { string: number; fret: number } | null {
  let string = 0, near = Infinity;
  for (let s = 0; s < STRINGS; s++) { const d = Math.abs(y - yOf(n, s, x)); if (d < near) { near = d; string = s; } }
  if (near > n.atBridge * 0.7 || x > n.bridge) return null;
  if (x < n.nut || x > xOf(n, FRETS)) return { string, fret: 0 };
  let fret = 1;
  while (fret < FRETS && x > xOf(n, fret)) fret++;
  return { string, fret };
}
/** Where a finger stands to stop the string at `fret`: just behind it. */
export const fingerAt = (n: Neck, fret: number) => (fret < 0.5 ? n.nut : xOf(n, fret) - Math.min(9, (xOf(n, fret) - xOf(n, fret - 1)) * 0.36));

const GAUGE = [2.4, 2.1, 1.8, 1.75, 1.45, 1.25];
const TAU = 2 * Math.PI;
const wound = (s: number) => s < 3;
type Paint = string | CanvasGradient;

function ramp(p: CanvasGradient, ...colors: string[]) {
  colors.forEach((c, i) => p.addColorStop(i / (colors.length - 1), c));
  return p;
}
function bar(g: G, x: number, y: number, w: number, h: number, paint: Paint, radius = 0) {
  g.fillStyle = paint;
  if (!radius) g.fillRect(x, y, w, h);
  else { g.beginPath(); g.roundRect(x, y, w, h, radius); g.fill(); }
}
function stroke(g: G, color: Paint, width: number) {
  g.strokeStyle = color; g.lineWidth = width; g.stroke();
}
function shadow(g: G, y: number, blur: number, alpha: string) {
  const scale = g.getTransform().d;
  g.shadowColor = alpha; g.shadowOffsetY = scale * y; g.shadowBlur = scale * blur;
}

/** The guitar's pictures (`views/FretboardView.tsx`), null while they load. */
export type GuitarArt = Record<'bench' | 'body' | 'rosette' | 'neck' | 'bridge', CanvasImageSource | null>;

/** Bench, guitar and fret numbers. The pictures were painted over this geometry at 980 x 336, so each
 *  lies at its place there and stretches with the view as the strings do; only the rosette stays round. */
export function drawGuitar(g: G, n: Neck, art: GuitarArt) {
  const { w, h, mid } = n;
  bar(g, 0, 0, w, h, '#26100a');
  const put = (im: CanvasImageSource | null, x: number, y: number, pw: number, ph: number) => {
    if (im) g.drawImage(im, (x / 980) * w, (y / 336) * h, (pw / 980) * w, (ph / 336) * h);
  };
  g.imageSmoothingQuality = 'high';
  put(art.bench, 0, 0, 980, 336);
  put(art.body, 420, 0, 560, 336);
  const r = Math.min(w * 0.088, h * 0.27) * 1.36, x = w * 0.723;
  if (art.rosette) g.drawImage(art.rosette, x - r, mid - r, 2 * r, 2 * r);
  put(art.neck, 0, 74, 680, 246);
  put(art.bridge, 875, 44, 105, 296);

  g.save();
  g.textAlign = 'center';
  g.font = '500 11px system-ui, sans-serif';
  for (const f of [3, 5, 7, 9, 12, 15]) {
    // the last one stands on the pale top, the others on the bench
    const pale = f === 15, at = (xOf(n, f - 1) + xOf(n, f)) / 2;
    shadow(g, pale ? 0 : 1, pale ? 0 : 3, pale ? 'transparent' : '#000');
    g.fillStyle = pale ? '#2a1209' : '#f9f2e1';
    g.fillText(String(f), at, yOf(n, 0, at) + n.atNut * 0.62 + 20);
  }
  shadow(g, 1, 4, '#000c');
  g.font = '500 19px Georgia, "Times New Roman", serif'; g.fillStyle = '#f9f2e1';
  g.fillText('Synkopa', w * 0.42, 27);
  g.restore();
}

/** Per-string state. Keep the last moving fret separate from a new, directly struck note. */
export function newHand() {
  const values = () => new Float32Array(STRINGS);
  return {
    swing: values(), fret: values(), finger: values(), aside: values(), node: new Uint8Array(STRINGS),
    tail: values(), touch: values(), sliding: new Uint8Array(STRINGS), last: 0,
  };
}
export type Hand = ReturnType<typeof newHand>;

function ease(a: Float32Array, s: number, x: number, k: number) {
  const v = a[s] + (x - a[s]) * k;
  a[s] = Math.abs(v - x) < 0.004 ? x : v;
}

/** Zero time requests static feedback. A final change still has to invalidate the resting frame. */
export function follow(m: Hand, strings: Uint8Array | null, t = performance.now() / 1000): number {
  const dt = t && m.last ? Math.min(0.045, t - m.last) : 1 / 60;
  m.last = t;
  const fast = t ? 1 - Math.exp(-65 * dt) : 1, slow = t ? 1 - Math.exp(-18 * dt) : 1, fade = t ? 1 - Math.exp(-6 * dt) : 1;
  let redraw = false;
  for (let s = 0; s < STRINGS; s++) {
    const q = strings ? stringAt(strings, s) : null;
    const up = q ? Math.max(0, Math.min(1, (q.level - 0.42) / 0.5)) : 0;
    const level = t ? up * up : +(up > 0.08);
    const held = !!q && (q.held || q.moving) && q.fret > 0.5;
    const old = m.fret[s], down = m.finger[s], pull = m.aside[s], swing = m.swing[s], node = m.node[s];
    ease(m.swing, s, level, level > swing ? fast : slow);
    ease(m.finger, s, +held, held ? fast : slow);
    ease(m.aside, s, held ? q.aside : 0, fast);
    if (held) {
      m.node[s] = +q.node;
      const slide = !!t && down > 0.05 && !q.node && (q.moving || m.sliding[s]);
      if (slide) ease(m.fret, s, q.fret, fast);
      else m.fret[s] = q.fret;
      m.sliding[s] = +(q.moving || (slide && Math.abs(q.fret - m.fret[s]) > 0.01));
      if (!slide && (down === 0 || Math.abs(old - q.fret) > 0.05)) {
        m.tail[s] = m.fret[s]; m.touch[s] = t ? 1 : 0;
      }
    } else {
      m.sliding[s] = 0;
      if (!down) m.tail[s] = m.fret[s];
    }
    ease(m.tail, s, m.fret[s], fade);
    ease(m.touch, s, 0, slow);
    if (down !== m.finger[s] || old !== m.fret[s] || pull !== m.aside[s] || node !== m.node[s] || swing !== m.swing[s]
      || (t && (m.swing[s] > 0.01 || m.touch[s] || m.tail[s] !== m.fret[s]))) redraw = true;
  }
  return +redraw;
}

export interface Shown { pluck: number; mute: number; over: { string: number; fret: number } | null; grip: boolean }

function glow(g: G, x: number, y: number, w: number, h: number, color: string) {
  g.save(); g.translate(x, y); g.scale(w, h);
  bar(g, -1, -1, 2, 2, ramp(g.createRadialGradient(0, 0, 0, 0, 0, 1), color, '#e78d3c33', '#d4691800'));
  g.restore();
}

function slideLight(g: G, n: Neck, s: number, from: number, to: number, y: number) {
  const d = to - from;
  if (Math.abs(d) < 1) return;
  g.globalAlpha = Math.min(1, Math.abs(d) / 18);
  const trail = ramp(g.createLinearGradient(from, 0, to, 0), '#e6782200', '#eb9b49aa', '#ffe4aa');
  g.beginPath(); g.moveTo(from, yOf(n, s, from)); g.lineTo(to, y);
  const alpha = g.globalAlpha;
  g.globalAlpha = alpha * 0.12; stroke(g, trail, 12);
  g.globalAlpha = alpha * 0.26; stroke(g, trail, 6);
  g.globalAlpha = alpha; stroke(g, trail, 2);
  for (let f = 1; f <= FRETS; f++) {
    const x = xOf(n, f), progress = (x - from) / d;
    if (progress < 0 || progress > 1) continue;
    const v = yOf(n, s, x);
    g.globalAlpha = alpha * Math.sqrt(progress);
    glow(g, x, v, 7, 29, '#ffbe6e');
    bar(g, x - 1, v - 21, 2, 42, ramp(g.createLinearGradient(0, v - 21, 0, v + 21), '#ffc47000', '#fff8d5', '#ffc47000'));
  }
  g.globalAlpha = 1;
}

const coils = [0.46, 1.1], plain: number[] = [];
function ring(g: G, x: number, y: number, end: number, last: number, a: number, phase: number, level: number, s: number) {
  const gauge = GAUGE[s];
  if (a > 0.2) {
    // Shear the blur along the string so both ends stay anchored, even during a bend.
    g.save();
    g.transform((end - x) / 2, (last - y) / 2, 0, a * 1.45, (end + x) / 2, (last + y) / 2);
    g.globalAlpha = level;
    bar(g, -1, -1, 2, 2, ramp(g.createRadialGradient(0, 0, 0, 0, 0, 1), '#ffc167aa', '#ffad4c50', '#ffb65c00'));
    g.restore();
  }
  g.beginPath(); g.moveTo(x, y);
  g.quadraticCurveTo((x + end) / 2, (y + last) / 2 + a * phase, end, last);
  stroke(g, '#160b0866', gauge + 1);
  stroke(g, '#bdb5a8bf', gauge);
  g.globalAlpha = Math.sqrt(level);
  stroke(g, '#ffc374', gauge + 0.65 * level);
  g.globalAlpha = 1;
  stroke(g, '#fff5dd', gauge * 0.5);
  if (wound(s)) {
    g.setLineDash(coils); stroke(g, '#25181152', gauge); g.setLineDash(plain);
  }
}

function stillString(g: G, s: number, x: number, y: number, end: number, v: number) {
  const gauge = GAUGE[s];
  g.beginPath(); g.moveTo(x, y); g.lineTo(end, v);
  stroke(g, '#130a0899', gauge + 1);
  stroke(g, wound(s) ? '#958e83' : '#bdb5a8bf', gauge);
  const dy = gauge * 0.21;
  g.beginPath(); g.moveTo(x, y - dy); g.lineTo(end, v - dy);
  stroke(g, wound(s) ? '#e7dece' : '#efede6cc', gauge * 0.38);
  if (wound(s)) {
    g.setLineDash(coils); stroke(g, '#25181169', gauge); g.setLineDash(plain);
  }
}

function contact(g: G, x: number, y: number, r: number, node: boolean, hit: number) {
  glow(g, x, y, 5 * r, 3 * r, '#ffb452bb');
  g.beginPath();
  if (node) {
    g.arc(x, y, r, 0, TAU);
    stroke(g, '#190d08c9', 4); stroke(g, '#ffe1a4', 1.5);
    return;
  }
  g.ellipse(x, y, r * (0.66 + hit * 0.24), r * 1.24, 0.38, 0, TAU);
  g.fillStyle = ramp(g.createLinearGradient(x, y - r, x, y + r), '#fff3cb', '#e69742', '#8e3d11');
  stroke(g, '#160b08ae', 3); g.fill();
  glow(g, x, y, 3 * r, r, '#fff0b7');
  bar(g, x - r * 1.35, y - 0.8, 2.7 * r, 1.6, '#fff9e3', 1);
}

export function drawStrings(g: G, n: Neck, m: Hand, show: Shown, t: number) {
  const { nut, bridge } = n, px = pluckAt(n, show.pluck), r = n.atNut * 0.248;
  const y0 = yOf(n, 5, px) - 13, y1 = yOf(n, 0, px) + 24;
  g.save();
  if (show.mute > 0.01) {
    const x = bridge - n.w * 0.075;
    g.globalAlpha = show.mute;
    bar(g, x, y0, bridge - x, y1 - y0, ramp(g.createLinearGradient(x, 0, bridge, 0), '#1a101000', '#171219bb', '#211519ee'), 4);
    g.globalAlpha = 1;
  }
  g.beginPath(); g.moveTo(px, y0); g.lineTo(px, y1);
  stroke(g, '#120b0966', 2); stroke(g, show.grip ? '#fff3ce' : '#ffe4baaa', 1);
  g.beginPath(); g.moveTo(px - 5, y1); g.lineTo(px + 5, y1); g.quadraticCurveTo(px, y1 + 16, px - 5, y1);
  g.fillStyle = show.grip ? '#fff3ce' : '#e5be7f'; g.fill(); stroke(g, '#271607', 1);

  for (let s = 0; s < STRINGS; s++) {
    const down = m.finger[s], amount = m.swing[s], node = !!m.node[s] && down > 0.03;
    const x = node ? xOf(n, m.fret[s]) : down > 0.03 ? fingerAt(n, m.fret[s]) : nut;
    const y = yOf(n, s, x) + m.aside[s] * n.atNut * 0.32 * (wound(s) ? 1 : -1) * down;
    const start = yOf(n, s, nut), end = yOf(n, s, bridge), gauge = GAUGE[s];
    g.beginPath(); g.moveTo(0, start + 3); g.lineTo(nut, start + 3); g.lineTo(x, y + 3); g.lineTo(bridge, end + 3);
    stroke(g, '#09050466', gauge + 0.5);
    stillString(g, s, 0, start, nut, start);
    if (x > nut && !node) stillString(g, s, nut, start, x, y);
    const a = t ? amount * n.atNut * 0.46 * (1 - 0.75 * show.mute) : 0;
    const phase = Math.sin(t * (26 + s * 4) + s);
    if (amount > 0.01) {
      if (node) ring(g, nut, start, x, y, a, -phase, amount, s);
      ring(g, x, y, bridge, end, a, phase, amount, s);
    } else {
      if (node) stillString(g, s, nut, start, x, y);
      stillString(g, s, x, y, bridge, end);
    }
    if (down > 0.03) {
      if (t && !node && m.tail[s] !== m.fret[s]) slideLight(g, n, s, fingerAt(n, m.tail[s]), x, y);
      g.globalAlpha = down;
      contact(g, x, y, r, node, t ? m.touch[s] : 0);
      g.globalAlpha = 1;
    }
  }
  if (show.over) {
    const x = fingerAt(n, show.over.fret), y = yOf(n, show.over.string, x);
    g.beginPath(); g.arc(x, y, r + 1, 0, TAU);
    stroke(g, '#130906aa', 3); stroke(g, '#ffe4ba', 1.25);
  }
  g.restore();
}
