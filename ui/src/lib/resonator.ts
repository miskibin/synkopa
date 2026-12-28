// Resonator physical-modeling tables, mode-spectrum calculation, starter presets, validation
// (mock parity) and Mutate helper. Mirrors `crates/engine/src/resonator.rs` and is pinned to it
// by `ui/src/lib/resonatorParity.test.ts`.
import {
  RES_BRIGHTNESS, RES_DECAY_S, RES_DYNAMICS, RES_ENSEMBLE, RES_EXCITER, RES_GRIT,
  RES_HARDNESS, RES_LIFE, RES_MATERIAL, RES_MOTION, RES_MOTION_TARGET, RES_POSITION,
  RES_SPACE, RES_STRUCTURE, RES_SUSTAIN, type ResonatorState,
} from '../api/types';

export const RES_MODES = 24;
export const RES_MATERIALS = 5;

export const RES_MATERIAL_RATIOS: readonly (readonly number[])[] = [
  // 0: String (harmonic series)
  [
    1.000, 2.000, 3.000, 4.000, 5.000, 6.000, 7.000, 8.000, 9.000, 10.000, 11.000, 12.000,
    13.000, 14.000, 15.000, 16.000, 17.000, 18.000, 19.000, 20.000, 21.000, 22.000, 23.000, 24.000,
  ],
  // 1: Wood bar / marimba
  [
    1.000, 2.756, 3.930, 5.404, 6.820, 8.120, 9.200, 10.850, 12.400, 13.950, 15.600, 17.300,
    19.100, 20.950, 22.850, 24.800, 26.850, 28.950, 31.100, 33.350, 35.650, 38.000, 40.450, 42.950,
  ],
  // 2: Glass / Bell
  [
    1.000, 1.183, 1.506, 2.000, 2.514, 2.662, 3.011, 3.550, 4.070, 4.540, 5.180, 5.830,
    6.460, 7.120, 7.890, 8.640, 9.480, 10.350, 11.240, 12.180, 13.160, 14.200, 15.300, 16.450,
  ],
  // 3: Metal plate / gong
  [
    1.000, 1.414, 1.732, 2.118, 2.449, 2.828, 3.162, 3.464, 3.873, 4.243, 4.690, 5.099,
    5.568, 6.000, 6.481, 7.000, 7.550, 8.124, 8.718, 9.327, 10.000, 10.720, 11.490, 12.290,
  ],
  // 4: Membrane (Bessel roots)
  [
    1.000, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.500, 3.598, 3.647, 4.059, 4.132,
    4.230, 4.601, 4.611, 4.832, 4.903, 5.085, 5.131, 5.412, 5.540, 5.556, 5.651, 5.975,
  ],
];

export const RES_MATERIAL_WEIGHTS: readonly (readonly number[])[] = [
  [
    1.00, 0.78, 0.62, 0.50, 0.42, 0.36, 0.31, 0.27, 0.24, 0.21, 0.19, 0.17,
    0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.095, 0.09, 0.085, 0.08, 0.075, 0.07,
  ],
  [
    1.00, 0.26, 0.72, 0.22, 0.18, 0.16, 0.38, 0.15, 0.13, 0.12, 0.11, 0.10,
    0.09, 0.085, 0.08, 0.075, 0.07, 0.065, 0.06, 0.055, 0.05, 0.048, 0.045, 0.042,
  ],
  [
    1.00, 0.56, 0.42, 0.78, 0.52, 0.36, 0.44, 0.30, 0.34, 0.24, 0.22, 0.19,
    0.17, 0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.09, 0.085, 0.08, 0.075, 0.07,
  ],
  [
    0.92, 0.68, 0.60, 0.54, 0.50, 0.46, 0.44, 0.40, 0.38, 0.35, 0.33, 0.30,
    0.28, 0.26, 0.24, 0.22, 0.20, 0.19, 0.18, 0.17, 0.16, 0.15, 0.14, 0.13,
  ],
  [
    1.00, 0.62, 0.45, 0.48, 0.34, 0.32, 0.26, 0.24, 0.22, 0.20, 0.18, 0.17,
    0.16, 0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.095, 0.09, 0.085, 0.08, 0.075,
  ],
];

export interface ResonatorPreset {
  name: string;
  genre: string;
  state: Omit<ResonatorState, 'preset'>;
}

