import { describe, expect, it } from 'vitest';
import { transitionNames } from '../api/backend';
import { ENDINGS, outline, repeats, type Ending } from './transitionArt';

describe('Smart Transitions artwork', () => {
  it('draws every ending the engine knows', () => {
    expect([...Object.keys(ENDINGS), 'snareRoll'].sort()).toEqual(Object.keys(transitionNames).sort());
  });
  it('fills the window with repeats, never past it', () => {
    for (const beats of [1, 2, 4, 8]) {
      const [at, len] = repeats(beats).at(-1)!;
      expect(at + len).toBeCloseTo(beats);
    }
  });
  it('keeps outlines in range, and only ringing ones pass the boundary', () => {
    for (const kind of Object.keys(ENDINGS) as Ending[]) for (const beats of [1, 2, 4, 8]) {
      for (let b = 0; b < beats + 4; b += 0.05) {
        const v = outline(kind, b, beats);
        expect(v).toBeGreaterThanOrEqual(0);
        expect(v).toBeLessThanOrEqual(1);
      }
      const rings = ['echoOut', 'washOut', 'cymbalSwell', 'dropOut', 'drumFill'].includes(kind);
      expect(outline(kind, beats + 0.02, beats) > 0).toBe(rings);
    }
  });
});
