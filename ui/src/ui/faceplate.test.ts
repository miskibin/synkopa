import { describe, expect, it } from 'vitest';
import { BUILTIN_FACE_THEMES, faceplateStyleVars, FX_FACE, onScreen } from './faceplate';
import { DARK, LIGHT, T, theme } from './theme';

describe('faceplate display', () => {
  it('draws a faceplate display with the dark tokens and restores the app theme after', () => {
    Object.assign(T, LIGHT); theme.light = true;
    const seen = onScreen('blackface', () => ({ viz: T.viz, fg: T.fg, light: theme.light }));
    expect(seen).toEqual({ viz: DARK.viz, fg: DARK.fg, light: false });
    expect(T.viz).toBe(LIGHT.viz);
    expect(theme.light).toBe(true);
  });
  it('restores the theme when the draw throws', () => {
    Object.assign(T, LIGHT); theme.light = true;
    expect(() => onScreen('blackface', () => { throw new Error('x'); })).toThrow('x');
    expect(T.bg0).toBe(LIGHT.bg0);
    expect(theme.light).toBe(true);
  });
  it('leaves effects without a faceplate on the app theme', () => {
    Object.assign(T, LIGHT);
    expect(FX_FACE.reverb).toBeUndefined();
    expect(onScreen(FX_FACE.reverb, () => T.viz)).toBe(LIGHT.viz);
    expect(FX_FACE.fet).toBe(FX_FACE.comp);
  });
  it('maps built-in and custom Community themes to host-defined --face-* tokens only', () => {
    const vars = faceplateStyleVars({
      builtin: null,
      plate: '#1C1A18',
      ink: '#F2E9DC',
      accent: '#E09F4A',
      knob: 'vintage',
      font: 'mono',
      hasTexture: false,
    });
    expect(vars['--face-plate']).toBe('#1c1a18');
    expect(vars['--face-ink']).toBe('#f2e9dc');
    expect(vars['--face-accent']).toBe('#e09f4a');
    expect(vars['--face-font']).toContain('Geist Mono');

    // Invalid / non-opaque tokens fall back safely to Studio defaults.
    const bad = faceplateStyleVars({
      builtin: null,
      plate: 'url(javascript:alert(1))',
      ink: '#fff',
      accent: '#11223344',
      knob: 'studio',
      font: 'sans',
      hasTexture: false,
    });
    expect(bad['--face-plate']).toBe(BUILTIN_FACE_THEMES.studio.plate);
    expect(bad['--face-ink']).toBe(BUILTIN_FACE_THEMES.studio.ink);
    expect(bad['--face-accent']).toBe(BUILTIN_FACE_THEMES.studio.accent);
  });
});
