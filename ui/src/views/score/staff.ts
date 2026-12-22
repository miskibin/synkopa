// One staff of a system, drawn around its own top line: heads, stems, beams, accidentals,
// ledger lines, ties and tuplets on a five-line staff; numbers and their rhythm on a tab staff.
import { ACC, HEAD_W, headGlyph, RESTS, STEM, stemmed, type Bar, type Beam, type Chord, type Note, type Tuplet } from './bar';
import { GLYPHS, type GlyphName } from './glyphs';
import type { Head, Mark, StaffBox, System } from './model';

const LEDGER = 0.16, BEAM = 0.5, BEAM_STEP = 0.75;
const TAB_TEXT = 1.75, TAB_STEM = 3.1;
const FLAG_UP: GlyphName[] = ['flagUp8', 'flagUp16', 'flagUp32', 'flagUp64'], FLAG_DOWN: GlyphName[] = ['flagDown8', 'flagDown16', 'flagDown32', 'flagDown64'];

export interface Part { box: StaffBox; marks: Mark[]; heads: Head[]; sky: Sky }

/** How far marks reach above a staff's top line and below it, per space of width. */
export class Sky {
  private readonly top: Float32Array;
  private readonly bottom: Float32Array;
  constructor(w: number) {
    this.top = new Float32Array(Math.ceil(w) + 4).fill(99);
    this.bottom = new Float32Array(Math.ceil(w) + 4).fill(-99);
  }
  add(x0: number, x1: number, y0: number, y1: number): void {
    for (let i = Math.max(0, Math.floor(x0)); i <= x1 && i < this.top.length; i++) {
      this.top[i] = Math.min(this.top[i], y0);
      this.bottom[i] = Math.max(this.bottom[i], y1);
    }
  }
  minTop(): number { return this.top.reduce((a, b) => Math.min(a, b), 0); }
  maxBottom(): number { return this.bottom.reduce((a, b) => Math.max(a, b), 0); }
  /** The room the staff below needs under this one, whose last line is at `foot`. */
  clear(below: Sky, foot: number): number {
    let g = 0;
    for (let i = 1; i < this.top.length - 1; i++) {
      const b = Math.max(foot, this.bottom[i - 1], this.bottom[i], this.bottom[i + 1]), t = Math.min(0, below.top[i]);
      g = Math.max(g, b - foot - t);
    }
    return g;
  }
}

export function drawStaff(p: Part, line: Bar[], colX: ReadonlyMap<Chord, number>, sys: System, units: number): void {
  const { marks, sky } = p, mine = (c: Chord) => c.staff === p.box.staff;
  const glyph = (g: GlyphName, x: number, y: number, ev?: number[]) => {
    const b = GLYPHS[g].box;
    marks.push({ t: 'glyph', g, x, y, ...(ev ? { ev } : {}) });
    sky.add(x + b[0], x + b[2], y + b[1], y + b[3]);
  };
  const seq: Chord[] = [];
  line.forEach((bar, bi) => {
    const m = sys.measures[bi], chords = bar.chords.filter(mine);
    for (const c of chords) c.x = colX.get(c)! + c.dx;
    for (const c of chords) {
      if (c.rest) {
        if (c.whole) { glyph('restWhole', (m.x0 + m.x1) / 2 - 0.56, 1); continue; }
        const g = RESTS[c.type] ?? 'restQuarter';
        glyph(g, c.x, c.type === 'whole' ? c.restY - 1 : c.restY);
        for (let i = 0; i < c.dots; i++) glyph('dot', c.x + GLYPHS[g].w + 0.25 + i * 0.6, c.restY - 0.5);
        continue;
      }
      seq.push(c);
      drawHeads(p, c, glyph);
      const evs = c.notes.map(n => n.ev), hi = c.notes[c.notes.length - 1].y, lo = c.notes[0].y;
      if (!stemmed(c.type)) { c.tip = c.up ? hi - 0.5 : lo + 0.5; continue; }
      const len = 3.5 + Math.max(0, c.flags - 2) * 0.75;
      c.tip = c.up ? Math.min(hi - len, 2) : Math.max(lo + len, 2);
      if (c.beam) continue;
      stem(marks, sky, c, evs);
      if (c.flags) glyph((c.up ? FLAG_UP : FLAG_DOWN)[c.flags - 1], stemX(c) - STEM / 2, c.tip, evs);
    }
    for (const b of bar.beams) if (mine(b.chords[0])) drawBeam(marks, sky, b);
    for (const t of bar.tuplets) if (mine(t.chords[0])) drawTuplet(marks, sky, t);
  });
  drawTies(p, seq, sys, units);
}

