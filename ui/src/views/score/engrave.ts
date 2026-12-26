// The engraver: the engine's notation as systems of music, the way a printed page sets it.
// Notes stand where their rhythm needs them, not on a linear time axis: a column per attack,
// spaced by how long it lasts and never closer than its accidentals, heads and dots allow. Bars
// break into systems as wide as the window; stems, beams, ties, rests and tuplets follow the
// usual rules of engraving (Gould, "Behind Bars"). Pure: notation in, marks out.
import type { NotationClef, NotationEvent, NotationScore, StaffLayout } from '../../api/types';
import { analyse, barWidth, CLEF_ROOM, CLEF_SIZE, columnXs, HEAD_W, type Bar, type Chord, type Timing } from './bar';
import { GLYPHS, type GlyphName } from './glyphs';
import { type Head, type Mark, type Page, type StaffBox, type System } from './model';
import { drawStaff, drawTab, Sky, type Part } from './staff';

export interface EngraveOpts {
  /** Width of the page. */
  width: number;
  layout: StaffLayout;
  /** The five-line staves are drawn. */
  staves: boolean;
  /** The tab staff: strings, and where each event is played (by event index). */
  tab?: { strings: number; at: ReadonlyMap<number, { string: number; fret: number }> };
  /** The staves are written an octave above the sound (guitar, bass guitar, low basses). */
  octaveUp?: boolean;
}
/** One instrument of a full score. */
export interface PartIn { score: NotationScore; layout: StaffLayout; octaveUp?: boolean; /** Its name before the staves. */ name?: string }

export const TAB_GAP = 1.5;
/** Size of the instruments' names. */
export const NAME_SIZE = 1.5;
const STAFF_LINE = 0.11, BAR = 0.16;
/** Height of the strip with the bar numbers, on top of every system: where playback is set. */
export const BAND = 1.9;

const digits = (n: number) => String(n).split('').map(c => ('time' + c) as GlyphName);
const digitsW = (n: number) => digits(n).reduce((w, g) => w + GLYPHS[g].w, 0);
const shift = (m: Mark, dy: number): Mark =>
  m.t === 'line' || m.t === 'beam' ? { ...m, y0: m.y0 + dy, y1: m.y1 + dy } : { ...m, y: m.y + dy };

/** Which bars share a system: the breaks that leave every line about equally full. */
function breakLines(need: number[], room: (first: boolean) => number): [number, number][] {
  const n = need.length, cost = new Array<number>(n + 1).fill(Infinity), prev = new Array<number>(n + 1).fill(0);
  cost[0] = 0;
  for (let i = 0; i < n; i++) {
    let w = 0;
    // The clef, signature and names can use the entire viewport. No two bars
    // fit in that case: a negative fill ratio would consider every remaining
    // bar at every starting point (and tie several into an overflowing line).
    const available = Math.max(1, room(i === 0));
    for (let j = i; j < n; j++) {
      w += need[j];
      const fill = w / available, count = j - i + 1;
      if (fill > 1.12 && j > i) break;
      const loose = fill > 1 ? (fill - 1) * 5 : (1 - fill) * (j === n - 1 ? 0.55 : 1);
      // four bars or two to a line keep phrases in one place down the page
      const c = cost[i] + loose * loose + (count % 4 === 0 ? 0 : count % 2 === 0 ? 0.012 : 0.03);
      if (c < cost[j + 1]) { cost[j + 1] = c; prev[j + 1] = i; }
    }
  }
  const out: [number, number][] = [];
  for (let j = n; j > 0; j = prev[j]) out.push([prev[j], j]);
  return out.reverse();
}

/** The stretch that makes a line `want` wide, at most `cap`. */
function justify(line: Bar[], want: number, cap: number): number {
  if (want <= 0) return 0.55; // no room even at minimum stretch
  const wide = (s: number) => line.reduce((w, b) => w + barWidth(b, s), 0);
  if (wide(cap) <= want) return cap;
  let lo = 0.55, hi = cap;
  for (let k = 0; k < 24; k++) { const mid = (lo + hi) / 2; if (wide(mid) > want) hi = mid; else lo = mid; }
  return lo;
}

