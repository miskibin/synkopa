// Faceplates of the built-in effects (styles.css, "plugin faceplates"): which effect wears which
// style, and the display every faceplate shares, a screen that stays dark in every app theme.
import type { FxKind } from '../api/types';
import { DARK, T, theme } from './theme';

export type FxFace = 'blackface' | 'vocoder';

/** Effects with a faceplate of their own; the rest keep the app's flat Studio look. */
export const FX_FACE: Partial<Record<FxKind, FxFace>> = {
  comp: 'blackface', fet: 'blackface', // the studio compressor: black anodised, silver knobs
  vocoder: 'vocoder', // matte charcoal rack panel, cream silkscreen, amber LED analyzer
};

/** Run a draw with the dark theme's tokens: a faceplate's display is a screen, dark in every app
 *  theme. Draws are synchronous, so the swap never leaks into another view's frame; layer caches stay
 *  keyed by the theme epoch, and this display always draws inside the swap. */
export function onScreen<R>(face: FxFace | undefined, draw: () => R): R {
  if (!face) return draw();
  const saved = { ...T }, light = theme.light;
  Object.assign(T, DARK); theme.light = false;
  try { return draw(); } finally { Object.assign(T, saved); theme.light = light; }
}
