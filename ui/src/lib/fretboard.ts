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

const GAUGE = [2.5, 2.1, 1.7, 1.75, 1.4, 1.15];
const wound = (s: number) => s < 3;

/** What does not move: wood, frets, soundhole, bridge. */
export function drawGuitar(g: G, n: Neck) {
  const { w, h, nut, bridge, mid } = n, end = xOf(n, FRETS) + 6, joint = xOf(n, 12), hole = xOf(n, 23), r = h * 0.26;
  const edge = (x: number) => n.atNut * 3.05 + (n.atBridge - n.atNut) * 3 * (x - nut) / (bridge - nut);
  // the top: spruce in low light
  const top = g.createLinearGradient(joint, 0, w, h);
  top.addColorStop(0, '#3a2918'); top.addColorStop(0.45, '#5d4327'); top.addColorStop(1, '#2c1f13');
  const outline = () => {
    g.beginPath();
    g.moveTo(joint, mid - edge(joint)); g.bezierCurveTo(joint - 4, h * 0.1, joint + w * 0.05, -h * 0.04, joint + w * 0.16, -h * 0.05);
    g.lineTo(w + 4, -h * 0.05); g.lineTo(w + 4, h * 1.05); g.lineTo(joint + w * 0.16, h * 1.05);
    g.bezierCurveTo(joint + w * 0.05, h * 1.04, joint - 4, h * 0.95, joint, mid + edge(joint)); g.closePath();
  };
  outline(); g.fillStyle = top; g.fill();
  g.save(); g.clip();
  g.lineWidth = 1;
  for (let y = 3, i = 0; y < h; y += 3.5 + (i * 7 % 5) * 0.5, i++) { g.strokeStyle = `rgba(20, 12, 5, ${0.1 + (i * 13 % 7) * 0.018})`; g.beginPath(); g.moveTo(joint, y); g.lineTo(w, y + 0.8); g.stroke(); }
  g.restore();
  outline(); g.strokeStyle = '#8a6a43'; g.lineWidth = 1.5; g.stroke();
  // rosette and soundhole
  for (const [q, width, c] of [[1.2, 1, '#8a6a43'], [1.13, r * 0.09, '#2a1c10'], [1.06, 1, '#8a6a43']] as const) { g.beginPath(); g.arc(hole, mid, r * q, 0, 7); g.strokeStyle = c; g.lineWidth = width; g.stroke(); }
  g.save(); g.setLineDash([2.5, 4]); g.beginPath(); g.arc(hole, mid, r * 1.13, 0, 7); g.strokeStyle = '#b48a54'; g.lineWidth = r * 0.045; g.stroke(); g.restore();
  const dark = g.createRadialGradient(hole, mid + r * 0.3, r * 0.2, hole, mid, r);
  dark.addColorStop(0, '#17100b'); dark.addColorStop(1, '#080605');
  g.beginPath(); g.arc(hole, mid, r, 0, 7); g.fillStyle = dark; g.fill();
  // the bridge
  const by = 4.1 * n.atBridge;
  g.fillStyle = '#23160d'; g.beginPath(); g.roundRect(bridge - 5, mid - by, w * 0.032, by * 2, 4); g.fill();
  g.fillStyle = '#d9ceb4'; g.fillRect(bridge - 1.5, mid - 2.9 * n.atBridge, 3, 5.8 * n.atBridge);
  // the fretboard and its head
  const ebony = g.createLinearGradient(0, mid - edge(nut), 0, mid + edge(nut));
  ebony.addColorStop(0, '#2c2320'); ebony.addColorStop(0.5, '#1d1715'); ebony.addColorStop(1, '#14100f');
  g.fillStyle = '#2b1c11'; g.beginPath(); g.moveTo(nut, mid - edge(nut)); g.lineTo(0, mid - edge(nut) * 1.22); g.lineTo(0, mid + edge(nut) * 1.22); g.lineTo(nut, mid + edge(nut)); g.fill();
  g.fillStyle = ebony; g.beginPath(); g.moveTo(nut, mid - edge(nut)); g.lineTo(end, mid - edge(end)); g.lineTo(end, mid + edge(end)); g.lineTo(nut, mid + edge(nut)); g.fill();
  for (let f = 1; f <= FRETS; f++) {
    const x = xOf(n, f), e = edge(x) - 1;
    g.fillStyle = '#0b0908'; g.fillRect(x + 1, mid - e, 1.5, e * 2);
    g.fillStyle = f === 12 ? '#c9b48c' : '#8d8272'; g.fillRect(x - 1, mid - e, 2, e * 2);
  }
  g.fillStyle = '#e4dac2'; g.fillRect(nut - 4, mid - edge(nut), 4, edge(nut) * 2);
  // the numbers of the places a hand looks for
  g.font = '400 10px "Inter", system-ui, sans-serif'; g.textAlign = 'center'; g.fillStyle = '#7d7363';
  for (const f of [3, 5, 7, 9, 12, 15]) g.fillText(String(f), (xOf(n, f - 1) + xOf(n, f)) / 2, mid + edge(xOf(n, f)) + 15);
}

