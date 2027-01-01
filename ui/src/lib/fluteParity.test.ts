// The flute's knobs and presets live in Rust (`crates/instruments/src/flute/params.rs`) and in
// `lib/flute.ts`: this reads the Rust source, so the two cannot drift apart.
import { describe, expect, it } from 'vitest';
import { fluteBodies, FLUTE, FLUTE_KNOBS, FLUTE_PRESETS } from './flute';
import source from '../../../crates/instruments/src/flute/params.rs?raw';

describe('Synkopa Flute settings', () => {
  it('match the engine', () => {
    const table = source.slice(source.indexOf('\nknobs! {'), source.indexOf('pub fn index_of'));
    const rust = [...table.matchAll(/^ {4}(\w+): (-?[\d.]+), (-?[\d.]+), (-?[\d.]+), (true|false), (true|false)(?:, (true))?;/gm)]
      .map(m => ({ id: m[1], min: +m[2], max: +m[3], def: +m[4], log: m[5] === 'true', live: m[6] === 'true', ...(m[7] ? { integer: true } : {}) }));
    expect(rust).toEqual(FLUTE_KNOBS);
    const presets = [...source.slice(source.indexOf('pub const PRESETS')).matchAll(/^ {4}\(\s*"([^"]+)",\s*&\[([^\]]*)\],?\s*\),/gm)]
      .map(m => ({ name: m[1], set: Object.fromEntries([...m[2].matchAll(/\("(\w+)", (-?[\d.]+)\)/g)].map(q => [q[1], +q[2]])) }));
    expect(presets).toEqual(FLUTE_PRESETS);
  });
  it('shows the engine ranges in body order', () => {
    const ranges = [...source.matchAll(/Self::\w+ => \((\d+), (\d+)\)/g)].map(m => [+m[1], +m[2]]);
    expect(ranges).toEqual(fluteBodies.map(b => [b.lo, b.hi]));
    expect(FLUTE.knob('body').live).toBe(false);
  });
  it('are valid in every preset, and refused out of range', () => {
    for (const body of [-1, 0.5, 4, NaN]) expect(FLUTE.error({ ...FLUTE.defaults(), body })).toBeTruthy();
    for (const p of FLUTE_PRESETS) expect(FLUTE.error(FLUTE.preset(p.name)!)).toBeNull();
    expect(FLUTE.error({ ...FLUTE.defaults(), rate: 0 })).toBe('flute rate must be 3..8');
  });
});
