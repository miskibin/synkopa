import { describe, expect, it } from 'vitest';
import { gridW, stepX } from '../lib/pattern';
import { handleShown, handleX, stepBox, type RackGeo } from './patternDraw';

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

describe('a lit step stays inside its cell', () => {
  const g = { cw: 26, pad: 4 };
  it('an on-grid step fills its cell', () => {
    expect(stepBox(5, 1, 1, g)).toEqual({ x: stepX(5, 26) + 4, w: 18 });
  });
  it.each([[15.75, 1], [15.9, 1], [3.75, 1], [4 / 3 + 1.2, 4 / 3], [0.45, 0.5]])('a hit at %f (cell of %f) ends in it', (step, u) => {
    const cell = Math.floor(step / u) * u, b = stepBox(step, u, u, g);
    expect(b.w).toBeGreaterThanOrEqual(1);
    expect(b.x).toBeGreaterThanOrEqual(stepX(cell, 26) + 4 - 1e-6);
    expect(b.x + b.w).toBeLessThanOrEqual(stepX(cell, 26) + u * 26 - 4 + 1e-6);
  });
  it.each([2, 3, 4, 6, 8])('a roll of %i hits shows each of them, none over the next', n => {
    const boxes = Array.from({ length: n }, (_, i) => stepBox(15 + i / n, i < n - 1 ? 1 / n : 1, 1, g));
    for (let i = 1; i < n; i++) expect(boxes[i - 1].x + boxes[i - 1].w).toBeLessThanOrEqual(boxes[i].x + 1e-6);
  });
  it.each([2, 3, 4])('a roll of %i hits in a 1/32 cell still shows each of them', n => {
    const boxes = Array.from({ length: n }, (_, i) => stepBox(15.5 + i / n / 2, i < n - 1 ? 1 / n / 2 : 0.5, 0.5, g));
    for (let i = 1; i < n; i++) expect(boxes[i - 1].x + boxes[i - 1].w).toBeLessThan(boxes[i].x);
  });
  it('the last hit of the bar does not pass the pattern end', () => {
    const b = stepBox(15.75, 1, 1, g);
    expect(b.x + b.w).toBeLessThanOrEqual(gridW(16, 26));
  });
});
