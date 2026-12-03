import { describe, expect, it } from 'vitest';
import { curvePoints, isLinear, LINEAR_CURVE, mapVelocity, sanitizeCurve } from './velocityCurve';

/** The same reference points as crates/midi-in/src/tests.rs `CURVE_FIXTURE`: the preview must
 *  draw exactly what the keyboard plays. Inputs 1, 20, 40, 64, 100, 127. */
const FIXTURE: [number, number, number, number[]][] = [
  [0, 1, 127, [1, 20, 40, 64, 100, 127]],
  [50, 1, 127, [1, 50, 71, 90, 113, 127]],
  [100, 1, 127, [1, 80, 95, 107, 120, 127]],
  [-50, 1, 127, [1, 4, 13, 33, 79, 127]],
  [-100, 1, 127, [1, 1, 2, 9, 49, 127]],
  [0, 40, 110, [40, 51, 62, 75, 95, 110]],
  [30, 64, 127, [64, 82, 93, 104, 118, 127]],
];

describe('velocity curve', () => {
  it('matches the engine reference points', () => {
    for (const [curve, min, max, want] of FIXTURE) {
      expect([1, 20, 40, 64, 100, 127].map(v => mapVelocity({ curve, min, max }, v)), `curve ${curve} ${min}..${max}`).toEqual(want);
    }
  });

  it('is the identity by default and stays monotonic within the range', () => {
    for (let v = 1; v <= 127; v++) expect(mapVelocity(LINEAR_CURVE, v)).toBe(v);
    expect(isLinear(LINEAR_CURVE)).toBe(true);
    for (const curve of [-100, -20, 33, 100]) {
      let prev = 0;
      for (let v = 1; v <= 127; v++) {
        const o = mapVelocity({ curve, min: 30, max: 90 }, v);
        expect(o).toBeGreaterThanOrEqual(Math.max(prev, 30));
        expect(o).toBeLessThanOrEqual(90);
        prev = o;
      }
    }
  });

  it('sanitizes like the engine: clamps, rounds and swaps a reversed range', () => {
    expect(sanitizeCurve({ curve: 140, min: 0, max: 300 })).toEqual({ curve: 100, min: 1, max: 127 });
    expect(sanitizeCurve({ curve: -12.6, min: 90, max: 20 })).toEqual({ curve: -13, min: 20, max: 90 });
    expect(sanitizeCurve({ curve: NaN, min: NaN, max: NaN })).toEqual({ curve: 0, min: 1, max: 127 });
  });

  it('draws a bounded polyline from the bottom-left to the top-right', () => {
    const pts = curvePoints({ curve: 50, min: 1, max: 127 }, 100, 50).split(' ').map(p => p.split(',').map(Number));
    expect(pts[0]).toEqual([0, 50]);
    expect(pts[pts.length - 1]).toEqual([100, 0]);
    expect(pts.every(([x, y]) => x >= 0 && x <= 100 && y >= 0 && y <= 50)).toBe(true);
  });
});