export const RES_PRESETS: readonly ResonatorPreset[] = [
  {
    name: 'Midnight Kalimba', genre: 'Trap',
    state: { exciter: 1, hardness: 42, grit: 10, sustain: 12, material: 32, structure: 12, position: 28, brightness: 48, decay: 1.5, dynamics: 72, motion: 8, motionTarget: 0, life: 32, ensemble: 12, space: 34 },
  },
  {
    name: 'Drill Nylon Pluck', genre: 'Drill',
    state: { exciter: 1, hardness: 58, grit: 14, sustain: 10, material: 0, structure: 8, position: 42, brightness: 54, decay: 1.15, dynamics: 75, motion: 5, motionTarget: 0, life: 24, ensemble: 0, space: 24 },
  },
  {
    name: 'Haunted Music Box Bell', genre: 'Dark',
    state: { exciter: 1, hardness: 78, grit: 18, sustain: 8, material: 54, structure: 36, position: 55, brightness: 70, decay: 3.1, dynamics: 60, motion: 28, motionTarget: 2, life: 58, ensemble: 22, space: 52 },
  },
  {
    name: 'Temple Bell', genre: 'Ambient',
    state: { exciter: 0, hardness: 60, grit: 8, sustain: 16, material: 62, structure: 24, position: 38, brightness: 68, decay: 6.5, dynamics: 70, motion: 18, motionTarget: 2, life: 45, ensemble: 10, space: 58 },
  },
  {
    name: 'Dusty Toy Piano', genre: 'Lo-Fi',
    state: { exciter: 0, hardness: 64, grit: 28, sustain: 10, material: 38, structure: 28, position: 44, brightness: 52, decay: 1.4, dynamics: 78, motion: 22, motionTarget: 2, life: 62, ensemble: 16, space: 28 },
  },
  {
    name: 'Felt Tines', genre: 'Neo-Soul',
    state: { exciter: 0, hardness: 32, grit: 12, sustain: 20, material: 20, structure: 10, position: 26, brightness: 50, decay: 2.3, dynamics: 82, motion: 26, motionTarget: 1, life: 36, ensemble: 32, space: 30 },
  },
  {
    name: 'Bedroom Harp', genre: 'Lo-Fi',
    state: { exciter: 1, hardness: 30, grit: 12, sustain: 28, material: 4, structure: 6, position: 22, brightness: 46, decay: 2.8, dynamics: 76, motion: 15, motionTarget: 0, life: 38, ensemble: 20, space: 44 },
  },
  {
    name: 'Lagos Wood Marimba', genre: 'Afrobeats',
    state: { exciter: 0, hardness: 36, grit: 6, sustain: 12, material: 25, structure: 14, position: 26, brightness: 56, decay: 0.72, dynamics: 80, motion: 6, motionTarget: 0, life: 26, ensemble: 0, space: 20 },
  },
  {
    name: 'Log Drum Bass', genre: 'Amapiano',
    state: { exciter: 0, hardness: 54, grit: 22, sustain: 8, material: 88, structure: 8, position: 16, brightness: 36, decay: 0.36, dynamics: 72, motion: 0, motionTarget: 0, life: 12, ensemble: 0, space: 10 },
  },
  {
    name: 'Muted Guitar', genre: 'Dancehall',
    state: { exciter: 1, hardness: 46, grit: 18, sustain: 8, material: 2, structure: 10, position: 56, brightness: 38, decay: 0.28, dynamics: 84, motion: 4, motionTarget: 0, life: 20, ensemble: 8, space: 16 },
  },
  {
    name: 'Bowed Glass Pad', genre: 'Ambient',
    state: { exciter: 2, hardness: 44, grit: 16, sustain: 68, material: 50, structure: 14, position: 34, brightness: 58, decay: 4.2, dynamics: 55, motion: 46, motionTarget: 2, life: 48, ensemble: 46, space: 72 },
  },
  {
    name: 'Deep House Mallet', genre: 'House',
    state: { exciter: 0, hardness: 56, grit: 8, sustain: 10, material: 28, structure: 16, position: 40, brightness: 66, decay: 0.55, dynamics: 74, motion: 10, motionTarget: 1, life: 20, ensemble: 18, space: 32 },
  },
  {
    name: 'Warehouse Pipe Stab', genre: 'Techno',
    state: { exciter: 0, hardness: 84, grit: 34, sustain: 12, material: 72, structure: 42, position: 68, brightness: 74, decay: 0.65, dynamics: 65, motion: 12, motionTarget: 0, life: 28, ensemble: 14, space: 42 },
  },
  {
    name: 'Tom Bass', genre: 'Melodic Techno',
    state: { exciter: 0, hardness: 42, grit: 16, sustain: 10, material: 100, structure: 4, position: 14, brightness: 32, decay: 0.44, dynamics: 76, motion: 0, motionTarget: 0, life: 14, ensemble: 0, space: 14 },
  },
  {
    name: 'Liquid Crystal Keys', genre: 'DnB',
    state: { exciter: 0, hardness: 58, grit: 10, sustain: 18, material: 46, structure: 12, position: 40, brightness: 68, decay: 2.1, dynamics: 74, motion: 28, motionTarget: 1, life: 34, ensemble: 36, space: 46 },
  },
  {
    name: 'Candy Chime', genre: 'Hyperpop',
    state: { exciter: 1, hardness: 88, grit: 14, sustain: 8, material: 56, structure: 22, position: 72, brightness: 88, decay: 1.3, dynamics: 52, motion: 32, motionTarget: 2, life: 40, ensemble: 42, space: 36 },
  },
  {
    name: 'Cello Horizon', genre: 'Cinematic',
    state: { exciter: 2, hardness: 46, grit: 28, sustain: 52, material: 6, structure: 10, position: 48, brightness: 56, decay: 1.8, dynamics: 70, motion: 24, motionTarget: 0, life: 44, ensemble: 38, space: 50 },
  },
  {
    name: 'Singing Bowl', genre: 'Ambient',
    state: { exciter: 2, hardness: 28, grit: 10, sustain: 78, material: 66, structure: 18, position: 28, brightness: 52, decay: 7.2, dynamics: 50, motion: 42, motionTarget: 2, life: 64, ensemble: 24, space: 64 },
  },
  {
    name: 'Rain on Glass', genre: 'Ambient',
    state: { exciter: 3, hardness: 62, grit: 10, sustain: 48, material: 50, structure: 16, position: 48, brightness: 72, decay: 2.6, dynamics: 60, motion: 52, motionTarget: 0, life: 56, ensemble: 34, space: 68 },
  },
  {
    name: 'Subterranean Gong', genre: 'Cinematic',
    state: { exciter: 0, hardness: 48, grit: 26, sustain: 24, material: 76, structure: 48, position: 38, brightness: 66, decay: 9.2, dynamics: 78, motion: 34, motionTarget: 1, life: 68, ensemble: 28, space: 66 },
  },
  {
    name: 'Koto Strings', genre: 'World',
    state: { exciter: 1, hardness: 76, grit: 16, sustain: 10, material: 0, structure: 24, position: 74, brightness: 76, decay: 1.8, dynamics: 80, motion: 10, motionTarget: 0, life: 30, ensemble: 0, space: 26 },
  },
  {
    name: 'Velvet Vibraphone', genre: 'Neo-Soul',
    state: { exciter: 0, hardness: 26, grit: 6, sustain: 16, material: 34, structure: 10, position: 28, brightness: 50, decay: 3.4, dynamics: 82, motion: 44, motionTarget: 1, life: 40, ensemble: 24, space: 38 },
  },
  {
    name: 'Wire Snare', genre: 'Drums',
    state: { exciter: 0, hardness: 92, grit: 75, sustain: 8, material: 100, structure: 20, position: 70, brightness: 70, decay: 0.28, dynamics: 55, motion: 0, motionTarget: 0, life: 20, ensemble: 0, space: 8 },
  },
  {
    name: 'Tin Hat', genre: 'Drums',
    state: { exciter: 1, hardness: 100, grit: 70, sustain: 4, material: 75, structure: 62, position: 92, brightness: 100, decay: 0.12, dynamics: 75, motion: 0, motionTarget: 0, life: 30, ensemble: 0, space: 6 },
  },
];