/** How far each string swings and where its finger is, eased from frame to frame. */
export interface Hand { swing: Float32Array; fret: Float32Array; finger: Float32Array; aside: Float32Array; node: boolean[] }
export const newHand = (): Hand => ({ swing: new Float32Array(STRINGS), fret: new Float32Array(STRINGS), finger: new Float32Array(STRINGS), aside: new Float32Array(STRINGS), node: Array(STRINGS).fill(false) });

/** Follows the engine; returns how much still moves (0 = the picture stands still). */
export function follow(m: Hand, strings: Uint8Array | null): number {
  let change = 0;
  const to = (a: Float32Array, s: number, x: number, k: number) => { const v = a[s] + (x - a[s]) * k; a[s] = Math.abs(v - x) < 0.004 ? x : v; change = Math.max(change, Math.abs(x - a[s])); };
  for (let s = 0; s < STRINGS; s++) {
    const q = strings ? stringAt(strings, s) : null, up = q ? Math.max(0, Math.min(1, (q.level - 0.42) / 0.5)) : 0;
    to(m.swing, s, up * up, up * up > m.swing[s] ? 0.8 : 0.25);
    const on = !!q && q.held && q.fret > 0.5;
    // a finger lands where it is needed; only a slide carries it along the string
    if (on && (m.finger[s] < 0.05 || !q.moving && Math.abs(q.fret - m.fret[s]) > 0.6)) m.fret[s] = q.fret;
    else if (on) to(m.fret, s, q.fret, 0.6);
    to(m.finger, s, on ? 1 : 0, on ? 0.6 : 0.3);
    to(m.aside, s, q && q.held ? q.aside : 0, 0.6);
    if (on) m.node[s] = q.node;
    if (m.swing[s] > 0.01) change = Math.max(change, 0.02);
  }
  return change;
}

export interface Shown { pluck: number; mute: number; over: { string: number; fret: number } | null; grip: boolean }

