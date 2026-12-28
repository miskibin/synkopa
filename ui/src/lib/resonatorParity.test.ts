// Resonator constants, physical mode tables and starter presets live in Rust
// (`crates/engine/src/resonator.rs`, single source of truth) and in TS (`types.ts` +
// `lib/resonator.ts`, for knob travel, automation, mode-spectrum visual and mock validation).
// This test reads the Rust source directly so the two copies can never drift silently.
import { describe, expect, it } from 'vitest';
import {
  RES_BRIGHTNESS, RES_DECAY_S, RES_DYNAMICS, RES_ENSEMBLE, RES_EXCITER, RES_GRIT,
  RES_HARDNESS, RES_LIFE, RES_MATERIAL, RES_MOTION, RES_MOTION_TARGET, RES_POSITION,
  RES_SPACE, RES_STRUCTURE, RES_SUSTAIN,
} from '../api/types';
import {
  modeProfile, modeRatioWeight, mutateResonator, softRound, RES_MATERIAL_HF_LOSS, RES_MATERIAL_RATIOS, RES_MATERIAL_WEIGHTS,
  RES_MODES, RES_PRESETS, resonatorDefault, resonatorError,
} from './resonator';

import source from '../../../crates/engine/src/resonator.rs?raw';

const RANGES = {
  EXCITER: RES_EXCITER,
  HARDNESS: RES_HARDNESS,
  GRIT: RES_GRIT,
  SUSTAIN: RES_SUSTAIN,
  MATERIAL: RES_MATERIAL,
  STRUCTURE: RES_STRUCTURE,
  POSITION: RES_POSITION,
  BRIGHTNESS: RES_BRIGHTNESS,
  DECAY_S: RES_DECAY_S,
  DYNAMICS: RES_DYNAMICS,
  MOTION: RES_MOTION,
  MOTION_TARGET: RES_MOTION_TARGET,
  LIFE: RES_LIFE,
  ENSEMBLE: RES_ENSEMBLE,
  SPACE: RES_SPACE,
} as const;

function parseRustMatrix(name: string): number[][] {
  const re = new RegExp(`pub const ${name}: \\[\\[f32; MODES\\]; MATERIALS\\] = \\[([\\s\\S]*?)\\n\\];`);
  const m = re.exec(source);
  expect(m, `${name} must exist in resonator.rs`).not.toBeNull();
  const rows: number[][] = [];
  for (const row of m![1].matchAll(/\[([\d.,\s]+)\]/g)) {
    const nums = row[1].split(',').map(s => s.trim()).filter(Boolean).map(Number);
    if (nums.length === RES_MODES) rows.push(nums);
  }
  return rows;
}

