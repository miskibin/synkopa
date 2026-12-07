// The chord loops of a clip, for the in-browser mock: a port of crates/engine/src/chord_loops.rs (keep the two
// in step). The engine answers `loops` with `chords_analyze`; the dialog only reads them.
import type { ChordLoop, ChordQuality, ChordSegment, Section, SectionLabel } from '../api/types';
import { chordName, simpleQuality } from './chords';

/** Assign a name when one section label covers at least 60% of the loop. */
export function nameChordLoops(loops: ChordLoop[], sections: readonly Section[]): void {
  const counts = new Map<SectionLabel, number>();
  for (const loop of loops) {
    const duration = loop.spans.reduce((sum, [a, b]) => sum + b - a, 0);
    const coverage = new Map<SectionLabel, number>();
    for (const { start, end, label } of sections) {
      const covered = loop.spans.reduce((sum, [a, b]) => sum + Math.max(0, Math.min(b, end) - Math.max(a, start)), 0);
      coverage.set(label, (coverage.get(label) ?? 0) + covered);
    }
    const winners = [...coverage].filter(([, span]) => duration > 0 && span >= 0.6 * duration);
    const label = winners.length === 1 ? winners[0][0] : undefined;
    if (label === undefined) {
      delete loop.name;
      continue;
    }
    const count = (counts.get(label) ?? 0) + 1;
    counts.set(label, count);
    const title = label[0].toUpperCase() + label.slice(1);
    loop.name = count === 1 ? title : title + ' ' + count;
  }
}

const QUALITIES: ChordQuality[] = ['maj', 'min', '7', 'maj7', 'm7', 'sus2', 'sus4', 'dim'];
const NO_CHORD = 12 * QUALITIES.length;
const PERIODS = [1, 2, 3, 4, 6, 8];
const CELLS_PER_BEAT = 2;
const BAR_MATCH = 0.75;
const LONGER_MARGIN = 0.05;
const SAME_LOOP = 0.75;
const OFF_BAR = 0.75;
const MAX_LOOPS = 4;

interface Bar { start: number; len: number; cells: number[]; edges: [number, number] }
interface Cand { period: number; from: number; to: number; phase: number; cells: number[][]; support: number[][]; agreement: number }

const cls = (root: number, q: ChordQuality) => (((root % 12) + 12) % 12) * QUALITIES.length + QUALITIES.indexOf(q);
const repeats = (c: Cand) => Math.floor((c.to - c.phase) / c.period);
/** A class as major or minor (C7 is C, Am7 is Am). */
const family = (k: number) => (k === NO_CHORD ? k : Math.floor(k / QUALITIES.length) * QUALITIES.length + QUALITIES.indexOf(simpleQuality(QUALITIES[k % QUALITIES.length])));
const distinct = (c: Cand) => new Set(c.cells.flat().map(family).filter(x => x !== NO_CHORD)).size;
const overlap = (a: Cand, b: Cand) => Math.max(0, Math.min(a.to, b.to) - Math.max(a.from, b.from));

/** The engine's `fit_bars`: equal bars moved onto the chord changes, one bar apart give or take half a beat. */
export function fitBars(segs: readonly ChordSegment[], bars: readonly [number, number][]): [number, number][] {
  if (!bars.length) return [...bars];
  const [from, len] = bars[0], [last, lastLen] = bars[bars.length - 1];
  if (bars.some(b => Math.abs(b[1] - len) > 1e-6)) return [...bars];
  const step = 1 / CELLS_PER_BEAT, nominal = Math.round(len * CELLS_PER_BEAT);
  const count = Math.floor((last + lastLen - from) / step) + 1;
  if (nominal < 2 || count < 2 * nominal) return [...bars];
  // the first chord starts and the last one ends on a bar line
  const changes: number[] = [...segs.slice(0, 1).map(x => x.start), ...segs.slice(-1).map(x => x.end)];
  for (let i = 1; i < segs.length; i++) {
    const a = segs[i - 1], b = segs[i];
    if (cls(a.root, a.quality) !== cls(b.root, b.quality) || b.start - a.end > step) changes.push(b.start);
  }
  const pull = Array.from({ length: count }, (_, k) => changes.reduce((m, c) => Math.max(m, 1 - Math.abs(c - (from + k * step)) / step), 0));
  const best = new Array<number>(count).fill(-Infinity), prev = new Array<number>(count).fill(-1);
  for (let k = 0; k < count; k++) {
    if (k < nominal) best[k] = pull[k];
    for (const l of [nominal - 1, nominal, nominal + 1]) {
      if (k < l || !Number.isFinite(best[k - l])) continue;
      const v = best[k - l] + pull[k] - (l === nominal ? 0 : OFF_BAR);
      if (v > best[k]) { best[k] = v; prev[k] = k - l; }
    }
  }
  let k = -1;
  for (let j = Math.max(0, count - nominal - 1); j < count; j++) if (Number.isFinite(best[j]) && (k < 0 || best[j] >= best[k])) k = j; // ties: the last, like Rust's max_by
  if (k < 0) return [...bars];
  const lines = [k];
  while (prev[k] >= 0) { k = prev[k]; lines.push(k); }
  lines.reverse();
  return lines.slice(1).map((l, i) => [from + lines[i] * step, (l - lines[i]) * step]);
}