function drawHeads(p: Part, c: Chord, glyph: (g: GlyphName, x: number, y: number, ev?: number[]) => void): void {
  const g = headGlyph(c.type), w = GLYPHS[g].w;
  // ledger lines, once each, as wide as the heads that need them
  const rows = new Map<number, [number, number]>();
  for (const n of c.notes) {
    const x = c.x + n.dx;
    const reach = (ly: number) => { const r = rows.get(ly) ?? [x, x + w]; rows.set(ly, [Math.min(r[0], x), Math.max(r[1], x + w)]); };
    for (let ly = -1; ly >= n.y; ly--) reach(ly);
    for (let ly = 5; ly <= n.y; ly++) reach(ly);
  }
  for (const [ly, [a, b]] of rows) p.marks.push({ t: 'line', x0: a - 0.35, x1: b + 0.35, y0: ly, y1: ly, w: LEDGER });
  const right = Math.max(...c.notes.map(n => c.x + n.dx + w)), dotRows = new Set<number>();
  for (const n of c.notes) {
    const x = c.x + n.dx;
    glyph(g, x, n.y, [n.ev]);
    p.heads.push({ ev: n.ev, e: n.e, on: p.box, x: x + w / 2, y: n.y, w, box: 0.5 });
    if (n.e.accidental) glyph(ACC[n.e.accidental], x + n.ax, n.y, [n.ev]);
    if (!c.dots) continue;
    // a dot stands in a space, never on a line, and never on another one
    let dy = Number.isInteger(n.y) ? n.y + (c.voice === 2 && !c.up ? 0.5 : -0.5) : n.y;
    while (dotRows.has(dy)) dy += 1;
    dotRows.add(dy);
    for (let i = 0; i < c.dots; i++) glyph('dot', right + 0.3 + i * 0.6, dy, [n.ev]);
  }
}

const stemX = (c: Chord) => c.up ? c.x + GLYPHS[headGlyph(c.type)].w - STEM / 2 : c.x + STEM / 2;
function stem(marks: Mark[], sky: Sky, c: Chord, ev: number[]): void {
  const x = stemX(c), from = c.up ? c.notes[0].y - 0.17 : c.notes[c.notes.length - 1].y + 0.17;
  marks.push({ t: 'line', x0: x, x1: x, y0: from, y1: c.tip, w: STEM, ev });
  sky.add(x, x, Math.min(from, c.tip), Math.max(from, c.tip));
}