export const resonatorDefault = (): ResonatorState => ({
  preset: null,
  exciter: RES_EXCITER.def,
  hardness: RES_HARDNESS.def,
  grit: RES_GRIT.def,
  sustain: RES_SUSTAIN.def,
  material: RES_MATERIAL.def,
  structure: RES_STRUCTURE.def,
  position: RES_POSITION.def,
  brightness: RES_BRIGHTNESS.def,
  decay: RES_DECAY_S.def,
  dynamics: RES_DYNAMICS.def,
  motion: RES_MOTION.def,
  motionTarget: RES_MOTION_TARGET.def,
  life: RES_LIFE.def,
  ensemble: RES_ENSEMBLE.def,
  space: RES_SPACE.def,
});

const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);

export function decayToNorm(sec: number): number {
  const s = Math.min(RES_DECAY_S.max, Math.max(RES_DECAY_S.min, sec));
  return clamp01(Math.log(s / RES_DECAY_S.min) / Math.log(RES_DECAY_S.max / RES_DECAY_S.min));
}

export function decayFromNorm(t: number): number {
  return RES_DECAY_S.min * Math.pow(RES_DECAY_S.max / RES_DECAY_S.min, clamp01(t));
}

/** A continuous stand-in for `Math.round` (flat at the integers, no jump at the halves), so a Material
 *  sweep moves each partial smoothly. Mirrors `soft_round` in `crates/engine/src/resonator.rs`. */