function sampleBar(segs: readonly ChordSegment[], start: number, len: number, beats: number): Bar {
  const n = Math.max(1, beats * CELLS_PER_BEAT), w = len / n;
  const cells = Array.from({ length: n }, (_, i) => {
    const mid = start + (i + 0.5) * w;
    const s = segs.find(x => x.start <= mid && mid < x.end);
    return s ? cls(s.root, s.quality) : NO_CHORD;
  });
  return { start, len, cells, edges: [NO_CHORD, NO_CHORD] };
}

/** The engine's `cell_same`: cell `i` is the same chord, a change one cell early or late allowed. */
function cellSame(a0: (j: number) => number, b0: (j: number) => number, i: number): boolean {
  const a = (j: number) => family(a0(j)), b = (j: number) => family(b0(j));
  const near = (x: typeof a, y: typeof a) => x(i) === y(i) || x(i) === y(i - 1) || x(i) === y(i + 1);
  return a(i) === b(i) || (near(a, b) && near(b, a) && a(i) !== NO_CHORD && b(i) !== NO_CHORD);
}
const barCell = (bar: Bar) => (j: number) => (j < 0 ? bar.edges[0] : j >= bar.cells.length ? bar.edges[1] : bar.cells[j]);

function barMatch(a: Bar, b: Bar): number {
  if (a.cells.length !== b.cells.length) return 0;
  let heard = 0, same = 0;
  a.cells.forEach((x, i) => { const y = b.cells[i]; if (x === NO_CHORD && y === NO_CHORD) return; heard++; if (cellSame(barCell(a), barCell(b), i)) same++; });
  return heard ? same / heard : 0;
}

const consensus = (g: Bar[], p: number, from: number, to: number, phase: number) => vote(g, p, [[from, to, phase, 0]]);

/** The engine's `vote`: bar `b` of stretch `[from, to, phase, rot]` is place `(b - phase - rot) mod p` of the loop. */
function vote(g: Bar[], p: number, stretches: [number, number, number, number][]): Cand | null {
  const [from, to, phase] = stretches[0];
  const cells: number[][] = [], support: number[][] = [];
  let agree = 0, heard = 0;
  for (let o = 0; o < p; o++) {
    const all: Bar[] = [];
    for (const [f, t, ph, rot] of stretches) for (let b = f; b < t; b++) if ((b + 2 * p - (ph % p) - rot) % p === o) all.push(g[b]);
    // a bar read on a missed or extra downbeat sits out the vote, unless most bars here are like it
    const count = g[phase + o].cells.length;
    const at = all.filter(b => b.cells.length === count);
    if (2 * at.length <= all.length) return null;
    const row: number[] = [], sup: number[] = [];
    for (let i = 0; i < count; i++) {
      // the bars vote for a major or minor chord, then for its most heard spelling (Gm or Gm7)
      const tally = (key: (k: number) => number, only?: number) => {
        const votes: [number, number][] = [];
        for (const b of at) {
          const c = b.cells[i];
          if (only !== undefined && family(c) !== only) continue;
          const v = votes.find(x => x[0] === key(c)); if (v) v[1]++; else votes.push([key(c), 1]);
        }
        return votes;
      };
      const votes = tally(family);
      const best = votes.reduce<[number, number]>((m, v) => (v[1] > m[1] || (v[1] === m[1] && m[0] === NO_CHORD) ? v : m), [NO_CHORD, 0]);
      const spelled = tally(k => k, best[0]).reduce<[number, number]>((m, v) => (v[1] > m[1] ? v : m), [best[0], 0])[0];
      row.push(spelled); sup.push(best[1] / Math.max(1, at.length));
      const silent = votes.find(v => v[0] === NO_CHORD)?.[1] ?? 0;
      if (best[0] !== NO_CHORD) agree += best[1];
      heard += at.length - silent;
    }
    cells.push(row); support.push(sup);
  }
  return { period: p, from, to, phase, cells, support, agreement: heard ? agree / heard : 0 };
}

