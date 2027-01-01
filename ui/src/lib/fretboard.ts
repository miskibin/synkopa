// The Synkopa Guitar's picture: a classical guitar from nut to bridge, its frets where they are on
// a real one, the highest string on top as in a tablature. What moves comes from the engine.
import { SANS } from '../ui/font';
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

// Long fibres and short pores. Stable across repaints, clipped to the piece of wood.
function grain(g: G, x: number, y: number, w: number, h: number, spruce = false) {
  let seed = 7521;
  const rand = () => (seed = seed * 16807 % 2147483647) / 2147483647;
  g.save();
  for (let v = 0; v < h; v += 0.32 + rand() * 0.78) {
    const light = rand() > 0.6, dy = Math.sin(v * 0.07) * 1.3;
    g.globalAlpha = rand() * (spruce ? 0.104 : 0.062);
    g.beginPath(); g.moveTo(x, y + v);
    g.bezierCurveTo(x + w * 0.3, y + v + dy, x + w * 0.7, y + v - dy, x + w, y + v + 1);
    stroke(g, light ? '#ffe4ba' : '#220800', 0.3 + rand() ** 3 * 1.6);
    for (let i = 0; i < 6; i++) {
      g.globalAlpha = rand() * (spruce ? 0.086 : 0.075);
      bar(g, x + rand() * w, y + v + rand(), rand() ** 3 * w * 0.14, 0.45, light ? '#ffebcc' : '#080304');
    }
  }
  g.restore();
}

function soundboard(g: G, n: Neck) {
  const { w, h, mid } = n, joint = xOf(n, 12);
  bar(g, 0, 0, w, h, ramp(g.createRadialGradient(w * 0.38, h * 0.45, 0, w * 0.38, h * 0.45, w * 0.46), '#323031', '#1b1b1f', '#0d0e12'));
  g.save(); g.beginPath(); g.moveTo(joint, mid);
  g.translate(0, mid); g.scale(w, h);
  g.bezierCurveTo(0.49, -0.34, 0.55, -0.504, 0.634, -0.504);
  g.bezierCurveTo(0.714, -0.504, 0.74, -0.388, 0.816, -0.388);
  g.bezierCurveTo(0.89, -0.388, 0.923, -0.62, 1.02, -0.65);
  g.lineTo(1.02, 0.65);
  g.bezierCurveTo(0.923, 0.62, 0.89, 0.388, 0.816, 0.388);
  g.bezierCurveTo(0.74, 0.388, 0.714, 0.504, 0.634, 0.504);
  g.bezierCurveTo(0.55, 0.504, 0.49, 0.34, joint / w, 0);
  g.scale(1 / w, 1 / h); g.translate(0, -mid);
  g.closePath();
  shadow(g, 9, 21, '#000c'); stroke(g, '#130a09', 16);
  shadow(g, 0, 0, 'transparent');
  stroke(g, ramp(g.createLinearGradient(0, 0, 0, h), '#aea097', '#36262a', '#160c0a', '#48332b', '#110908'), 14);
  stroke(g, '#1e0e0b', 10); stroke(g, '#c5945e', 6); stroke(g, '#321511', 4); stroke(g, '#dfbb80', 1.5);
  g.clip();
  const top = g.createRadialGradient(w * 0.652, h * 0.29, 0, w * 0.70, h * 0.35, w * 0.37);
  bar(g, joint, 0, w - joint, h, ramp(top, '#e2b778', '#c18646', '#905027', '#69361c', '#2a140d'));
  grain(g, joint, 0, w - joint, h, true);
  bar(g, joint, 0, w - joint, h, ramp(g.createLinearGradient(w * 0.58, 0, w * 0.77, h), '#fff4da50', '#fed09206', '#40180d20', '#210d0a94'));
  g.restore();
}

