// Chords of audio, UI side: the voicing the engine writes (crates/engine/src/chords.rs `voice`, mirrored
// for the in-browser mock), chord names, and the dialog's range helpers.
import type { ChordQuality, ChordSegment } from '../api/types';

const CHORD_INTERVALS: Record<ChordQuality, number[]> = {
  maj: [0, 4, 7], min: [0, 3, 7], '7': [0, 4, 7, 10], maj7: [0, 4, 7, 11], m7: [0, 3, 7, 10], sus2: [0, 2, 7], sus4: [0, 5, 7], dim: [0, 3, 6],
};
const SUFFIX: Record<ChordQuality, string> = { maj: '', min: 'm', '7': '7', maj7: 'maj7', m7: 'm7', sus2: 'sus2', sus4: 'sus4', dim: 'dim' };
export const SHARPS = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export const FLATS = ['C', 'Db', 'D', 'Eb', 'E', 'F', 'Gb', 'G', 'Ab', 'A', 'Bb', 'B'];

/** "Bbmaj7", "F#m". */
export const chordName = (root: number, q: ChordQuality, flats: boolean) => (flats ? FLATS : SHARPS)[((root % 12) + 12) % 12] + SUFFIX[q];
/** Major or minor: what a chord is at the "simple" detail. */
export const simpleQuality = (q: ChordQuality): ChordQuality => (q === 'min' || q === 'm7' || q === 'dim' ? 'min' : 'maj');
/** A key written with flats (F, Bb, Eb, Ab, Db, Gb major and their relative minors). */
export const keyUsesFlats = (root: number, minor: boolean) => [5, 10, 3, 8, 1, 6].includes(minor ? (root + 3) % 12 : root % 12);

const BASS_LOW = 36, UPPER_LOW = 54, UPPER_HIGH = 76;

/** One chord's keys, the bass first, for an explicit pitch-class tone set (root first): voicings chords
 *  outside the model's quality vocabulary (add9 and friends). Same as the engine's `voice_tones`. */
export function voiceTones(tones: number[], prev?: number[] | null): number[] {
  const root = ((tones[0] % 12) + 12) % 12;
  const bass = BASS_LOW + ((root + 12 - (BASS_LOW % 12)) % 12);
  let best: { cost: number; v: number[] } | null = null;
  for (let start = UPPER_LOW; start < UPPER_LOW + 12; start++) {
    if (!tones.includes(start % 12)) continue;
    const v = [start];
    while (v.length < tones.length) {
      let k = v[v.length - 1] + 1;
      while (!tones.includes(k % 12) || v.some(x => x % 12 === k % 12)) k++;
      v.push(k);
    }
    if (v[v.length - 1] > UPPER_HIGH) continue;
    const mean = (a: number[]) => a.reduce((s, x) => s + x, 0) / a.length;
    const cost = prev && prev.length
      ? v.reduce((s, x) => s + Math.min(...prev.map(y => Math.abs(x - y))), 0) + 0.5 * Math.abs(mean(prev) - mean(v))
      : Math.abs(mean(v) - 64);
    if (!best || cost < best.cost) best = { cost, v };
  }
  return [bass, ...(best?.v ?? [])];
}

/** One chord's keys, the bass first: the root in E1..D#2, the chord tones close together from F#3 up, in the
 *  inversion nearest `prev` (the previous chord's upper voices). Same as the engine. */
export function voiceChord(root: number, q: ChordQuality, prev?: number[] | null): number[] {
  root = ((root % 12) + 12) % 12;
  return voiceTones(CHORD_INTERVALS[q].map(i => (root + i) % 12), prev);
}

/** The chords overlapping `from..to`, cut to it. */
export function chordsIn(segs: readonly ChordSegment[], from: number, to: number): ChordSegment[] {
  return segs.filter(s => s.end > from + 1e-6 && s.start < to - 1e-6).map(s => ({ ...s, start: Math.max(s.start, from), end: Math.min(s.end, to) }));
}

/** The dialog's starting range: the Playlist's time selection where it overlaps the clip, else the whole clip. */
export function defaultChordRange(clip: { start: number; end: number }, loop: { a: number; b: number } | null | undefined): [number, number] {
  if (loop && loop.b > clip.start + 1e-6 && loop.a < clip.end - 1e-6) return [Math.max(loop.a, clip.start), Math.min(loop.b, clip.end)];
  return [clip.start, clip.end];
}


/** A chord sequence with its repeats folded: Am F C G Am F C G Dm → [{Am F C G ×2}, {Dm ×1}]. Each step takes the
 *  run (up to 8 chords long) that covers the most chords by repeating at least twice; else one chord. */
export function foldRepeats(names: readonly string[]): { names: string[]; times: number }[] {
  const out: { names: string[]; times: number }[] = [];
  let i = 0;
  while (i < names.length) {
    let best = { p: 1, times: 1 };
    for (let p = 1; p <= 8 && i + 2 * p <= names.length; p++) {
      let t = 1;
      while (i + (t + 1) * p <= names.length && names.slice(i + t * p, i + (t + 1) * p).every((n, k) => n === names[i + k])) t++;
      if (t > 1 && t * p > best.times * best.p) best = { p, times: t };
    }
    const part = names.slice(i, i + best.p);
    const last = out[out.length - 1];
    // single chords run together into one group
    if (best.times === 1 && last && last.times === 1) last.names.push(...part);
    else out.push({ names: part, times: best.times });
    i += best.p * best.times;
  }
  return out;
}

const NUMERALS = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII'];
const MAJOR_STEPS = [0, 2, 4, 5, 7, 9, 11], MINOR_STEPS = [0, 2, 3, 5, 7, 8, 10];
const NUMERAL_SUFFIX: Record<ChordQuality, string> = { maj: '', min: '', '7': '7', maj7: 'maj7', m7: '7', sus2: 'sus2', sus4: 'sus4', dim: '°' };

/** The chord's Roman numeral in a key: its scale degree (♭/♯ when it is outside the scale, a flat preferred in
 *  major keys and a sharp in minor ones), upper case for major chords and lower case for minor and diminished ones.
 *  Am in C major → "vi", Bb in C major → "♭VII", Abmaj7 in C minor → "VImaj7". */
export function romanNumeral(root: number, q: ChordQuality, keyRoot: number, minor: boolean): string {
  const steps = minor ? MINOR_STEPS : MAJOR_STEPS;
  const iv = (((root - keyRoot) % 12) + 12) % 12;
  let deg = steps.indexOf(iv), acc = '';
  if (deg < 0) {
    const flat = steps.indexOf((iv + 1) % 12), sharp = steps.indexOf((iv + 11) % 12);
    if (minor ? sharp < 0 : flat >= 0) { deg = flat; acc = '♭'; } else { deg = sharp; acc = '♯'; }
  }
  const lower = q === 'min' || q === 'm7' || q === 'dim';
  const n = NUMERALS[deg];
  return acc + (lower ? n.toLowerCase() : n) + NUMERAL_SUFFIX[q];
}
