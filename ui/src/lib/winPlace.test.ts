import { describe, expect, it } from 'vitest';
import { clearOf } from './winPlace';

const screen = { x: 0, y: 44, w: 1600, h: 856 };

describe('clearOf', () => {
  it('leaves a window that does not cover the panel', () => {
    expect(clearOf({ x: 100, y: 60, w: 600, h: 300 }, { x: 0, y: 600, w: 1600, h: 300 }, screen)).toBeNull();
  });
  it('lifts a window off a mixer docked at the bottom', () => {
    expect(clearOf({ x: 500, y: 400, w: 620, h: 420 }, { x: 0, y: 560, w: 1600, h: 340 }, screen)).toEqual({ x: 500, y: 140 });
  });
  it('moves sideways off a mixer docked on the right', () => {
    expect(clearOf({ x: 900, y: 100, w: 620, h: 420 }, { x: 1100, y: 44, w: 500, h: 856 }, screen)).toEqual({ x: 480, y: 100 });
  });
  it('covers as little as it can when it cannot clear the panel', () => {
    // 600 tall, only 516 above the mixer: it goes to the top and covers 84 px of it, not 300
    expect(clearOf({ x: 300, y: 300, w: 620, h: 600 }, { x: 0, y: 560, w: 1600, h: 340 }, screen)).toEqual({ x: 300, y: 44 });
  });
  it('stays when no move uncovers more of the panel', () => {
    expect(clearOf({ x: 0, y: 44, w: 1600, h: 856 }, { x: 0, y: 560, w: 1600, h: 340 }, screen)).toBeNull();
  });
});