/** Strings, fingers and the place where the right hand plays. `t` in seconds (0 = no motion wanted). */
export function drawStrings(g: G, n: Neck, m: Hand, show: Shown, t: number) {
  const px = pluckAt(n, show.pluck), y0 = yOf(n, 5, px) - 11, y1 = yOf(n, 0, px) + 11;
  if (show.mute > 0.01) {
    const x = n.bridge - (n.bridge - n.nut) * 0.075, shade = g.createLinearGradient(x, 0, n.bridge, 0);
    shade.addColorStop(0, 'rgba(240, 200, 150, 0)'); shade.addColorStop(1, `rgba(240, 200, 150, ${0.34 * show.mute})`);
    g.fillStyle = shade; g.fillRect(x, yOf(n, 5, x) - 9, n.bridge - x, yOf(n, 0, x) - yOf(n, 5, x) + 18);
  }
  for (let s = 0; s < STRINGS; s++) {
    const amount = m.swing[s], stop = m.finger[s] > 0.5 && !m.node[s] ? fingerAt(n, m.fret[s]) : n.nut;
    const pull = m.aside[s] * -n.atNut * 0.32 * (s < 3 ? -1 : 1) * m.finger[s], ya = yOf(n, s, stop) + pull, yb = yOf(n, s, n.bridge), y = yOf(n, s, n.nut);
    const color = wound(s) ? '#c9ad7e' : '#efe6d2', mx = (stop + n.bridge) / 2, my = (ya + yb) / 2, a = amount * n.atNut * 0.62;
    g.lineCap = 'round'; g.strokeStyle = 'rgba(0, 0, 0, .45)'; g.lineWidth = GAUGE[s];
    g.beginPath(); g.moveTo(0, y + 2.5); g.lineTo(stop, ya + 2.5); g.lineTo(n.bridge, yb + 2.5); g.stroke();
    if (a > 0.3) {
      g.globalAlpha = 0.16 + 0.24 * amount; g.fillStyle = '#ffb765';
      g.beginPath(); g.moveTo(stop, ya); g.quadraticCurveTo(mx, my + a * 2, n.bridge, yb); g.quadraticCurveTo(mx, my - a * 2, stop, ya); g.fill();
      g.globalAlpha = 1;
    }
    const swing = a > 0.3 ? Math.sin(t * (31 + s * 5) + s) * a * 1.7 : 0;
    g.strokeStyle = amount > 0.02 ? mix(color, amount) : color; g.lineWidth = GAUGE[s];
    g.beginPath(); g.moveTo(0, y); g.lineTo(n.nut, y); g.lineTo(stop, ya); g.quadraticCurveTo(mx, my + swing, n.bridge + 6, yb); g.stroke();
    if (wound(s)) { g.save(); g.setLineDash([1, 2]); g.strokeStyle = 'rgba(40, 24, 10, .5)'; g.lineWidth = GAUGE[s] * 0.8; g.stroke(); g.restore(); }
  }
  g.lineCap = 'butt';
  // where the right hand plucks
  g.strokeStyle = show.grip ? '#f3d7a6' : 'rgba(243, 215, 166, .5)'; g.lineWidth = 1.25;
  g.beginPath(); g.moveTo(px, y0); g.lineTo(px, y1); g.stroke();
  g.fillStyle = show.grip ? '#f3d7a6' : '#c8a873'; g.beginPath(); g.arc(px, y1 + 4, 4, 0, 7); g.fill();
  const dot = n.atNut * 0.4;
  if (show.over) {
    const x = fingerAt(n, show.over.fret);
    g.strokeStyle = 'rgba(243, 215, 166, .75)'; g.lineWidth = 1.25; g.beginPath(); g.arc(show.over.fret ? x : n.nut - 2, yOf(n, show.over.string, x), dot, 0, 7); g.stroke();
  }
  for (let s = 0; s < STRINGS; s++) if (m.finger[s] > 0.03) {
    const x = m.node[s] ? xOf(n, m.fret[s]) : fingerAt(n, m.fret[s]), y = yOf(n, s, x) + m.aside[s] * -n.atNut * 0.32 * (s < 3 ? -1 : 1);
    g.globalAlpha = m.finger[s]; g.beginPath(); g.arc(x, y, dot * (0.7 + 0.3 * m.finger[s]), 0, 7);
    if (m.node[s]) { g.strokeStyle = '#ffcf8f'; g.lineWidth = 2; g.stroke(); } else { g.fillStyle = '#ffb765'; g.fill(); g.fillStyle = 'rgba(255, 246, 228, .55)'; g.beginPath(); g.arc(x - dot * 0.25, y - dot * 0.3, dot * 0.32, 0, 7); g.fill(); }
    g.globalAlpha = 1;
  }
}
const mix = (c: string, a: number) => { const to = [255, 205, 140], v = (i: number) => { const x = parseInt(c.slice(1 + 2 * i, 3 + 2 * i), 16); return Math.round(x + (to[i] - x) * Math.min(1, a * 1.4)); }; return `rgb(${v(0)}, ${v(1)}, ${v(2)})`; };
