// The Chords effect's timeline from notes, mirrored from crates/engine/src/chord_coach.rs for the in-browser
// mock: which material an insert hears (routing, mutes, pattern repeats), naming a beat's notes as a chord,
// holding a chord through rests for up to a bar, and layering audio chords where the notes leave gaps.
import { channelSoloActive } from './audibility';
import type { ChordDetail, ChordQuality, ChordSegment, CoachChord, Id, Project } from '../api/types';
import { chordName, simpleQuality, voiceChord } from './chords';
import { warpActive, warpedTo } from './clipOps';
import { tempoClock } from './tempoLane';
import { pitchClass, playedNotes } from './projectKey';
import { audibleInserts, sendsOf, toMaster } from './routing';

const QUALITIES: ChordQuality[] = ['maj', 'min', '7', 'maj7', 'm7', 'sus2', 'sus4', 'dim'];
const IV: Record<ChordQuality, number[]> = {
  maj: [0, 4, 7], min: [0, 3, 7], '7': [0, 4, 7, 10], maj7: [0, 4, 7, 11], m7: [0, 3, 7, 10], sus2: [0, 2, 7], sus4: [0, 5, 7], dim: [0, 3, 6],
};
const MAX_BEATS = 8192;

/** engine `chord_coach::feeds`: insert `from` is heard on `target` through paths that carry sound — every insert on
 *  the way (`from` included, `target` not) heard (`heard`: `audibleInserts`) with its fader up, passing on through a
 *  send above zero or its output to the master. */
export function feeds(p: Pick<Project, 'inserts'>, heard: ReadonlySet<Id>, from: Id, target: Id): boolean {
  const master = p.inserts[0]?.id;
  const stack = [from], seen = new Set<Id>();
  while (stack.length) {
    const x = stack.pop()!;
    if (x === target) return true;
    if (seen.has(x)) continue;
    seen.add(x);
    const m = p.inserts.find(i => i.id === x);
    if (!m || !heard.has(x) || m.vol <= 0) continue;
    for (const s of sendsOf(m)) if (s.gain > 0) stack.push(s.to);
    if (toMaster(m) && x !== master && master != null) stack.push(master);
  }
  return false;
}

export interface Sounding { start: number; end: number; key: number; vel: number }

/** engine `chord_coach::sounding_notes`. */
export function soundingNotes(p: Project, target: Id, exact = false): [Sounding[], number] {
  const trackSolo = p.tracks.some(t => t.solo), chans = p.channels ?? [], chanSolo = channelSoloActive(chans, p.tracks);
  const heard = audibleInserts(p);
  const out: Sounding[] = [];
  let clips = 0;
  for (const c of p.clips) {
    if (c.kind !== 'pat' || c.muted) continue;
    const tr = p.tracks[c.track];
    if (!tr || tr.muted || (trackSolo && !tr.solo)) continue;
    const pat = p.patterns.find(x => x.id === c.ref); if (!pat) continue;
    const notes = playedNotes(pat), plen = Math.max(pat.len, 0.25);
    const from = Math.max(0, c.offset), to = from + Math.min(Math.max(0, c.len), MAX_BEATS);
    const before = out.length;
    for (let k = Math.floor(from / plen); k * plen < to; k++) {
      for (const n of notes) {
        const at = k * plen + n.step / 4;
        if (at < from || at >= to) continue;
        const ch = chans.find(x => x.id === n.ch);
        if (!ch || ch.mute || (chanSolo && !ch.solo)) continue;
        if (exact && (tr.vol <= 0 || ch.vol <= 0 || (n.v ?? 1) <= 0 || n.slide || ch.midiOut)) continue;
        const own = ch.insert != null && p.inserts.some(m => m.id === ch.insert) ? ch.insert : tr.insert;
        const key = n.p ?? ch.root;
        // outside the channel's key range a note never sounds (engine `chanfunc::in_range`)
        if (ch.func && (key < ch.func.keyLo || key > ch.func.keyHi)) continue;
        if (!feeds(p, heard, own, target)) continue;
        const pc = pitchClass(p, ch, key); if (pc == null) continue;
        const start = c.start + at - from;
        out.push({ start, end: Math.min(start + Math.max(n.len / 4, exact ? 0 : 1 / 16), c.start + c.len), key: key - (((key % 12) + 12) % 12) + pc, vel: Math.max(0.05, n.v ?? 1) });
      }
    }
    if (out.length > before) clips++;
  }
  return [out, clips];
}