function tiles(x: Cand, y: Cand): boolean {
  const shift = (x.phase + y.period - (y.phase % y.period)) % y.period;
  let same = 0, all = 0;
  for (let o = 0; o < x.cells.length; o++) {
    const row = x.cells[o], yr = y.cells[(o + shift) % y.period];
    if (yr.length !== row.length) return false;
    row.forEach((a, i) => { all++; if (a === yr[i]) same++; });
  }
  return all > 0 && same * 10 >= all * 9;
}

/** The engine's `same_loop`: the rotation `r` with `a[o]` ≈ `b[(o + r) % p]` (SAME_LOOP of the cells, a change half a
 *  beat off allowed), the best one, or -1 when they are different loops. */
function sameLoop(a: number[][], b: number[][]): number {
  const p = a.length;
  const at = (l: number[][], o: number, j: number) => {
    const row = l[o % p];
    return j < 0 ? (l[(o + p - 1) % p].at(-1) ?? NO_CHORD) : j >= row.length ? (l[(o + 1) % p][0] ?? NO_CHORD) : row[j];
  };
  let best = -1, bestScore = -1;
  for (let r = 0; r < p; r++) {
    let same = 0, all = 0, ok = true;
    for (let o = 0; o < p && ok; o++) {
      const x = a[o], y = b[(o + r) % p];
      if (x.length !== y.length) { ok = false; break; }
      for (let i = 0; i < x.length; i++) { all++; if (cellSame(j => at(a, o, j), j => at(b, o + r, j), i)) same++; }
    }
    const score = ok && all > 0 ? same / all : -1;
    if (score >= SAME_LOOP && score > bestScore) { best = r; bestScore = score; }
  }
  return best;
}

/** The engine's `start_on_tonic`: the loop turned to start on its first bar that starts with the key's root. */
function startOnTonic(c: Cand, tonic: number | null | undefined): number {
  if (tonic == null) return 0;
  const opens = (row: number[]) => row.length > 0 && row[0] !== NO_CHORD && Math.floor(row[0] / QUALITIES.length) === tonic;
  if ((c.cells.length && opens(c.cells[0])) || repeats(c) < 2) return 0;
  const k = c.cells.findIndex(opens);
  if (k > 0 && c.phase + k + c.period <= c.to) {
    c.cells = [...c.cells.slice(k), ...c.cells.slice(0, k)];
    c.support = [...c.support.slice(k), ...c.support.slice(0, k)];
    c.phase += k;
    return k;
  }
  return 0;
}

/** The engine's `settle_bar_lines`: a one-cell chord at a bar line that is the neighbour bar's chord played early or
 *  late goes back to the chord it cut short. */
function settleBarLines(cells: number[][]): void {
  const p = cells.length;
  for (let o = 0; o < p; o++) {
    const nextFirst = cells[(o + 1) % p][0], prevLast = cells[(o + p - 1) % p].at(-1);
    const row = cells[o], n = row.length;
    if (n >= 3 && row[n - 1] === nextFirst && row[n - 2] !== row[n - 1] && row[n - 2] !== NO_CHORD) row[n - 1] = row[n - 2];
    if (n >= 3 && row[0] === prevLast && row[1] !== row[0] && row[1] !== NO_CHORD) row[0] = row[1];
  }
}

/** The chord loops in `segments` on the whole bars `bars` (`[start, len]`, consecutive; the first is song bar
 *  `firstBar`, 0-based); `cut` = the clip starts
 *  inside its audio (a loop from the clip's start then starts on the song's bar grid). Longest-playing first. */
