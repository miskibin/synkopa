import { afterAll, describe, expect, it } from 'vitest';
import { stepOn } from './patternDraw';
import { setTheme, T, THEMES } from '../ui/theme';

// "#rrggbb" or "rgb(r,g,b)" → [r, g, b]
function rgb(c: string): [number, number, number] {
  if (c.startsWith('#')) { const n = parseInt(c.slice(1, 7), 16); return [(n >> 16) & 255, (n >> 8) & 255, n & 255]; }
  return c.slice(c.indexOf('(') + 1, -1).split(',').slice(0, 3).map(Number) as [number, number, number];
}
const lin = (u: number) => { const s = u / 255; return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; };
const lum = (c: string) => { const [r, g, b] = rgb(c); return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b); };
const ratio = (a: string, b: string) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };

describe('muted channel notes stay readable (channel rack mini roll, step rows)', () => {
  afterAll(() => setTheme('dark'));

  for (const th of THEMES) {
    it(`${th.id}: a muted note stays ≥ 3:1 against the roll behind it at every velocity`, () => {
      setTheme(th.id);
      for (const v of [0, 0.2, 0.6, 1]) expect(ratio(stepOn(v, true), T.bg2), `velocity ${v} on ${th.id}`).toBeGreaterThanOrEqual(3);
    });

    it(`${th.id}: at full velocity a muted note sits closer to the background than a live one`, () => {
      setTheme(th.id);
      expect(ratio(stepOn(1, true), T.bg2)).toBeLessThan(ratio(stepOn(1, false), T.bg2));
    });
  }
});