export function softRound(x: number): number {
  const tau = 2 * Math.PI;
  const once = x - Math.sin(tau * x) / tau;
  return once - Math.sin(tau * once) / tau;
}

/** Exact mirror of `resonator::mode_ratio_weight` in Rust. */
export function modeRatioWeight(k: number, material: number, structure: number): [number, number] {
  const m = clamp01(material) * (RES_MATERIALS - 1);
  const i0 = Math.min(Math.floor(m), RES_MATERIALS - 2);
  const i1 = i0 + 1;
  const frac = m - i0;
  const baseR = RES_MATERIAL_RATIOS[i0][k] + (RES_MATERIAL_RATIOS[i1][k] - RES_MATERIAL_RATIOS[i0][k]) * frac;
  const weight = RES_MATERIAL_WEIGHTS[i0][k] + (RES_MATERIAL_WEIGHTS[i1][k] - RES_MATERIAL_WEIGHTS[i0][k]) * frac;
  if (k === 0) return [1, weight];
  const s = clamp01(structure);
  let r: number;
  if (s < 0.2) {
    const pull = ((0.2 - s) / 0.2) * 0.45;
    const harm = Math.max(1, softRound(baseR));
    r = baseR + (harm - baseR) * pull;
  } else {
    const u = (s - 0.2) / 0.8;
    const b = 0.0045 * u * u;
    r = Math.pow(baseR, 1 + 0.14 * u) * Math.sqrt(1 + b * k * k);
  }
  return [r, weight];
}

/** How fast each material loses its highs relative to its fundamental. Mirrors `MATERIAL_HF_LOSS`. */
export const RES_MATERIAL_HF_LOSS: number[] = [1.0, 1.8, 0.35, 0.16, 1.3];

/** `RES_MATERIAL_HF_LOSS` interpolated at normalized `material`. Mirrors `resonator::hf_loss`. */
export function hfLoss(material: number): number {
  const m = clamp01(material) * (RES_MATERIAL_HF_LOSS.length - 1);
  const i = Math.min(Math.floor(m), RES_MATERIAL_HF_LOSS.length - 2);
  return RES_MATERIAL_HF_LOSS[i] + (RES_MATERIAL_HF_LOSS[i + 1] - RES_MATERIAL_HF_LOSS[i]) * (m - i);
}

export interface ModeBar {
  ratio: number;
  level: number;
  relDecay: number;
}