export function findChordLoops(segments: readonly ChordSegment[], bars: readonly [number, number][], firstBar: number, cut: boolean, flats: boolean, tonic?: number | null): ChordLoop[] {
  const lens = bars.map(b => Math.round(b[1])).sort((a, b) => a - b);
  const usual = lens[Math.floor(lens.length / 2)] ?? 4;
  const g = bars.map(([s, l]) => sampleBar(segments, s, l, Math.abs(l - usual) <= 0.6 ? usual : Math.max(1, Math.round(l))));
  g.forEach((b, i) => { b.edges = [g[i - 1]?.cells.at(-1) ?? NO_CHORD, g[i + 1]?.cells[0] ?? NO_CHORD]; });
  const n = g.length;
  let cands: Cand[] = [];
  for (const p of PERIODS) {
    if (2 * p > n) break;
    const m = (a: number, b: number) => a >= 0 && a < n && b < n && barMatch(g[a], g[b]) >= BAR_MATCH;
    const misheard = Array.from({ length: n }, (_, j) => {
      const fits = (j >= p && m(j - p, j)) || m(j, j + p);
      const around = (j >= p && m(j - p, j + p)) || (j < p && m(j + p, j + 2 * p)) || (j >= 2 * p && j + p >= n && m(j - 2 * p, j - p));
      return !fits && around;
    });
    const lone = (j: number) => misheard[j] && !(j > 0 && misheard[j - 1]) && !(j + 1 < n && misheard[j + 1]);
    const good = Array.from({ length: n - p }, (_, k) => m(k, k + p) || lone(k) || lone(k + p));
    let k = 0;
    while (k < good.length) {
      if (!good[k]) { k++; continue; }
      const from = k;
      while (k < good.length && good[k]) k++;
      const to = k + p;
      if (to - from < 2 * p) continue;
      let phase = from;
      if (from === 0 && cut) for (let o = 0; o < p; o++) if ((firstBar + from + o) % p === 0) { phase = from + o; break; }
      if (to - phase < 2 * p) continue;
      const c = consensus(g, p, from, to, phase);
      if (c && distinct(c) >= 2) cands.push(c);
    }
  }
  cands = cands.filter(x => !cands.some(y => y.period < x.period && x.period % y.period === 0 && overlap(x, y) * 2 >= x.to - x.from
    && (tiles(x, y) || x.agreement < y.agreement + LONGER_MARGIN)));
  const score = (c: Cand) => (c.to - c.from) * c.agreement;
  cands.sort((a, b) => score(b) - score(a) || a.period - b.period || a.from - b.from);
  const chosen: Cand[] = [];
  for (const c of cands) if (chosen.every(y => overlap(c, y) * 2 < c.to - c.from)) chosen.push(c);
  chosen.sort((a, b) => b.agreement - a.agreement || a.from - b.from);
  const groups: [Cand, number][][] = [];
  for (const c of chosen) {
    let found: [number, number] | null = null;
    for (let i = 0; i < groups.length && !found; i++) {
      for (const [m, rm] of groups[i]) {
        if (m.period !== c.period) continue;
        const r = sameLoop(m.cells, c.cells);
        if (r >= 0) { found = [i, (rm + r) % c.period]; break; }
      }
    }
    if (found) groups[found[0]].push([c, found[1]]); else groups.push([[c, 0]]);
  }
  for (const grp of groups) {
    grp.sort((a, b) => a[0].from - b[0].from);
    const p = grp[0][0].period, r0 = grp[0][1];
    for (const m of grp) m[1] = (m[1] + p - r0) % p;
  }
  const out: ChordLoop[] = [];
  for (const grp of groups) {
    const joint = vote(g, grp[0][0].period, grp.map(([c, r]) => [c.from, c.to, c.phase, r]));
    if (!joint) continue;
    // anticipations first: a chord played early can hide the bar that opens on the tonic
    settleBarLines(joint.cells);
    const turn = startOnTonic(joint, tonic), p = joint.period;
    // full repetitions from where the (turned) loop starts in each stretch
    const reps = grp.reduce((s, [c, r]) => s + (turn === 0 ? repeats(c) : Math.floor(Math.max(0, c.to - c.phase - ((turn + r) % p)) / p)), 0);
    out.push(toLoop(g, joint, grp.map(([c]) => [c.from, c.to]), reps, flats));
  }
  const cover = (l: ChordLoop) => l.spans.reduce((s, x) => s + x[1] - x[0], 0);
  out.sort((a, b) => cover(b) - cover(a) || a.start - b.start);
  return out.slice(0, MAX_LOOPS);
}

function toLoop(g: Bar[], c: Cand, spans: [number, number][], repeats: number, flats: boolean): ChordLoop {
  const chords: ChordSegment[] = [];
  let at = 0;
  c.cells.forEach((row, o) => {
    const len = g[c.phase + o].len, w = len / row.length;
    row.forEach((k, i) => {
      const a = at + i * w, b = at + (i + 1) * w, s = c.support[o][i];
      const last = chords[chords.length - 1];
      if (k === NO_CHORD) return;
      if (last && cls(last.root, last.quality) === k && Math.abs(last.end - a) < 1e-9) {
        const la = last.end - last.start, lb = b - a;
        last.confidence = (last.confidence * la + s * lb) / (la + lb); last.end = b;
        return;
      }
      const root = Math.floor(k / QUALITIES.length), quality = QUALITIES[k % QUALITIES.length];
      chords.push({ start: a, end: b, root, quality, name: chordName(root, quality, flats), confidence: s });
    });
    at += len;
  });
  return {
    start: g[c.phase].start, len: at, bars: c.period, chords,
    spans: spans.map(([f, t]) => [g[f].start, g[t - 1].start + g[t - 1].len] as [number, number]), repeats, agreement: c.agreement,
  };
}
