// The choir's knobs and presets live in Rust (`crates/engine/src/choir/params.rs`) and in
// `lib/choir.ts`: this reads the Rust source, so the two cannot drift apart.
import { describe, expect, it } from 'vitest';
import { CHOIR, CHOIR_KNOBS, CHOIR_PRESETS, choirParts, choirPlaces, choirSeat, gather, isSoloist, newSinger, partOf, placeOf, singerAt, type Part } from './choir';
import source from '../../../crates/engine/src/choir/params.rs?raw';

describe('Synkopa Choir settings', () => {
  it('match the engine', () => {
    const table = source.slice(source.indexOf('\nknobs! {'), source.indexOf('pub fn index_of'));
    const rust = [...table.matchAll(/^ {4}(\w+): (-?[\d.]+), (-?[\d.]+), (-?[\d.]+), (true|false), (true|false);/gm)]
      .map(m => ({ id: m[1], min: +m[2], max: +m[3], def: +m[4], log: m[5] === 'true', live: m[6] === 'true' }));
    expect(rust).toEqual(CHOIR_KNOBS);
    const presets = [...source.slice(source.indexOf('pub const PRESETS')).matchAll(/^ {4}\(\s*"([^"]+)",\s*&\[([^\]]*)\],?\s*\),/gm)]
      .map(m => ({ name: m[1], set: Object.fromEntries([...m[2].matchAll(/\("(\w+)", (-?[\d.]+)\)/g)].map(q => [q[1], +q[2]])) }));
    expect(presets).toEqual(CHOIR_PRESETS);
  });
  it('are valid in every preset, and refused out of range', () => {
    for (const p of CHOIR_PRESETS) expect(CHOIR.error(CHOIR.preset(p.name)!)).toBeNull();
    expect(CHOIR.error({ ...CHOIR.defaults(), voices: 0 })).toBe('choir voices must be 1..16');
  });
});

describe('the choir on its panel', () => {
  it('stands sopranos left and basses right, a soloist near the middle', () => {
    const c = { voices: 12, width: 100 };
    expect(choirParts(0)).toEqual([0, 1, 2, 3]);
    expect(choirSeat(c, 0, 0)).toBeLessThan(choirSeat(c, 0, 11));
    expect(choirSeat(c, 0, 5)).toBeLessThan(choirSeat(c, 3, 5));
    expect(Math.abs(choirSeat({ voices: 1, width: 100 }, 0, 0))).toBeLessThan(0.2);
    expect(choirSeat({ voices: 12, width: 0 }, 0, 0)).toBeCloseTo(0);
  });
  it('gives each key to the part that sings it', () => {
    expect([40, 57, 62, 72].map(k => partOf(0, k))).toEqual([3, 2, 1, 0]);
    expect(partOf(1, 40)).toBe(1);
    expect(partOf(5, 90)).toBe(2);
  });
  it('reads singers and gathers their mouths by loudness', () => {
    const cast = Uint8Array.from([5 | 16, 0, 255, 0x70, 0x17, 255, 0, 0, /**/ 13, 255, 140, 0x88, 0x13, 0, 255, 255]);
    expect(singerAt(cast, 0, newSinger())).toEqual({ part: 1, inhales: true, seat: -1, level: 1, key: 60, front: 1, open: 0, shut: 0 });
    const m = gather(cast, 2, { level: 0, front: 0, open: 0, shut: 0, inhales: false });
    expect(m).toEqual({ level: 1, front: 1, open: 0, shut: 0, inhales: true });
    expect(gather(undefined, 0, m).level).toBe(0);
  });
});

describe('the stage', () => {
  it('gives every singer a place of their own inside the picture, whatever the size of the choir', () => {
    for (const parts of [[0, 1, 2, 3], [0, 1], [2]] as Part[][]) for (const n of [1, 2, 6, 7, 12, 16]) for (const width of [0, 80, 150]) {
      const at = choirPlaces(parts, n, width, 430, 190);
      expect(at).toHaveLength(n * parts.length);
      for (const q of at) {
        expect(q.x - q.size * 0.95).toBeGreaterThanOrEqual(0); expect(q.x + q.size * 0.95).toBeLessThanOrEqual(430);
        expect(q.y - q.size * 1.12).toBeGreaterThanOrEqual(0); expect(q.y + q.size * 0.95).toBeLessThanOrEqual(190.01);
        // heads in one row stay apart
        for (const o of at) if (o !== q && o.row === q.row) expect(Math.abs(o.x - q.x)).toBeGreaterThan(q.size);
      }
    }
  });

  it('finds the place of a singer from where they are heard', () => {
    const c = { voices: 12, width: 80 };
    for (const part of [0, 1, 2, 3] as Part[]) for (let i = 0; i < 12; i++) expect(placeOf({ part, seat: choirSeat(c, part, i) }, 12, 80, 0)).toBe(i);
    expect(placeOf({ part: 0, seat: 0 }, 12, 0, 13)).toBe(1); // too narrow to tell: their turn
  });

  it('tells a soloist from a quartet', () => {
    expect([{ voices: 1, section: 3 }, { voices: 1, section: 0 }, { voices: 4, section: 3 }].map(isSoloist)).toEqual([true, false, false]);
  });
});
