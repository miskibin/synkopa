// Melody harmonization (issue #570): mirrors `crates/engine/src/harmonize.rs` for the
// browser mock, which has no engine to ask. Same segmentation, vocabulary, transition
// table and Viterbi pass, so both agree chord for chord — `harmonize.test.ts` is their
// contract, against the engine-generated `__fixtures__/harmonize.json`.
import type { HarmonyAlternative, HarmonyPlan, HarmonyPlanChord, HarmonyPlanNote, HarmonyStyle } from '../api/types';
import { TOTAL_BEATS } from '../api/types';
import { estimateKey } from './projectKey';
import { FLATS, keyUsesFlats, SHARPS, voiceTones } from './chords';

export type HarmonyKeyChoice = { kind: 'project' } | { kind: 'infer' } | { kind: 'pick'; root: number; minor: boolean };

/** One melody note, pattern-local beats. */
export interface MelodyNote {
  start: number;
  len: number;
  key: number;
  vel: number;
}

export const MAX_SLOTS = 512;
export const ALTERNATIVES = 3;
export const MAJOR_OFFSETS = [0, 2, 4, 5, 7, 9, 11];
export const MINOR_OFFSETS = [0, 2, 3, 5, 7, 8, 10];

const TRIAD_MAJ = [0, 4, 7], TRIAD_MIN = [0, 3, 7], TRIAD_DIM = [0, 3, 6], TRIAD_AUG = [0, 4, 8];
const TONES_SUS4 = [0, 5, 7];
const SEVENTH_MAJ = [0, 4, 7, 11], SEVENTH_DOM = [0, 4, 7, 10], SEVENTH_MIN = [0, 3, 7, 10], SEVENTH_M7B5 = [0, 3, 6, 10];

type Func = 0 | 1 | 2 | 3; // T, S, D, X
const T = 0 as Func, S = 1 as Func, D = 2 as Func, X = 3 as Func;

// cost of moving from one function to the next, rows = from; hand-written functional harmony
const TRANSITION: number[][] = [
  //    T     S     D     X
  [0.15, 0.10, 0.10, 0.25], // T
  [0.15, 0.20, 0.05, 0.25], // S
  [0.00, 0.90, 0.30, 0.60], // D
  [0.20, 0.15, 0.20, 0.40], // X
];

const SAME_CHORD = 0.0, RETROGRADE = 0.90, DOMINANT_HIT = 0.0, DOMINANT_MISS = 1.40;
const FIT_WEIGHT = 1.4, EMPTY_FIT = 0.35, CHROMATIC_PENALTY = 0.25, ROOT_BONUS = 0.15, THIRD_BONUS = 0.06;
const ROMAN = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII'];

interface Cand {
  root: number;
  tones: number[];
  suffix: string;
  func: Func;
  target: number | null;
  roman: string;
}

/** The triad a diatonic stack on degree `deg` spells: [suffix, is-minor-third]. */
function triadQuality(offs: number[], deg: number): [string, boolean] {
  const pick = (i: number) => offs[i % offs.length] + 12 * Math.floor(i / offs.length);
  const third = pick(deg + 2) - pick(deg), fifth = pick(deg + 4) - pick(deg);
  if (third === 4 && fifth === 7) return ['', false];
  if (third === 3 && fifth === 7) return ['m', true];
  if (third === 3 && fifth === 6) return ['dim', true];
  if (third === 4 && fifth === 8) return ['aug', false]; // harmonic minor's III+ stays diatonic
  return ['', false];
}

/** The seventh a diatonic stack spells, null when it is none of the four shapes. */
function seventhQuality(offs: number[], deg: number): [string, number[]] | null {
  const pick = (i: number) => offs[i % offs.length] + 12 * Math.floor(i / offs.length);
  const root = pick(deg);
  const iv = [pick(deg + 2) - root, pick(deg + 4) - root, pick(deg + 6) - root];
  const eq = (a: number[], b: number[]) => a.length === b.length && a.every((x, i) => x === b[i]);
  if (eq(iv, [4, 7, 11])) return ['maj7', SEVENTH_MAJ];
  if (eq(iv, [4, 7, 10])) return ['7', SEVENTH_DOM];
  if (eq(iv, [3, 7, 10])) return ['m7', SEVENTH_MIN];
  if (eq(iv, [3, 6, 10])) return ['m7♭5', SEVENTH_M7B5];
  return null;
}

