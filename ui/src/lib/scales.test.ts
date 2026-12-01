import { describe, expect, it } from 'vitest';
import { SCALES, COMMON_SCALES } from './pattern';
import { scaleMask } from './pitch';
import { scaleMask as bloomMask } from './bloom';
import { modeOf } from './projectKey';

// every scale the picker lists has the same notes as the engine's pitch::scale_mask
describe('scales', () => {
  it('the list, pitch.ts and Bloom agree on every id 0..11', () => {
    expect(SCALES.map(s => s[1]).sort((a, b) => a - b)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    for (const [, id, mask] of SCALES) {
      expect(scaleMask(id)).toBe(mask);
      expect(bloomMask(id)).toBe(mask);
    }
    expect(scaleMask(12)).toBe(0xfff);
  });
  it('common scales first: major, minor, harmonic minor, the pentatonics and blues', () => {
    expect([...COMMON_SCALES].sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 6]);
  });
  it('the mode follows the third', () => {
    expect([1, 3, 9, 10, 11].map(modeOf)).toEqual([false, false, false, false, false]);
    expect([2, 4, 5, 6, 7, 8].map(modeOf)).toEqual([true, true, true, true, true, true]);
    expect(modeOf(0)).toBeNull();
  });
});