/** How much wider than its page the fullest line is (1 = it fits): a bar goes on one line whole. */
export const overflow = (page: Page): number => page.systems.reduce((m, s) => Math.max(m, (s.x1 + 0.6) / page.width), 1);

/** One instrument, or its tab. */
export const engrave = (score: NotationScore, o: EngraveOpts): Page => engraveParts([{ score, layout: o.layout, octaveUp: o.octaveUp }], o);

/** A bar of all the instruments: a column per attack of any of them, as wide as the widest asks. */
function together(own: Bar[], units: number): Bar {
  if (own.length === 1) return own[0];
  const at = [...new Set(own.flatMap(b => b.cols.map(c => c.at)))].sort((a, b) => a - b);
  const col = own.map(b => new Map(b.cols.map(c => [c.at, c])));
  return {
    ...own[0], chords: own.flatMap(b => b.chords), beams: [], tuplets: [], silent: own.every(b => b.silent), tail: Math.max(...own.map(b => b.tail)),
    cols: at.map((a, i) => {
      const here = col.flatMap(m => m.get(a) ?? []);
      return { at: a, left: Math.max(...here.map(c => c.left)), right: Math.max(...here.map(c => c.right)), gap: (at[i + 1] ?? units) - a };
    }),
  };
}

/** Instruments under each other, bar by bar on the same columns. They share key, meter and
 *  measures (`full_score`); their events are numbered through, part after part. `nameW`: room
 *  before the staves for the names. */
