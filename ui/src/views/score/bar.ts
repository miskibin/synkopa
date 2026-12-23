// One bar of music analysed for engraving: its notes gathered into chords, which way their
// stems point, what beams and tuplets join them, how two voices keep out of each other's way,
// and how much room every column needs.
import type { NotationEvent, NotationScore } from '../../api/types';
import type { EngraveOpts } from './engrave';
import { GLYPHS, type GlyphName } from './glyphs';
import { BOTTOM, diaOf } from './model';

export const HEAD_W = GLYPHS.headBlack.w;
export const STEM = 0.12;
const FLAGS: Record<string, number> = { eighth: 1, '16th': 2, '32nd': 3, '64th': 4 };
export const RESTS: Record<string, GlyphName> = { breve: 'restBreve', whole: 'restWhole', half: 'restHalf', quarter: 'restQuarter', eighth: 'rest8', '16th': 'rest16', '32nd': 'rest32', '64th': 'rest64' };
export const ACC: Record<string, GlyphName> = { sharp: 'sharp', flat: 'flat', natural: 'natural', 'double-sharp': 'doubleSharp', 'flat-flat': 'doubleFlat' };

export interface Note { ev: number; e: NotationEvent; d: number; y: number; /** Shift of the head off its chord. */ dx: number; /** Its accidental, off the head. */ ax: number }
/** One attack (or rest) of one voice. */
export interface Chord {
  staff: number; voice: number;
  /** Start in the bar and written length, in 1/48 of a quarter. */
  at: number; units: number;
  type: string; dots: number; tuplet?: readonly [number, number];
  rest: boolean; /** A rest for the whole bar. */ whole: boolean;
  /** Low to high. */
  notes: Note[];
  up: boolean; flags: number;
  /** Shift of the whole chord off its column, to clear the other voice. */
  dx: number;
  restY: number;
  beam: Beam | null;
  x: number; /** Where the stem ends. */ tip: number;
}
export interface Beam { chords: Chord[]; up: boolean }
export interface Tuplet { chords: Chord[]; n: number }
export interface Bar {
  index: number; chords: Chord[]; beams: Beam[]; tuplets: Tuplet[];
  /** A column per attack: the room left and right of the head's left edge, and the time to the next. */
  cols: { at: number; left: number; right: number; gap: number }[];
  silent: boolean;
  /** Room at the end for a change of clef. */
  tail: number;
  /** Room at the start for a change of meter. */
  lead: number;
}

/** Where a bar stands and how it is counted, in 1/48 of a quarter. */
export interface Timing { from: number; units: number; num: number; den: number; /** Room for the meter, where it changes. */ lead: number }

export const headGlyph = (type: string): GlyphName => type === 'breve' ? 'headBreve' : type === 'whole' ? 'headWhole' : type === 'half' ? 'headHalf' : 'headBlack';
export const stemmed = (type: string) => type !== 'breve' && type !== 'whole';

