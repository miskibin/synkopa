// Pump: one cycle of the ducking curve (Kickstart-style). The gain the effect applies (curve ×
// Mix) over one Length, the dot riding it while playing, the current reduction in dB, and what
// went in and came out over the cycle (peaks per slice, filled in as the playhead passes). The
// shaded part is the curve's slope: drag it left/right to fit the duck to the kick (FxWindow
// wires the pointer handlers).
import type { Fx, PumpCurve } from '../../api/types';
import type { FxFrame } from '../../api/telemetry';
import { clamp } from '../../lib/format';
import { t as tr } from '../../lib/i18n';
import { kneeAt, pumpGain } from '../../lib/pump';
import { S } from '../../state/store';
import { FXMETA } from '../../ui/icons';
import { MONO11, rgba, SANS11, T, type Viz } from './common';

const BINS = 96;

export function pumpCurve(fx: Fx): PumpCurve | null {
  const cs = S.catalog?.pump; if (!cs?.length) return null;
  return cs[clamp(Math.round(fx.params.curve ?? 0), 0, cs.length - 1)];
}
export const pumpSlope = (fx: Fx) => clamp((fx.params.slope ?? 0) / 100, -1, 1);
export const pumpMix = (fx: Fx) => clamp((fx.params.mix ?? 80) / 100, 0, 1);

export function pumpGeom(W: number, H: number) {
  const x0 = 12, x1 = W - 12, y0 = 30, y1 = H - 12;
  return { x0, x1, y0, y1, w: x1 - x0, h: y1 - y0 };
}

export class PumpViz implements Viz {
  cursor = 'ew-resize';
  hover = false;
  private phase = -1;
  private gain = 1;
  private seen = -1;
  /** peaks per slice of the cycle: input and output */
  private pin = new Float32Array(BINS);
  private pout = new Float32Array(BINS);
  private lastBin = -1;
  ingest(a: FxFrame) {
    const ph = a.meters[0];
    if (!(ph >= 0)) { this.lastBin = -1; return; }
    const b = Math.min(BINS - 1, Math.floor(ph * BINS));
    // fill every slice the playhead crossed since the last frame (wrapping at the cycle end)
    let k = this.lastBin < 0 || this.lastBin === b ? b : (this.lastBin + 1) % BINS;
    for (let n = 0; n < BINS; n++) {
      this.pin[k] = a.inPeak; this.pout[k] = a.outPeak;
      if (k === b) break;
      k = (k + 1) % BINS;
    }
    this.lastBin = b;
  }
  update(_fx: Fx, a: FxFrame | null) {
    if (a && a.seq !== this.seen) {
      this.seen = a.seq;
      const ph = a.meters[0], g = a.meters[1];
      if (ph !== this.phase || g !== this.gain) { this.phase = ph; this.gain = g; return true; }
      return false;
    }
    if (!a && this.phase !== -1) { this.phase = -1; this.gain = 1; return true; }
    return false;
  }

  draw(g: CanvasRenderingContext2D, W: number, H: number, fx: Fx) {
    const G = pumpGeom(W, H), col = FXMETA.pump.color, c = pumpCurve(fx);
    g.fillStyle = T.viz; g.fillRect(0, 0, W, H);
    if (!c) return;
    const slope = pumpSlope(fx), mix = pumpMix(fx), X = (p: number) => G.x0 + p * G.w, Y = (v: number) => G.y1 - v * G.h;
    // the slope: the part Slope moves (drag it)
    const kx = X(kneeAt(c.knee, slope));
    g.fillStyle = rgba(col, this.hover ? 0.1 : 0.05); g.fillRect(G.x0, G.y0, kx - G.x0, G.h);
    g.strokeStyle = rgba(col, this.hover ? 0.6 : 0.25); g.setLineDash([3, 3]);
    g.beginPath(); g.moveTo(Math.round(kx) + 0.5, G.y0); g.lineTo(Math.round(kx) + 0.5, G.y1); g.stroke(); g.setLineDash([]);
    // in / out over the cycle
    const bw = G.w / BINS, mid = (G.y0 + G.y1) / 2, amp = G.h / 2 - 2;
    for (let k = 0; k < BINS; k++) {
      const a = Math.min(1, this.pin[k]) * amp, b = Math.min(1, this.pout[k]) * amp, x = G.x0 + k * bw;
      if (a > 0.5) { g.fillStyle = rgba(T.vizLabel, 0.16); g.fillRect(x, mid - a, Math.max(1, bw - 1), 2 * a); }
      if (b > 0.5) { g.fillStyle = rgba(col, 0.28); g.fillRect(x, mid - b, Math.max(1, bw - 1), 2 * b); }
    }
    // the gain curve
    const n = Math.max(64, Math.round(G.w));
    g.beginPath();
    for (let i = 0; i <= n; i++) { const p = i / n, y = Y(pumpGain(c, p, slope, mix)); i ? g.lineTo(X(p), y) : g.moveTo(X(p), y); }
    g.strokeStyle = fx.bypass ? T.vizLabel : col; g.lineWidth = 2.5; g.stroke(); g.lineWidth = 1;
    // header: curve name, current reduction
    g.font = SANS11; g.fillStyle = T.vizLabel; g.textAlign = 'left';
    g.fillText(c.name, G.x0, 19);
    g.textAlign = 'right';
    if (this.phase >= 0) {
      const db = 20 * Math.log10(Math.max(1e-4, this.gain));
      g.font = MONO11; g.fillStyle = col; g.fillText((db < -0.05 ? db.toFixed(1) : '0.0') + ' dB', G.x1, 19);
      const px = X(clamp(this.phase, 0, 1)), py = Y(pumpGain(c, this.phase, slope, mix));
      g.fillStyle = T.playhead; g.beginPath(); g.arc(px, py, 4.5, 0, Math.PI * 2); g.fill();
    } else {
      g.fillStyle = T.vizLabel; g.fillText(tr('c.fx.pump.stopped'), G.x1, 19);
    }
    g.textAlign = 'left';
  }
}