export function engraveParts(parts: readonly PartIn[], o: Omit<EngraveOpts, 'layout' | 'octaveUp'> & { nameW?: number }): Page {
  const score = parts[0].score, spu = 1 / 12;
  const whens: Timing[] = [];
  let num = score.timeNum, den = score.timeDen, from = 0;
  for (const m of score.measures) {
    if (m.time) [num, den] = m.time;
    whens.push({ from, units: m.units, num, den, lead: m.time ? Math.max(digitsW(num), digitsW(den)) + 0.6 : 0 });
    from += m.units;
  }
  let base = 0;
  const own = parts.map(({ score: s, layout, octaveUp }) => {
    const octave = octaveUp ? 1 : 0, byBar: { e: NotationEvent; i: number }[][] = score.measures.map(() => []);
    s.events.forEach((e, i) => byBar[e.measure]?.push({ e, i: base + i }));
    base += s.events.length;
    return {
      score: s, octave, staves: !o.staves ? [] : layout === 'grand' ? [1, 2] : layout === 'treble' ? [1] : [2],
      bars: byBar.map((evs, m) => analyse(evs, m, whens[m], s, octave, { ...o, layout })),
    };
  });
  const bars = score.measures.map((_, m) => together(own.map(p => p.bars[m]), whens[m].units)), many = parts.length > 1, grand = own.some(p => p.staves.length > 1);

  // the head of a system: clef, key, and on the first one the meter
  const accs = Math.abs(score.fifths), keyG: GlyphName = score.fifths > 0 ? 'sharp' : 'flat', keyStep = score.fifths > 0 ? 1.02 : 0.92;
  const keyW = o.staves && accs ? accs * keyStep + 0.9 : 0;
  const meterW = Math.max(digitsW(score.timeNum), digitsW(score.timeDen));
  const left = (o.nameW ? o.nameW + 0.6 : 0) + (grand ? 1.4 : 0.6);
  const clefEnd = left + 0.7 + (o.staves ? GLYPHS.gClef.w : GLYPHS.tabClef.w) + 0.7;
  const headOf = (first: boolean) => clefEnd + keyW + (first ? meterW + 0.8 : 0);
  const room = (first: boolean) => o.width - headOf(first) - 0.6;
  const breaks = breakLines(bars.map(b => barWidth(b, 1)), room);

  const systems: System[] = [];
  let y = 0.6, stretch = 1;
  breaks.forEach(([a, b], si) => {
    const line = bars.slice(a, b), first = si === 0, last = si === breaks.length - 1, x0 = headOf(first), want = room(first);
    stretch = justify(line, want, last ? (breaks.length > 1 ? Math.max(1.35, Math.min(stretch * 1.15, 2.2)) : 2) : 3);
    const sys: System = { y, h: 0, left, x0, x1: 0, staves: [], lines: [], marks: [], heads: [], measures: [], time: [] };
    let x = x0;
    const colX = new Map<Chord, number>();
    for (const bar of line) {
      const xs = columnXs(bar, stretch), start = x;
      bar.cols.forEach((c, i) => sys.time.push({ step: (whens[bar.index].from + c.at) * spu, x: start + xs.at[i] + (bar.silent ? 0 : HEAD_W / 2) }));
      const at = new Map(bar.cols.map((c, i) => [c.at, start + xs.at[i]]));
      for (const c of bar.chords) colX.set(c, at.get(c.at)!);
      x += xs.width;
      const { from, units } = whens[bar.index];
      sys.measures.push({ index: bar.index, x0: start, x1: x, from: from * spu, to: (from + units) * spu });
    }
    sys.x1 = x;
    sys.time.push({ step: sys.measures[sys.measures.length - 1].to, x });

    // the staves, each drawn around its own top line, then set as close as they clear
    const drawn: Part[] = [];
    const part = (box: StaffBox): Part => ({ box, marks: [], heads: [] as Head[], sky: new Sky(x) });
    own.forEach((of, k) => {
      const mine = of.bars.slice(a, b);
      for (const staff of of.staves) {
        const clefs: StaffBox['clefs'] = [];
        line.forEach((bar, i) => {
          const clef = of.score.measures[bar.index].clefs[staff - 1];
          if (clef !== clefs[clefs.length - 1]?.clef) clefs.push({ x: i ? sys.measures[i].x0 : 0, clef });
        });
        const p = part({ staff, part: k, clefs, y: 0, lines: 5, gap: 1, octave: of.octave });
        drawStaff(p, mine, colX, sys);
        drawn.push(p);
      }
      if (o.tab) {
        const p = part({ staff: 0, part: k, clefs: [], y: 0, lines: o.tab.strings, gap: TAB_GAP, octave: 0 });
        drawTab(p, mine, colX, sys, o.tab, !o.staves);
        drawn.push(p);
      }
    });
    const footOf = (s: StaffBox) => (s.lines - 1) * s.gap;
    drawn.forEach((p, i) => {
      if (!i) p.box.y = BAND + Math.max(0.6, -p.sky.minTop());
      else {
        const above = drawn[i - 1], foot = footOf(above.box);
        // the staves of one instrument stand closer than two instruments
        p.box.y = above.box.y + foot + Math.max(!p.box.staff ? 3.4 : above.box.part === p.box.part ? 5 : 5.5, above.sky.clear(p.sky, foot) + (above.box.part === p.box.part ? 0.8 : 1.2));
      }
      sys.staves.push(p.box);
      for (const m of p.marks) sys.marks.push(shift(m, p.box.y));
      for (const h of p.heads) sys.heads.push({ ...h, y: h.y + p.box.y });
    });
    const lowest = drawn[drawn.length - 1], top = drawn[0].box.y, foot = lowest.box.y + footOf(lowest.box);
    sys.h = Math.max(foot + 0.6, lowest.box.y + lowest.sky.maxBottom());

    // lines, clefs, signatures
    const meter = (mid: number, half: number, over = score.timeNum, under = score.timeDen, at = clefEnd + keyW, wide = meterW) => {
      for (const [num, dy] of [[over, -half], [under, half]]) {
        let tx = at + (wide - digitsW(num)) / 2;
        for (const g of digits(num)) { sys.marks.push({ t: 'glyph', g, x: tx, y: mid + dy }); tx += GLYPHS[g].w; }
      }
    };
    for (const s of sys.staves) {
      for (let i = 0; i < s.lines; i++) sys.lines.push({ t: 'line', x0: left, x1: x, y0: s.y + i * s.gap, y1: s.y + i * s.gap, w: STAFF_LINE });
      if (!s.staff) {
        const few = s.lines < 6;
        sys.marks.push({ t: 'glyph', g: few ? 'tabClef4' : 'tabClef', x: left + 0.7, y: s.y + footOf(s) / 2 });
        if (first && !o.staves) meter(s.y + footOf(s) / 2, 1.05);
        continue;
      }
      const clef = (c: NotationClef, cx: number, k?: number) =>
        sys.marks.push({ t: 'glyph', g: c === 'treble' ? (s.octave ? 'gClef8vb' : 'gClef') : s.octave ? 'fClef8vb' : 'fClef', x: cx, y: s.y + (c === 'treble' ? 3 : 1), k });
      clef(s.clefs[0].clef, left + 0.7);
      // a change stands small before the barline, also where the next line starts with it
      line.forEach((bar, i) => {
        const ms = own[s.part].score.measures, next = ms[bar.index + 1]?.clefs[s.staff - 1];
        if (own[s.part].bars[bar.index].tail && next !== ms[bar.index].clefs[s.staff - 1]) clef(next, sys.measures[i].x1 - CLEF_ROOM + 0.1, CLEF_SIZE);
      });
      const order = score.fifths > 0 ? [8, 5, 9, 6, 3, 7, 4] : [4, 7, 3, 6, 2, 5, 1], low = s.clefs[0].clef === 'bass' ? 2 : 0;
      for (let i = 0; i < accs; i++) sys.marks.push({ t: 'glyph', g: keyG, x: clefEnd + i * keyStep, y: s.y + 4 - (order[i] - low) / 2 });
      if (first) meter(s.y + 2, 1);
      line.forEach((bar, i) => {
        const { num, den, lead } = whens[bar.index];
        if (lead) meter(s.y + 2, 1, num, den, sys.measures[i].x0 + 0.6, lead - 0.6);
      });
    }

    // barlines through each instrument, one line down the left of them all; bar numbers, braces, names
    const reach = own.map((_, k) => { const st = sys.staves.filter(s => s.part === k), z = st[st.length - 1]; return { y0: st[0].y, y1: z.y + footOf(z), of: st }; });
    const line1 = (px: number, w: number, y0: number, y1: number) => sys.marks.push({ t: 'line', x0: px, x1: px, y0: y0 - STAFF_LINE / 2, y1: y1 + STAFF_LINE / 2, w });
    const post = (px: number, w: number) => { for (const r of reach) line1(px, w, r.y0, r.y1); };
    if (sys.staves.length > 1) line1(left + BAR / 2, BAR, top, foot);
    sys.measures.forEach((m, i) => {
      if (last && i === sys.measures.length - 1) { post(m.x1 - 0.95, BAR); post(m.x1 - 0.25, 0.5); } else post(m.x1 - BAR / 2, BAR);
      sys.marks.push({ t: 'text', s: String(m.index + 1), x: i ? m.x0 : left, y: 1.2, size: 1.25, dim: true, left: true });
    });
    reach.forEach((r, k) => {
      const five = r.of.filter(s => s.staff), name = parts[k].name;
      if (five.length > 1) sys.marks.push({ t: 'glyph', g: 'brace', x: left - 0.75, y: five[1].y + 4, k: (five[1].y + 4 - five[0].y) / 4 });
      if (name) sys.marks.push({ t: 'text', s: name, x: left - (grand ? 1.4 : 0.6), y: (r.y0 + r.y1) / 2, size: NAME_SIZE, name: k });
    });
    systems.push(sys);
    y += sys.h + (many ? 2.4 : 1.2);
  });
  return { systems, h: y, width: o.width, barSteps: (whens[0]?.units ?? 192) * spu, steps: from * spu };
}