export function analyse(evs: { e: NotationEvent; i: number }[], index: number, when: Timing, score: NotationScore, octave: number, o: EngraveOpts): Bar {
  const { units } = when;
  let chords: Chord[] = [];
  for (const { e, i } of evs) {
    const at = Math.round(e.onset * 12) - when.from;
    let c = chords.find(k => k.staff === e.staff && k.voice === e.voice && k.at === at);
    if (!c) {
      c = { staff: e.staff, voice: e.voice, at, units: Math.round(e.lenSteps * 12), type: e.noteType, dots: e.dots, tuplet: e.tuplet ?? undefined, rest: e.rest, whole: !!e.measureRest, notes: [], up: true, flags: FLAGS[e.noteType] ?? 0, dx: 0, restY: 2, beam: null, x: 0, tip: 0 };
      chords.push(c);
    }
    if (!e.rest) {
      const d = diaOf(e) + 7 * octave;
      c.notes.push({ ev: i, e, d, y: 4 - (d - BOTTOM[score.measures[index].clefs[e.staff - 1]]) / 2, dx: 0, ax: 0 });
    }
  }
  chords.sort((a, b) => a.at - b.at || a.staff - b.staff || a.voice - b.voice);
  for (const c of chords) c.notes.sort((a, b) => a.d - b.d);

  const beams: Beam[] = [], tuplets: Tuplet[] = [], silent = chords.every(c => c.whole);
  for (const staff of [1, 2]) {
    const [first, second] = [1, 2].map(v => chords.filter(c => c.staff === staff && c.voice === v));
    const two = first.some(c => !c.rest) && second.some(c => !c.rest);
    const gone = new Set<Chord>();
    if (two) {
      // the second voice is written only where it sounds: silence around it says nothing
      const from = second.findIndex(c => !c.rest), to = second.map(c => c.rest).lastIndexOf(false);
      second.forEach((c, i) => { if (c.rest && (i < from || i > to)) gone.add(c); });
    }
    [first, second.filter(c => !gone.has(c))].forEach((v, vi) => {
      for (const c of v) if (!c.rest) c.up = two ? vi === 0 : stemUp([c]);
      groupTuplets(v, tuplets, units);
      for (const run of beamRuns(v, when)) {
        const beam: Beam = { chords: run, up: two ? vi === 0 : stemUp(run) };
        for (const c of run) { c.beam = beam; c.up = beam.up; }
        beams.push(beam);
      }
    });
    for (const c of [...first, ...second]) if (!c.rest) displaceSeconds(c);
    if (two) clearVoices(first, second.filter(c => !gone.has(c)), gone);
    if (gone.size) chords = chords.filter(c => !gone.has(c));
  }

  const ats = [...new Set(chords.map(c => c.at))].sort((a, b) => a - b);
  if (!ats.length) ats.push(0);
  const cols = ats.map((at, i) => {
    let l = 0, r = HEAD_W;
    for (const staff of [1, 2]) {
      const here = chords.filter(c => c.at === at && c.staff === staff);
      if (!here.length) continue;
      if (o.staves) {
        l = Math.max(l, accidentals(here));
        for (const c of here) r = Math.max(r, rightOf(c));
      } else for (const c of here) r = Math.max(r, c.rest ? GLYPHS[RESTS[c.type] ?? 'restQuarter'].w : HEAD_W, c.dots ? HEAD_W + 0.8 : 0);
      if (o.tab) for (const c of here) for (const n of c.notes) if ((o.tab.at.get(n.ev)?.fret ?? 0) > 9) { l = Math.max(l, 0.4); r = Math.max(r, HEAD_W + 0.4); }
    }
    return { at, left: l, right: r, gap: (ats[i + 1] ?? units) - at };
  });
  const now = score.measures[index].clefs, next = score.measures[index + 1]?.clefs;
  const tail = o.staves && next && (o.layout === 'grand' ? [0, 1] : []).some(s => next[s] !== now[s]) ? CLEF_ROOM : 0;
  return { index, chords, beams, tuplets, cols, silent, tail, lead: when.lead };
}

/** Stem direction by the note farthest from the middle line (down when level). */
function stemUp(chords: Chord[]): boolean {
  let hi = 2, lo = 2;
  for (const c of chords) for (const n of c.notes) { hi = Math.min(hi, n.y); lo = Math.max(lo, n.y); }
  if (chords.length > 1 && Math.abs(lo - 2 - (2 - hi)) < 1e-6) {
    // level at the edges: the side most notes are on
    return chords.reduce((s, c) => s + c.notes.reduce((q, n) => q + Math.sign(n.y - 2), 0), 0) > 0;
  }
  return lo - 2 > 2 - hi;
}

/** Seconds within a chord: a head too close to one already set goes to the other side of the
 *  stem, and in a cluster (C, C sharp and D) beside them. */
