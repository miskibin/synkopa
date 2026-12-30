// The endings of Smart Transitions, drawn like the effects (fxArt.ts): two stroke colours on 24×24.
// The colour says the family: warm = a hand on the machine, blue and teal = space and filter,
// violet and pink = a build-up, green = drums.
import type { FillStyle, TransitionKind } from '../api/backend';
import { INST_ICONS } from './instIcons';
import { libGlyph, type MenuGlyph } from './menuIcons';
import { mark } from './fxArt';

export type Ending = Exclude<TransitionKind, 'snareRoll'>;

const ending = (color: string, light: string, main: string, accent: string) => ({ color, svg: mark(color, light, main, accent) });

/** In rows of six, as the dialog shows them. */
export const ENDINGS: Record<Ending, { color: string; svg: string }> = {
  tapeStop: ending('#ff894e', '#ffd69e', 'M10 9a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M22 9a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M6 13h12', 'M3 18h7c5 0 6 3 11 3'),
  spinback: ending('#ff6f61', '#ffc49e', 'M3.5 9a9 9 0 1 1-.5 4 M3 3v6h6', 'M14 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0'),
  stutter: ending('#ffac50', '#ffe199', 'M3 5v14 M8 5v14 M13 5v14', 'M17 8v8 M20 10v4 M22.5 11.5v1'),
  gate: ending('#f7c437', '#fff1aa', 'M2 19V5h6v14 M12 19V5h4v14', 'M20 5v14'),
  echoOut: ending('#49c3b0', '#99efce', 'M4 3v18 M9 6v12', 'M14 8.5v7 M18 10v4 M21.5 11.5v1'),
  washOut: ending('#439cff', '#86e4ff', 'M2 8q5-7 10 0t10 0', 'M5 15q3.5-5 7 0t7 0 M10 20.5q2-3 4 0'),
  reverseReverb: ending('#6f8cff', '#a2e8ff', 'M12.5 7v10 M17 4.5v15 M21.5 2v20', 'M3 11v2 M7.5 9.5v5'),
  filterSweep: ending('#27c7bd', '#91ffea', 'M2 19h4c8 0 5-12 13-12h2', 'M18 3.5l3.5 3.5-3.5 3.5'),
  riser: ending('#ac82ff', '#e1caff', 'M3 20L20 4 M12 4h8v8', 'M10 20h11 M16 15h5'),
  cymbalSwell: ending('#c77af5', '#f1cbff', 'M2 11Q12 4 22 11Z M12 11v10', 'M12 2v2.5 M8 21h8'),
  dropOut: ending('#f2549c', '#ffc2e4', 'M3 8v8 M7.5 5v14 M21 3v18', 'M12.5 12h.1 M16.5 12h.1'),
  drumFill: ending('#50cd95', '#acffcc', 'M3 10q9-4 18 0v9q-9 4-18 0Z M3 10q9 4 18 0', 'M5 2l6 4 M20 2l-5 3 M8 13v6 M16 13v6'),
};

/** Who plays a Drum Fill, with the marks the Browser gives those sounds. */
export const FILL_GLYPH: Record<'snareRoll' | FillStyle, MenuGlyph> = {
  snareRoll: libGlyph('Snares'), toms: libGlyph('Toms'), breakbeat: libGlyph('Loops'), ballad: libGlyph('Tonal'),
  electro: INST_ICONS.synth, trap: libGlyph('Hats'), latin: libGlyph('Percussion'),
};

/** Repeats of Stutter and Gate Chop as the engine times them: [start beat, length]. */
export function repeats(beats: number): [number, number][] {
  const slow = Math.max(beats >= 2 ? 0.5 : 0.25, Math.min(1, Math.max(0.25, beats / 4)));
  const out: [number, number][] = [];
  let at = 0;
  for (const [share, div] of [[0.5, 1], [0.25, 2], [0.25, 4]]) {
    const len = Math.max(0.125, slow / div);
    for (let i = Math.round(beats * share / len); i > 0; i--) { out.push([at, len]); at += len; }
  }
  return out;
}

/** The outline an ending draws over the clips, 0..1: `b` beats after its start, `beats` long.
 *  What rings on over the next section goes past `beats`. */
export function outline(kind: Ending, b: number, beats: number): number {
  const t = b / beats, after = b - beats;
  if (b < 0) return 0;
  switch (kind) {
    case 'tapeStop': return t >= 1 ? 0 : 1 - Math.max(0, (t - 0.15) / 0.85) ** 1.6;
    case 'spinback': return t >= 1 ? 0 : t < 0.3 ? 1 - t / 0.3 : 0.9 * Math.sin(Math.PI * (t - 0.3) / 0.7);
    case 'stutter': case 'gate': {
      const r = repeats(beats).find(([at, len]) => b >= at && b < at + len);
      if (!r) return 0;
      const phase = (b - r[0]) / r[1];
      return kind === 'gate' ? (phase < 0.55 ? 0.9 : 0) : 1 - 0.85 * phase;
    }
    case 'echoOut': {
      const n = Math.floor(b / 0.75);
      return 0.95 * 0.8 ** n * (1 - 0.8 * (b / 0.75 - n));
    }
    case 'washOut': return after < 0 ? 0.35 + 0.6 * t : 0.95 * Math.exp(-1.1 * after);
    case 'reverseReverb': return t >= 1 ? 0 : 0.05 + 0.95 * t ** 2.4;
    case 'filterSweep': return t >= 1 ? 0 : 0.08 + 0.87 * t * t * (3 - 2 * t);
    case 'riser': return t >= 1 ? 0 : 0.04 + 0.92 * t;
    case 'cymbalSwell': return after < 0 ? 0.03 + 0.92 * t ** 3 : 0.95 * Math.exp(-1.2 * after);
    case 'dropOut': return t < 0.75 ? 0.75 : after < 0 ? 0 : Math.exp(-2.5 * after);
    case 'drumFill': {
      if (after >= 0) return Math.exp(-2.5 * after);
      const n = Math.floor(b * 4), accent = n % 4 === 0 ? 1 : n % 2 === 0 ? 0.8 : 0.5;
      return accent * (0.55 + 0.4 * t) * (1 - 0.85 * (b * 4 - n));
    }
  }
}
