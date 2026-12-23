// Saturator helpers shared by the mock and project migration (crates/engine/src/dsp/saturator.rs).

/** dsp::saturator::drive_db: the Drive knob (0–100 %) is quadratic, 36 dB at the top; Punish adds 20 dB. */
export function satDriveDb(p: Record<string, number>): number {
  const pos = Math.min(1, Math.max(0, (p.drive ?? 40) / 100));
  return 36 * pos * pos + ((p.punish ?? 0) >= 0.5 ? 20 : 0);
}

/**
 * dsp::saturator::migrate_params: `sat` params saved before the character saturator (drive
 * 0–36 dB, mix, out) → same gain into the stage, tape voicing, auto gain off. Returns
 * whether anything changed; a current parameter set is untouched.
 */
export function migrateSatParams(p: Record<string, number>): boolean {
  if ('style' in p) return false;
  const old = Math.min(36, Math.max(0, p.drive ?? 6));
  p.drive = Math.sqrt(old / 36) * 100;
  p.style = 0;
  p.auto = 0;
  p.out = Math.min(12, Math.max(-24, (p.out ?? 0) - old * 0.5));
  return true;
}

/** dsp::saturator::voicing: the part of each style that shapes the curve (headroom, curve blend, asymmetry, bias). */
const VOICES = [
  { k: 0.60, wt: 0.55, wa: 0.45, wc: 0, asym: 1.35, bias: 0.06 },
  { k: 0.50, wt: 0.40, wa: 0, wc: 0.60, asym: 1, bias: 0.02 },
  { k: 0.55, wt: 0.80, wa: 0.20, wc: 0, asym: 1.25, bias: 0.05 },
  { k: 0.75, wt: 0, wa: 1, wc: 0, asym: 2, bias: 0.12 },
  { k: 0.90, wt: 0.25, wa: 0, wc: 0.75, asym: 1, bias: 0 },
];

/**
 * The static curve of the stage for these settings (dsp::saturator, voicing_at + Curve2): input
 * sample → output, both in dBFS amplitude, before make-up. What moves with the signal (the bias
 * following the level, the memory loop, the pre-emphasis) is left out: this is for the picture.
 */
export function satCurve(p: Record<string, number>): (x: number) => number {
  const v = VOICES[Math.min(4, Math.max(0, Math.round(p.style ?? 0)))];
  const pos = Math.min(1, Math.max(0, (p.drive ?? 40) / 100)), t = Math.min(1, Math.max(0, (pos - 0.5) / 0.5));
  const cubic = v.wc + 0.5 * t * t * (3 - 2 * t), sum = v.wt + v.wa + cubic;
  const wt = v.wt / sum, wa = v.wa / sum, wc = cubic / sum;
  const f = (u: number) => {
    const a = Math.abs(u), x = Math.min(1, a / 1.5);
    const y = wc * 1.5 * (x - x * x * x / 3) + (u >= 0 ? (wt + wa) * Math.tanh(a) : wt * Math.tanh(a) + wa / v.asym * Math.tanh(v.asym * a));
    return u < 0 ? -y : y;
  };
  const gain = v.k * Math.pow(10, satDriveDb(p) / 20), rest = f(v.bias);
  return x => (f(x * gain + v.bias) - rest) / v.k;
}