describe('the UI Resonator tables and constants mirror crates/engine/src/resonator.rs', () => {
  it('copies every knob range tuple exactly', () => {
    const found = new Map<string, [number, number, number]>();
    for (const [, name, lo, hi, def] of source.matchAll(/pub const (\w+): \(f32, f32, f32\) = \(([\d.]+), ([\d.]+), ([\d.]+)\)/g)) {
      found.set(name, [Number(lo), Number(hi), Number(def)]);
    }
    for (const [name, { min, max, def }] of Object.entries(RANGES)) {
      const rust = found.get(name);
      expect(rust, `${name} must exist in resonator.rs`).toBeDefined();
      expect([min, max, def], name).toEqual(rust);
    }
    expect(found.size).toBe(Object.keys(RANGES).length);
  });

  it('copies MATERIAL_RATIOS and MATERIAL_WEIGHTS exactly', () => {
    const rustRatios = parseRustMatrix('MATERIAL_RATIOS');
    const rustWeights = parseRustMatrix('MATERIAL_WEIGHTS');
    expect(rustRatios.length).toBe(5);
    expect(rustWeights.length).toBe(5);
    expect(RES_MATERIAL_RATIOS).toEqual(rustRatios);
    expect(RES_MATERIAL_WEIGHTS).toEqual(rustWeights);
  });

  it('copies MATERIAL_HF_LOSS exactly, and the spectrum shows it', () => {
    const m = /pub const MATERIAL_HF_LOSS: \[f32; MATERIALS\] = \[([^\]]+)\]/.exec(source);
    expect(m).not.toBeNull();
    expect(RES_MATERIAL_HF_LOSS).toEqual(m![1].split(',').map(Number));
    // the same partial rings longer on glass than on wood, relative to the note
    const near4 = (mat: number) => modeProfile(mat, 20, 35, 60, 2).reduce((a, b) => (Math.abs(b.ratio - 4) < Math.abs(a.ratio - 4) ? b : a));
    expect(near4(50).relDecay).toBeGreaterThan(near4(25).relDecay * 2);
  });

  it('copies all starter presets (names, genres and parameters) identically', () => {
    const start = source.indexOf('pub const PRESETS: &[Preset] = &[');
    expect(start).toBeGreaterThan(0);
    const presetSection = source.slice(start);
    const presetBlocks = [...presetSection.matchAll(/Preset\s*\{([\s\S]*?)\}/g)].map(m => m[1]);
    expect(RES_PRESETS.length).toBe(presetBlocks.length);
    expect(RES_PRESETS.length).toBeGreaterThanOrEqual(20);
    presetBlocks.forEach((blk, idx) => {
      const str = (k: string) => new RegExp(`${k}:\\s*"([^"]+)"`).exec(blk)?.[1];
      const num = (k: string) => Number(new RegExp(`${k}:\\s*([\\d.]+)`).exec(blk)?.[1]);
      const p = RES_PRESETS[idx];
      expect(p.name).toBe(str('name'));
      expect(p.genre).toBe(str('genre'));
      expect(p.state.exciter).toBe(num('exciter'));
      expect(p.state.hardness).toBe(num('hardness'));
      expect(p.state.grit).toBe(num('grit'));
      expect(p.state.sustain).toBe(num('sustain'));
      expect(p.state.material).toBe(num('material'));
      expect(p.state.structure).toBe(num('structure'));
      expect(p.state.position).toBe(num('position'));
      expect(p.state.brightness).toBe(num('brightness'));
      expect(p.state.decay).toBe(num('decay'));
      expect(p.state.dynamics).toBe(num('dynamics'));
      expect(p.state.motion).toBe(num('motion'));
      expect(p.state.motionTarget).toBe(num('motion_target'));
      expect(p.state.life).toBe(num('life'));
      expect(p.state.ensemble).toBe(num('ensemble'));
      expect(p.state.space).toBe(num('space'));
      expect(resonatorError({ preset: p.name, ...p.state })).toBeNull();
    });
  });

  it('computes modeProfile with 24 valid modes and mutate stays in range', () => {
    const prof = modeProfile(50, 20, 35, 60, 2.0);
    expect(prof.length).toBe(RES_MODES);
    expect(prof[0].ratio).toBe(1);
    for (let i = 1; i < prof.length; i++) {
      expect(prof[i].ratio).toBeGreaterThan(prof[i - 1].ratio);
      expect(prof[i].relDecay).toBeLessThanOrEqual(prof[i - 1].relDecay + 1e-6);
    }
    const base = resonatorDefault();
    const mut = mutateResonator(base, () => 0.9);
    expect(mut.preset).toBeNull();
    expect(resonatorError(mut)).toBeNull();
    expect(Math.abs(mut.hardness - base.hardness)).toBeLessThanOrEqual(10);
    expect(Math.abs(mut.material - base.material)).toBeLessThanOrEqual(10);
  });

  it('moves the spectrum partials continuously through a Material sweep (as the engine does)', () => {
    expect(source).toContain('pub fn soft_round');
    expect(source).toContain('let harm = soft_round(base_r).max(1.0);');
    expect(softRound(3)).toBeCloseTo(3, 9);
    // the pull scales the material's own motion by at most 1 + 0.45 · 3 (a rounded target
    // jumped by the whole pull, 0.45 at Structure 0, in one step); 20 % Structure has no pull
    const base = (k: number, m: number) => modeRatioWeight(k, m, 0.2)[0];
    for (const structure of [0, 0.1]) {
      for (let k = 1; k < RES_MODES; k++) {
        for (let i = 1; i <= 2000; i++) {
          const [m0, m1] = [(i - 1) / 2000, i / 2000];
          const step = Math.abs(modeRatioWeight(k, m1, structure)[0] - modeRatioWeight(k, m0, structure)[0]);
          const moved = Math.abs(base(k, m1) - base(k, m0));
          if (step > 3 * moved + 1e-3) expect.fail(`mode ${k} at structure ${structure}, material ${m1}: ${step} vs ${moved}`);
        }
      }
    }
  });
});