function rosette(g: G, x: number, y: number, r: number) {
  g.save(); g.translate(x, y); g.scale(r / 90, r / 90);
  const disk = (size: number, color: Paint) => {
    g.beginPath(); g.arc(0, 0, size, 0, TAU); g.fillStyle = color; g.fill();
  };
  const maple = '#eac18a', rose = '#743326', dark = '#251715';
  for (const [size, c] of [[122, dark], [120, maple], [119, rose], [118, dark], [116, maple], [115, dark],
    [112, maple], [111, dark], [102, maple], [101, dark], [98, maple], [97, dark], [95, rose], [94, dark], [93, '#c48245']] as const) disk(size, c);
  for (let i = 0; i < 72; i++) {
    g.rotate(TAU / 72);
    g.beginPath(); g.moveTo(-4.6, 106.5); g.lineTo(0, 103); g.lineTo(4.6, 106.5); g.lineTo(0, 110); g.closePath();
    g.fillStyle = rose; g.fill(); stroke(g, maple, 0.95);
    bar(g, -1, 105.5, 2, 2, '#de975a');
    for (let j = -3; j <= 3; j += 3) {
      g.beginPath(); g.moveTo(j - 1, 112); g.lineTo(j + 1, 115); g.moveTo(j + 1, 98); g.lineTo(j - 1, 101);
      stroke(g, '#c89b64', 1.2);
    }
  }
  disk(122, ramp(g.createLinearGradient(0, -122, 0, 122), '#ffdfbb1a', '#360d0733', '#180703a8'));
  disk(91, ramp(g.createLinearGradient(0, -91, 0, 91), '#160b08', '#48250e', '#e3a15e'));
  disk(87, ramp(g.createRadialGradient(25, 30, 2, 0, 0, 88), '#261612', '#100b0b', '#040304', '#020203'));
  g.restore();
}

function bridge(g: G, n: Neck) {
  const { bridge: x, mid, atBridge: gap } = n, h = 2.98 * gap;
  g.save(); g.translate(x, mid); g.scale(n.w / 980, 1);
  const band = (x: number, w: number, ...colors: string[]) => ramp(g.createLinearGradient(x, 0, x + w, 0), ...colors);
  shadow(g, 6, 8, '#160703bf');
  bar(g, -10, -4.4 * gap, 49, 8.8 * gap, band(-10, 49, '#180d0b', '#542f23', '#291716', '#462418', '#190f0c'), 2);
  shadow(g, 0, 0, 'transparent');
  bar(g, -9, -4.4 * gap, 47, 8.8 * gap, ramp(g.createLinearGradient(0, -4.4 * gap, 0, 4.4 * gap), '#ffdfb743', '#16080500', '#0007'), 1);
  bar(g, -10, -h, 49, h * 2, '#130a09', 1);
  bar(g, -9, -h, 18, h * 2 - 2, band(-9, 18, '#765040', '#2a1812', '#160d0a', '#593528', '#28150f'), 2);
  bar(g, -2.7, -h + 3, 5, h * 2 - 7, band(-3, 6, '#9d8261', '#fff6db', '#d2b88e', '#61442c'), 1);
  bar(g, 14, -h, 24, h * 2 - 2, band(14, 24, '#694835', '#311c19', '#48261a', '#211210'));
  for (const i of [15, 35]) bar(g, i, -h, 1.6, h * 2 - 2, '#c2a57a');
  g.save(); g.beginPath(); g.rect(-10, -4.4 * gap, 49, 8.8 * gap); g.clip();
  g.rotate(TAU / 4); grain(g, -4.4 * gap, -39, gap * 8.8, 49); g.restore();
  for (let s = 0; s < STRINGS; s++) {
    const y = yOf(n, s, x) - mid, sign = wound(s) ? 1 : -1;
    g.save(); g.translate(0, y); g.scale(1, sign);
    g.beginPath(); g.moveTo(0, 0); g.lineTo(13, 0);
    g.moveTo(11, 0); g.quadraticCurveTo(10, -4, 15, -3);
    g.lineTo(35, 1); g.quadraticCurveTo(39, 2, 40, 10 + s * 0.8);
    g.moveTo(13, 1); g.lineTo(37, -2);
    stroke(g, '#130908', GAUGE[s] + 1.1); stroke(g, wound(s) ? '#bcb09d' : '#a9906d', GAUGE[s]);
    stroke(g, '#fff3d7', 0.55);
    for (let j = 0; j < (wound(s) ? 1 : 3); j++) {
      const u = 32 - j * 5;
      g.beginPath(); g.moveTo(u - 2, -2.4); g.quadraticCurveTo(u, -1, u, 1.5);
      stroke(g, '#2c1e19', 2.8); stroke(g, '#e2d5b9', 1.5);
    } g.restore();
  }
  g.restore();
}

