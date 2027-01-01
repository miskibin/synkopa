// Lyrics on notes (pure): a typed line taken apart into syllables, and the syllables laid on notes
// one after another. The syllable itself is read by the engine (`choir/latin.rs`) or a voicebank.
import type { Channel, Note } from '../api/types';
import { keyOf } from './pattern';

/** Notes that start within this many 16ths of each other are one chord and share a syllable (as in the engine). */
const CHORD = 0.25;

const plain = (s: string) => s.toLowerCase().replace(/[æǽ]/g, 'ae').replace(/œ/g, 'oe');
const isVowel = (c: string | undefined) => !!c && /[aeiouy]/.test(c.normalize('NFD')[0]);
/** Consonants that open a syllable together: a stop with l or r, and the pairs written for one sound. */
const OPENS = /^(?:[bcdfgpt][lr]|[cpt]h[lr]?|gn|[gq]u|s[cpt][lr]?|sch|.)$/;

/** A Latin word in syllables, with the hyphens that join them: `corpus` → `cor-`, `pus`. */
export function latinSyllables(word: string): string[] {
  const s = [...word], low = s.map(plain);
  const at = (i: number) => low[i] ?? '';
  // the vowels, each as [first letter, one past the last]
  const vowels: [number, number][] = [];
  for (let i = 0; i < s.length; i++) {
    if (!isVowel(at(i)) && at(i).length === 1) continue;
    const next = at(i + 1), before = at(i - 1);
    if (at(i) === 'u' && isVowel(next) && (before === 'q' || (before === 'g' && at(i - 2) === 'n'))) continue;
    // i and u between vowels, or before one at the start, are consonants: Iesus, alleluia
    if ((at(i) === 'i' || at(i) === 'u') && isVowel(next) && (i === 0 || (at(i) === 'i' && isVowel(before)))) continue;
    const pair = at(i) + next, eu = pair === 'eu' && (i === 0 || /^(?:h|s|c)eu$/.test(low.join('')));
    const two = pair === 'ae' || pair === 'oe' || pair === 'au' || eu;
    vowels.push([i, i + (two ? 2 : 1)]);
    if (two) i++;
  }
  const cuts: number[] = [];
  for (let k = 1; k < vowels.length; k++) {
    const from = vowels[k - 1][1], to = vowels[k][0];
    // as many consonants as a word could begin with go to the later vowel
    let cut = from;
    // ex- stays whole: ex-a-mi-ne
    if (low.slice(0, 2).join('') === 'ex' && from === 1 && to === 2) cut = to;
    while (cut < to - 1 && !OPENS.test(low.slice(cut, to).join(''))) cut++;
    cuts.push(cut);
  }
  const out: string[] = [];
  let a = 0;
  for (const c of cuts) { out.push(s.slice(a, c).join('') + '-'); a = c; }
  out.push(s.slice(a).join(''));
  return out;
}

/**
 * A typed line in syllables: spaces and hyphens part them, `_` holds the last one over a note, a
 * hyphen on its own is a rest. `latin` also parts whole words.
 */
export function syllablesOf(text: string, latin: boolean): string[] {
  const parts = text.match(/[^\s_-]+-?|_|-/g) ?? [];
  if (!latin) return parts;
  return parts.flatMap((p, i) => {
    // a word with a hyphen of its own is parted as written; `br` is a breath
    if (p === '_' || p === '-' || p === 'br' || p.endsWith('-') || parts[i - 1]?.length > 1 && parts[i - 1].endsWith('-')) return [p];
    return latinSyllables(p);
  });
}

type At = { step: number; idx: number[] };
function chords(notes: readonly Note[], idx: readonly number[]): At[] {
  const out: At[] = [];
  for (const i of [...idx].filter(i => notes[i]).sort((a, b) => notes[a].step - notes[b].step)) {
    const last = out[out.length - 1];
    if (last && notes[i].step - last.step < CHORD) last.idx.push(i);
    else out.push({ step: notes[i].step, idx: [i] });
  }
  return out;
}

/** The syllables of notes `idx` as a line that [`syllablesOf`] reads back; null without any. */
export function lyricLine(notes: readonly Note[], idx: readonly number[]): string | null {
  const all = chords(notes, idx).map(c => c.idx.map(i => notes[i].lyric).find(l => l != null) ?? '_');
  while (all.length && all[all.length - 1] === '_') all.pop();
  if (!all.length) return null;
  return all.reduce((line, s, i) => line + (i && (!line.endsWith('-') || all[i - 1] === '-' || s === '-') ? ' ' : '') + s, '');
}

/**
 * Lays syllables on notes `idx`, a chord at a time (on its highest note); a selection of one chord
 * goes on over the channel's notes after it. `left` = syllables that found no note.
 */
export function layLyrics(notes: readonly Note[], idx: readonly number[], chan: Channel | undefined, syllables: readonly string[]): { notes: Note[]; left: number } {
  const out = notes.slice();
  let to = chords(notes, idx);
  if (to.length === 1) {
    const ch = notes[to[0].idx[0]].ch, from = to[0].step;
    const rest = notes.flatMap((n, i) => (n.ch === ch && !n.slide && !n.muted && n.step >= from + CHORD ? [i] : []));
    to = to.concat(chords(notes, rest).slice(0, Math.max(0, syllables.length - 1)));
  }
  to.forEach((c, k) => {
    const top = c.idx.reduce((a, b) => (keyOf(notes[b], chan) > keyOf(notes[a], chan) ? b : a));
    for (const i of c.idx) {
      const { lyric: _l, ...rest } = notes[i];
      const s = syllables[k];
      if (i === top && s != null && s !== '_') out[i] = { ...rest, lyric: s };
      else if (_l != null) out[i] = rest;
    }
  });
  return { notes: out, left: Math.max(0, syllables.length - to.length) };
}