/** Roman numeral of a diatonic chord on degree `deg` (`Imaj7`, `ii7`, `V7`, `iiø7`). */
function romanDeg(offs: number[], deg: number, seventh: string | null): string {
  const [q, lower] = triadQuality(offs, deg);
  let base = lower || q === 'm' || q === 'dim' ? ROMAN[deg].toLowerCase() : ROMAN[deg];
  if (q === 'dim' && !seventh) base += '°';
  else if (q === 'aug' && !seventh) base += '+';
  const tail = !seventh ? '' : seventh === 'maj7' ? 'maj7' : seventh === 'm7♭5' ? 'ø7' : '7';
  return base + tail;
}

function vocabulary(key: number, minor: boolean, offs: number[], style: HarmonyStyle): Cand[] {
  const stackRoot = (deg: number) => (key + offs[deg % 7]) % 12;
  const funcs: Func[] = [T, S, T, S, D, T, D];
  const above = (root: number, rel: number[]) => rel.map(i => (root + i) % 12);
  const out: Cand[] = [];
  // diatonic triads
  for (let deg = 0; deg < 7; deg++) {
    const [suffix] = triadQuality(offs, deg);
    const rel = suffix === 'm' ? TRIAD_MIN : suffix === 'dim' ? TRIAD_DIM : suffix === 'aug' ? TRIAD_AUG : TRIAD_MAJ;
    const root = stackRoot(deg);
    out.push({ tones: above(root, rel), root, suffix, func: funcs[deg], target: null, roman: romanDeg(offs, deg, null) });
  }
  const push = (root: number, rel: number[], suffix: string, func: Func, target: number | null, roman: string) =>
    out.push({ tones: above(root, rel), root: ((root % 12) + 12) % 12, suffix, func, target: target == null ? null : ((target % 12) + 12) % 12, roman });
  if (style === 'emotional') {
    if (minor) {
      push(key + 7, TRIAD_MAJ, '', D, null, 'V');
      push(key + 5, TRIAD_MAJ, '', S, null, 'IV');
    } else {
      push(key + 10, TRIAD_MAJ, '', X, null, 'bVII');
      push(key + 5, TRIAD_MIN, 'm', S, null, 'iv');
      push(key + 8, TRIAD_MAJ, '', X, null, 'bVI');
    }
    for (const deg of [0, 3, 5]) {
      // the ninth over the scale's own triad, so minor degrees stay minor — and the
      // numeral reads the same scale, not the key's major/minor (a dorian IV is major)
      const [suffix, lower] = triadQuality(offs, deg);
      if (suffix === 'dim' || suffix === 'aug') continue;
      const rel = suffix === 'm' ? TRIAD_MIN : TRIAD_MAJ;
      const root = stackRoot(deg);
      const tones = [...rel.map(i => (root + i) % 12), (root + 2) % 12];
      out.push({
        tones,
        root: ((root % 12) + 12) % 12,
        suffix: lower ? 'madd9' : 'add9',
        func: funcs[deg],
        target: null,
        roman: `${romanDeg(offs, deg, null)}add9`,
      });
    }
    push(stackRoot(4), TONES_SUS4, 'sus4', D, null, minor ? 'vsus4' : 'Vsus4');
  } else if (style === 'jazz') {
    for (let deg = 0; deg < 7; deg++) {
      const sq = seventhQuality(offs, deg);
      if (sq) push(stackRoot(deg), sq[1], sq[0], funcs[deg], null, romanDeg(offs, deg, sq[0]));
    }
    if (minor) {
      push(key + 7, SEVENTH_DOM, '7', D, key, 'V7');
      push(key + 5, SEVENTH_MAJ, 'maj7', S, null, 'IVmaj7');
      push(key + 10, SEVENTH_DOM, '7', X, key + 5, 'bVII7');
    } else {
      push(key + 2, SEVENTH_DOM, '7', X, key + 7, 'V/V');
      push(key + 9, SEVENTH_DOM, '7', X, key + 2, 'V/ii');
      push(key + 10, SEVENTH_DOM, '7', X, key + 5, 'bVII7');
      push(key + 1, SEVENTH_DOM, '7', X, key, 'bII7');
    }
  }
  return out;
}