function fingerboard(g: G, n: Neck) {
  const { mid, nut } = n, end = xOf(n, FRETS) + 6;
  const edge = (x: number) => yOf(n, 0, x) - mid + n.atNut * 0.62;
  const a = edge(nut), b = edge(end);
  g.save();
  g.beginPath(); g.moveTo(-2, mid - a - 13); g.quadraticCurveTo(nut - 14, mid - a - 1, nut, mid - a);
  g.lineTo(nut, mid + a); g.quadraticCurveTo(nut - 14, mid + a + 1, -2, mid + a + 13); g.closePath();
  g.fillStyle = ramp(g.createLinearGradient(0, mid - a, nut, mid + a), '#754331', '#221414', '#472316', '#160c0a');
  g.fill(); stroke(g, '#936749', 1);
  g.save(); g.clip();
  grain(g, 0, mid - a - 13, nut, 2 * a + 26);
  bar(g, -10, mid - a - 13, nut, 2 * a + 26, ramp(g.createLinearGradient(0, 0, nut, 0), '#050404b0', '#09070700'));
  g.restore();
  g.beginPath(); g.moveTo(nut, mid - a); g.lineTo(end, mid - b); g.lineTo(end, mid + b); g.lineTo(nut, mid + a); g.closePath();
  shadow(g, 10, 14, '#000b'); g.fillStyle = '#090709'; g.fill();
  shadow(g, 4, 3, '#000c'); stroke(g, '#100c0c', 3);
  shadow(g, 0, 0, 'transparent'); g.clip();
  bar(g, nut, mid - b, end - nut, 2 * b, ramp(g.createLinearGradient(0, mid - b, 0, mid + b), '#48413e', '#2c2726', '#241e1c', '#191515', '#110f10'));
  grain(g, nut, mid - b, end - nut, 2 * b);
  bar(g, nut, mid - b, end - nut, 2 * b, ramp(g.createLinearGradient(0, mid - b, end, mid + b), '#05050a77', '#b3c9f009', '#30212100', '#0b090838'));
  stroke(g, '#d6c1a14a', 2);
  g.restore();
  const bone = ramp(g.createLinearGradient(nut - 8, 0, nut + 1, 0), '#654a38', '#dfc9a5', '#fff0d3', '#d7c4a4', '#745948');
  bar(g, nut - 8, mid - a, 9, 2 * a, bone, 1.5);
  for (let f = 1; f <= FRETS; f++) {
    const x = xOf(n, f), e = edge(x) - 0.8;
    bar(g, x - 2, mid - e, 6, 2 * e, ramp(g.createLinearGradient(x - 2, 0, x + 4, 0), '#0002', '#000c', '#0000'));
    const wire = ramp(g.createLinearGradient(x - 1.6, 0, x + 1.6, 0), '#383439', '#f4e3c9', '#ae9f8b', '#655953', '#32292a');
    bar(g, x - 1.6, mid - e, 3.2, 2 * e, wire, 1.5);
    const shine = ramp(g.createLinearGradient(0, mid - e, 0, mid + e), '#fff9e0aa', '#dce4ff15', '#18100e55', '#ffedca30', '#1d161577');
    bar(g, x - 1.5, mid - e, 2.8, 2 * e, shine, 1);
  }
  g.save(); shadow(g, 1, 2, '#000');
  g.font = '500 10px ' + SANS; g.textAlign = 'center';
  for (const f of [3, 5, 7, 9, 12, 15]) {
    const x = (xOf(n, f - 1) + xOf(n, f)) / 2;
    g.fillStyle = f === 15 ? '#ffdfab' : '#b6afa4'; g.fillText(String(f), x, mid + edge(x) + 20);
  }
  g.restore();
}

/** Wood, inlay and hardware share the view's size- and density-keyed layer. */
export function drawGuitar(g: G, n: Neck) {
  soundboard(g, n);
  rosette(g, n.w * 0.723, n.mid, Math.min(n.w * 0.088, n.h * 0.27));
  bridge(g, n);
  fingerboard(g, n);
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
