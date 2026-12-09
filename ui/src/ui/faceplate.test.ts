import { describe, expect, it } from 'vitest';
import { FX_FACE, onScreen } from './faceplate';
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
});
