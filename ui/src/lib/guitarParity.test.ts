// The guitar's knobs and presets live in Rust (`crates/instruments/src/guitar/params.rs`) and in
// `lib/guitar.ts`: this reads the Rust source, so the two cannot drift apart.
import { describe, expect, it } from 'vitest';
import { fretAt, neck, xOf, yOf } from './fretboard';
import { GUITAR, GUITAR_KNOBS, GUITAR_PRESETS, stringAt } from './guitar';
import source from '../../../crates/instruments/src/guitar/params.rs?raw';

describe('Synkopa Guitar settings', () => {
  it('match the engine', () => {
    const table = source.slice(source.indexOf('\nknobs! {'), source.indexOf('pub fn index_of'));
    const rust = [...table.matchAll(/^ {4}(\w+): (-?[\d.]+), (-?[\d.]+), (-?[\d.]+), (true|false), (true|false);/gm)]
      .map(m => ({ id: m[1], min: +m[2], max: +m[3], def: +m[4], log: m[5] === 'true', live: m[6] === 'true' }));
    expect(rust).toEqual(GUITAR_KNOBS);
    const presets = [...source.slice(source.indexOf('pub const PRESETS')).matchAll(/^ {4}\(\s*"([^"]+)",\s*&\[([^\]]*)\],?\s*\),/gm)]
      .map(m => ({ name: m[1], set: Object.fromEntries([...m[2].matchAll(/\("(\w+)", (-?[\d.]+)\)/g)].map(q => [q[1], +q[2]])) }));
    expect(presets).toEqual(GUITAR_PRESETS);
  });
  it('are valid in every preset, and refused out of range', () => {
    for (const p of GUITAR_PRESETS) expect(GUITAR.error(GUITAR.preset(p.name)!)).toBeNull();
    expect(GUITAR.error({ ...GUITAR.defaults(), strum: 500 })).toBe('guitar strum must be 0..120');
  });
});

describe('the guitar on its panel', () => {
  it('reads a string', () => {
    const b = new Uint8Array(24); b.set([255, 35, 3, 178], 8);
    expect(stringAt(b, 2)).toEqual({ level: 1, fret: 3.5, held: true, moving: true, node: false, aside: 1 });
  });
  it('finds the string and fret under the pointer at every size', () => {
    for (const [w, h] of [[560, 260], [940, 320]]) {
      const n = neck(w, h);
      for (let s = 0; s < 6; s++) for (const f of [0, 1, 7, 12, 19]) {
        const x = f ? (xOf(n, f - 1) + xOf(n, f)) / 2 : n.nut - 4;
        expect(fretAt(n, x, yOf(n, s, x))).toEqual({ string: s, fret: f });
      }
      expect(fretAt(n, n.nut + 40, 2)).toBeNull();
      expect(xOf(n, 12)).toBeCloseTo((n.nut + n.bridge) / 2);
      // as slim as a real neck: a string is about 13 times as long as the strings are wide apart at the nut
      expect((n.bridge - n.nut) / (yOf(n, 0, n.nut) - yOf(n, 5, n.nut))).toBeGreaterThan(12);
      expect(xOf(n, 19)).toBeLessThan(w);
    }
  });
});