/** engine `chord_coach::name_chord`. */
export function nameChord(w: number[], bass: number | null): [number, ChordQuality] | null {
  const total = w.reduce((s, x) => s + x, 0);
  if (total <= 0 || w.filter(x => x > 0).length < 3) return null;
  let best: [number, number, ChordQuality] | null = null;
  for (let root = 0; root < 12; root++) {
    if (w[root] <= 0) continue;
    for (const q of QUALITIES) {
      const tones = IV[q].map(i => (root + i) % 12);
      const present = tones.filter(t => w[t] > 0).length;
      if (present < 3 || w[tones[1]] <= 0) continue;
      const covered = tones.reduce((s, t) => s + w[t], 0) / total;
      if (covered < 0.7) continue;
      let score = covered - 0.15 * (tones.length - present) - 0.02 * tones.length;
      if (bass === root) score += 0.1;
      if (!best || score > best[0] + 1e-6) best = [score, root, q];
    }
  }
  return best ? [best[1], best[2]] : null;
}

/** engine `chord_coach::chords_of_notes`. */
export function chordsOfNotes(notes: Sounding[], detail: ChordDetail, flats: boolean, hold = 4): ChordSegment[] {
  if (!notes.length) return [];
  const first = Math.min(...notes.map(n => n.start)), last = Math.max(...notes.map(n => n.end));
  const b0 = Math.floor(first), beats = Math.min(Math.max(1, Math.ceil(last - b0)), MAX_BEATS);
  const w = Array.from({ length: beats }, () => new Array(12).fill(0));
  const bass: (number | null)[] = new Array(beats).fill(null);
  for (const n of notes) {
    const i0 = Math.min(Math.max(0, Math.floor(n.start - b0)), beats), i1 = Math.min(Math.max(0, Math.ceil(n.end - b0)), beats);
    for (let i = i0; i < i1; i++) {
      const overlap = Math.max(0, Math.min(n.end, b0 + i + 1) - Math.max(n.start, b0 + i));
      if (overlap < 1 / 16 - 1e-9) continue;
      w[i][((n.key % 12) + 12) % 12] += overlap * n.vel;
      if (bass[i] == null || n.key < bass[i]!) bass[i] = n.key;
    }
  }
  const segs: ChordSegment[] = [];
  let held = 0;
  for (let i = 0; i < beats; i++) {
    const a = b0 + i, b = a + 1;
    const named = nameChord(w[i], bass[i] == null ? null : ((bass[i]! % 12) + 12) % 12);
    const last = segs[segs.length - 1];
    if (named) {
      held = 0;
      const [root, q0] = named, q = detail === 'simple' ? simpleQuality(q0) : q0;
      if (last && last.root === root && last.quality === q && Math.abs(last.end - a) < 1e-9) last.end = b;
      else segs.push({ start: a, end: b, root, quality: q, name: chordName(root, q, flats), confidence: 1 });
    } else if (++held <= hold && last && Math.abs(last.end - a) < 1e-9) last.end = b;
  }
  const end = segs[segs.length - 1];
  if (end) end.end = Math.min(end.end, Math.max(last, end.start + 1e-6));
  return segs;
}

/** engine `chord_coach::uncovered`: the parts of `fill` that `base` leaves free. */
export function uncovered(base: readonly ChordSegment[], fill: readonly ChordSegment[]): ChordSegment[] {
  const out: ChordSegment[] = [];
  for (const f of fill) {
    let pieces: [number, number][] = [[f.start, f.end]];
    for (const s of base) {
      pieces = pieces.flatMap(([a, b]): [number, number][] => (s.end <= a || s.start >= b ? [[a, b]]
        : ([[a, s.start], [s.end, b]] as [number, number][]).filter(([x, y]) => y - x > 1e-6)));
    }
    out.push(...pieces.map(([a, b]) => ({ ...f, start: a, end: b })));
  }
  return out;
}

/** engine `chord_coach::finish`: equal touching chords joined, each voiced nearest the one before. */
export function finishChords(segs: [ChordSegment, CoachChord['from']][]): CoachChord[] {
  const out: CoachChord[] = [];
  let prev: number[] | null = null;
  for (const [s, from] of segs) {
    const last = out[out.length - 1];
    if (last && last.root === s.root && last.quality === s.quality && Math.abs(last.end - s.start) < 1e-6) { last.end = s.end; continue; }
    const keys = voiceChord(s.root, s.quality, prev);
    prev = keys.slice(1);
    out.push({ ...s, keys, from });
  }
  return out;
}

