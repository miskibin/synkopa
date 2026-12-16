// Faceplates of built-in and community effects (styles.css, "plugin faceplates"): which effect
// wears which style, unified host-defined `--face-*` tokens for both built-in and data-only
// community themes, and the display screen that stays dark in every app theme.
import type { CommunityTheme, FxKind } from '../api/types';
import { DARK, T, theme } from './theme';

export type FxFace = 'blackface' | 'vocoder';
export type FacePreset = 'studio' | FxFace;

/** Effects with a faceplate of their own; the rest keep the app's flat Studio look. */
export const FX_FACE: Partial<Record<FxKind, FxFace>> = {
  comp: 'blackface', fet: 'blackface', // the studio compressor: black anodised, silver knobs
  vocoder: 'vocoder', // matte charcoal rack panel, cream silkscreen, amber LED analyzer
};

/** Built-in faceplates expressed in the same data-only descriptor shape as Community themes. */
export const BUILTIN_FACE_THEMES: Record<FacePreset, CommunityTheme> = {
  studio: { builtin: 'studio', plate: '#1b1f26', ink: '#e4e8f0', accent: '#5aa9e6', knob: 'studio', font: 'sans', hasTexture: false },
  blackface: { builtin: 'blackface', plate: '#141619', ink: '#e8ecf2', accent: '#d6a44b', knob: 'vintage', font: 'mono', hasTexture: false },
  vocoder: { builtin: 'vocoder', plate: '#1d1b18', ink: '#f0e6d2', accent: '#f0a43b', knob: 'vintage', font: 'mono', hasTexture: false },
};

const FONT_STACK: Record<CommunityTheme['font'], string> = {
  sans: '"Geist Variable", Geist, sans-serif',
  mono: '"Geist Mono Variable", "Geist Mono", monospace',
  display: '"Geist Variable", Geist, sans-serif',
};

const HEX_RGB = /^#[0-9a-fA-F]{6}$/;

/**
 * Resolve a built-in or custom data-only Community theme into host-defined `--face-*` CSS
 * custom properties. Rejects non-opaque / invalid values by falling back to Studio defaults, so
 * no author CSS ever executes.
 */
export function faceplateStyleVars(spec: CommunityTheme | null | undefined): Record<string, string> {
  const base = spec?.builtin ? BUILTIN_FACE_THEMES[spec.builtin] : BUILTIN_FACE_THEMES.studio;
  const plate = spec && HEX_RGB.test(spec.plate) ? spec.plate.toLowerCase() : base.plate;
  const ink = spec && HEX_RGB.test(spec.ink) ? spec.ink.toLowerCase() : base.ink;
  const accent = spec && HEX_RGB.test(spec.accent) ? spec.accent.toLowerCase() : base.accent;
  const font = spec && spec.font in FONT_STACK ? FONT_STACK[spec.font] : FONT_STACK[base.font];
  return {
    '--face-plate': plate,
    '--face-ink': ink,
    '--face-accent': accent,
    '--face-font': font,
  };
}

/** Run a draw with the dark theme's tokens: a faceplate's display is a screen, dark in every app
 *  theme. Draws are synchronous, so the swap never leaks into another view's frame; layer caches stay
 *  keyed by the theme epoch, and this display always draws inside the swap. */
export function onScreen<R>(face: FxFace | undefined, draw: () => R): R {
  if (!face) return draw();
  const saved = { ...T }, light = theme.light;
  Object.assign(T, DARK); theme.light = false;
  try { return draw(); } finally { Object.assign(T, saved); theme.light = light; }
}
