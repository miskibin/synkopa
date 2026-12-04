import { describe, expect, it } from 'vitest';
import { edgeSpeed, fitRows, fitSpan, rowsInSpan, zoomScroll, zoomToRange } from './viewNav';

describe('edge auto-scroll speed', () => {
  it('is zero away from the edges', () => {
    expect(edgeSpeed(200, 0, 400)).toBe(0);
    expect(edgeSpeed(28, 0, 400)).toBe(0);
    expect(edgeSpeed(372, 0, 400)).toBe(0);
  });
  it('ramps towards and past an edge, signed, capped', () => {
    expect(edgeSpeed(390, 0, 400)).toBeGreaterThan(0);
    expect(edgeSpeed(10, 0, 400)).toBeLessThan(0);
    expect(edgeSpeed(399, 0, 400)).toBeGreaterThan(edgeSpeed(380, 0, 400));
    expect(edgeSpeed(5000, 0, 400)).toBe(22);
    expect(edgeSpeed(-5000, 0, 400)).toBe(-22);
  });
  it('keeps a dead zone in a very small view', () => {
    expect(edgeSpeed(20, 0, 40)).toBe(0);
    expect(edgeSpeed(39, 0, 40)).toBeGreaterThan(0);
  });
});

describe('zoom box rows', () => {
  const tops = [0, 56, 112, 168, 224]; // four lanes of 56 px
  it('marks whole rows: every row the span touches', () => {
    expect(rowsInSpan(tops, 84, 196)).toEqual([1, 3]); // from the middle of lane 1 to the middle of lane 3
    expect(rowsInSpan(tops, 196, 84)).toEqual([1, 3]); // dragged upward: the same lanes
    expect(rowsInSpan(tops, 60, 70)).toEqual([1, 1]);
    expect(rowsInSpan(tops, 70, 70)).toEqual([1, 1]);
  });
  it('a span ending exactly on a boundary does not take the next row', () => {
    expect(rowsInSpan(tops, 56, 112)).toEqual([1, 1]);
    expect(rowsInSpan(tops, 0, 112)).toEqual([0, 1]);
    expect(rowsInSpan(tops, 112, 112)).toEqual([2, 2]);
  });
  it('holds to the rows there are', () => {
    expect(rowsInSpan(tops, -40, 10)).toEqual([0, 0]);
    expect(rowsInSpan(tops, 200, 900)).toEqual([3, 3]);
    expect(rowsInSpan(tops, -5, 900)).toEqual([0, 3]);
    expect(rowsInSpan([0], 0, 10)).toBeNull();
    expect(rowsInSpan([], 0, 10)).toBeNull();
  });
  it('rows of different heights (and take lanes inside them) are found by their tops', () => {
    expect(rowsInSpan([0, 30, 250, 300], 31, 260)).toEqual([1, 2]);
  });
  it('fits the marked rows to the view exactly and scrolls the first to its top', () => {
    const hs = [56, 56, 56, 56, 56, 56, 56, 56];
    const r = fitRows(hs, [], 1, 3, 457, 28, 220);
    expect(r.heights[1] + r.heights[2] + r.heights[3]).toBe(457);
    expect(r.scroll).toBe(r.heights[0]);
    // every lane scaled alike (whole pixels)
    for (const h of r.heights) expect(Math.abs(h - 457 / 3)).toBeLessThanOrEqual(1);
  });
  it('keeps the proportions of the lanes', () => {
    const r = fitRows([40, 80, 120, 40], [], 1, 2, 400, 28, 220);
    expect(r.heights).toEqual([80, 160, 220, 80]); // x2; the 120 px lane would be 240: held at the tallest
    expect(r.scroll).toBe(80);
  });
  it('one lane fills the view only as far as the tallest lane goes; many lanes only down to the shortest', () => {
    expect(fitRows([56, 56, 56], [], 1, 1, 457, 28, 220).heights).toEqual([220, 220, 220]);
    const many = fitRows(new Array(40).fill(56), [], 0, 39, 457, 28, 220);
    expect(many.heights.every(h => h === 28)).toBe(true);
    expect(many.scroll).toBe(0);
  });
  it('open take lanes under a marked row keep their height: the lanes share what is left', () => {
    const r = fitRows([56, 56, 56], [0, 90, 0], 1, 2, 400, 28, 220);
    expect(r.heights[1] + r.heights[2] + 90).toBe(400);
    // and they count in the scroll when they are above the box
    expect(fitRows([56, 56, 56], [90, 0, 0], 1, 2, 300, 28, 220).scroll).toBe(150 + 90);
  });
  it('a fit that changes nothing returns the same heights', () => {
    expect(fitRows([100, 100], [], 0, 1, 200, 28, 220)).toEqual({ heights: [100, 100], scroll: 0 });
  });
});

describe('zoom helpers', () => {
  it('keeps the content under the anchor in place', () => {
    // beat 10 under x = 200 at 20 px/beat (scroll 0): still under x = 200 at 40 px/beat
    const s = zoomScroll(0, 200, 20, 40);
    expect((s + 200) / 40).toBeCloseTo(10);
    expect(zoomScroll(0, 0, 20, 40)).toBe(0);
    expect(zoomScroll(0, 200, 40, 20)).toBe(0); // never scrolls before the start
  });
  it('fits a range to the view, centring one the limits cannot fit exactly', () => {
    expect(zoomToRange(8, 16, 800, 4, 96)).toEqual({ k: 96, scroll: 12 * 96 - 400 }); // 100 px per beat is past the limit
    const r = zoomToRange(16, 32, 800, 4, 96);
    expect(r.k).toBe(50); expect(r.scroll).toBe(800);
    // reversed ends are the same range
    expect(zoomToRange(32, 16, 800, 4, 96)).toEqual(r);
    // too long for the minimum zoom: centred
    const w = zoomToRange(0, 1000, 800, 4, 96);
    expect(w.k).toBe(4); expect(w.scroll).toBe(500 * 4 - 400);
  });
  it('a range within the limits fills the view exactly: its start at the left edge, its end at the right', () => {
    for (const [a, b, w] of [[8, 20, 1152], [600, 604, 1152], [0.5, 3.25, 987], [100, 101, 640]] as const) {
      const z = zoomToRange(a, b, w, 4, 1024);
      expect(z.scroll / z.k).toBeCloseTo(a, 9);
      expect((z.scroll + w) / z.k).toBeCloseTo(b, 9);
    }
  });
  it('fits the content to whole units, with a minimum', () => {
    expect(fitSpan(0, 4, 16)).toBe(16);
    expect(fitSpan(17, 4, 16)).toBe(20);
    expect(fitSpan(20, 4, 16)).toBe(20);
    expect(fitSpan(64.5, 4, 16)).toBe(68);
  });
});
