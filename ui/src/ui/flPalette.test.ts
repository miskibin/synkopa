import { expect, it } from 'vitest';
import { parsePalette } from './flPalette';

it('reads signed BGR fields and persists only numeric palette entries', () => {
  const p = parsePalette('Test.FLSTHEME', '\uFEFFHue=0\r\nLightmode=1\r\nHighlight=-16776961\r\nBackHTMLFileName=theme.html\r\nNoteColor0=12');
  expect(p).toMatchObject({ name: 'Test', shade: 'light', accent: '#ff0000' });
  expect(p!.data).not.toContain('theme.html');
  expect(parsePalette('Test.fltheme', p!.data)).toEqual(p);
});

it('rejects invalid colours, unrelated files and oversized themes', () => {
  expect(parsePalette('x.flstheme', 'Highlight=98765432112345')).toBeNull();
  expect(parsePalette('x.html', 'Selected=255')).toBeNull();
  expect(parsePalette('x.fltheme', 'Hue=50')).toBeNull();
  expect(parsePalette('x.fltheme', 'Selected=0\n' + ' '.repeat(131072))).toBeNull();
});

const palette = (fields: Record<string, number>) =>
  parsePalette('T.flstheme', ['Highlight=8421504', ...Object.entries(fields).map(([k, v]) => k + '=' + v)].join('\r\n'))!;
const DARK_TEXT = 0x342b20, LIGHT_TEXT = 0xf0e8e0;

it('takes light or dark from the Lightness slider, not from LightMode', () => {
  // FL's own switch keeps elements visible at extremes: dark themes have it on, light ones may not
  expect(palette({ Lightmode: 1, Lightness: -110, TextColor: LIGHT_TEXT }).shade).toBe('dark');
  expect(palette({ Lightmode: 0, Lightness: 157, TextColor: DARK_TEXT }).shade).toBe('light');
  expect(palette({ Lightmode: 0, Lightness: 90 }).shade).toBe('midLight');
});

it('lets the label colour decide around the middle of the slider', () => {
  expect(palette({ Lightmode: 0, Lightness: 39, TextColor: LIGHT_TEXT }).shade).toBe('midDark');
  expect(palette({ Lightmode: 0, Lightness: 39, TextColor: DARK_TEXT }).shade).toBe('midLight');
  expect(palette({ Lightmode: 1, Lightness: 39 }).shade).toBe('midLight');
  expect(palette({ Lightmode: 1, Lightness: -20, TextColor: DARK_TEXT }).shade).toBe('midDark');
});

it('goes by LightMode in a file without Lightness, and keeps Lightness across a restart', () => {
  expect(palette({ Lightmode: 1 }).shade).toBe('light');
  expect(palette({ Lightmode: 0 }).shade).toBe('dark');
  const p = palette({ Lightmode: 0, Lightness: 157 });
  expect(parsePalette('T.flstheme', p.data)).toEqual(p);
});

it('turns the hue the way FL does', () => {
  // the Hue slider's value and the colour FL shows for it
  for (const [hue, shown] of [[58, 147], [18, 187], [-22, 227], [-104, 309], [158, 47], [-146, 351]]) expect(palette({ Hue: hue }).hue).toBe(shown);
});