function drawBeam(marks: Mark[], sky: Sky, b: Beam): void {
  const cs = b.chords, dir = b.up ? -1 : 1, first = cs[0], last = cs[cs.length - 1];
  // the head the beam is nearest to
  const edge = (c: Chord) => c.notes[b.up ? c.notes.length - 1 : 0].y;
  const x0 = stemX(first), x1 = stemX(last), a = edge(first), z = edge(last);
  // the slant follows the outer notes, gently; a note that sticks out in the middle levels it
  let slant = Math.sign(z - a) * Math.min(Math.abs(z - a) * 0.5, 1.25, (x1 - x0) * 0.16);
  if (cs.slice(1, -1).some(c => dir * edge(c) >= Math.max(dir * a, dir * z))) slant = 0;
  slant = Math.round(slant * 4) / 4;
  const along = (x: number) => x1 > x0 ? slant * (x - x0) / (x1 - x0) : 0;
  const levels = Math.max(...cs.map(c => c.flags));
  let y0 = -dir * Infinity;
  for (const c of cs) {
    const least = (c === first || c === last ? 3.25 : 2.75) + (levels > 1 ? 0.25 : 0) + Math.max(0, levels - 2) * 0.75;
    const tip = b.up ? Math.min(edge(c) - least, 2.25) : Math.max(edge(c) + least, 1.75);
    y0 = dir * Math.max(dir * y0, dir * (tip - along(stemX(c))));
  }
  y0 = dir * Math.ceil(dir * y0 * 4 - 1e-6) / 4;
  for (const c of cs) { c.tip = y0 + along(stemX(c)); stem(marks, sky, c, c.notes.map(n => n.ev)); }
  beamLevels(cs, stemX, (l, xa, xb, ev) => {
    const off = y0 + (b.up ? (l - 1) * BEAM_STEP : -(l - 1) * BEAM_STEP - BEAM);
    marks.push({ t: 'beam', x0: xa, x1: xb, y0: off + along(xa), y1: off + along(xb), h: BEAM, ev });
  });
}

/** Walks the beams of a run, level by level: whole stretches, and stubs for lone notes. */
function beamLevels(cs: Chord[], xOf: (c: Chord) => number, put: (level: number, x0: number, x1: number, ev: number[]) => void): void {
  const evs = (run: Chord[]) => run.flatMap(c => c.notes.map(n => n.ev));
  put(1, xOf(cs[0]) - STEM / 2, xOf(cs[cs.length - 1]) + STEM / 2, evs(cs));
  const top = Math.max(...cs.map(c => c.flags)), beat = (c: Chord) => Math.floor(c.at / 48);
  for (let l = 2; l <= top; l++) {
    let i = 0;
    while (i < cs.length) {
      if (cs[i].flags < l) { i++; continue; }
      let j = i;
      // finer beams break at the beat, so its place stays visible
      while (j + 1 < cs.length && cs[j + 1].flags >= l && beat(cs[j + 1]) === beat(cs[i])) j++;
      const x = xOf(cs[i]);
      if (j > i) put(l, x - STEM / 2, xOf(cs[j]) + STEM / 2, evs(cs.slice(i, j + 1)));
      else {
        // a stub points into the group: back from an off-beat note, on from one on the beat
        const unit = 48 >> l, back = i > 0 && (i === cs.length - 1 || Math.round(cs[i].at / unit) % 2 === 1);
        put(l, back ? x - 1.1 : x - STEM / 2, back ? x + STEM / 2 : x + 1.1, evs([cs[i]]));
      }
      i = j + 1;
    }
  }
}

/** A tuplet's number, with a bracket unless a beam already holds exactly its notes. `line`:
 *  where and on which side it stands, when not decided by the stems (tab). */
function drawTuplet(marks: Mark[], sky: Sky, t: Tuplet, at?: { y: number; dir: number }): void {
  const cs = t.chords, notes = cs.filter(c => !c.rest), a = cs[0], z = cs[cs.length - 1];
  const dir = at?.dir ?? (notes.filter(c => c.up).length * 2 >= notes.length ? -1 : 1);
  const joined = !!a.beam && a.beam.chords.length === cs.length && cs.every(c => c.beam === a.beam);
  const x0 = a.x - 0.1, x1 = z.x + HEAD_W + 0.1, mid = joined && !at ? (stemX(a) + stemX(z)) / 2 : (x0 + x1) / 2;
  let edge = dir < 0 ? -0.6 : 4.6;
  if (at) edge = at.y;
  else if (joined) edge = (a.tip + z.tip) / 2;
  else for (const c of cs) {
    const v = c.rest ? c.restY + dir * 1.3 : c.up === dir < 0 ? c.tip : c.notes[dir < 0 ? c.notes.length - 1 : 0].y + dir * 0.6;
    edge = dir * Math.max(dir * edge, dir * v);
  }
  const line = edge + dir * 0.95, k = 0.92;
  const digits = String(t.n).split('').map(d => ('tuplet' + d) as GlyphName), w = digits.reduce((s, g) => s + GLYPHS[g].w * k, 0);
  let x = mid - w / 2;
  for (const g of digits) { marks.push({ t: 'glyph', g, x, y: line + 0.7, k }); x += GLYPHS[g].w * k; }
  sky.add(x0, x1, line - 0.8, line + 0.8);
  if (joined) return;
  for (const [p, q, hook] of [[x0, mid - w / 2 - 0.3, x0], [mid + w / 2 + 0.3, x1, x1]]) if (q > p) {
    marks.push({ t: 'line', x0: p, x1: q, y0: line, y1: line, w: 0.13 }, { t: 'line', x0: hook, x1: hook, y0: line - 0.065, y1: line - dir * 0.7, w: 0.13 });
  }
}