function displaceSeconds(c: Chord): void {
  const ns = c.up ? c.notes : [...c.notes].reverse(), w = (GLYPHS[headGlyph(c.type)].w - STEM) * (c.up ? 1 : -1);
  ns.forEach((n, i) => {
    const close = ns.slice(0, i).filter(k => Math.abs(n.d - k.d) <= 1);
    n.dx = [0, w, -w, 2 * w, -2 * w, 3 * w].find(x => close.every(k => Math.abs(k.dx - x) > 0.1)) ?? 0;
  });
}

/** Two voices on one staff: rests move out of the way, heads that would touch stand apart. */
function clearVoices(top: Chord[], low: Chord[], gone: Set<Chord>): void {
  const meet = (c: Chord, d: Chord) => c.at < d.at + d.units && d.at < c.at + c.units;
  for (const [mine, other, dir] of [[top, low, -1], [low, top, 1]] as const) for (const c of mine) {
    if (!c.rest) continue;
    const near = other.filter(d => meet(c, d));
    // both are silent alike: one rest says it
    if (dir > 0 && near.some(d => d.rest && d.at === c.at && d.units === c.units)) { gone.add(c); continue; }
    if (!near.some(d => !d.rest)) continue;
    let y = 2 + dir * 2;
    for (const d of near) for (const n of d.notes) y = dir < 0 ? Math.min(y, Math.floor(n.y) - 2) : Math.max(y, Math.ceil(n.y) + 2);
    c.restY = y;
  }
  for (const d of low) {
    const c = d.rest ? undefined : top.find(k => k.at === d.at && !k.rest);
    if (!c) continue;
    const gap = c.notes[0].d - d.notes[d.notes.length - 1].d;
    if (gap >= 2) continue;
    const alike = headGlyph(c.type) === headGlyph(d.type) && c.dots === d.dots;
    if (gap === 0 && alike) continue; // one head with two stems
    d.dx = GLYPHS[headGlyph(c.type)].w + (gap === 1 ? -STEM : 0.25);
  }
}

/** The runs of flagged notes that share a beam: inside a beat, or half a bar of plain eighths. */
function beamRuns(v: Chord[], { num, den, units }: Timing): Chord[][] {
  const small = 192 / den, compound = den >= 8 && num % 3 === 0;
  const out: Chord[][] = [];
  const split = (from: number, to: number, size: number) => {
    let run: Chord[] = [], end = -1;
    const flush = () => { if (run.length > 1) out.push(run); run = []; };
    for (const c of v) {
      if (c.at < from || c.at >= to) continue;
      if (c.rest || !c.flags || (run.length && (c.at !== end || Math.floor(run[0].at / size) !== Math.floor(c.at / size)))) flush();
      if (!c.rest && c.flags) { run.push(c); end = c.at + c.units; }
    }
    flush();
  };
  if (compound) split(0, units, small * 3);
  else {
    // 4/4 joins the eighths of each half, 3/4 those of the whole bar
    const wide = num % 2 === 0 ? 96 : units;
    for (let a = 0; a < units; a += wide) {
      const b = Math.min(units, a + wide), here = v.filter(c => c.at >= a && c.at < b), tail = here[here.length - 1];
      const span = here.flatMap(c => c.notes.map(n => n.y));
      const plain = wide <= 144 && Math.max(...span) - Math.min(...span) <= 5.5 && here.length > 1 && here[0].at === a && tail.at + tail.units === b && here.every(c => !c.rest && c.type === 'eighth' && !c.dots && !c.tuplet);
      split(a, b, plain ? wide : 48);
    }
  }
  return out;
}

