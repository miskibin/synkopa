// Saturator: the curve, what it does to a wave, and the harmonics it adds to the signal.
import type { Fx } from '../../api/types';
import { SCOPE_LEN, type FxFrame } from '../../api/telemetry';
import { clamp, dbg } from '../../lib/format';
import { langReadyKey, t as tr } from '../../lib/i18n';
import { satCurve, satDriveDb } from '../../lib/saturator';
import { Layer } from '../../ui/frameLoop';
import { FXMETA } from '../../ui/icons';
import { freqGrid, MONO9, rgba, SANS10, specCurve, T, TeleGate, type Viz } from './common';

/** Longest in → out delay searched when lining the two scopes up (the oversampler's latency). */
const SAT_LAG = 48;
const SAT_N = SCOPE_LEN - SAT_LAG;
/** The level the drawing assumes while nothing plays. */
const IDLE_DB = -6;
/** `AXIS`: the frequency labels' strip under the spectrum. */
const HEAD = 24, PAD = 8, GAP = 10, AXIS = 15;

/** The three panels: x, width (all of them HEAD..H−PAD high). */
export function satGeom(W: number, H: number) {
  const h = H - HEAD - PAD, cw = Math.min(h, Math.round(W * 0.27)), rest = W - 2 * PAD - 2 * GAP - cw;
  const ww = Math.round(rest * 0.42), wx = PAD + cw + GAP, sx = wx + ww + GAP;
  return { y: HEAD, h, cx: PAD, cw, wx, ww, sx, sw: rest - ww };
}

/**
 * Left to right, the way the effect works. CURVE: input level across, output level up (as FL's
 * WaveShaper); dashed = untouched, bright = the part the signal reaches at its present level.
 * WAVE: a sine at that level before (grey) and after (colour): the flattened tops are the
 * saturation. SPECTRUM: the real signal, with what the stage added tinted.
 */
export class SatViz implements Viz {
  cursor = 'default';
  private layer = new Layer();
  private gate = new TeleGate();
  private specIn = new Float32Array(128).fill(-120);
  private specOut = new Float32Array(128).fill(-120);
  private live = false;
  /** Share of the output that is not a scaled copy of the input (0..1), smoothed. */
  private amount = 0;
  /** Input peak, dBFS: up at once, down slowly, so the picture does not flicker with the wave. */
  private levelDb = IDLE_DB;

  update(_fx: Fx, a: FxFrame | null) {
    if (!this.gate.fresh(a, 2)) return false;
    const f = a!, i0 = f.scopeIn, o0 = f.scopeOut, was = this.live;
    this.live = f.inPeak > 1e-4;
    this.specIn.set(f.specIn); this.specOut.set(f.specOut);
    const db = this.live ? 20 * Math.log10(f.inPeak) : IDLE_DB;
    this.levelDb = !this.live || !was ? db : Math.max(db, this.levelDb - 0.25);
    // line the output up with the input: the lag with the strongest correlation
    let best = 0, bc = 0;
    for (let lag = 0; lag <= SAT_LAG; lag++) {
      let c = 0;
      for (let i = 0; i < SAT_N; i += 2) c += i0[i] * o0[i + lag];
      if (Math.abs(c) > Math.abs(bc)) { bc = c; best = lag; }
    }
    let sii = 0, sio = 0, soo = 0;
    for (let i = 0; i < SAT_N; i++) {
      const x = i0[i], y = o0[i + best];
      sii += x * x; sio += x * y; soo += y * y;
    }
    // what is left of the output after the best-fitting gain of the input is taken out
    const gain = sii > 1e-9 ? sio / sii : 0, res = Math.max(0, soo - gain * sio);
    const amt = this.live && soo > 1e-9 ? Math.sqrt(res / soo) : 0;
    this.amount += (amt - this.amount) * 0.25;
    return true;
  }

