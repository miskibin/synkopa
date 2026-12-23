// Limiter: input and output peaks over the last seconds, on a scale that goes past 0 dB.
import type { Fx } from '../../api/types';
import type { FxFrame } from '../../api/telemetry';
import { clamp } from '../../lib/format';
import { langReadyKey, t as tr } from '../../lib/i18n';
import { Layer } from '../../ui/frameLoop';
import { MONO10, MONO11, MONO9, rgba, SANS10, SANS11, T, TimeRing, type Viz } from './common';

const SECS = 6, TOP = 12, FLOOR = -36;
const HEAD = 26, FOOT = 18, LEFT = 34, COL = 26;
const lin2db = (x: number) => (x > 1e-6 ? 20 * Math.log10(x) : -120);
const num = (db: number) => (db > -100 ? (db > 0.05 ? '+' : '') + (Math.abs(db) < 0.05 ? 0 : db).toFixed(1) : '−∞').replace('-', '−');

/** The history plot (x, w), the three meters after it, the dB scale (y0..y0+h). */
export function limGeom(W: number, H: number) {
  const mw = 3 * COL + 2 * 10, mx = W - mw - 12;
  return { x: LEFT, w: mx - 14 - LEFT, mx, y0: HEAD, h: H - HEAD - FOOT };
}
export const limY = (db: number, H: number) => HEAD + clamp((TOP - db) / (TOP - FLOOR), 0, 1) * (H - HEAD - FOOT);
export const limDb = (y: number, H: number) => TOP - (y - HEAD) / (H - HEAD - FOOT) * (TOP - FLOOR);
/** The pointer is on the Ceiling line. */
export const limHit = (ceil: number, x: number, y: number, W: number, H: number) => {
  const G = limGeom(W, H);
  return x >= G.x && x <= G.x + G.w && Math.abs(y - limY(ceil, H)) < 7;
};

export class LimitViz implements Viz {
  cursor = 'default';
  hover = false; drag = false;
  private layer = new Layer();
  /** Input before Gain, output, gain reduction: dB. The input is raised by Gain when drawn, so turning the knob shows at once. */
  private ring = new TimeRing(SECS * 70 + 60, 3);
  private lastPush = 0; private lastLoud = -1e12;
  /** When it was last switched on or off: the words describe only what came after. */
  private since = -1e12; private bypassed: boolean | null = null;

  ingest(a: FxFrame, at: number) {
    const i = lin2db(a.inPeak), o = lin2db(a.outPeak);
    this.ring.push(at, [i, o, i > -100 ? Math.min(0, a.grDb) : 0], a.seq);
    this.lastPush = at;
    if (i > -90 || o > -90) this.lastLoud = at;
  }

  update(fx: Fx, a: FxFrame | null, now: number): boolean {
    if (this.bypassed !== fx.bypass) { if (this.bypassed !== null) this.since = now; this.bypassed = fx.bypass; }
    const live = now - this.lastLoud < SECS * 1000 + 400;
    // no telemetry (stopped): silence scrolls the last sound out of the window
    if (!a && live && now - this.lastPush > 33) { this.ring.push(now, [-120, -120, 0]); this.lastPush = now; }
    return live;
  }

