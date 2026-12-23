import { describe, expect, it } from 'vitest';
import { applyFit, fitBar, fitLevel, FIT_MAX, FIT_STEPS, gridFits } from './toolbarFit';

/** A bar whose content needs `need` px at level 0 and frees `free[i]` px at level i + 1. */
function bar(room: number, need: number, free: number[]) {
  let level = -1;
  const applied: number[] = [];
  const apply = (n: number) => { level = n; applied.push(n); };
  const fits = () => need - free.slice(0, level).reduce((a, b) => a + b, 0) <= room;
  return { apply, fits, applied };
}

describe('fitLevel', () => {
  it('hides nothing when everything fits', () => {
    const b = bar(1000, 900, [50, 50]);
    expect(fitLevel(b.apply, b.fits)).toBe(0);
    expect(b.applied).toEqual([0]);
  });
  it('steps aside only as far as needed', () => {
    const b = bar(1000, 1080, [50, 50, 50]);
    expect(fitLevel(b.apply, b.fits)).toBe(2);
  });
  it('starts from nothing hidden every time, so growing the window brings parts back', () => {
    const narrow = bar(900, 1080, [50, 50, 50, 50]);
    expect(fitLevel(narrow.apply, narrow.fits)).toBe(4);
    const wide = bar(1100, 1080, [50, 50, 50, 50]);
    expect(fitLevel(wide.apply, wide.fits)).toBe(0);
  });
  it('stops at the last level when even that does not fit', () => {
    const b = bar(10, 1080, []);
    expect(fitLevel(b.apply, b.fits)).toBe(FIT_STEPS.length - 1);
  });
});

describe('applyFit', () => {
  const at = (n: number) => {
    const classes = new Set(['toolbar', 'r1', 'r2', 'f1', 'f2']); // as a narrower bar left it
    applyFit({ classList: { toggle: (c: string, on?: boolean) => { if (on) classes.add(c); else classes.delete(c); return !!on; } } }, FIT_STEPS[n]);
    return [...classes].join(' ');
  };
  it('takes room from quieter names before the panel names', () => {
    expect([0, 1, 2].map(at)).toEqual(['toolbar', 'toolbar r1', 'toolbar r1 r2']);
  });
  it('gives the quieter names back once the panel names go', () => expect(at(3)).toBe('toolbar f1'));
  it('ends with every level and no loan', () => {
    const last = at(FIT_STEPS.length - 1).split(' ');
    expect(last).toHaveLength(FIT_MAX + 1);
    expect(last).not.toContain('r1');
  });
});

describe('fitBar', () => {
  /** A bar of `need` px at most, where a class frees `free[class]` px. */
  const run = (room: number, need: number, free: Record<string, number>) => {
    let on: readonly string[] = [];
    const left = fitBar(c => { on = c; }, () => need - on.reduce((a, c) => a + (free[c] ?? 0), 0) <= room);
    expect(on).toEqual(left); // what it returns is what it left applied
    return left;
  };
  it('gives back what fits once a bigger part has gone', () => {
    // f1 to f3 free 60 of the 100 missing px, f4 alone 100: the first three come back
    expect(run(900, 1000, { f1: 20, f2: 20, f3: 20, f4: 100 })).toEqual(['f4']);
  });
  it('gives the panel names back before quieter parts', () => {
    // 50 px to spare after f4: room for the names (f1) or for the typing keyboard's (f3), not both
    expect(run(900, 1000, { f1: 40, f2: 0, f3: 40, f4: 70 })).toEqual(['f3', 'f4']);
  });
  it('gives nothing back when even the last step does not fit', () => {
    expect(run(10, 1000, { f1: 5 })).toHaveLength(FIT_MAX);
  });
});

describe('gridFits', () => {
  it('fits when the columns need no more than the bar is wide', () => {
    expect(gridFits({ scrollWidth: 1000, clientWidth: 1000 })).toBe(true);
    expect(gridFits({ scrollWidth: 1001, clientWidth: 1000 })).toBe(true); // a sub-pixel rounding
  });
  it('does not fit when the columns run past the bar', () => expect(gridFits({ scrollWidth: 1010, clientWidth: 1000 })).toBe(false));
});
