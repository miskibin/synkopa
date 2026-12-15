import { describe, expect, it } from 'vitest';
import { cutActive, cutByOf, withCut, withCutBy } from './cutGroups';
import { samplerError } from './pattern';
import { samplerDefault } from '../api/types';

describe('Cut / Cut by (engine SamplerState::set_cut / set_cut_by)', () => {
  it('reads an absent Cut by as the same group as Cut (projects from before the split)', () => {
    expect(cutByOf({ cut: 3 })).toBe(3);
    expect(cutByOf({ cut: 3, cutBy: 0 })).toBe(0);
    expect(cutActive({ cut: 0 })).toBe(false);
    expect(cutActive({ cut: 0, cutBy: 2 })).toBe(true);
  });

  it('keeps a linked Cut by following Cut, and one set apart where it is', () => {
    // a fresh channel picked into group 1 chokes itself, as a cut group always did
    let s = withCut({ cut: 0 }, 1);
    expect([s.cut, cutByOf(s)]).toEqual([1, 1]);
    s = withCut(s, 4);
    expect([s.cut, cutByOf(s)]).toEqual([4, 4]);
    // the closed hat: Cut 4, Cut by none — moving Cut leaves Cut by alone
    s = withCutBy(s, 0);
    expect(s).toEqual({ cut: 4, cutBy: 0 });
    s = withCut(s, 5);
    expect([s.cut, cutByOf(s)]).toEqual([5, 0]);
    // an explicit Cut by equal to the old Cut is linked too
    expect(cutByOf(withCut({ cut: 2, cutBy: 2 }, 6))).toBe(6);
    // picking Cut by equal to Cut stores it linked (absent)
    expect(withCutBy({ cut: 5, cutBy: 0 }, 5)).toEqual({ cut: 5, cutBy: undefined });
  });

  it('the open hat: Cut by 1 alone leaves Cut at none', () => {
    expect(withCutBy({ cut: 0 }, 1)).toEqual({ cut: 0, cutBy: 1 });
  });

  it('validates Cut by like the engine', () => {
    expect(samplerError({ ...samplerDefault(), cutBy: 8 })).toBeNull();
    expect(samplerError({ ...samplerDefault(), cutBy: 9 })).toMatch(/cut by/);
    expect(samplerError({ ...samplerDefault(), cutBy: 1.5 })).toMatch(/cut by/);
  });
});