/** Notes under one tuplet number: neighbours whose lengths add up to the tuplet's span. */
function groupTuplets(v: Chord[], out: Tuplet[], units: number): void {
  let i = 0;
  while (i < v.length) {
    const t = v[i].tuplet;
    if (!t) { i++; continue; }
    let sum = 0, j = i;
    while (j < v.length && v[j].tuplet?.[0] === t[0] && v[j].tuplet?.[1] === t[1]) {
      sum += v[j].units; j++;
      // three in the time of two closes on a beat or a part of one; the others count their notes
      if (t[0] === 3 ? j - i > 1 && [12, 24, 48, 96, 192].includes(sum) && v[i].at % sum === 0 : j - i === t[0]) break;
      if (sum >= units) break;
    }
    const chords = v.slice(i, j);
    if (chords.some(c => !c.rest)) out.push({ chords, n: t[0] });
    i = j;
  }
}

function rightOf(c: Chord): number {
  if (c.rest) return GLYPHS[RESTS[c.type] ?? 'restQuarter'].w + (c.dots ? 0.2 + 0.6 * c.dots : 0);
  const r = c.dx + GLYPHS[headGlyph(c.type)].w + Math.max(0, ...c.notes.map(n => n.dx));
  if (c.dots) return r + 0.3 + 0.6 * c.dots;
  return c.flags && !c.beam && c.up ? r + 0.9 : r;
}

/** Places the accidentals of one column on one staff in as few ranks as clear each other, and
 *  returns the room they take left of the column. */
function accidentals(chords: Chord[]): number {
  const heads = chords.flatMap(c => c.notes.map(n => ({ x: c.dx + n.dx, y: n.y })));
  const need = chords.flatMap(c => c.notes.filter(n => n.e.accidental).map(n => ({ c, n }))).sort((a, b) => a.n.y - b.n.y);
  // from the outside in: the top one, the bottom one, the next from the top …
  const order: typeof need = [];
  for (let a = 0, b = need.length - 1; a <= b; a++, b--) { order.push(need[a]); if (b > a) order.push(need[b]); }
  const placed: { x0: number; x1: number; y0: number; y1: number }[] = [];
  let reach = Math.max(0, ...heads.map(h => -h.x));
  for (const { c, n } of order) {
    const g = GLYPHS[ACC[n.e.accidental!]], y0 = n.y + g.box[1], y1 = n.y + g.box[3];
    let x = Math.min(0, ...heads.filter(h => h.y + 0.3 > y0 && h.y - 0.3 < y1).map(h => h.x)) - 0.22 - g.w;
    for (let again = true; again;) {
      again = false;
      for (const p of placed) if (x < p.x1 && x + g.w > p.x0 && y0 + 0.2 < p.y1 && y1 - 0.2 > p.y0) { x = p.x0 - 0.12 - g.w; again = true; }
    }
    placed.push({ x0: x, x1: x + g.w, y0, y1 });
    n.ax = x - c.dx - n.dx;
    reach = Math.max(reach, -x);
  }
  return reach;
}

const PAD_L = 1.0, PAD_R = 0.7;
/** A change of clef: its size, and the room it takes before the barline. */
export const CLEF_SIZE = 0.75;
export const CLEF_ROOM = 2.5;
/** The width a stretch of time likes: longer notes get more room, but not in proportion. */
const ideal = (units: number) => 3.35 * Math.pow(units / 24, 0.58);

/** The columns of a bar at a stretch `s`: their left edges from the barline, and the width. */
export function columnXs(b: Bar, s: number): { at: number[]; width: number } {
  if (b.silent) return { at: [b.lead + PAD_L], width: b.lead + Math.max(6, 8 * s) + b.tail };
  const at: number[] = [];
  let x = b.lead + PAD_L + b.cols[0].left;
  b.cols.forEach((c, i) => {
    at.push(x);
    const next = b.cols[i + 1];
    x += Math.max(ideal(c.gap) * s, c.right + (next ? next.left + 0.45 : PAD_R));
  });
  return { at, width: x + 0.2 + b.tail };
}
export const barWidth = (b: Bar, s: number): number => columnXs(b, s).width;
