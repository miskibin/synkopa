import { describe, expect, it } from 'vitest';
import { classifyInsertBand, sampleMixBands, samplePitchClasses, type BandLevels } from './backdropAudio';
import type { Channel, Insert, Pattern } from '../api/types';

const ins = (name: string) => ({ name } as Insert);
const ch = (name: string, insert: number) => ({ id: insert, name, insert } as unknown as Channel);

describe('backdropAudio', () => {
  it('classifies mixer inserts into low, mid, and high from names and routed channels', () => {
    expect(classifyInsertBand(ins('Drums'), 1)).toBe('low');
    expect(classifyInsertBand(ins('Sub Bass'), 2)).toBe('low');
    expect(classifyInsertBand(ins('Hats'), 3)).toBe('high');
    expect(classifyInsertBand(ins('Vocal'), 4)).toBe('mid');
    expect(classifyInsertBand(ins('Insert 5'), 5, [ch('808 Kick', 5)])).toBe('low');
    expect(classifyInsertBand(ins('Insert 6'), 6, [ch('Open HiHat', 6)])).toBe('high');
  });

  it('samples Low / Mid / High bands from per-insert peaks and falls back to Master when needed', () => {
    const mixer = [ins('Master'), ins('Drums'), ins('Hats'), ins('Pad')];
    const peaks = new Map<number, { l: number; r: number }>([
      [0, { l: 0.7, r: 0.9 }],
      [1, { l: 0.8, r: 0.75 }],
      [2, { l: 0.3, r: 0.35 }],
      [3, { l: 0.5, r: 0.45 }],
    ]);
    const out: BandLevels = { low: 0, mid: 0, high: 0, master: 0, pan: 0 };
    sampleMixBands(peaks, mixer, undefined, out);
    expect(out.low).toBeCloseTo(0.8);
    expect(out.mid).toBeCloseTo(0.5);
    expect(out.high).toBeCloseTo(0.35);
    expect(out.master).toBeCloseTo(0.9);
    expect(out.pan).toBeGreaterThan(0);

    // Master-only fallback
    const masterOnly = new Map([[0, { l: 0.6, r: 0.6 }]]);
    sampleMixBands(masterOnly, mixer, undefined, out);
    expect(out.low).toBeGreaterThan(0);
    expect(out.mid).toBeGreaterThan(0);
    expect(out.high).toBeGreaterThan(0);
  });

  it('samples active pitch classes from MIDI, typing keys, and currently playing pattern notes', () => {
    const out = new Float32Array(12);
    const pat = {
      id: 1, name: 'Beat', color: '#4f8ef7', len: 4,
      notes: [
        { ch: 1, step: 0, len: 2, p: 60, v: 0.8 },
        { ch: 1, step: 0, len: 2, p: 67, v: 0.9 },
        { ch: 1, step: 4, len: 1, p: 64, v: 0.8 },
        { ch: 1, step: 0, len: 2, p: 62, v: 0.8, muted: true },
      ],
    } as unknown as Pattern;

    const count = samplePitchClasses([63], [74], pat, 0.5, out);
    expect(count).toBe(4); // C (0), D# (3), G (7), D (2 from typing)
    expect(out[0]).toBeGreaterThan(0);
    expect(out[2]).toBe(1);
    expect(out[3]).toBe(1);
    expect(out[7]).toBeGreaterThan(0);
    expect(out[4]).toBe(0); // step 4 is not active at step 0.5
  });
});