/** Exact mirror of `resonator::mode_profile` in Rust (for the live mode-spectrum visual). */
export function modeProfile(materialPct: number, structurePct: number, positionPct: number, brightnessPct: number, decayS: number): ModeBar[] {
  const mat = clamp01(materialPct / 100);
  const struct = clamp01(structurePct / 100);
  const pos = clamp01(positionPct / 100);
  const bright = clamp01(brightnessPct / 100);
  const dec = Math.min(RES_DECAY_S.max, Math.max(RES_DECAY_S.min, decayS));
  const x = Math.min(0.5, Math.max(0.04, 0.5 - 0.44 * pos));
  const f0 = 261.6256;
  const t0 = Math.min(14, Math.max(0.04, dec));
  const b1 = 1 / t0;
  const invB = 1 - bright;
  const cHf = (0.025 + 0.85 * invB * invB) * hfLoss(mat);
  const out: ModeBar[] = [];
  for (let k = 0; k < RES_MODES; k++) {
    const [r, w] = modeRatioWeight(k, mat, struct);
    const s = Math.sin(Math.PI * (k + 1) * x);
    const pg = k === 0 ? 0.55 + 0.45 * Math.abs(s) : Math.abs(s);
    const tilt = Math.pow(Math.max(1, r), -(1.35 - 1.15 * bright));
    const level = Math.min(1, pg * w * tilt);
    const fk = f0 * Math.max(1, r);
    const air = 0.00022 * (fk * 0.001) * (fk * 0.001);
    const rate = b1 * (1 + cHf * (Math.max(1, r) * Math.max(1, r) - 1)) + air;
    const t60k = Math.min(14, Math.max(0.006, 1 / rate));
    out.push({ ratio: r, level, relDecay: clamp01(t60k / t0) });
  }
  return out;
}

/** Validation mirrored from `crates/engine/src/resonator.rs::check` for mock backend parity. */
export function resonatorError(r: ResonatorState | undefined): string | null {
  if (!r) return null;
  if (!(Number.isInteger(r.exciter) && r.exciter >= 0 && r.exciter <= 3)) {
    return 'resonator exciter must be 0..3 (Strike, Pluck, Bow, Dust)';
  }
  if (!(Number.isInteger(r.motionTarget) && r.motionTarget >= 0 && r.motionTarget <= 2)) {
    return 'resonator motionTarget must be 0..2 (Position, Brightness, Shimmer)';
  }
  const pcts: [string, number, { min: number; max: number }][] = [
    ['hardness', r.hardness, RES_HARDNESS],
    ['grit', r.grit, RES_GRIT],
    ['sustain', r.sustain, RES_SUSTAIN],
    ['material', r.material, RES_MATERIAL],
    ['structure', r.structure, RES_STRUCTURE],
    ['position', r.position, RES_POSITION],
    ['brightness', r.brightness, RES_BRIGHTNESS],
    ['dynamics', r.dynamics, RES_DYNAMICS],
    ['motion', r.motion, RES_MOTION],
    ['life', r.life, RES_LIFE],
    ['ensemble', r.ensemble, RES_ENSEMBLE],
    ['space', r.space, RES_SPACE],
  ];
  for (const [name, v, rng] of pcts) {
    if (!(Number.isFinite(v) && v >= rng.min && v <= rng.max)) {
      return `resonator ${name} must be ${rng.min}..${rng.max} %`;
    }
  }
  if (!(Number.isFinite(r.decay) && r.decay >= RES_DECAY_S.min && r.decay <= RES_DECAY_S.max)) {
    return `resonator decay must be ${RES_DECAY_S.min}..${RES_DECAY_S.max} s`;
  }
  return null;
}

/**
 * Nudges every continuous Resonator knob randomly by ~±10% of its travel (keeps Exciter &
 * Motion Target intact so the patch stays in its playable family). Applied as ONE undoable op.
 */
export function mutateResonator(cur: ResonatorState, rand: () => number = Math.random): ResonatorState {
  const nudgePct = (v: number) => Math.round(Math.min(100, Math.max(0, v + (rand() * 2 - 1) * 10)));
  const decT = clamp01(decayToNorm(cur.decay) + (rand() * 2 - 1) * 0.1);
  return {
    ...cur,
    preset: null,
    hardness: nudgePct(cur.hardness),
    grit: nudgePct(cur.grit),
    sustain: nudgePct(cur.sustain),
    material: nudgePct(cur.material),
    structure: nudgePct(cur.structure),
    position: nudgePct(cur.position),
    brightness: nudgePct(cur.brightness),
    decay: Number(decayFromNorm(decT).toFixed(3)),
    dynamics: nudgePct(cur.dynamics),
    motion: nudgePct(cur.motion),
    life: nudgePct(cur.life),
    ensemble: nudgePct(cur.ensemble),
    space: nudgePct(cur.space),
  };
}
