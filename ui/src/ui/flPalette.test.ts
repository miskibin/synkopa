import { expect, it } from 'vitest';
import { parsePalette } from './flPalette';

it('reads signed BGR fields and persists only numeric palette entries', () => {
  const p = parsePalette('Test.FLSTHEME', '\uFEFFHue=0\r\nLightmode=1\r\nHighlight=-16776961\r\nBackHTMLFileName=theme.html\r\nNoteColor0=12');
  expect(p).toMatchObject({ name: 'Test', light: true, accent: '#ff0000' });
  expect(p!.data).not.toContain('theme.html');
  expect(parsePalette('Test.fltheme', p!.data)).toEqual(p);
});

it('rejects invalid colours, unrelated files and oversized themes', () => {
  expect(parsePalette('x.flstheme', 'Highlight=98765432112345')).toBeNull();
  expect(parsePalette('x.html', 'Selected=255')).toBeNull();
  expect(parsePalette('x.fltheme', 'Hue=50')).toBeNull();
  expect(parsePalette('x.fltheme', 'Selected=0\n' + ' '.repeat(131072))).toBeNull();
});
