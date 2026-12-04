import { describe, expect, it } from 'vitest';
import { rowOffset } from './reorderMotion';

describe('reorder preview', () => {
  it('moves only crossed siblings by the size of the held row', () => {
    const offsets = (from: number, to: number) => [0, 1, 2, 3].map(i => rowOffset(i, from, to, 44));
    expect(offsets(0, 2)).toEqual([0, -44, -44, 0]);
    expect(offsets(3, 1)).toEqual([0, 44, 44, 0]);
    expect(offsets(2, 2)).toEqual([0, 0, 0, 0]);
  });
});
