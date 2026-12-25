import { describe, expect, it } from 'vitest';
import { parsePalette } from './flPalette';
import { DARK, THEMES, paletteTheme } from './theme';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const lum = (hex: string) => {
  const n = parseInt(hex.replace('#', ''), 16);
  const ch = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map(v => { const c = v / 255; return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; });
  return 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
};
const contrast = (a: string, b: string) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };

describe('themes', () => {
  it('uses the same default surfaces and labels in canvas and CSS', () => {
    const styles = readFileSync(join(__dirname, '../styles.css'), 'utf8');
    const root = styles.match(/:root\s*\{([^}]*)\}/)?.[1] ?? '';
    const vars = new Map(Array.from(root.matchAll(/--([\w-]+):\s*([^;]+);/g), m => [m[1], m[2].trim()]));
    for (const [key, value] of Object.entries(DARK)) {
      if (/^(bg\d|line\d?|fg(Hi|\d)?)$/.test(key)) {
        expect(vars.get(key === 'fgHi' ? 'fg-hi' : key), key).toBe(value);
      }
    }
  });
  it('have unique ids', () => {
    expect(new Set(THEMES.map(t => t.id)).size).toBe(THEMES.length);
  });
  for (const th of THEMES) {
    it(`${th.id}: body text and secondary labels stay readable on panels`, () => {
      for (const bg of [th.t.bg2, th.t.bg4, th.t.bg6]) {
        expect(contrast(th.t.fg, bg)).toBeGreaterThanOrEqual(7);
        expect(contrast(th.t.fg4, bg)).toBeGreaterThanOrEqual(3);
      }
    });
    it(`${th.id}: is on the side it claims (light vs dark)`, () => {
      expect(lum(th.t.bg2) > 0.18).toBe(th.light);
    });
  }
});

it('keeps the shared foreground visible on imported Play and primary button fills', () => {
  const theme = paletteTheme(parsePalette('Test.flstheme', 'LightMode=1\nHighlight=8421504\nMute=0')!);
  for (const fill of [theme.t.blue, theme.t.green]) expect(contrast(theme.css['--on-accent'], fill)).toBeGreaterThanOrEqual(3);
});

describe('imported palettes', () => {
  const of = (lines: string) => paletteTheme(parsePalette('T.flstheme', 'Highlight=8421504\n' + lines)!);
  for (const hue of [-104, 0, 58, 158]) for (const l of [-208, -110, -40, 0, 85, 157]) {
    it(`hue ${hue}, lightness ${l}: labels stay readable on the panels`, () => {
      const th = of(`Hue=${hue}\nSaturation=256\nLightness=${l}\nLightmode=1`);
      for (const bg of [th.t.bg2, th.t.bg4, th.t.bg6]) {
        expect(contrast(th.t.fg, bg)).toBeGreaterThanOrEqual(7);
        expect(contrast(th.t.fg4, bg)).toBeGreaterThanOrEqual(3);
      }
      expect(lum(th.t.bg2) > 0.18).toBe(th.light);
    });
  }
  it('gives the Playlist the palette\'s own grid, dark under light panels, with a playhead that shows on it', () => {
    // dark teal #1f3b45
    const th = of('Lightness=120\nHue=100\nPLGridCustom=1\nPLGridback=' + 0x453b1f);
    expect(th.light).toBe(true);
    expect(th.t.grid).toBe('#1f3b45');
    expect(contrast(th.css['--grid-playhead'], th.t.grid)).toBeGreaterThanOrEqual(7);
    expect(th.css['--grid-playhead-edge']).toContain('0,0,0'); // on the light clips
    expect(th.t.laneShade).toContain('255,255,255');
    // the piano roll keeps the panels' own bands
    expect(th.t.gridShade).toBe('rgba(0,0,0,.045)');
  });
  it('ignores a grid colour the palette has switched off', () => {
    const th = of('Lightness=120\nPLGridCustom=0\nPLGridback=' + 0x453b1f);
    expect(th.t.grid).toBe(th.t.bg2);
    expect(th.css['--grid-playhead']).toBeUndefined();
  });
});
