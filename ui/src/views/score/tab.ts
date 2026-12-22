// Guitar tablature: which string and fret each note is played on. A pitch has up to six places
// on the neck, so the choice is made for the whole part at once — the cheapest path through
// every attack's possible fingerings, where a hand has a reach, moving costs, and open strings
// and low positions are easy. A string the user chose for a note is kept.
import type { NotationScore } from '../../api/types';

/** Open strings, highest first. */
export const TUNINGS = {
  guitar: [64, 59, 55, 50, 45, 40],
  dropD: [64, 59, 55, 50, 45, 38],
  halfDown: [63, 58, 54, 49, 44, 39],
  wholeDown: [62, 57, 53, 48, 43, 38],
  dadgad: [62, 57, 55, 50, 45, 38],
  openG: [62, 59, 55, 50, 43, 38],
  guitar7: [64, 59, 55, 50, 45, 40, 35],
  bass: [43, 38, 33, 28],
  bass5: [43, 38, 33, 28, 23],
  ukulele: [69, 64, 60, 67],
} as const satisfies Record<string, readonly number[]>;
export type TuningId = keyof typeof TUNINGS;
export const FRETS = 24;

export interface Place { string: number; fret: number }
/** One attack: its notes (any order) with the string the user pinned, and when each stops. */
export interface Attack { at: number; notes: { id: number; midi: number; end: number; pin?: number }[] }

interface Shape { places: Place[]; /** Lowest and highest fretted fret, 0 when all strings are open. */ lo: number; hi: number; cost: number }
/** Fingerings kept for one attack. */
const KEEP = 24;

/** Every way to play some notes at once, cheapest first. */
function shapes(notes: Attack['notes'], tuning: readonly number[]): Shape[] {
  const out: Shape[] = [];
  const places: Place[] = new Array(notes.length);
  // the notes with the fewest places decide first
  const options = notes.map(n => tuning.map((open, string) => ({ string, fret: n.midi - open })).filter(p => p.fret >= 0 && p.fret <= FRETS && (n.pin == null || n.pin === p.string || n.midi < tuning[n.pin] || n.midi > tuning[n.pin] + FRETS)));
  const order = notes.map((_, i) => i).sort((a, b) => options[a].length - options[b].length);
  const walk = (k: number, used: number, lo: number, hi: number) => {
    if (out.length > 4000) return;
    if (k === order.length) {
      const strings = places.map(p => p.string).sort((a, b) => a - b), fretted = places.filter(p => p.fret > 0).length;
      const span = hi ? hi - lo : 0, skipped = strings[strings.length - 1] - strings[0] + 1 - strings.length;
      let cost = Math.max(0, span - 2) * 1.2 + (span > 4 ? (span - 4) * 6 : 0) + skipped * 0.9 + fretted * 0.12;
      // more than four fretted notes need a barre: several on the lowest fret
      if (fretted > 4 && places.filter(p => p.fret === lo).length < fretted - 3) cost += 8;
      out.push({ places: places.slice(), lo, hi, cost });
      return;
    }
    for (const p of options[order[k]]) {
      if (used & (1 << p.string)) continue;
      const a = p.fret ? (lo ? Math.min(lo, p.fret) : p.fret) : lo, b = Math.max(hi, p.fret);
      if (a && b - a > 6) continue;
      places[order[k]] = p;
      walk(k + 1, used | (1 << p.string), a, b);
    }
  };
  walk(0, 0, 0, 0);
  return out.sort((a, b) => a.cost - b.cost).slice(0, KEEP);
}

/** Where the hand can be for a shape: the fret under the first finger. The other three reach
 *  the next frets; a shape with a wider stretch is held from its lowest fret. */
function positions(s: Shape): number[] {
  if (!s.lo) return [0];
  const out: number[] = [];
  for (let p = Math.max(1, Math.min(s.lo, s.hi - 3)); p <= s.lo; p++) out.push(p);
  return out;
}

/** The string and fret of every note that can be played; those below or above the neck, or
 *  beyond what the strings can hold at once, are left out. */
