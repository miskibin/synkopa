// How to play a chord: a guitar shape in standard tuning (with an optional capo) and the keys a pianist plays
// (the engine's voicing). Shapes are found, not looked up: every playable fingering of the chord's tones is scored
// like a teacher would pick one (open strings and low positions first, few muted strings, no stretch beyond four
// frets, at most four fingers with a barre counting as one), so all 96 chords of the Chords effect get a shape and
// the common ones come out as the open chords every guitarist learns first (C x32010, G 320003, Am x02210…).
import type { ChordQuality } from '../api/types';

/** Semitones above the root (crates/engine/src/chords.rs `Quality::intervals`). */
export const INTERVALS: Record<ChordQuality, readonly number[]> = {
  maj: [0, 4, 7], min: [0, 3, 7], '7': [0, 4, 7, 10], maj7: [0, 4, 7, 11], m7: [0, 3, 7, 10], sus2: [0, 2, 7], sus4: [0, 5, 7], dim: [0, 3, 6],
};

/** Open strings low E to high E (MIDI). */
export const TUNING = [40, 45, 50, 55, 59, 64] as const;

export interface GuitarShape {
  /** Per string, low E first: the fret above the capo (0 = open, −1 = not played). */
  frets: number[];
  /** A finger laid across strings `from`..5 at `fret` (the shape's lowest fretted fret). */
  barre: { fret: number; from: number } | null;
  /** Lowest fret the diagram shows (1 = the nut / capo). */
  base: number;
}

/** Frets a hand spans without a stretch (first to last fretted fret inclusive). */
const SPAN = 4;
/** Highest position searched (above the capo). */
const TOP = 12;

function fingering(frets: number[]): { fingers: number; barre: GuitarShape['barre'] } | null {
  const fretted = frets.filter(f => f > 0);
  if (!fretted.length) return { fingers: 0, barre: null };
  const low = Math.min(...fretted);
  const atLow = frets.map((f, i) => (f === low ? i : -1)).filter(i => i >= 0);
  // a barre covers every string from its first to the top one: none of those may be open or muted below it
  const from = atLow[0];
  const canBarre = atLow.length >= 2 && frets.slice(from).every(f => f >= low);
  const plain = fretted.length;
  const barred = canBarre ? 1 + frets.slice(from).filter(f => f > low).length + frets.slice(0, from).filter(f => f > 0).length : Infinity;
  if (plain <= 4 && plain <= barred) return { fingers: plain, barre: null };
  if (barred <= 4) return { fingers: barred, barre: { fret: low, from } };
  return null;
}

const cache = new Map<string, GuitarShape | null>();

/** The shape to play `root` (0 = C) `quality` with a capo on fret `capo` (0 = none), or null if none fits. */
export function guitarShape(root: number, quality: ChordQuality, capo = 0): GuitarShape | null {
  const k = `${root}|${quality}|${capo}`;
  if (!cache.has(k)) cache.set(k, findShape(((root % 12) + 12) % 12, quality, capo));
  return cache.get(k)!;
}

function findShape(root: number, quality: ChordQuality, capo: number): GuitarShape | null {
  const iv = INTERVALS[quality];
  const tones = iv.map(i => (root + i) % 12);
  const fifth = (root + 7) % 12;
  const open = TUNING.map(n => n + capo);
  let best: { score: number; frets: number[]; barre: GuitarShape['barre'] } | null = null;
  for (let pos = 1; pos <= TOP - SPAN + 1; pos++) {
    // per string: muted, open, or a chord tone in the window pos..pos+SPAN-1
    const options = open.map(o => {
      const opts = [-1];
      if (tones.includes(o % 12)) opts.push(0);
      for (let f = pos; f < pos + SPAN; f++) if (tones.includes((o + f) % 12)) opts.push(f);
      return opts;
    });
    const frets = new Array<number>(6).fill(-1);
    const walk = (s: number) => {
      if (s === 6) { consider(frets); return; }
      for (const f of options[s]) {
        // muted strings only below the first played one (strummed shapes)
        if (f === -1 && s > 0 && frets[s - 1] !== -1) continue;
        frets[s] = f;
        walk(s + 1);
      }
    };
    const consider = (fr: number[]) => {
      const played = fr.map((f, i) => (f < 0 ? -1 : open[i] + f)).filter(n => n >= 0);
      if (played.length < 4) return;
      // the root in the bass
      if (Math.min(...played) % 12 !== root) return;
      const has = new Set(played.map(n => n % 12));
      const missing = tones.filter(t => !has.has(t));
      // only a seventh chord may drop its fifth
      if (missing.length > 1 || (missing.length === 1 && (iv.length < 4 || missing[0] !== fifth))) return;
      const fretted = fr.filter(f => f > 0);
      if (fretted.length && Math.max(...fretted) - Math.min(...fretted) >= SPAN) return;
      const fg = fingering(fr);
      if (!fg) return;
      const opens = fr.filter(f => f === 0).length, mutes = fr.filter(f => f < 0).length;
      const lowest = fretted.length ? Math.min(...fretted) : 0, highest = fretted.length ? Math.max(...fretted) : 0;
      // open strings only ring in the first position
      if (opens && highest > 4) return;
      const score = lowest * 1.2 + highest * 0.4 + mutes * 0.9 + fg.fingers * 0.3 + (fg.barre ? 1.5 : 0) + missing.length * 1.5 - opens * 0.2;
      if (!best || score < best.score - 1e-9) best = { score, frets: fr.slice(), barre: fg.barre };
    };
    walk(0);
  }
  if (!best) return null;
  const b = best as { frets: number[]; barre: GuitarShape['barre'] };
  const fretted = b.frets.filter(f => f > 0);
  const high = fretted.length ? Math.max(...fretted) : 0;
  return { frets: b.frets, barre: b.barre, base: high <= SPAN ? 1 : Math.min(...fretted) };
}

/** "x32010": a shape as guitarists write it (frets above 9 in parentheses). */
export function shapeText(s: GuitarShape): string {
  return s.frets.map(f => (f < 0 ? 'x' : f > 9 ? `(${f})` : String(f))).join('');
}

const NAMES_SHARP = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const NAMES_FLAT = ['C', 'Db', 'D', 'Eb', 'E', 'F', 'Gb', 'G', 'Ab', 'A', 'Bb', 'B'];
const SUFFIX: Record<ChordQuality, string> = { maj: '', min: 'm', '7': '7', maj7: 'maj7', m7: 'm7', sus2: 'sus2', sus4: 'sus4', dim: 'dim' };

/** The chord's name as the capo shape is fingered: with a capo on 2, a sounding B plays as an A shape. */
export function shapeName(root: number, quality: ChordQuality, capo: number, flats: boolean): string {
  const r = (((root - capo) % 12) + 12) % 12;
  return (flats ? NAMES_FLAT : NAMES_SHARP)[r] + SUFFIX[quality];
}

/** Keyboard range for `keys`: from the C at or below the lowest to the B at or above the highest. */
export function pianoRange(keys: readonly number[]): [number, number] {
  if (!keys.length) return [48, 71];
  const lo = Math.min(...keys), hi = Math.max(...keys);
  return [lo - (lo % 12), hi + (11 - (hi % 12))];
}

export const isBlackKey = (k: number) => [1, 3, 6, 8, 10].includes(((k % 12) + 12) % 12);