/** Metric weight by where a note starts in the bar: the downbeat carries a chord choice. */
function metricWeight(start: number, barBeats: number): number {
  const pos = ((start % Math.max(1, barBeats)) + Math.max(1, barBeats)) % Math.max(1, barBeats);
  if (pos < 1e-6) return 1.0;
  if (((pos % 1) + 1) % 1 < 1e-6) return 0.7;
  return 0.45;
}

/** Weighted share of chord tones, minus chromatic clash, plus a root-note bonus. */
function fit(notes: [number, number][], tones: number[], scalePcs: number[], root: number): number {
  const total = notes.reduce((s, [w]) => s + w, 0);
  if (total <= 0) return EMPTY_FIT;
  let hit = 0, chromatic = 0;
  for (const [w, k] of notes) {
    const pc = ((k % 12) + 12) % 12;
    if (tones.includes(pc)) hit += w;
    else if (!scalePcs.includes(pc)) chromatic += w;
  }
  let score = hit / total - CHROMATIC_PENALTY * (chromatic / total);
  // the engine's max_by keeps the LAST maximum on ties
  let best: [number, number] | null = null;
  for (const n of notes) if (!best || n[0] >= best[0]) best = n;
  // the melody's strongest note defining the chord's root or third leans the choice
  if (best) {
    const pc = ((best[1] % 12) + 12) % 12;
    if (pc === ((root % 12) + 12) % 12) score += ROOT_BONUS;
    else if (tones.length > 1 && pc === ((tones[1] % 12) + 12) % 12) score += THIRD_BONUS;
  }
  return Math.min(1.1, Math.max(-0.2, score));
}

function transition(prev: Cand, cur: Cand): number {
  if (prev.root === cur.root && prev.suffix === cur.suffix) return SAME_CHORD;
  let cost: number;
  if (prev.target != null) cost = cur.root === ((prev.target % 12) + 12) % 12 ? DOMINANT_HIT : DOMINANT_MISS;
  else cost = TRANSITION[prev.func][cur.func];
  if (cur.target != null && ((cur.target % 12) + 12) % 12 === prev.root) cost += RETROGRADE;
  else if (prev.root === cur.root) cost += 0.1;
  return cost;
}

function positionCost(first: boolean, last: boolean, func: Func): number {
  let cost = 0;
  if (first) cost += func === T ? -0.35 : func === D ? 0.50 : func === X ? 0.30 : 0.0;
  if (last) cost += func === T ? -0.50 : func === D ? 0.90 : func === X ? 0.60 : 0.10;
  return cost;
}

/** The key of a melody, from its duration- and velocity-weighted pitch profile. */
export function inferKey(melody: MelodyNote[]): { root: number; minor: boolean } | null {
  const chroma = new Array(12).fill(0);
  for (const n of melody) chroma[((n.key % 12) + 12) % 12] += n.vel * n.len;
  const est = estimateKey(chroma);
  return est ? { root: est.root, minor: est.minor } : null;
}

function realize(path: number[], cands: Cand[], t0: number, slotLen: number, melody: MelodyNote[], flats: boolean): HarmonyAlternative {
  const names = flats ? FLATS : SHARPS;
  const chords: HarmonyPlanChord[] = [];
  const notes: HarmonyPlanNote[] = [];
  let prev: number[] | null = null;
  for (const [s, ci] of path.entries()) {
    const c = cands[ci];
    const start = t0 + s * slotLen;
    // the planner rounds the span up to whole slots: the last one clips at the arrangement
    const end = Math.min(start + slotLen, TOTAL_BEATS);
    const len = end - start;
    chords.push({ start, len, name: names[((c.root % 12) + 12) % 12] + c.suffix, roman: c.roman });
    const voiced = voiceTones(c.tones, prev);
    const sounding = melody.filter(n => n.start <= start + 1e-9 && start < n.start + n.len - 1e-9).map(n => n.key);
    voiced.forEach((k, i) => {
      let key = k;
      if (sounding.includes(key) && i > 0 && key >= 48) key -= 12;
      if (sounding.includes(key)) return;
      notes.push({ key, step: start * 4, len: len * 4, v: 0.8 });
    });
    prev = voiced.slice(1);
  }
  const joined = chords.map(c => c.roman).join('–');
  const roman = chords.length > 8 ? `${chords.slice(0, 8).map(c => c.roman).join('–')}–…` : joined;
  return { roman, chords, notes };
}