export function finger(attacks: readonly Attack[], tuning: readonly number[]): Map<number, Place> {
  const out = new Map<number, Place>();
  const lowest = Math.min(...tuning), highest = Math.max(...tuning) + FRETS;
  /** A way to play an attack with the hand somewhere; `from` is the state before it. */
  interface State { shape: number; hand: number; cost: number; from: number }
  interface Step { notes: Attack['notes']; list: Shape[]; states: State[] }
  const steps: Step[] = [];
  let prev: Step | undefined, prevAt = 0;
  for (const a of attacks) {
    let notes = a.notes.filter(n => n.midi >= lowest && n.midi <= highest);
    let list = notes.length ? shapes(notes, tuning) : [];
    // strings chosen one by one can end up in each other's way: then none of them counts
    if (!list.length && notes.some(n => n.pin != null)) list = shapes(notes = notes.map(n => ({ ...n, pin: undefined })), tuning);
    // more notes than a hand or the strings can take: the inner ones give way first
    while (!list.length && notes.length > 1) {
      const inner = [...notes].sort((x, y) => x.midi - y.midi)[notes.length >> 1];
      notes = notes.filter(n => n !== inner);
      list = shapes(notes, tuning);
    }
    if (!list.length) continue;
    const states: State[] = [], was = prev;
    // time to move makes a shift cheaper
    const haste = 1.4 - 0.7 * Math.min(1, (a.at - prevAt) / 48);
    list.forEach((s, shape) => {
      // a string still ringing should not be taken by the next note
      const taken = was?.list.map(q => q.places.reduce((sum, p, k) =>
        sum + (was.notes[k].end > a.at + 1 && s.places.some((x, m) => x.string === p.string && notes[m].midi !== was.notes[k].midi) ? 1.6 : 0), 0));
      const open = s.places.some(p => !p.fret);
      for (const at of positions(s)) {
        const best: State = { shape, hand: at, cost: was ? Infinity : s.cost + at * 0.05 + (open && at > 4 ? 0.9 : 0), from: 0 };
        was?.states.forEach((q, i) => {
          const hand = at || q.hand, move = q.hand && at ? Math.abs(at - q.hand) : 0;
          const c = q.cost + s.cost + taken![q.shape] + hand * 0.05 + (open && hand > 4 ? 0.9 : 0) + (move ? 0.9 + move * 0.22 : 0) * haste;
          if (c < best.cost) { best.cost = c; best.from = i; best.hand = hand; }
        });
        states.push(best);
      }
    });
    // small numbers stay small over a long part
    const base = Math.min(...states.map(s => s.cost));
    for (const s of states) s.cost -= base;
    prev = { notes, list, states };
    prevAt = a.at;
    steps.push(prev);
  }
  let k = prev ? prev.states.findIndex(s => s.cost === 0) : 0;
  for (let i = steps.length - 1; i >= 0; i--) {
    const { notes, list, states } = steps[i];
    notes.forEach((n, j) => out.set(n.id, list[states[k].shape].places[j]));
    k = states[k].from;
  }
  return out;
}

/** Places for the events of a notation: tied pieces stay on the string they were struck on.
 *  `pin`: the string the user chose for a note, by its index in the notated notes. */
export function fingerScore(score: NotationScore, tuning: readonly number[], pin?: (noteIx: number) => number | undefined): Map<number, Place> {
  const attacks = new Map<number, Attack>(), seen = new Set<number>(), ends = new Map<number, number>();
  // a held note is over with the last of its tied pieces
  for (const e of score.events) if (e.noteIx != null) ends.set(e.noteIx, Math.max(ends.get(e.noteIx) ?? 0, Math.round((e.onset + e.lenSteps) * 12)));
  for (const e of score.events) {
    if (e.rest || e.midi == null || e.noteIx == null) continue;
    const at = Math.round(e.onset * 12);
    if (seen.has(e.noteIx)) continue;
    seen.add(e.noteIx);
    let a = attacks.get(at);
    if (!a) attacks.set(at, a = { at, notes: [] });
    a.notes.push({ id: e.noteIx, midi: e.midi, end: ends.get(e.noteIx)!, pin: pin?.(e.noteIx) });
  }
  const by = finger([...attacks.values()].sort((a, b) => a.at - b.at), tuning);
  const out = new Map<number, Place>();
  score.events.forEach((e, i) => { const p = e.noteIx != null ? by.get(e.noteIx) : undefined; if (p) out.set(i, p); });
  return out;
}