/** Ties: from a head to the next piece of the same note, or to the end of the line. */
function drawTies(p: Part, seq: Chord[], sys: System, units: number): void {
  const barOf = (n: Note) => Math.floor(Math.round(n.e.onset * 12) / units);
  const two = new Set(seq.filter(c => c.voice === 2).map(c => barOf(c.notes[0])));
  for (const b of [...two]) if (!seq.some(c => c.voice === 1 && barOf(c.notes[0]) === b)) two.delete(b);
  const put = (x0: number, x1: number, y: number, up: boolean, ev: number[]) => {
    const h = Math.min(1.2, Math.max(0.45, 0.28 * Math.sqrt(Math.max(0.5, x1 - x0)))) * (up ? -1 : 1);
    p.marks.push({ t: 'tie', x0, x1, y, h, ev });
    p.sky.add(x0, x1, Math.min(y, y + h), Math.max(y, y + h));
  };
  /** Away from the stem; in a chord the upper half bends up and the lower half down. */
  const bendsUp = (c: Chord, n: Note): boolean => {
    if (two.has(barOf(n))) return c.voice === 1;
    if (c.notes.length === 1) return !c.up;
    const i = c.notes.indexOf(n) * 2 + 1;
    return i > c.notes.length || (i === c.notes.length && !c.up);
  };
  const after = (c: Chord, n: Note) => c.x + n.dx + GLYPHS[headGlyph(c.type)].w + (c.dots ? 0.35 + 0.6 * c.dots : 0.12);
  const open = new Map<string, { c: Chord; n: Note }>();
  for (const c of seq) for (const n of c.notes) {
    const key = `${n.e.noteIx}`, from = open.get(key);
    if (n.e.tieStop) {
      const up = bendsUp(from?.c ?? c, from?.n ?? n), outer = n === c.notes[up ? c.notes.length - 1 : 0];
      const w = GLYPHS[headGlyph(c.type)].w, x1 = c.x + n.dx + (outer ? w * 0.28 : -0.12), y = n.y + (outer ? 0.62 : 0.3) * (up ? -1 : 1);
      if (from) put(outer && !from.c.dots ? after(from.c, from.n) - 0.12 - w * 0.28 : after(from.c, from.n), x1, y, up, [from.n.ev, n.ev]);
      else if (barOf(n) === sys.measures[0].index) put(Math.min(sys.x0 - 0.3, x1 - 1), x1, y, up, [n.ev]);
    }
    open.delete(key);
    if (n.e.tieStart) open.set(key, { c, n });
  }
  for (const { c, n } of open.values()) {
    // the note goes on on the next line
    const up = bendsUp(c, n), x0 = after(c, n);
    put(x0, Math.max(x0 + 1, sys.x1 - 0.2), n.y + (up ? -0.5 : 0.5), up, [n.ev]);
  }
}