/** The chord at `beat` (index into `chords`, sorted by start), or −1 between chords. */
export function chordAt(chords: readonly CoachChord[], beat: number): number {
  let lo = 0, hi = chords.length - 1;
  while (lo <= hi) {
    const m = (lo + hi) >> 1;
    if (chords[m].end <= beat) lo = m + 1;
    else if (chords[m].start > beat) hi = m - 1;
    else return m;
  }
  return -1;
}

/** The first chord starting after `beat`, or −1. */
export function nextChord(chords: readonly CoachChord[], beat: number): number {
  let lo = 0, hi = chords.length;
  while (lo < hi) { const m = (lo + hi) >> 1; if (chords[m].start > beat + 1e-9) hi = m; else lo = m + 1; }
  return lo < chords.length ? lo : -1;
}

/** The chord that plays next from `beat` and how many beats until it starts. Inside a loop the
 *  playhead wraps at `loop.b` back to `loop.a`, so a chord past the loop's end never comes: the
 *  next one is whatever sounds at (or first starts after) the loop's start. */
export function upcoming(
  chords: readonly CoachChord[], beat: number, loop: { a: number; b: number } | null | undefined,
): { index: number; inBeats: number } {
  const n = nextChord(chords, beat);
  const looping = !!loop && loop.b > loop.a && beat >= loop.a - 1e-9 && beat < loop.b;
  if (!looping || (n >= 0 && chords[n].start < loop!.b - 1e-9)) {
    return { index: n, inBeats: n >= 0 ? chords[n].start - beat : 0 };
  }
  const atStart = chordAt(chords, loop!.a);
  const wrap = atStart >= 0 ? atStart : nextChord(chords, loop!.a - 1e-6);
  if (wrap < 0 || chords[wrap].start >= loop!.b - 1e-9) return { index: -1, inBeats: 0 };
  // the same chord carrying on across the wrap is no change to count down to
  if (wrap === chordAt(chords, beat)) return { index: -1, inBeats: 0 };
  return { index: wrap, inBeats: loop!.b - beat + Math.max(0, chords[wrap].start - loop!.a) };
}

/** Resolve once per Correct click. Don't extend a chord through rests or across a note
 * that straddles a change. Times passed by the editor are in source seconds. */
export function pitchHarmony(p: Project, clip: Project['clips'][number]) {
  const master = p.inserts[0];
  const clock = tempoClock(p.tempoPoints, p.bpm);
  const dur = p.sources.find(s => s.id === clip.ref)?.dur ?? 0;
  if (!master || master.vol <= 0 || master.muted || clip.rev || (warpActive(clip) && !dur)) return () => [] as number[];
  const [notes] = soundingNotes(p, master.id, true);
  // A beat bin can cover a rest or two different chords. Sweep actual
  // onsets and releases, keeping the Chord Coach's beat bins unchanged.
  const events = notes.flatMap(n => [
    { at: n.start, key: n.key, v: n.vel }, { at: n.end, key: n.key, v: -n.vel },
  ]).sort((a, b) => a.at - b.at);
  const weights = new Array<number>(12).fill(0), keys = new Map<number, number>();
  const spans: [ChordSegment, 'notes'][] = [];
  for (let i = 0; i + 1 < events.length; i++) {
    const { at, key, v } = events[i], pc = (key % 12 + 12) % 12;
    const count = (keys.get(key) ?? 0) + Math.sign(v);
    if (count) keys.set(key, count); else keys.delete(key);
    weights[pc] += v;
    if (Math.abs(weights[pc]) < 1e-9) weights[pc] = 0;
    const end = events[i + 1].at;
    if (end <= at || keys.size < 3) continue;
    const named = nameChord(weights, (Math.min(...keys.keys()) % 12 + 12) % 12);
    if (!named) continue;
    const [root, quality] = named;
    spans.push([{ start: at, end, root, quality, confidence: 1, name: chordName(root, quality, false) }, 'notes']);
  }
  const chords = finishChords(spans);
  const origin = clock.secondsAt(clip.start - clip.offset);
  const beat = (t: number) => clock.beatAt(origin + (warpActive(clip) ? warpedTo(clip, t, dur) : t * (clip.stretch ?? 1)));
  return (start: number, end: number): number[] => {
    const a = Math.max(clip.start, beat(start)), b = Math.min(clip.start + clip.len, beat(end));
    if (b <= a || end - start < 0.12) return [];
    const ch = chords[chordAt(chords, (a + b) / 2)];
    return ch && Math.min(b, ch.end) - Math.max(a, ch.start) >= 0.7 * (b - a) ? ch.keys : [];
  };
}