  draw(g: CanvasRenderingContext2D, W: number, H: number, fx: Fx, _a: FxFrame | null, ex: { now: number }) {
    const p = fx.params, G = limGeom(W, H), Y = (db: number) => limY(db, H), bottom = G.y0 + G.h;
    const ceil = p.ceil ?? -1, gain = fx.bypass ? 0 : p.gain ?? 0, zero = Math.round(Y(0)) + 0.5, cy = Math.round(Y(ceil)) + 0.5;
    g.fillStyle = T.viz; g.fillRect(0, 0, W, H);
    g.drawImage(this.layer.get(W, H, 'lim' + langReadyKey(), c => {
      c.fillStyle = T.vizPanel; c.fillRect(G.x, G.y0, G.w, G.h);
      for (let k = 0; k < 3; k++) c.fillRect(G.mx + k * (COL + 10), G.y0, COL, G.h);
      // above 0 dB nothing survives a WAV export or a sound card
      c.fillStyle = rgba(T.red, 0.1 * T.tint); c.fillRect(G.x, G.y0, G.w, zero - G.y0);
      for (let k = 0; k < 2; k++) c.fillRect(G.mx + k * (COL + 10), G.y0, COL, zero - G.y0);
      c.lineWidth = 1; c.textAlign = 'right';
      for (let db = TOP; db >= FLOOR; db -= 6) {
        const y = Math.round(Y(db)) + 0.5;
        if (db) { c.strokeStyle = T.vizGrid2; c.beginPath(); c.moveTo(G.x, y); c.lineTo(G.x + G.w, y); c.stroke(); }
        c.font = db ? MONO10 : MONO11; c.fillStyle = db ? T.vizLabel : T.fgHi;
        c.fillText(db > 0 ? '+' + db : String(db).replace('-', '−'), G.x - 6, y + (db === TOP ? 7 : 3.5));
      }
      c.textAlign = 'center'; c.font = MONO9; c.fillStyle = T.fg3;
      [tr('c.viz.in'), tr('c.viz.out'), 'GR'].forEach((s, k) => c.fillText(s, G.mx + k * (COL + 10) + COL / 2, H - 6));
    }) as CanvasImageSource, 0, 0, W, H);

    // ---- history
    const R = this.ring, tEnd = R.clock(ex.now), t0 = tEnd - SECS * 1000;
    const px = (t: number) => G.x + (t - t0) / (SECS * 1000) * G.w;
    let first = R.n;
    for (let i = R.n - 1; i >= 0; i--) { first = i; if (R.t[R.at(i)] < t0) break; }
    let inMax = -120, outMax = -120, grMax = 0;
    for (let i = first; i < R.n; i++) {
      const j = R.at(i); if (R.t[j] < Math.max(t0, this.since)) continue;
      inMax = Math.max(inMax, R.ch[0][j]); outMax = Math.max(outMax, R.ch[1][j]); grMax = Math.min(grMax, R.ch[2][j]);
    }
    if (inMax > -100) inMax += gain;
    const path = (c: number, add: number) => {
      g.beginPath(); g.moveTo(px(R.t[R.at(first)]), bottom);
      for (let i = first; i < R.n; i++) { const j = R.at(i); g.lineTo(px(R.t[j]), Y(R.ch[c][j] + add)); }
      g.lineTo(px(R.t[R.at(R.n - 1)]), bottom); g.closePath();
    };
    /** Fills the current path in one dB range only. */
    const band = (c: number, add: number, hi: number, lo: number, fill: string) => {
      const y1 = Y(hi), y2 = Y(lo); if (y2 <= y1) return;
      g.save(); g.beginPath(); g.rect(G.x, y1, G.w, y2 - y1); g.clip(); path(c, add); g.fillStyle = fill; g.fill(); g.restore();
    };
    if (R.n - first > 1) {
      band(0, gain, TOP, 0, T.red);
      if (!fx.bypass) band(0, gain, 0, ceil, T.amber);
      band(0, gain, fx.bypass ? 0 : ceil, FLOOR, rgba(T.pre, 0.35));
      if (!fx.bypass) {
        g.save(); g.beginPath(); g.rect(G.x, G.y0, G.w, G.h); g.clip();
        path(1, 0); g.fillStyle = T.viz; g.fill(); g.fillStyle = rgba(T.blue, 0.6); g.fill();
        g.restore();
        // still over 0 dB on the way out (Mix below 100 %)
        band(1, 0, TOP, 0, T.red);
      }
    }

    // ---- the two lines that matter
    g.lineWidth = 1.5; g.strokeStyle = T.fgHi; g.beginPath(); g.moveTo(G.x, zero); g.lineTo(G.x + G.w, zero); g.stroke();
    g.font = SANS10; g.fillStyle = T.red; g.textAlign = 'left'; g.fillText(tr('c.viz.limOver'), G.x + 8, G.y0 + 14);
    g.globalAlpha = fx.bypass ? 0.45 : 1;
    const hot = this.hover || this.drag;
    g.strokeStyle = T.amber; g.lineWidth = hot ? 2.5 : 1.5; g.setLineDash([5, 4]);
    g.beginPath(); g.moveTo(G.x, cy); g.lineTo(G.x + G.w, cy); g.stroke(); g.setLineDash([]);
    g.font = SANS10;
    const lab = tr('c.fx.sec.ceiling') + ' ' + num(ceil) + ' dB', lw = g.measureText(lab).width + 18, lx = G.x + G.w - lw - 6;
    g.fillStyle = T.amber; g.beginPath(); g.roundRect(lx, cy + 4, lw, 17, 4); g.fill();
    g.fillStyle = T.onBand; g.fillText('↕ ' + lab, lx + 6, cy + 16);
    g.globalAlpha = 1;

    // ---- meters: now (filled), the loudest of the window (tick and number)
    const v = (c: number) => (R.n ? R.valueAt(c, tEnd) : -120), inNow = v(0) + gain, outNow = v(1), grNow = R.n ? v(2) : 0;
    const meter = (k: number, db: number, max: number, body: string) => {
      const x = G.mx + k * (COL + 10);
      const seg = (hi: number, lo: number, fill: string) => { const a = Y(Math.min(hi, db)), b = Y(lo); if (db > lo && b > a) { g.fillStyle = fill; g.fillRect(x, a, COL, b - a); } };
      const on = !k && !fx.bypass;
      seg(TOP, 0, T.red); if (on) seg(0, ceil, T.amber); seg(on ? ceil : 0, FLOOR, body);
      if (max > FLOOR) { g.fillStyle = max > 0.05 ? T.red : T.fgHi; g.fillRect(x, Y(max) - 1, COL, 2); }
      g.fillStyle = max > 0.05 ? T.red : T.fg2; g.fillText(num(max), x + COL / 2, G.y0 - 8);
    };
    g.font = MONO10; g.textAlign = 'center';
    meter(0, inNow, inMax, rgba(T.pre, 0.6)); meter(1, outNow, outMax, T.blue);
    const gx = G.mx + 2 * (COL + 10), grH = (db: number) => clamp(-db / (TOP - FLOOR), 0, 1) * G.h;
    g.fillStyle = T.amber; g.fillRect(gx, G.y0, COL, grH(grNow));
    if (grMax < -0.05) g.fillRect(gx, G.y0 + grH(grMax) - 1, COL, 2);
    g.fillStyle = grMax < -0.05 ? T.amber : T.fg2; g.fillText(num(grMax < -0.05 ? grMax : 0), gx + COL / 2, G.y0 - 8);
    g.strokeStyle = T.fgHi; g.lineWidth = 1; g.beginPath(); g.moveTo(G.mx, zero); g.lineTo(G.mx + 2 * COL + 10, zero); g.stroke();

    // ---- what it means, in words
    const over = inMax > 0.05;
    const [msg, col] = inMax < -100 ? [tr('c.viz.limIdle'), T.fg3]
      : over && fx.bypass ? [tr('c.viz.limClips', { over: num(inMax) }), T.red]
      : over ? [tr('c.viz.limSaved', { over: num(inMax), out: num(outMax) }), outMax > 0.05 ? T.red : T.amber]
      : !fx.bypass && inMax > ceil + 0.05 ? [tr('c.viz.limWorks', { gr: num(-grMax).replace('+', '') }), T.amber]
      : [tr('c.viz.limClear', { room: num(ceil - inMax).replace('+', '') }), T.green];
    g.textAlign = 'left'; g.font = SANS11; g.fillStyle = col as string; g.fillText(msg as string, G.x, 17);
    // legend and time span
    g.font = MONO9; g.fillStyle = T.vizLabel; g.fillText('−' + SECS + ' s', G.x, H - 6);
    let kx = G.x + 44;
    for (const [c, s] of [[rgba(T.pre, 0.6), tr('c.viz.limIn')], [T.blue, tr('c.viz.output')], [T.amber, tr('c.viz.limCut')], [T.red, tr('c.viz.limClip')]]) {
      g.fillStyle = c; g.fillRect(kx, H - 13, 8, 8); g.fillStyle = T.fg3; g.fillText(s, kx + 12, H - 6);
      kx += 12 + g.measureText(s).width + 16;
    }
  }
}