  draw(g: CanvasRenderingContext2D, W: number, H: number, fx: Fx) {
    const col = fx.bypass ? T.vizLabel : FXMETA.sat.color, G = satGeom(W, H), { y: y0, h } = G, p = fx.params;
    const driveDb = satDriveDb(p), f = satCurve(p), top = Math.max(Math.abs(f(1)), Math.abs(f(-1)));
    const mid = y0 + h / 2, amp = h / 2 * 0.88, level = clamp(dbg(this.levelDb), 0, 1);
    const cx = (x: number) => G.cx + G.cw / 2 + x * G.cw / 2, cy = (x: number) => mid - f(x) / top * amp;
    const curve = (c: CanvasRenderingContext2D, to: number) => {
      c.beginPath();
      for (let i = 0; i <= 120; i++) { const x = (i / 60 - 1) * to; if (i) c.lineTo(cx(x), cy(x)); else c.moveTo(cx(x), cy(x)); }
    };
    g.fillStyle = T.viz; g.fillRect(0, 0, W, H);
    g.drawImage(this.layer.get(W, H, ['sat3', langReadyKey(), p.style, p.drive, p.punish, fx.bypass].join(), c0 => {
      const c = c0 as CanvasRenderingContext2D;
      c.fillStyle = T.vizPanel;
      for (const [x, w] of [[G.cx, G.cw], [G.wx, G.ww], [G.sx, G.sw]]) { c.beginPath(); c.roundRect(x, y0, w, h, 4); c.fill(); }
      c.lineWidth = 1; c.strokeStyle = T.vizGrid2; c.beginPath();
      c.moveTo(G.cx, Math.round(mid) + 0.5); c.lineTo(G.cx + G.cw, Math.round(mid) + 0.5);
      c.moveTo(Math.round(cx(0)) + 0.5, y0); c.lineTo(Math.round(cx(0)) + 0.5, y0 + h);
      c.moveTo(G.wx, Math.round(mid) + 0.5); c.lineTo(G.wx + G.ww, Math.round(mid) + 0.5);
      c.stroke();
      c.setLineDash([4, 4]); c.strokeStyle = T.vizLabel; c.beginPath(); c.moveTo(cx(-1), mid + amp); c.lineTo(cx(1), mid - amp); c.stroke(); c.setLineDash([]);
      curve(c, 1); c.strokeStyle = rgba(col, 0.4); c.lineWidth = 1.5; c.stroke();
      c.save(); c.translate(0, y0); c.beginPath(); c.rect(G.sx, 0, G.sw, h); c.clip(); freqGrid(c, G.sw, h, G.sx); c.restore();
      c.textAlign = 'left'; c.font = SANS10; c.fillStyle = T.fg3;
      c.fillText(tr('c.viz.satCurve'), G.cx + 2, 15); c.fillText(tr('c.viz.satWave'), G.wx + 2, 15); c.fillText(tr('c.viz.satSpec'), G.sx + 2, 15);
      c.font = MONO9; c.fillStyle = T.vizLabel;
      c.fillText(tr('c.viz.out') + ' ↑', cx(0) + 5, y0 + 11);
      c.textAlign = 'right'; c.fillText(tr('c.viz.in') + ' →', G.cx + G.cw - 4, mid + 12);
    }) as CanvasImageSource, 0, 0, W, H);

    // the part of the curve the signal reaches
    const lx = cx(-level), rx = cx(level);
    g.fillStyle = rgba(col, 0.08 * T.tint); g.fillRect(lx, y0, rx - lx, h);
    curve(g, level); g.strokeStyle = col; g.lineWidth = 2.5; g.stroke();
    g.fillStyle = col;
    for (const x of [-level, level]) { g.beginPath(); g.arc(cx(x), cy(x), 3.5, 0, Math.PI * 2); g.fill(); }

    // a sine at that level, before and after, both as tall as their own peak
    const pk = Math.max(1e-9, Math.abs(f(level)), Math.abs(f(-level)));
    const wave = (shape: (s: number) => number) => {
      g.beginPath();
      for (let i = 0; i <= 160; i++) {
        const x = G.wx + i / 160 * G.ww, y = mid - shape(Math.sin(i / 160 * Math.PI * 4)) * amp;
        if (i) g.lineTo(x, y); else g.moveTo(x, y);
      }
    };
    const after = (s: number) => (fx.bypass ? s : f(s * level) / pk);
    g.save(); g.beginPath(); g.rect(G.wx, y0, G.ww, h); g.clip();
    wave(after); g.lineTo(G.wx + G.ww, mid); g.lineTo(G.wx, mid); g.closePath(); g.fillStyle = rgba(col, 0.16 * T.tint); g.fill();
    wave(s => s); g.setLineDash([4, 3]); g.strokeStyle = T.pre; g.lineWidth = 1.2; g.stroke(); g.setLineDash([]);
    wave(after); g.strokeStyle = col; g.lineWidth = 2; g.stroke();
    g.restore();

    // spectrum: the output first, then the input over it, so the tint that stays is what was added
    const sh = h - AXIS, Y = (db: number) => y0 + (1 - clamp((db + 96) / 90, 0, 1)) * sh;
    g.save(); g.beginPath(); g.rect(G.sx, y0, G.sw, sh); g.clip();
    specCurve(g, this.specOut, G.sw, Y, y0 + sh + 2, G.sx); g.fillStyle = rgba(col, 0.55); g.fill();
    specCurve(g, this.specIn, G.sw, Y, y0 + sh + 2, G.sx); g.fillStyle = T.vizPanel; g.fill(); g.fillStyle = rgba(T.pre, 0.3); g.fill();
    specCurve(g, this.specOut, G.sw, Y, y0 + sh + 2, G.sx); g.strokeStyle = col; g.lineWidth = 1.2; g.stroke();
    g.restore();

    // readouts, right-aligned in the title row of their panel
    g.font = MONO9; g.textAlign = 'right';
    g.fillStyle = T.fg3; g.fillText('Drive +' + driveDb.toFixed(1) + ' dB', G.cx + G.cw - 2, 15);
    g.fillStyle = T.vizLabel;
    g.fillText(this.live ? tr('c.viz.satLevel', { db: this.levelDb.toFixed(0) }) : tr('c.viz.satIdle', { db: IDLE_DB }), G.wx + G.ww - 2, 15);
    const on = this.live && !fx.bypass;
    g.fillStyle = on ? col : T.vizLabel;
    g.fillText(tr('c.viz.addedHarmonics') + ' ' + (on ? Math.round(this.amount * 100) + ' %' : '—'), G.sx + G.sw - 2, 15);
    // legend of the two waves
    g.textAlign = 'left';
    g.fillStyle = T.pre; g.fillText('╌ ' + tr('c.viz.before'), G.wx + 6, y0 + h - 6);
    g.textAlign = 'right'; g.fillStyle = col; g.fillText('━ ' + tr('c.viz.after'), G.wx + G.ww - 6, y0 + h - 6);
    g.textAlign = 'left';
  }
}
