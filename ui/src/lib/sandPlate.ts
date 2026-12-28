// Sand on a vibrating plate (Chladni figures), drawn from the same modes the Resonator spectrum
// shows. Grains wander while the plate moves and stay where it does not, so they pile up on the
// still lines between its modes. A picture of the sound's modes, not a measurement of the output.
import type { ModeBar } from './resonator';

export const GRAINS = 3200;
const N = 48; // field cells per side
/** How many of the loudest overtones shape the figure: more of them only blur the lines. */
const MODES = 4;

export class SandPlate {
  /** Grain positions, x and y in turn, each 0..1. */
  readonly pos = new Float32Array(GRAINS * 2);
  /** How far the plate moves at each corner of the N × N cells. */
  private readonly field = new Float32Array((N + 1) * (N + 1));
  private seed = 0x2f6e2b1;

  constructor() { for (let i = 0; i < this.pos.length; i++) this.pos[i] = this.rnd(); }

  private rnd(): number {
    let s = this.seed;
    s ^= s << 13; s ^= s >>> 17; s ^= s << 5;
    this.seed = s;
    return (s >>> 0) / 4294967296;
  }

  /**
   * Shapes the plate from the sound's overtones: the fundamental is the loudest mode of every
   * material and would draw much the same figure for all of them. A higher mode gets more waves, and
   * its ratio also turns the way they run, both smoothly, so a slowly turned knob bends the figure.
   */
  setModes(bars: readonly ModeBar[]) {
    const top = bars.map((b, k) => ({ k, ratio: Math.max(1, b.ratio), w: Math.sqrt(b.level * (0.35 + 0.65 * b.relDecay)) }))
      .slice(1).sort((a, b) => b.w - a.w).slice(0, MODES);
    const sum = top.reduce((s, m) => s + m.w, 0) || 1;
    this.field.fill(0);
    for (const m of top) {
      const waves = Math.min(11, 3.6 * Math.pow(m.ratio, 0.7)), dir = Math.PI / 4 + 0.6 * Math.sin(m.ratio * 2.4 + m.k);
      const nx = waves * Math.cos(dir) * Math.PI, ny = waves * Math.sin(dir) * Math.PI;
      const g = (m.w / sum) * (m.k % 2 ? -1 : 1);
      for (let j = 0; j <= N; j++) for (let i = 0; i <= N; i++) {
        const x = i / N - 0.5, y = j / N - 0.5; // from the centre: the figure is symmetric
        this.field[j * (N + 1) + i] += g * (Math.cos(nx * x) * Math.cos(ny * y) - 0.8 * Math.cos(ny * x) * Math.cos(nx * y));
      }
    }
    // the same reach whatever the mix of modes, so every figure forms at the same speed
    let peak = 1e-6;
    for (const v of this.field) peak = Math.max(peak, Math.abs(v));
    for (let i = 0; i < this.field.length; i++) this.field[i] /= peak;
  }

  /** The plate's movement at a point, −1..1. */
  at(x: number, y: number): number {
    const a = x * N, b = y * N, i = Math.min(N - 1, a | 0), j = Math.min(N - 1, b | 0), u = a - i, v = b - j;
    const f = this.field, p = j * (N + 1) + i, q = p + N + 1;
    return (f[p] * (1 - u) + f[p + 1] * u) * (1 - v) + (f[q] * (1 - u) + f[q + 1] * u) * v;
  }

  /** One frame of shaking at `energy` 0..1; at 0 nothing moves. */
  step(energy: number) {
    const e = Math.min(1, Math.max(0, energy));
    if (!e) return;
    const P = this.pos, h = 0.5 / N;
    for (let i = 0; i < P.length; i += 2) {
      let x = P[i], y = P[i + 1];
      const v = this.at(x, y), a = Math.abs(v), s = v > 0 ? -1 : 1;
      const gx = (this.at(Math.min(1, x + h), y) - this.at(Math.max(0, x - h), y)) * N;
      const gy = (this.at(x, Math.min(1, y + h)) - this.at(x, Math.max(0, y - h))) * N;
      const pull = (s * e * 0.02 * Math.min(1, a + 0.06)) / (1 + Math.hypot(gx, gy) * 0.12);
      const hop = e * (0.05 * a * a + 0.0025);
      x += gx * pull + (this.rnd() - 0.5) * hop;
      y += gy * pull + (this.rnd() - 0.5) * hop;
      // a grain shaken off the plate, or now and then any grain, lands somewhere new
      if (x < 0 || x > 1 || y < 0 || y > 1 || this.rnd() < e * 0.003) { x = this.rnd(); y = this.rnd(); }
      P[i] = x; P[i + 1] = y;
    }
  }
}
