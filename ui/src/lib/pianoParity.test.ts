// The piano's knobs and presets live in Rust (`crates/instruments/src/piano/params.rs`) and in
// `lib/piano.ts`: this reads the Rust source, so the two cannot drift apart.
import { describe, expect, it } from 'vitest';
import { PIANO_KNOBS, PIANO_PRESETS, pianoDefault, pianoDenorm, pianoError, pianoNorm, pianoPreset } from './piano';
import source from '../../../crates/instruments/src/piano/params.rs?raw';

describe('Synkopa Piano settings', () => {
  it('match the engine', () => {
    const table = source.slice(source.indexOf('\nknobs! {'), source.indexOf('pub fn index_of'));
    const rust = [...table.matchAll(/^ {4}(\w+): (-?[\d.]+), (-?[\d.]+), (-?[\d.]+), (true|false), (true|false);/gm)]
      .map(m => ({ id: m[1], min: +m[2], max: +m[3], def: +m[4], log: m[5] === 'true', live: m[6] === 'true' }));
    expect(rust).toEqual(PIANO_KNOBS);
    const presets = [...source.slice(source.indexOf('pub const PRESETS')).matchAll(/^ {4}\(\s*"([^"]+)",\s*&\[([^\]]*)\],?\s*\),/gm)]
      .map(m => ({ name: m[1], set: Object.fromEntries([...m[2].matchAll(/\("(\w+)", ([\d.]+)\)/g)].map(q => [q[1], +q[2]])) }));
    expect(presets).toEqual(PIANO_PRESETS);
  });
  it('travel there and back', () => {
    for (const k of PIANO_KNOBS) for (const v of [0, 0.3, 1]) expect(pianoNorm(k.id, pianoDenorm(k.id, v))).toBeCloseTo(v, 6);
  });
  it('are valid in every preset, and refused out of range', () => {
    for (const p of PIANO_PRESETS) expect(pianoError(pianoPreset(p.name)!)).toBeNull();
    expect(pianoError({ ...pianoDefault(), sustain: 5 })).toBe('piano sustain must be 25..400');
    expect(pianoError({ ...pianoDefault(), lid: NaN })).toBe('piano lid must be 0..100');
  });
});