/** The tab staff: fret numbers on the strings, and with `rhythm` their stems under it. */
export function drawTab(p: Part, line: Bar[], colX: ReadonlyMap<Chord, number>, sys: System, tab: { strings: number; at: ReadonlyMap<number, { string: number; fret: number }> }, rhythm: boolean): void {
  const { marks, sky } = p, gap = p.box.gap, foot = (tab.strings - 1) * gap;
  sky.add(sys.left, sys.x1, -0.9, foot + 0.9);
  const mid = (c: Chord) => colX.get(c)! + HEAD_W / 2;
  line.forEach((bar, bi) => {
    const m = sys.measures[bi];
    const two = [1, 2].every(v => bar.chords.some(c => c.voice === v && !c.rest));
    const dirOf = (c: Chord) => two && c.voice === 1 ? -1 : 1;
    const baseOf = (dir: number) => dir > 0 ? foot + 1.1 : -1.1;
    for (const c of bar.chords) {
      const x = colX.get(c)!, ev = c.notes.map(n => n.ev);
      if (c.rest) {
        if (!rhythm) continue;
        const g = c.whole ? 'restWhole' : RESTS[c.type] ?? 'restQuarter', y = foot / 2 + (two ? dirOf(c) * 2.2 : 0);
        marks.push({ t: 'glyph', g, x: c.whole ? (m.x0 + m.x1) / 2 - 0.56 : x, y: c.whole ? foot / 2 - 0.75 : y });
        for (let i = 0; i < c.dots; i++) marks.push({ t: 'glyph', g: 'dot', x: x + GLYPHS[g].w + 0.25 + i * 0.6, y: y - 0.5 });
        continue;
      }
      for (const n of c.notes) {
        const at = tab.at.get(n.ev), held = n.e.tieStop;
        if (!at) {
          if (!held) marks.push({ t: 'text', s: '×', x: mid(c), y: foot + 1.4, size: 1.6, bad: true, ev: [n.ev] });
          continue;
        }
        // a held note is not struck again: in brackets where a new bar starts, silent inside one
        const y = at.string * gap, s = String(at.fret);
        if (!held || c.at === 0) marks.push({ t: 'text', s: held ? `(${s})` : s, x: mid(c), y, size: held ? TAB_TEXT * 0.85 : TAB_TEXT, over: true, dim: held, ev: [n.ev] });
        p.heads.push({ ev: n.ev, e: n.e, on: p.box, x: mid(c), y, w: 0.6 + s.length * 0.8, box: gap / 2, string: at.string });
      }
      if (!rhythm || !stemmed(c.type)) continue;
      // the stems carry the rhythm only: under the staff, or over it for the upper of two voices
      const dir = dirOf(c), y0 = baseOf(dir), y1 = y0 + dir * TAB_STEM;
      marks.push({ t: 'line', x0: mid(c), x1: mid(c), y0, y1: c.type === 'half' ? y0 + dir * TAB_STEM / 2 : y1, w: STEM, ev });
      if (c.flags && !c.beam) marks.push({ t: 'glyph', g: (dir < 0 ? FLAG_UP : FLAG_DOWN)[c.flags - 1], x: mid(c) - STEM / 2, y: y1, ev });
      for (let i = 0; i < c.dots; i++) marks.push({ t: 'glyph', g: 'dot', x: mid(c) + 0.35 + i * 0.6, y: y1 - dir * (c.beam ? 1.2 : 0.3), ev });
      sky.add(mid(c) - 1, mid(c) + 1.3, Math.min(y0, y1), Math.max(y0, y1));
    }
    if (!rhythm) return;
    for (const b of bar.beams) {
      const dir = dirOf(b.chords[0]), y1 = baseOf(dir) + dir * TAB_STEM;
      beamLevels(b.chords, mid, (l, a, z, ev) => {
        const y = y1 - dir * (l - 1) * BEAM_STEP - (dir > 0 ? BEAM : 0);
        marks.push({ t: 'beam', x0: a, x1: z, y0: y, y1: y, h: BEAM, ev });
      });
    }
    for (const t of bar.tuplets) {
      const dir = dirOf(t.chords[0]);
      for (const c of t.chords) c.x = colX.get(c)!;
      drawTuplet(marks, sky, t, { y: baseOf(dir) + dir * TAB_STEM, dir });
    }
  });
}
