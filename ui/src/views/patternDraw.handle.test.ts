import { describe, expect, it } from 'vitest';
import { gridW, stepX } from '../lib/pattern';
import { handleShown, handleX, type RackGeo } from './patternDraw';

const G = (sx: number): RackGeo => ({ cw: 20, sx, sy: 0, rh: 24, steps: 64, end: 64, rows: 4, pad: 2 });

describe('the lane-length handle', () => {
  it('a row end inside the view has a handle; the pattern end at the edge is pinned just inside', () => {
    const W = gridW(16, 20);
    expect(handleShown(8, G(0), W)).toBe(true);
    expect(handleShown(16, G(0), W)).toBe(true);
    expect(handleX(16, G(0), W)).toBeLessThanOrEqual(W - 3);
  });
  it('a row end scrolled past the right edge has none, so a small drag cannot jump it to the view', () => {
    const W = gridW(16, 20);
    expect(handleShown(64, G(0), W)).toBe(false);
    expect(handleShown(64, G(stepX(48, 20)), W)).toBe(true);
  });
});
