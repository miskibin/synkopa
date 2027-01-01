// The interface font (Settings → Look). CSS takes it from `--sans`; canvases build their fonts from
// `SANS`, which is why no view may write the family out itself. Numbers stay in the monospaced font:
// readouts would jump about in any other.
import { repaint } from './theme';

const GEIST = '"Geist Variable", Geist, system-ui, sans-serif';
/** The preference's value for the system's own interface font; '' is Geist, the font Synkopa ships. */
export const SYSTEM_FONT = 'system-ui';
/** Offered in Settings where they are installed: interface fonts of the systems, and fonts made to be easy to read. */
const KNOWN = ['Arial', 'Atkinson Hyperlegible', 'Atkinson Hyperlegible Next', 'Avenir Next', 'Calibri', 'Cantarell', 'DejaVu Sans', 'Fira Sans', 'Helvetica Neue', 'IBM Plex Sans', 'Inter', 'Lexend', 'Noto Sans', 'Open Sans', 'OpenDyslexic', 'Roboto', 'Segoe UI', 'Source Sans 3', 'Tahoma', 'Trebuchet MS', 'Ubuntu', 'Verdana'];

/** The families of interface text, for a canvas `font`: `g.font = '500 10px ' + SANS`. */
export let SANS = GEIST;
const made: (() => void)[] = [];
/** Runs `make` now and after each change of the font: for fonts written out once per module. */
export function onFont(make: () => void): void { made.push(make); make(); }

/** A family name as it may stand in CSS: no quotes, escapes or control characters, 64 at most. */
export const cleanFont = (v: unknown): string =>
  (typeof v === 'string' ? v.replace(/["'\\;{}<>\u0000-\u001f\u007f]/g, '').replace(/\s+/g, ' ').trim().slice(0, 64).trim() : '');

/** Geist stands behind every choice, so a font that is gone from the computer changes nothing. */
const stackOf = (name: string) => (!name ? GEIST : (name === SYSTEM_FONT ? name : `"${name}"`) + ', ' + GEIST);

export function applyFont(name: string): void {
  const next = stackOf(cleanFont(name));
  if (next === SANS) return;
  SANS = next;
  for (const make of made) make();
  if (typeof document !== 'undefined') {
    const st = document.documentElement.style;
    if (next === GEIST) st.removeProperty('--sans'); else st.setProperty('--sans', next);
  }
  repaint();
}

/** True when the computer has a font of this name: text set in it is not as wide as in the font behind it. */
export function fontInstalled(name: string): boolean {
  const g = document.createElement('canvas').getContext('2d'), clean = cleanFont(name);
  if (!g || !clean) return false;
  const wide = (font: string) => { g.font = '72px ' + font; return g.measureText('mmmMWQ@ligj0189').width; };
  return ['monospace', 'serif'].some(b => Math.abs(wide(`"${clean}", ${b}`) - wide(b)) > 0.01);
}
let found: string[] | null = null;
export const installedFonts = (): string[] => (found ??= KNOWN.filter(fontInstalled));