/** Chords under the melody. `key` is the resolved tonic (infer with `inferKey`); `offsets`
 *  says which chords are diatonic. Slots are `barBeats / density` long. */
export function plan(melody: MelodyNote[], key: { root: number; minor: boolean }, offsets: number[], style: HarmonyStyle, density: number, barBeats: number): HarmonyPlan | null {
  const first = Math.min(...melody.map(n => n.start));
  const last = Math.min(Math.max(...melody.map(n => n.start + n.len)), TOTAL_BEATS);
  if (!(last > first + 1e-9)) return null;
  const d = Math.min(2, Math.max(1, Math.round(density) || 1));
  const slotLen = barBeats / d;
  const t0 = Math.floor(first / slotLen) * slotLen;
  const slotCount = Math.min(MAX_SLOTS, Math.max(1, Math.ceil((last - t0) / slotLen)));
  const spanEnd = t0 + slotCount * slotLen;

  const slotNotes: [number, number][][] = Array.from({ length: slotCount }, () => []);
  for (const n of melody) {
    const a = Math.max(n.start, t0), b = Math.min(n.start + n.len, spanEnd);
    if (b <= a) continue;
    const w0 = metricWeight(n.start, barBeats) * n.vel;
    const s0 = Math.min(Math.floor((a - t0) / slotLen), slotCount - 1);
    const s1 = Math.min(Math.max(Math.ceil((b - t0) / slotLen), s0 + 1), slotCount);
    for (let s = s0; s < s1; s++) {
      const sa = t0 + s * slotLen;
      const overlap = Math.max(0, Math.min(b, sa + slotLen) - Math.max(a, sa));
      if (overlap > 1e-9) slotNotes[s].push([w0 * overlap, n.key]);
    }
  }

  const cands = vocabulary(key.root, key.minor, offsets, style);
  const scalePcs = offsets.map(o => (key.root + o) % 12);
  const fits = slotNotes.map(notes => cands.map(c => fit(notes, c.tones, scalePcs, c.root)));

  // list Viterbi: the K best partial paths per (slot, candidate)
  const K = 6;
  interface Entry {
    cost: number;
    prev: [number, number] | null;
  }
  const dp: Entry[][][] = [];
  for (let s = 0; s < slotCount; s++) {
    const row: Entry[][] = [];
    for (const [ci, c] of cands.entries()) {
      let entries: Entry[];
      if (s === 0) {
        entries = [{ cost: FIT_WEIGHT * (1 - fits[0][ci]) + positionCost(true, slotCount === 1, c.func), prev: null }];
      } else {
        const list: Entry[] = [];
        for (const [pi, p] of cands.entries()) {
          const step = FIT_WEIGHT * (1 - fits[s][ci]) + transition(p, c) + positionCost(false, s === slotCount - 1, c.func);
          for (const [k, e] of dp[s - 1][pi].entries()) list.push({ cost: e.cost + step, prev: [pi, k] });
        }
        list.sort((a, b) => a.cost - b.cost);
        entries = list.slice(0, K);
      }
      row.push(entries);
    }
    dp.push(row);
  }

  // the best distinct progressions
  const ends: [number, number, number][] = [];
  for (const [ci, list] of dp[slotCount - 1].entries()) for (const [k, e] of list.entries()) ends.push([e.cost, ci, k]);
  ends.sort((a, b) => a[0] - b[0]);

  const flats = keyUsesFlats(key.root, key.minor);
  const alternatives: HarmonyAlternative[] = [];
  const seen = new Set<string>();
  for (const [, ci, k] of ends) {
    if (alternatives.length >= ALTERNATIVES) break;
    const path: number[] = [];
    let cur: [number, number] = [ci, k];
    let ok = true;
    for (let s = slotCount - 1; s >= 0; s--) {
      path.push(cur[0]);
      const e = dp[s][cur[0]][cur[1]];
      if (!e) { ok = false; break; }
      cur = e.prev ?? [-1, -1];
      if (cur[0] < 0) break;
    }
    path.reverse();
    if (!ok || path.length !== slotCount) continue;
    const signature = path.map(i => `${cands[i].root}:${cands[i].suffix}`).join('|');
    if (seen.has(signature)) continue;
    seen.add(signature);
    alternatives.push(realize(path, cands, t0, slotLen, melody, flats));
  }
  if (!alternatives.length) return null;
  return { root: key.root, minor: key.minor, inferred: false, alternatives };
}
