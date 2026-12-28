// Workspace backdrop scenes drawn from the project itself: Song map, Key & notes, Mix stage,
// Signal grid, Schematic and Horizon, plus the two older note/band visuals (Harmonic mesh, Note halo).
//
// Performance contract (the backdrop runs inside the one rAF loop, next to the editors):
// - every scene is split into a STATIC layer (frameLoop `Layer`, re-rendered only when its key
//   changes: project version, size, theme, fonts, options) and a per-frame OVERLAY;
// - overlays read only pre-allocated live state (`SceneLive`) and cached geometry: no arrays,
//   objects, closures or gradient objects are created per frame (gradients and glow sprites are
//   cached per colour and dropped with the theme), and strings are rebuilt only when their value
//   changes;
// - the song index is a sorted typed-array view of the clips, rebuilt when the arrangement
//   changes, so "what plays now" is a binary search plus the few clips that overlap the playhead.
import { channelSoloActive } from '../lib/audibility';
import { lighthouseOverlay, lighthouseStatic } from './lighthouseScene';
import { trainStatic, trainOverlay } from './trainScene';
import type { Id, Pattern, Project } from '../api/types';
import { scaleMask } from '../lib/pitch';
import { exportSeconds } from '../lib/export';
import { loop16Of } from '../lib/pattern';
import { keyShift } from '../lib/projectKey';
import { barAt, beatAtBar, compiledSig } from '../lib/signatures';
import { chordName } from '../lib/transforms';
import { classifyInsertBand } from '../lib/backdropAudio';
import { T, theme } from '../ui/theme';
import { fonts } from '../ui/frameLoop';

export type SceneId = 'songmap' | 'keys' | 'stage' | 'glyphs' | 'schematic' | 'train' | 'lighthouse' | 'horizon' | 'constellation' | 'harmony';

/** Mixer inserts the live arrays cover (the engine's own limit is higher; the rest are not drawn). */
export const MAX_INS = 256;
/** Channels whose drum hits are kept apart (the rest light nothing on Signal grid). */
export const MAX_CH = 512;

/** Live state the backdrop's frame task fills in place (allocated once per mount). */
export interface SceneLive {
  /** Song playhead in beats. */
  beat: number;
  playing: boolean;
  /** 16th steps into the looping pattern, -1 when no pattern loops. */
  patStep: number;
  /** The looping pattern's length in 16ths (0 without one). */
  patLen: number;
  /** The playhead's bar (0-based) and where in it, 0..1, and its beat in that bar (0-based), on the
   *  song's signature map; `sec` its time on the tempo map (`songClock`). */
  bar: number; barFrac: number; barBeat: number; sec: number;
  /** Smoothed peak level per insert INDEX (0 = master), 0..1. */
  lv: Float32Array;
  /** Slow loudness per insert index (the Mix stage's depth), 0..1. */
  loud: Float32Array;
  low: number; mid: number; high: number; master: number; pan: number;
  /** Intensity 0..1 per MIDI note. */
  notes: Float32Array;
  /** Index into `project.channels` of the channel that lit the note, -1 for live input. */
  noteCh: Int32Array;
  /** Intensity per pitch class (derived from `notes`). */
  pc: Float32Array;
  /** Drum (non-pitched) hits sounding now per channel index, 0..1: two drums on one key stay two. */
  hits: Float32Array;
  /** Seconds, for idle drift. */
  time: number;
}

export function newLive(): SceneLive {
  return {
    beat: 0, playing: false, patStep: -1, patLen: 0, bar: 0, barFrac: 0, barBeat: 0, sec: 0,
    lv: new Float32Array(MAX_INS), loud: new Float32Array(MAX_INS),
    low: 0, mid: 0, high: 0, master: 0, pan: 0,
    notes: new Float32Array(128), noteCh: new Int32Array(128).fill(-1), pc: new Float32Array(12), hits: new Float32Array(MAX_CH), time: 0,
  };
}

export interface SceneOpts {
  /** Alpha multiplier, 0.4..1.6. */
  intensity: number;
  /** Clip / insert / channel colours (true) or the theme's accents (false). */
  trackColors: boolean;
  /** Section, bar, key, tempo and labels on the scene. */
  info: boolean;
  /** Calm motion: slower, softer movement (each style remembers its own). */
  calm?: boolean;
}

export interface SceneText {
  bar: (n: number, total: number) => string;
  noKey: string;
  keyName: string;
  empty: string;
  front: string;
  back: string;
}

// ---------------------------------------------------------------- song index

export interface SongIndex {
  /** Song length in beats (end of the last clip, at least one bar). */
  len: number;
  n: number;
  start: Float64Array;
  end: Float64Array;
  /** Track index (row). */
  row: Int32Array;
  /** Insert index the clip's track feeds, -1 when none. */
  ins: Int32Array;
  /** Pattern of a pattern clip, else null; parallel to the arrays. */
  pat: (Pattern | null)[];
  /** Clip offset in beats (where the pattern loop starts reading). */
  offset: Float64Array;
  color: string[];
  /** Longest clip, for the overlap search. */
  maxLen: number;
  tracks: number;
  /** Channel id → index in `project.channels`. */
  chIndex: Map<Id, number>;
  /** Channel index → plays no pitches (a drum, sliced or unknown sample): drawn by row, not pitch. */
  chDrum: Uint8Array;
  /** Channel index → semitones its notes sound away from their key (a pitched sample's root and tuning). */
  chShift: Int16Array;
  /** Channel index → silent (muted, or another channel is soloed). */
  chMuted: Uint8Array;
  /** Beat where each bar starts on the signature map, `bars + 1` of them (the last is the song's end bar line). */
  barStart: Float64Array;
  bars: number;
  /** Seconds at every quarter beat up to `len` on the tempo map, and the tempo after it. */
  secAt: Float64Array;
  endBpm: number;
  /** Channel colours by index. */
  chColor: string[];
  /** Channel names by index (the drum lanes' labels). */
  chName: string[];
  /** Lowest and highest key the pitched notes of the project's patterns sound (-1 without any). */
  pLo: number; pHi: number;
  /** Drum channels with notes, in Channel Rack order (Key & notes' pad lanes), at most MAX_DRUMS. */
  drums: Int32Array;
  /** Channel index → its drum lane, -1 for none. */
  drumLane: Int16Array;
  /** Longest note in beats (how far back a still-sounding note can have started). */
  maxNote: number;
}

/** Drum lanes Key & notes draws beside the keyboard (the rest of a big kit is left out). */
export const MAX_DRUMS = 16;

/** What the song index is built from beyond the arrangement version: insert order and mutes,
 *  track routing, mute and solo, channel mute, solo and pitch, tempo and signature maps. Built
 *  when the project version changes (never per frame); the index is rebuilt when it differs. */
export function songIndexSig(p: Project): string {
  let sig = p.bpm + '|';
  for (const m of p.inserts) sig += m.id + (m.muted ? 'm,' : ',');
  sig += '|';
  for (const t of p.tracks) sig += t.insert + (t.muted ? 'm' : '') + (t.solo ? 's,' : ',');
  sig += '|';
  for (const c of p.channels ?? []) sig += c.id + (c.mute ? 'm' : '') + (c.solo ? 's' : '') + (c.kind === 'sample' ? `:${c.source}/${c.root}/${c.sampler?.semi ?? 0}/${c.slices?.length ?? 0},` : ',');
  sig += '|';
  for (const t of p.tempoPoints ?? []) sig += `${t.beat}:${t.bpm}${t.ramp ? 'r' : ''},`;
  sig += '|';
  for (const t of p.sigPoints ?? []) sig += `${t.beat}:${t.num}/${t.den},`;
  return sig;
}

/** The arrangement as sorted typed arrays: the clips playback hears (automation clips are not
 *  music; muted clips, tracks and inserts and tracks silenced by another's Solo are left out). */
export function buildSongIndex(p: Project): SongIndex {
  const insIdx = new Map<Id, number>();
  p.inserts.forEach((m, i) => insIdx.set(m.id, i));
  const patById = new Map<Id, Pattern>();
  for (const x of p.patterns) patById.set(x.id, x);
  const srcColor = new Map<Id, string>();
  for (const s of p.sources) srcColor.set(s.id, s.color);
  const chans = p.channels ?? [];
  const trackSolo = p.tracks.some(t => t.solo), chanSolo = channelSoloActive(chans, p.tracks);
  const audible = (c: Project['clips'][number]) => {
    const tr = p.tracks[c.track];
    if (!tr || tr.muted || (trackSolo && !tr.solo)) return false;
    const i = insIdx.get(tr.insert) ?? -1;
    return !(i > 0 && p.inserts[i].muted);
  };
  const clips = p.clips.filter(c => c.kind !== 'auto' && !c.muted && c.len > 0 && audible(c)).sort((a, b) => a.start - b.start);
  const n = clips.length;
  const idx: SongIndex = {
    len: 4, n, start: new Float64Array(n), end: new Float64Array(n), row: new Int32Array(n), ins: new Int32Array(n),
    pat: new Array(n), offset: new Float64Array(n), color: new Array(n), maxLen: 0, tracks: p.tracks.length,
    chIndex: new Map(), chDrum: new Uint8Array(chans.length), chShift: new Int16Array(chans.length), chMuted: new Uint8Array(chans.length),
    chColor: chans.map(c => c.color), barStart: new Float64Array(0), bars: 1, secAt: new Float64Array(0), endBpm: p.bpm,
    chName: chans.map(c => c.name), pLo: -1, pHi: -1, drums: new Int32Array(0), drumLane: new Int16Array(chans.length).fill(-1), maxNote: 0.25,
  };
  chans.forEach((c, i) => {
    idx.chIndex.set(c.id, i);
    const d = keyShift(p, c);
    idx.chDrum[i] = d == null ? 1 : 0;
    idx.chShift[i] = d ?? 0;
    idx.chMuted[i] = c.mute || (chanSolo && !c.solo) ? 1 : 0;
  });
  for (let i = 0; i < n; i++) {
    const c = clips[i];
    const tr = p.tracks[c.track];
    idx.start[i] = c.start;
    idx.end[i] = c.start + c.len;
    idx.row[i] = c.track;
    idx.ins[i] = tr ? insIdx.get(tr.insert) ?? -1 : -1;
    const pat = c.kind === 'pat' ? patById.get(c.ref) ?? null : null;
    idx.pat[i] = pat;
    idx.offset[i] = c.offset ?? 0;
    idx.color[i] = pat?.color ?? (c.kind === 'audio' ? srcColor.get(c.ref) : undefined) ?? tr?.color ?? T.blue;
    idx.maxLen = Math.max(idx.maxLen, c.len);
    idx.len = Math.max(idx.len, c.start + c.len);
  }
  songClockOf(p, idx);
  notesOf(p, idx);
  return idx;
}

/** What Key & notes lays out from every pattern (placed or not: a pattern can play on its own):
 *  the pitched notes' key range, the drum channels that play, the longest note. */
function notesOf(p: Project, idx: SongIndex) {
  const hasDrum = new Uint8Array(idx.chDrum.length);
  let lo = 128, hi = -1, longest = 0.25;
  for (const pat of p.patterns) {
    for (const n of pat.notes) {
      if (n.muted || n.v === 0) continue;
      const ch = idx.chIndex.get(n.ch) ?? -1;
      if (ch < 0 || idx.chMuted[ch]) continue;
      longest = Math.max(longest, (n.trig ? 0.5 : Math.max(0.25, n.len)) / 4);
      if (idx.chDrum[ch]) { hasDrum[ch] = 1; continue; }
      const k = (n.p ?? 60) + idx.chShift[ch];
      if (k < 0 || k > 127) continue;
      if (k < lo) lo = k;
      if (k > hi) hi = k;
    }
  }
  if (hi >= 0) { idx.pLo = lo; idx.pHi = hi; }
  const drums: number[] = [];
  for (let c = 0; c < hasDrum.length && drums.length < MAX_DRUMS; c++) if (hasDrum[c]) { idx.drumLane[c] = drums.length; drums.push(c); }
  idx.drums = Int32Array.from(drums);
  idx.maxNote = longest;
}

/** The notes Key & notes draws falling: every note sounding or starting within `win` beats of
 *  the playhead, written into the fixed `FALL` buffers (no allocation); returns how many. Song
 *  mode reads the pattern clips the window overlaps (each pattern looped over its clip from the
 *  clip's offset, cut at its end); with a looping pattern (`pat`, `patBeat` beats into it) the
 *  pattern repeats on its own. Muted notes and channels are left out, looped channels repeat at
 *  their own loop, a pitched sample's notes are placed at the key they sound. */
export function fallNotes(idx: SongIndex, beat: number, win: number, pat: Pattern | undefined, patBeat: number): number {
  let k = 0;
  if (pat && patBeat >= 0) {
    if (pat.len <= 0) return 0;
    const base0 = beat - (patBeat % pat.len);
    const first = Math.floor(-idx.maxNote / pat.len) - 1;
    for (let r = first; base0 + r * pat.len < beat + win && k < FALL_MAX; r++) k = fallPattern(idx, pat, base0 + r * pat.len, -Infinity, Infinity, beat, win, k);
    return k;
  }
  const from = beat - idx.maxNote, to = beat + win;
  // the last clip starting before the window's end, back to the first that can still reach it
  let lo = 0, hi = idx.n;
  while (lo < hi) { const m = (lo + hi) >> 1; if (idx.start[m] < to) lo = m + 1; else hi = m; }
  for (let i = lo - 1; i >= 0 && k < FALL_MAX; i--) {
    if (idx.start[i] < from - idx.maxLen) break;
    if (idx.end[i] <= from) continue;
    const pt = idx.pat[i];
    if (!pt || pt.len <= 0) continue;
    const origin = idx.start[i] - idx.offset[i];
    const rFrom = Math.floor((Math.max(idx.start[i], from) - origin) / pt.len) - 1;
    for (let r = Math.max(Math.floor(idx.offset[i] / pt.len), rFrom); origin + r * pt.len < Math.min(idx.end[i], to) && k < FALL_MAX; r++) {
      k = fallPattern(idx, pt, origin + r * pt.len, idx.start[i], idx.end[i], beat, win, k);
    }
  }
  return k;
}

/** A pattern's notes as Key & notes reads them each frame, resolved once per pattern edit or
 *  index rebuild: start (16ths), every how many 16ths it repeats, length in beats, key (or drum
 *  lane), channel index, velocity; silent notes (muted, past the end, past their channel's loop,
 *  on a muted channel or off the keyboard) are left out. */
interface FallNotes { notes: Pattern['notes']; idx: SongIndex; loops: unknown; len: number; n: number;
  step: Float32Array; every: Float32Array; dur: Float32Array; key: Int16Array; ch: Int32Array; drum: Uint8Array; v: Float32Array }
const fallCache = new WeakMap<Pattern, FallNotes>();
function fallOf(idx: SongIndex, pat: Pattern): FallNotes {
  const c = fallCache.get(pat);
  if (c && c.notes === pat.notes && c.idx === idx && c.loops === pat.channelLoops && c.len === pat.len) return c;
  const len = Math.max(1, pat.len * 4);
  const loops = loopsOf(pat);
  const ns = pat.notes, m = ns.length;
  const f: FallNotes = { notes: ns, idx, loops: pat.channelLoops, len: pat.len, n: 0,
    step: new Float32Array(m), every: new Float32Array(m), dur: new Float32Array(m), key: new Int16Array(m), ch: new Int32Array(m), drum: new Uint8Array(m), v: new Float32Array(m) };
  for (const n of ns) {
    if (n.muted || n.v === 0 || n.step >= len) continue;
    const ch = idx.chIndex.get(n.ch) ?? -1;
    if (ch < 0 || idx.chMuted[ch]) continue;
    const drum = idx.chDrum[ch] === 1;
    const key = drum ? idx.drumLane[ch] : (n.p ?? 60) + idx.chShift[ch];
    if (key < 0 || key > 127) continue;
    const loop = loops ? loops.get(n.ch) ?? 0 : 0;
    if (loop > 0 && n.step >= loop - 1e-4) continue;
    const i = f.n++;
    f.step[i] = n.step; f.every[i] = loop > 0 ? loop : len; f.dur[i] = (n.trig ? 0.5 : Math.max(0.25, n.len)) / 4;
    f.key[i] = key; f.ch[i] = ch; f.drum[i] = drum ? 1 : 0; f.v[i] = Math.min(1, Math.max(0.45, n.v ?? 0.8));
  }
  fallCache.set(pat, f);
  return f;
}

/** One pass of `pat` starting at song beat `base`, inside the clip [`c0`, `c1`). */
function fallPattern(idx: SongIndex, pat: Pattern, base: number, c0: number, c1: number, beat: number, win: number, k: number): number {
  const f = fallOf(idx, pat);
  const len = Math.max(1, pat.len * 4);
  // only notes this pass can still show: started before the window's end, ending after the playhead
  if (base + len / 4 + idx.maxNote <= beat || base >= beat + win) return k;
  for (let i = 0; i < f.n && k < FALL_MAX; i++) {
    for (let pos = f.step[i]; pos < len && k < FALL_MAX; pos += f.every[i]) {
      const at = base + pos / 4;
      if (at < c0 || at >= c1 || at >= beat + win) continue;
      const end = Math.min(at + f.dur[i], c1);
      if (end <= beat) continue;
      FALL.at[k] = at; FALL.end[k] = end; FALL.key[k] = f.key[i]; FALL.ch[k] = f.ch[i]; FALL.drum[k] = f.drum[i]; FALL.v[k] = f.v[i];
      k++;
    }
  }
  return k;
}

/** Notes Key & notes draws in one frame at most (a dense passage beyond this is thinned). */
export const FALL_MAX = 2048;
/** `fallNotes`' output: start and end beat, key (or drum lane), channel index, drum, velocity. */
export const FALL = {
  at: new Float64Array(FALL_MAX), end: new Float64Array(FALL_MAX), key: new Int16Array(FALL_MAX),
  ch: new Int32Array(FALL_MAX), drum: new Uint8Array(FALL_MAX), v: new Float32Array(FALL_MAX),
};

/** Bars and seconds of the song on its signature and tempo maps (the transport's own clock). */
function songClockOf(p: Project, idx: SongIndex) {
  const sig = compiledSig(p.sigPoints);
  const bars = Math.max(1, barAt(sig, idx.len - 1e-6) + 1);
  idx.bars = bars;
  idx.len = Math.max(idx.len, beatAtBar(sig, bars));
  idx.barStart = new Float64Array(bars + 1);
  for (let b = 0; b <= bars; b++) idx.barStart[b] = beatAtBar(sig, b);
  const pts = p.tempoPoints ?? [];
  const q = Math.ceil(idx.len * 4);
  idx.secAt = new Float64Array(q + 1);
  if (!pts.length) for (let i = 0; i <= q; i++) idx.secAt[i] = (i / 4) * 60 / Math.max(1, p.bpm);
  else {
    // quarter by quarter (on a tempo edit, never per frame), so steps and ramps land exactly
    const sorted = [...pts].sort((x, y) => x.beat - y.beat);
    for (let i = 1; i <= q; i++) idx.secAt[i] = idx.secAt[i - 1] + exportSeconds((i - 1) / 4, i / 4, p.bpm, 0, sorted);
    let last = p.bpm, at = -Infinity;
    for (const t of pts) if (t.beat <= idx.len && t.beat >= at) { last = t.bpm; at = t.beat; }
    idx.endBpm = Math.max(1, last);
  }
}

/** Fills the live clock (bar, place in the bar, seconds) for `beat`: a binary search, no allocation. */
export function songClock(idx: SongIndex, beat: number, L: SceneLive) {
  const bs = idx.barStart, last = idx.bars;
  let bar: number, start: number, len: number;
  if (beat >= bs[last]) {
    len = Math.max(0.25, bs[last] - bs[last - 1]);
    bar = last + Math.floor((beat - bs[last]) / len);
    start = bs[last] + (bar - last) * len;
  } else if (beat <= 0) { bar = 0; start = 0; len = Math.max(0.25, bs[1] - bs[0]); }
  else {
    let lo = 0, hi = last;
    while (lo < hi) { const m = (lo + hi + 1) >> 1; if (bs[m] <= beat + 1e-9) lo = m; else hi = m - 1; }
    bar = lo; start = bs[lo]; len = Math.max(0.25, bs[lo + 1] - bs[lo]);
  }
  L.bar = bar; L.barFrac = Math.max(0, Math.min(1, (beat - start) / len)); L.barBeat = Math.floor(beat - start + 1e-9);
  L.sec = secOf(idx, beat);
}

/** Seconds at `beat` on the song's tempo map. */
export function secOf(idx: SongIndex, beat: number): number {
  const sa = idx.secAt, n = sa.length - 1, q = Math.max(0, beat * 4), qi = Math.floor(q);
  return qi >= n ? sa[n] + ((beat - n / 4) * 60) / idx.endBpm : sa[qi] + (sa[qi + 1] - sa[qi]) * (q - qi);
}

/** Writes the indices of the clips sounding at `beat` into `out`; returns how many. */
export function activeClips(idx: SongIndex, beat: number, out: Int32Array): number {
  // last clip starting at or before `beat`
  let lo = 0, hi = idx.n;
  while (lo < hi) { const m = (lo + hi) >> 1; if (idx.start[m] <= beat) lo = m + 1; else hi = m; }
  let k = 0;
  for (let i = lo - 1; i >= 0 && k < out.length; i--) {
    if (idx.start[i] < beat - idx.maxLen) break;
    if (idx.end[i] > beat) out[k++] = i;
  }
  return k;
}

/**
 * Notes sounding now into `live.notes` / `live.noteCh` (cleared first): held MIDI and typing
 * keys, the looping pattern at `live.patStep`, else the pattern clips under the song playhead.
 */
export function sampleNotes(
  live: SceneLive, idx: SongIndex | null, held: readonly number[], typing: readonly number[],
  loopPat: Pattern | undefined, scratch: Int32Array, pitchedOnly = false,
) {
  pitched = pitchedOnly;
  const notes = live.notes, ch = live.noteCh;
  notes.fill(0);
  ch.fill(-1);
  live.hits.fill(0);
  for (let i = 0; i < held.length; i++) { const k = held[i]; if (k >= 0 && k < 128) notes[k] = 1; }
  for (let i = 0; i < typing.length; i++) { const k = typing[i]; if (k >= 0 && k < 128) notes[k] = 1; }
  if (loopPat && live.patStep >= 0) litPattern(live, idx, loopPat, live.patStep);
  else if (idx && live.playing) {
    const k = activeClips(idx, live.beat, scratch);
    for (let j = 0; j < k; j++) {
      const i = scratch[j], pat = idx.pat[i];
      if (!pat || pat.len <= 0) continue;
      litPattern(live, idx, pat, ((live.beat - idx.start[i] + idx.offset[i]) % pat.len) * 4);
    }
  }
  const pc = live.pc;
  pc.fill(0);
  for (let k = 0; k < 128; k++) if (notes[k] > pc[k % 12]) pc[k % 12] = notes[k];
}

/** sampleNotes' "pitched only" for this pass (one-shot drum hits are not pitches for Key & notes). */
let pitched = false;

/** Channel loops (in 16ths) per pattern, as playback folds them (`lib/pattern` loop16Of); kept
 *  while the pattern's loop and lane-rate maps are the same objects. */
const loopCache = new WeakMap<Pattern, { loops: unknown; rates: unknown; m: Map<Id, number> }>();
function loopsOf(pat: Pattern): Map<Id, number> | null {
  if (!pat.channelLoops) return null;
  let c = loopCache.get(pat);
  if (!c || c.loops !== pat.channelLoops || c.rates !== pat.channelRates) {
    const m = new Map<Id, number>();
    for (const k of Object.keys(pat.channelLoops)) { const l = loop16Of(pat, Number(k)); if (l > 0) m.set(Number(k), l); }
    c = { loops: pat.channelLoops, rates: pat.channelRates, m };
    loopCache.set(pat, c);
  }
  return c.m.size ? c.m : null;
}

/** The notes of `pat` sounding at 16th `step` (looped channels at their own loop position; muted
 *  notes and channels, and notes past the pattern's end, are silent): pitches into `notes` (at the
 *  key they sound, a pitched sample's root and tuning applied), drum hits into `hits` by channel. */
function litPattern(live: SceneLive, idx: SongIndex | null, pat: Pattern, step: number) {
  const len = Math.max(1, pat.len * 4);
  const pos = ((step % len) + len) % len;
  const loops = loopsOf(pat);
  const ns = pat.notes;
  for (let i = 0; i < ns.length; i++) {
    const n = ns[i];
    if (n.muted || n.v === 0 || n.step >= len) continue;
    let at = pos;
    const loop = loops ? loops.get(n.ch) ?? 0 : 0;
    if (loop > 0) { if (n.step >= loop - 1e-4) continue; at = pos % loop; }
    const dur = n.trig ? 0.5 : Math.max(0.25, n.len);
    if (at < n.step || at >= n.step + dur) continue;
    const ch = idx?.chIndex.get(n.ch) ?? -1;
    if (ch >= 0 && idx!.chMuted[ch]) continue;
    const drum = ch >= 0 && idx!.chDrum[ch] === 1;
    const v = Math.min(1, Math.max(0.45, n.v ?? 0.8));
    if (drum) {
      if (ch < MAX_CH && v > live.hits[ch]) live.hits[ch] = v;
      if (pitched) continue;
    }
    const key = (n.p ?? 60) + (ch >= 0 ? idx!.chShift[ch] : 0);
    if (key < 0 || key > 127) continue;
    if (v > live.notes[key]) {
      live.notes[key] = v;
      live.noteCh[key] = ch;
    }
  }
}

// ---------------------------------------------------------------- shared helpers

const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const BLACK = [false, true, false, true, false, false, true, false, true, false, true, false];

/** Glow sprites per colour (a radial falloff), dropped with the theme. Bounded: one per colour in use. */
const sprites = new Map<string, HTMLCanvasElement>();
let spriteEpoch = -1;
function glow(color: string): HTMLCanvasElement {
  if (spriteEpoch !== theme.epoch || sprites.size > 256) { sprites.clear(); spriteEpoch = theme.epoch; }
  let c = sprites.get(color);
  if (!c) {
    c = document.createElement('canvas');
    c.width = c.height = 64;
    const g = c.getContext('2d');
    if (g) {
      const gr = g.createRadialGradient(32, 32, 0, 32, 32, 32);
      gr.addColorStop(0, color);
      gr.addColorStop(0.35, color + '55');
      gr.addColorStop(1, color + '00');
      g.fillStyle = gr;
      g.fillRect(0, 0, 64, 64);
    }
    sprites.set(color, c);
  }
  return c;
}

/** `#rgb` / `#rrggbb` → `#rrggbb` (sprite alpha suffixes need the long form). */
function hex6(c: string): string {
  if (/^#[0-9a-f]{6}$/i.test(c)) return c;
  if (/^#[0-9a-f]{3}$/i.test(c)) return '#' + c[1] + c[1] + c[2] + c[2] + c[3] + c[3];
  return T.blue;
}

function rrect(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  if (w < 5 || h < 5 || !g.roundRect) { g.rect(x, y, w, h); return; }
  g.roundRect(x, y, w, h, Math.min(r, w / 2, h / 2));
}

/** Per-scene mutable state (geometry, caches, trails). One per backdrop mount. */
export class SceneState {
  // shared scratch
  readonly active = new Int32Array(512);
  // song map geometry
  x0 = 0; x1 = 0; top = 0; bot = 0; rowH = 0; pad = 0;
  // cached text
  barText = ''; lastBar = -1; lastTotal = -1; lastSection = -1; lastBpm = -1;
  lastTx: SceneText | null = null;
  chord = ''; chordSig = -1; chordBass = -1;
  // keys geometry: the keyboard, the drum pads beside it (lane centres), where notes fall from
  lo = 36; hi = 84; kx0 = 0; kw = 0; ky = 0; kh = 0; ktop = 0;
  readonly keyX = new Float32Array(128);
  nDrum = 0; dw = 0;
  readonly drumX = new Float32Array(MAX_DRUMS);
  // beam gradients per colour (absolute coordinates: valid for one geometry)
  beams = new Map<string, CanvasGradient>();
  beamKey = '';
  veil: CanvasGradient | null = null;
  veilKey = '';
  // mix stage
  readonly order = new Int32Array(MAX_INS);
  readonly labelX = new Float32Array(MAX_INS);
  // glyph grid
  cols = 0; rows = 0; cell = 40; gx0 = 0; gy0 = 0;
  energy = new Float32Array(0);
  ecolor: string[] = [];
  glyphOf = new Uint8Array(0);
  lastStep = -1;
  gBar = -1; gBeat = -1; gText = '';
  // horizon: the mix's envelope, newest sample at the centre (a ring of HZ_N per band)
  readonly hzMaster = new Float32Array(HZ_N);
  readonly hzLow = new Float32Array(HZ_N);
  hzHead = 0; hzAcc = 0;
  /** 1 while playing; fades to 0 over a moment once playback stops and the mix is silent. */
  hzFade = 1;
  /** Samples pushed since the last non-silent one; past HZ_N the ribbon is flat. */
  hzQuiet = HZ_N + 1;
  hzGrad = new Map<string, CanvasGradient>();
  hzKey = '';
  /** Insert whose colour the ribbon wears (track colours), and the readout's cached text. */
  hzIns = -1; hzSec = -1; hzLeft = ''; hzRight = '';
  // time
  lastTime = 0;

  /** Calm motion: glyphs fade slower. */
  calm = false;
  /** Called once per drawn frame before the overlay: advances decays (dt in s). */
  tick(dt: number) {
    if (this.energy.length) {
      const k = Math.pow(this.calm ? 0.45 : 0.12, dt); // ~0.9 per 60 Hz frame (calm ~0.99)
      for (let i = 0; i < this.energy.length; i++) { const e = this.energy[i] * k; this.energy[i] = e < 0.02 ? 0 : e; }
    }
  }
  /** Any animation still settling (glyphs fading, the horizon flattening). */
  busy(): boolean {
    for (let i = 0; i < this.energy.length; i++) if (this.energy[i] > 0) return true;
    return this.hzQuiet <= HZ_N;
  }
}

// ---------------------------------------------------------------- 1. Song map

function songGeom(s: SceneState, w: number, h: number, o: SceneOpts, tracks: number) {
  s.x0 = Math.round(w * 0.06); s.x1 = Math.round(w * 0.94);
  s.top = Math.round(h * 0.17); s.bot = Math.round(h * (o.info ? 0.72 : 0.86));
  s.rowH = (s.bot - s.top) / Math.max(1, tracks);
  s.pad = Math.min(3, s.rowH * 0.18);
}

export function songmapStatic(g: CanvasRenderingContext2D, w: number, h: number, p: Project, idx: SongIndex, s: SceneState, o: SceneOpts, tx: SceneText) {
  songGeom(s, w, h, o, idx.tracks);
  const { x0, x1, top, bot, rowH, pad } = s;
  if (!idx.n) {
    g.font = `500 12px ${'Geist Variable, sans-serif'}`;
    g.fillStyle = T.fg5; g.textAlign = 'center'; g.textBaseline = 'middle';
    g.fillText(tx.empty, w / 2, h / 2);
    g.textAlign = 'left';
    return;
  }
  const sx = (b: number) => x0 + (b / idx.len) * (x1 - x0);
  const marks = p.markers ?? [];
  g.font = '600 10px Geist Mono Variable, monospace';
  g.textBaseline = 'middle';
  for (let i = 0; i < marks.length; i++) {
    const a = sx(marks[i].at), b = sx(i + 1 < marks.length ? marks[i + 1].at : idx.len);
    if (i % 2) { g.fillStyle = T.fg; g.globalAlpha = 0.018 * o.intensity; g.fillRect(a, top - 24, b - a, bot - top + 30); }
    g.globalAlpha = 0.5; g.fillStyle = T.line2; g.fillRect(Math.round(a), top - 24, 1, bot - top + 32);
    const name = marks[i].name.toUpperCase();
    if (o.info && g.measureText(name).width < b - a - 12) { g.globalAlpha = 0.75; g.fillStyle = T.fg5; g.fillText(name, a + 7, top - 13); }
  }
  g.globalAlpha = Math.min(1, 0.17 * o.intensity);
  g.beginPath();
  let lastCol = '';
  for (let i = 0; i < idx.n; i++) {
    const col = o.trackColors ? idx.color[i] : T.fg5;
    if (col !== lastCol) {
      if (lastCol) { g.fillStyle = lastCol; g.fill(); g.beginPath(); }
      lastCol = col;
    }
    const a = sx(idx.start[i]), b = sx(idx.end[i]);
    rrect(g, a + 0.5, top + idx.row[i] * rowH + pad, Math.max(1.5, b - a - 1.5), Math.max(1, rowH - 2 * pad), 2);
  }
  if (lastCol) { g.fillStyle = lastCol; g.fill(); }
  g.globalAlpha = 1;
}

export function songmapOverlay(g: CanvasRenderingContext2D, w: number, h: number, p: Project, idx: SongIndex, s: SceneState, L: SceneLive, o: SceneOpts, tx: SceneText) {
  if (!idx.n) return;
  const { x0, x1, top, bot, rowH, pad } = s;
  const span = x1 - x0;
  const beat = Math.max(0, Math.min(idx.len, L.beat));
  const ph = x0 + (beat / idx.len) * span;
  const marks = p.markers ?? [];
  // current section
  let sec = -1;
  for (let i = 0; i < marks.length; i++) if (marks[i].at <= beat) sec = i;
  if (sec >= 0) {
    const a = x0 + (marks[sec].at / idx.len) * span;
    const b = x0 + ((sec + 1 < marks.length ? marks[sec + 1].at : idx.len) / idx.len) * span;
    g.globalAlpha = 0.05 * o.intensity; g.fillStyle = T.blue; g.fillRect(a, top - 24, b - a, bot - top + 30);
  }
  // played veil (one gradient per geometry, moved with a translate)
  const vk = `${top}|${bot}|${theme.epoch}`;
  if (s.veilKey !== vk) {
    s.veilKey = vk;
    s.veil = g.createLinearGradient(-140, 0, 0, 0);
    s.veil.addColorStop(0, T.blue + '00');
    s.veil.addColorStop(1, T.blue + '26');
  }
  g.globalAlpha = Math.min(1, o.intensity);
  g.translate(ph, 0);
  g.fillStyle = s.veil!;
  g.fillRect(-Math.min(140, ph - x0), top - 4, Math.min(140, ph - x0), bot - top + 8);
  g.translate(-ph, 0);
  // clips under the playhead light with their insert's level
  const k = activeClips(idx, beat, s.active);
  g.lineWidth = 1;
  for (let j = 0; j < k; j++) {
    const i = s.active[j];
    const lv = idx.ins[i] >= 0 ? L.lv[idx.ins[i]] : 0;
    const a = x0 + (idx.start[i] / idx.len) * span, b = x0 + (idx.end[i] / idx.len) * span;
    const y = top + idx.row[i] * rowH + pad, hh = Math.max(1, rowH - 2 * pad);
    const col = o.trackColors ? idx.color[i] : T.blue;
    g.fillStyle = col; g.globalAlpha = Math.min(1, (0.14 + lv * 0.5) * o.intensity);
    g.fillRect(a + 0.5, y, Math.max(1.5, b - a - 1.5), hh);
    g.strokeStyle = col; g.globalAlpha = Math.min(1, 0.45 + lv * 0.55);
    g.strokeRect(a + 1, y + 0.5, Math.max(1, b - a - 2.5), Math.max(0.5, hh - 1));
  }
  // playhead
  g.fillStyle = T.blue;
  g.globalAlpha = 0.22; g.fillRect(ph - 2, top - 28, 4, bot - top + 38);
  g.globalAlpha = 1; g.fillRect(ph - 0.75, top - 28, 1.5, bot - top + 38);
  g.beginPath(); g.moveTo(ph - 5, top - 33); g.lineTo(ph + 5, top - 33); g.lineTo(ph, top - 27); g.fill();
  if (!o.info) { g.globalAlpha = 1; return; }
  const bar = Math.min(L.bar, idx.bars - 1) + 1, total = idx.bars;
  if (bar !== s.lastBar || total !== s.lastTotal || sec !== s.lastSection || p.bpm !== s.lastBpm || tx !== s.lastTx) {
    s.lastBar = bar; s.lastTotal = total; s.lastSection = sec; s.lastBpm = p.bpm; s.lastTx = tx;
    s.barText = `${tx.bar(bar, total)}  ·  ${Math.round(p.bpm)} BPM  ·  ${tx.keyName}`;
  }
  const ty = Math.round(h * 0.86);
  g.textBaseline = 'alphabetic';
  let x = x0;
  if (sec >= 0) {
    g.font = '600 28px Geist Variable, sans-serif';
    g.fillStyle = T.fg; g.globalAlpha = Math.min(1, 0.2 + 0.12 * o.intensity);
    g.fillText(marks[sec].name, x, ty);
    x += g.measureText(marks[sec].name).width + 18;
  }
  g.font = '500 12px Geist Mono Variable, monospace';
  g.fillStyle = T.fg5; g.globalAlpha = 0.85;
  g.fillText(s.barText, x, ty);
  g.globalAlpha = 1;
}

// ---------------------------------------------------------------- 2. Key & notes

/** Seconds a note takes to fall from the top to the keys (calm motion: slower). */
export const FALL_S = 3, FALL_CALM_S = 4.5;

/** The keyboard spans the octaves the song's pitched notes use (3 at least, as many as fit), with
 *  a pad lane per drum channel to its right; notes fall from `ktop` to the keys at `ky`. */
function keysGeom(s: SceneState, w: number, h: number, idx: SongIndex | null) {
  const nDrum = idx ? Math.min(MAX_DRUMS, idx.drums.length) : 0;
  const avail = w * 0.88;
  // white keys at least 12 px: the widest keyboard that fits beside the drum lanes
  const maxWhites = Math.max(14, Math.floor((avail - nDrum * 1.4 * 12) / 12));
  let lo: number, hi: number;
  if (idx && idx.pHi >= 0) {
    lo = Math.floor(idx.pLo / 12) * 12; hi = (Math.floor(idx.pHi / 12) + 1) * 12;
    while (hi - lo < 36) { if (lo >= 12 && (hi > 108 || (hi - lo) % 24 === 12)) lo -= 12; else hi += 12; }
    // too wide for the screen: keep the octaves around the middle of the range
    while (((hi - lo) / 12) * 7 + 1 > maxWhites && hi - lo > 24) { if ((idx.pHi - lo) > (hi - idx.pLo)) lo += 12; else hi -= 12; }
  } else { lo = 48; hi = 84; }
  // MIDI ends at G9 (127): the octave above the top C stops there
  hi = Math.min(hi, 127);
  s.lo = lo; s.hi = hi;
  let whites = 0;
  for (let n = lo; n <= hi; n++) if (!BLACK[n % 12]) whites++;
  const units = whites + (nDrum ? 0.8 + nDrum * 1.4 : 0);
  s.kw = Math.min(40, avail / units);
  s.kx0 = (w - s.kw * units) / 2;
  s.ky = Math.round(h * 0.7);
  s.kh = Math.min(h * 0.17, s.kw * 4.4);
  s.ktop = Math.round(h * 0.06);
  s.keyX.fill(-1);
  let wi = 0;
  for (let n = lo; n <= hi; n++) {
    if (BLACK[n % 12]) s.keyX[n] = s.kx0 + wi * s.kw;
    else { s.keyX[n] = s.kx0 + wi * s.kw + s.kw / 2; wi++; }
  }
  s.nDrum = nDrum;
  s.dw = s.kw * 1.4;
  const dx0 = s.kx0 + whites * s.kw + 0.8 * s.kw;
  for (let i = 0; i < nDrum; i++) s.drumX[i] = dx0 + (i + 0.5) * s.dw;
}

/** A drum channel's name cut to fit `max` px (an ellipsis when cut). */
function fitName(g: CanvasRenderingContext2D, name: string, max: number): string {
  if (g.measureText(name).width <= max) return name;
  let t = name;
  while (t.length > 1 && g.measureText(t + '…').width > max) t = t.slice(0, -1);
  return t.length > 1 ? t + '…' : '';
}

export function keysStatic(g: CanvasRenderingContext2D, w: number, h: number, key: { root: number; scale: number; none: boolean }, idx: SongIndex | null, s: SceneState, o: SceneOpts) {
  keysGeom(s, w, h, idx);
  const mask = key.none ? 0 : scaleMask(key.scale);
  const inKey = (n: number) => mask !== 0 && ((mask >> ((n - key.root + 120) % 12)) & 1) === 1;
  const { kw, ky, kh, ktop } = s;
  g.lineWidth = 1;
  // the lanes notes fall down: a faint line at every C, and one per drum lane
  g.strokeStyle = T.fg; g.globalAlpha = 0.05;
  g.beginPath();
  for (let n = s.lo; n <= s.hi; n++) if (n % 12 === 0) { const x = Math.round(s.keyX[n] - kw / 2) + 0.5; g.moveTo(x, ktop); g.lineTo(x, ky); }
  for (let i = 0; i <= s.nDrum && s.nDrum; i++) { const x = Math.round(s.drumX[0] - s.dw / 2 + i * s.dw) + 0.5; g.moveTo(x, ktop); g.lineTo(x, ky); }
  g.stroke();
  for (let n = s.lo; n <= s.hi; n++) {
    if (BLACK[n % 12]) continue;
    const x = s.keyX[n] - kw / 2;
    const root = !key.none && (n - key.root + 120) % 12 === 0;
    g.beginPath(); rrect(g, x + 1, ky, kw - 2, kh, 3);
    g.fillStyle = inKey(n) ? T.blue : T.fg;
    g.globalAlpha = Math.min(1, inKey(n) ? (root ? 0.26 : 0.12) * o.intensity : 0.05);
    g.fill();
    g.strokeStyle = T.line3; g.globalAlpha = 0.8; g.stroke();
    if (root && o.info && kw >= 14) {
      g.font = '600 10px Geist Mono Variable, monospace'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillStyle = T.amber; g.globalAlpha = 0.9;
      g.fillText(NOTE_NAMES[n % 12] + (Math.floor(n / 12) - 1), s.keyX[n], ky + kh - 11);
    }
  }
  for (let n = s.lo; n <= s.hi; n++) {
    if (!BLACK[n % 12]) continue;
    const x = s.keyX[n];
    g.beginPath(); rrect(g, x - kw * 0.32, ky, kw * 0.64, kh * 0.6, 2);
    // black keys read dark on either theme: the theme's ink on a light one, its deepest surface on a dark one
    g.globalAlpha = theme.light ? 0.55 : 1; g.fillStyle = theme.light ? T.fg3 : T.bg1; g.fill(); g.globalAlpha = 1;
    if (inKey(n)) { g.fillStyle = T.blue; g.globalAlpha = Math.min(1, 0.34 * o.intensity); g.fill(); }
    g.strokeStyle = T.line3; g.globalAlpha = 0.8; g.stroke();
  }
  // a pad per drum channel, named under it
  for (let i = 0; i < s.nDrum; i++) {
    const ch = idx!.drums[i];
    const x = s.drumX[i], pw = s.dw - 4, ph = Math.min(kh * 0.62, pw * 1.2);
    g.beginPath(); rrect(g, x - pw / 2, ky, pw, ph, 3);
    g.fillStyle = o.trackColors && idx!.chColor[ch] ? idx!.chColor[ch] : T.amber; g.globalAlpha = Math.min(1, 0.12 * o.intensity); g.fill();
    g.strokeStyle = T.line3; g.globalAlpha = 0.8; g.stroke();
    if (o.info) {
      g.save(); g.translate(x, ky + ph + 6); g.rotate(Math.PI / 2);
      g.font = '500 10px Geist Variable, sans-serif'; g.textAlign = 'left'; g.textBaseline = 'middle';
      g.fillStyle = T.fg4; g.globalAlpha = 0.9;
      g.fillText(fitName(g, idx!.chName[ch] ?? '', h - (ky + ph + 10)), 0, 0);
      g.restore();
    }
  }
  g.globalAlpha = 1; g.textAlign = 'left';
}

function noteColor(L: SceneLive, idx: SongIndex | null, n: number, o: SceneOpts): string {
  const ch = L.noteCh[n];
  if (!o.trackColors) return ch < 0 ? T.green : T.blue;
  return ch >= 0 && idx && idx.chColor[ch] ? idx.chColor[ch] : T.blue;
}

/** The falling roll: chord name behind, the notes of the song (or the looping pattern) falling to
 *  the keys at their length, drum hits into their pads, and what sounds now lit on the keys. */
export function keysOverlay(g: CanvasRenderingContext2D, w: number, h: number, p: Project, idx: SongIndex | null, s: SceneState, L: SceneLive, o: SceneOpts, tx: SceneText, pat?: Pattern) {
  const { kw, ky, kh, ktop } = s;
  if (o.info) keysChord(g, w, h, s, L, o, tx);
  // notes reach the keys when they start and leave as they end; `win` beats are on screen
  const fall = ky - ktop;
  const win = Math.min(16, Math.max(1.5, ((o.calm ? FALL_CALM_S : FALL_S) * Math.max(20, p.bpm)) / 60));
  const n = idx ? fallNotes(idx, L.beat, win, pat, L.patStep >= 0 ? L.patStep / 4 : -1) : 0;
  const fadeH = fall * 0.16;
  let lastCol = '';
  for (let i = 0; i < n; i++) {
    const drum = FALL.drum[i] === 1, kk = FALL.key[i], ch = FALL.ch[i];
    let x: number, nw: number;
    if (drum) { if (kk >= s.nDrum) continue; x = s.drumX[kk]; nw = s.dw * 0.62; }
    else { if (kk < s.lo || kk > s.hi) continue; x = s.keyX[kk]; nw = BLACK[kk % 12] ? kw * 0.5 : kw * 0.74; }
    let yb = ky - ((FALL.at[i] - L.beat) / win) * fall;
    let yt = ky - ((FALL.end[i] - L.beat) / win) * fall;
    if (yb > ky) yb = ky;
    if (yt < ktop) yt = ktop;
    if (yb - yt < (drum ? 5 : 3)) yt = yb - (drum ? 5 : 3);
    if (yb <= ktop) continue;
    const sounding = FALL.at[i] <= L.beat;
    const col = !o.trackColors ? (drum ? T.amber : T.blue) : idx!.chColor[ch] || (drum ? T.amber : T.blue);
    const enter = Math.min(1, (yb - ktop) / fadeH);
    g.globalAlpha = Math.min(1, enter * (sounding ? 0.95 : 0.45 + 0.35 * FALL.v[i]) * o.intensity);
    // plain rectangles: a rounded path per note costs several times as much to fill
    if (col !== lastCol) { g.fillStyle = col; lastCol = col; }
    g.fillRect(x - nw / 2, yt, nw, yb - yt);
  }
  // what sounds now (the song, the pattern, MIDI and the typing keys): lit keys with a short glow
  const bk = `${ky}|${theme.epoch}`;
  if (s.beamKey !== bk) { s.beamKey = bk; s.beams.clear(); }
  const glowH = Math.min(36, fall * 0.12);
  for (let k = s.lo; k <= s.hi; k++) {
    const v = L.notes[k];
    if (v < 0.02) continue;
    const col = noteColor(L, idx, k, o);
    let gr = s.beams.get(col);
    if (!gr) {
      gr = g.createLinearGradient(0, ky, 0, ky - glowH);
      gr.addColorStop(0, hex6(col) + '70'); gr.addColorStop(1, hex6(col) + '00');
      s.beams.set(col, gr);
    }
    const bw = BLACK[k % 12] ? kw * 0.64 : kw - 2;
    g.globalAlpha = Math.min(1, v * o.intensity * (o.calm ? 0.6 : 1));
    g.fillStyle = gr; g.fillRect(s.keyX[k] - bw / 2, ky - glowH, bw, glowH);
    g.fillStyle = col; g.globalAlpha = (o.calm ? 0.3 : 0.35) + (o.calm ? 0.35 : 0.5) * v;
    if (BLACK[k % 12]) g.fillRect(s.keyX[k] - kw * 0.32, ky, kw * 0.64, kh * 0.6);
    else g.fillRect(s.keyX[k] - kw / 2 + 1, ky + kh * 0.62, kw - 2, kh * 0.38);
  }
  for (let i = 0; i < s.nDrum; i++) {
    const ch = idx!.drums[i];
    const v = ch < MAX_CH ? L.hits[ch] : 0;
    if (v < 0.02) continue;
    const pw = s.dw - 4, ph = Math.min(kh * 0.62, pw * 1.2);
    g.fillStyle = o.trackColors && idx!.chColor[ch] ? idx!.chColor[ch] : T.amber;
    g.globalAlpha = Math.min(1, ((o.calm ? 0.3 : 0.4) + (o.calm ? 0.3 : 0.5) * v) * o.intensity);
    g.beginPath(); rrect(g, s.drumX[i] - pw / 2, ky, pw, ph, 3); g.fill();
  }
  g.globalAlpha = 1;
}

/** The chord the sounding notes spell, large and faint behind the falling notes, with the key. */
function keysChord(g: CanvasRenderingContext2D, w: number, h: number, s: SceneState, L: SceneLive, o: SceneOpts, tx: SceneText) {
  // recomputed only when the sounding set changes
  let sig = 0, bass = -1, count = 0;
  for (let n = 0; n < 128; n++) if (L.notes[n] > 0.25) { sig |= 1 << (n % 12); if (bass < 0) bass = n; count++; }
  if (sig !== s.chordSig || bass !== s.chordBass) {
    s.chordSig = sig; s.chordBass = bass;
    if (count >= 2 && (sig & (sig - 1)) !== 0) {
      const ps: number[] = [];
      for (let n = 0; n < 128; n++) if (L.notes[n] > 0.25) ps.push(n);
      const c = chordName(ps);
      s.chord = c.endsWith('?') ? '' : c;
    } else s.chord = count ? NOTE_NAMES[bass % 12] : '';
  }
  g.textAlign = 'center'; g.textBaseline = 'alphabetic';
  if (s.chord) {
    g.font = '600 44px Geist Variable, sans-serif'; g.fillStyle = T.fg; g.globalAlpha = Math.min(1, 0.12 + 0.08 * o.intensity);
    g.fillText(s.chord, w / 2, h * 0.3);
  }
  g.font = '500 12px Geist Mono Variable, monospace'; g.fillStyle = T.fg5; g.globalAlpha = 0.7;
  g.fillText(tx.keyName || tx.noKey, w / 2, h * 0.3 + 24);
  g.textAlign = 'left'; g.globalAlpha = 1;
}

// ---------------------------------------------------------------- 3. Mix stage

function stageGeom(w: number, h: number) {
  const cx = w / 2, by = h * 0.84, top = h * 0.17;
  const halfW = Math.min(w * 0.42, (by - top) * 1.7);
  return { cx, by, top, halfW };
}

export function stageStatic(g: CanvasRenderingContext2D, w: number, h: number, o: SceneOpts, tx: SceneText) {
  const { cx, by, top, halfW } = stageGeom(w, h);
  g.strokeStyle = T.fg5; g.lineWidth = 1;
  for (let k = 0; k <= 4; k++) {
    const t = k / 4, y = Math.round(top + (by - top) * t) + 0.5, hw = halfW * (0.45 + 0.55 * t);
    g.globalAlpha = 0.18; g.beginPath(); g.moveTo(cx - hw, y); g.lineTo(cx + hw, y); g.stroke();
  }
  for (let k = -4; k <= 4; k++) {
    g.globalAlpha = k === 0 ? 0.32 : 0.12;
    g.beginPath(); g.moveTo(cx + (k / 4) * halfW * 0.45, top); g.lineTo(cx + (k / 4) * halfW, by); g.stroke();
  }
  if (!o.info) { g.globalAlpha = 1; return; }
  g.font = '600 10px Geist Mono Variable, monospace'; g.fillStyle = T.fg5; g.globalAlpha = 0.75; g.textBaseline = 'middle';
  g.textAlign = 'right'; g.fillText('L', cx - halfW - 10, by);
  g.textAlign = 'left'; g.fillText('R', cx + halfW + 10, by);
  g.textAlign = 'center'; g.fillText(tx.front, cx, by + 18); g.fillText(tx.back, cx, top - 14);
  g.textAlign = 'left'; g.globalAlpha = 1;
}

const BAND_COLOR = (band: 'low' | 'mid' | 'high') => (band === 'low' ? T.blue : band === 'mid' ? T.green : T.amber);

/** Per insert: its stage colour in theme mode (by low/mid/high role), cached by the caller per project version. */
export function insertBands(p: Project): ('low' | 'mid' | 'high')[] {
  return p.inserts.map((m, i) => classifyInsertBand(m, i, p.channels));
}

export function stageOverlay(g: CanvasRenderingContext2D, w: number, h: number, p: Project, bands: readonly ('low' | 'mid' | 'high')[], s: SceneState, L: SceneLive, o: SceneOpts) {
  const { cx, by, top, halfW } = stageGeom(w, h);
  const ins = p.inserts;
  const n = Math.min(ins.length, MAX_INS);
  // depth: how loud the insert has been lately, -42..-6 dB RMS from back to front (its fader
  // position until anything has played)
  let measured = false;
  for (let i = 1; i < n; i++) if (L.loud[i] > 0.004) { measured = true; break; }
  const depth = (i: number) => {
    const v = measured ? L.loud[i] : ins[i].muted ? 0 : ins[i].vol * 0.35;
    return v <= 0.008 ? 0 : Math.max(0, Math.min(1, (20 * Math.log10(v) + 42) / 36));
  };
  const panOf = (i: number) => Math.max(-1, Math.min(1, ins[i].pan || 0));
  // left to right by pan (insert number breaks ties), insertion sort, no allocation
  let m = 0;
  for (let i = 1; i < n; i++) {
    const pv = panOf(i);
    let b = m - 1;
    while (b >= 0 && panOf(s.order[b]) > pv) { s.order[b + 1] = s.order[b]; b--; }
    s.order[b + 1] = i; m++;
  }
  if (!m) return;
  // Most mixes keep several parts in the centre, so orbs keep their pan order but never sit closer
  // than one label apart: a lineup across the stage, not a pile in the middle.
  const left = cx - halfW, right = cx + halfW;
  const gap = Math.min(96, (right - left) / Math.max(1, m - 1));
  const X = s.labelX;
  let sumT = 0;
  for (let k = 0; k < m; k++) { X[k] = cx + panOf(s.order[k]) * halfW; sumT += X[k]; }
  for (let k = 1; k < m; k++) if (X[k] < X[k - 1] + gap) X[k] = X[k - 1] + gap;
  let sumP = 0;
  for (let k = 0; k < m; k++) sumP += X[k];
  const shift = (sumT - sumP) / m;
  for (let k = 0; k < m; k++) X[k] += shift;
  if (X[m - 1] > right) { X[m - 1] = right; for (let k = m - 2; k >= 0; k--) X[k] = Math.min(X[k], X[k + 1] - gap); }
  if (X[0] < left) { X[0] = left; for (let k = 1; k < m; k++) X[k] = Math.max(X[k], X[k - 1] + gap); }
  g.font = '500 10px Geist Mono Variable, monospace'; g.textBaseline = 'top'; g.textAlign = 'center';
  // with many inserts the lineup is denser than a label: name every one that has room, left to right
  const labelW = 72;
  let lastLabel = -1e9;
  for (let k = 0; k < m; k++) {
    const i = s.order[k], it = ins[i];
    const d = depth(i), lv = L.lv[i];
    const y = top + (by - top) * d;
    const x = cx + (X[k] - cx) * (0.72 + 0.28 * d);
    const r = (9 + 17 * d) * (0.8 + lv * 0.6);
    const col = o.trackColors ? hex6(it.color) : BAND_COLOR(bands[i] ?? 'mid');
    const dim = it.muted ? 0.35 : 1;
    const R = r * 2.4;
    // a faint stem down to the floor line ties each orb to where it sits left/right
    g.strokeStyle = col; g.lineWidth = 1; g.globalAlpha = 0.22 * dim;
    g.beginPath(); g.moveTo(x, y); g.lineTo(x, by); g.stroke();
    g.globalAlpha = Math.min(1, (0.3 + lv * 0.6) * o.intensity * dim);
    g.drawImage(glow(col), x - R, y - R, R * 2, R * 2);
    g.globalAlpha = 0.95 * dim; g.fillStyle = col;
    g.beginPath(); g.arc(x, y, Math.max(3, r * 0.3), 0, Math.PI * 2); g.fill();
    const wd = it.width ?? 1;
    g.globalAlpha = 0.4 * dim;
    g.beginPath(); g.ellipse(x, y, Math.max(3, r * (0.5 + 0.6 * wd)), Math.max(1.5, r * 0.26), 0, 0, Math.PI * 2); g.stroke();
    if (o.info && x - lastLabel >= labelW) {
      lastLabel = x;
      g.fillStyle = T.fg3; g.globalAlpha = 0.9 * dim;
      g.fillText(it.name, x, y + Math.max(6, r * 0.42) + 4, Math.max(gap, labelW) - 8);
    }
  }
  g.textAlign = 'left'; g.textBaseline = 'alphabetic'; g.globalAlpha = 1;
}

// ---------------------------------------------------------------- 4. Signal grid

const GLYPHS = ['·', '·', '·', '·', '+', '·', '□', '—', '·', '/', '\\', '_', '×', '|', '·', '+', '□', '·'];

function hash(a: number, b: number): number {
  let x = Math.imul(a + 0x9e37, 0x85ebca6b) ^ Math.imul(b + 0x7f4a, 0xc2b2ae35);
  x ^= x >>> 15; x = Math.imul(x, 0x27d4eb2f); x ^= x >>> 13;
  return x >>> 0;
}

function gridGeom(s: SceneState, w: number, h: number) {
  const cell = Math.max(28, Math.min(48, Math.round(Math.min(w, h) / 16)));
  const cols = Math.max(4, Math.floor((w - cell) / cell)), rows = Math.max(4, Math.floor((h - cell) / cell));
  if (cols !== s.cols || rows !== s.rows) {
    s.energy = new Float32Array(cols * rows);
    s.ecolor = new Array(cols * rows).fill('');
    s.glyphOf = new Uint8Array(cols * rows);
    for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) s.glyphOf[r * cols + c] = hash(c, r) % GLYPHS.length;
  }
  s.cell = cell; s.cols = cols; s.rows = rows;
  s.gx0 = (w - (cols - 1) * cell) / 2; s.gy0 = (h - (rows - 1) * cell) / 2;
}

export function glyphsStatic(g: CanvasRenderingContext2D, w: number, h: number, s: SceneState, o: SceneOpts) {
  gridGeom(s, w, h);
  g.font = '500 13px Geist Mono Variable, monospace'; g.textAlign = 'center'; g.textBaseline = 'middle';
  g.fillStyle = T.fg5;
  for (let r = 0; r < s.rows; r++) for (let c = 0; c < s.cols; c++) {
    const gl = GLYPHS[s.glyphOf[r * s.cols + c]];
    g.globalAlpha = Math.min(1, (gl === '·' ? 0.45 : 0.36) * o.intensity);
    g.fillText(gl, s.gx0 + c * s.cell, s.gy0 + r * s.cell);
  }
  g.globalAlpha = 1; g.textAlign = 'left';
}

/** Lights cells: the playhead column walks one column per 16th; sounding notes light their row. */
export function glyphsFeed(s: SceneState, idx: SongIndex | null, L: SceneLive, o: SceneOpts) {
  if (!s.cols) return;
  const step = L.patStep >= 0 ? Math.floor(L.patStep) : L.playing ? Math.floor(L.beat * 4) : -1;
  if (step < 0 || step === s.lastStep) return;
  s.lastStep = step;
  const col = ((step % s.cols) + s.cols) % s.cols;
  for (let n = 0; n < 128; n++) {
    const v = L.notes[n];
    if (v < 0.3) continue;
    const ch = L.noteCh[n];
    if (ch >= 0 && idx && idx.chDrum[ch] === 1) continue; // drums light by channel below
    const k = (s.rows - 1 - (n % s.rows)) * s.cols + col;
    if (v > s.energy[k]) { s.energy[k] = v; s.ecolor[k] = o.trackColors && ch >= 0 && idx?.chColor[ch] ? idx.chColor[ch] : T.blue; }
  }
  // every drum channel hitting lights its own row: a kick and a snare on one key stay two hits
  const nch = idx ? Math.min(idx.chDrum.length, MAX_CH) : 0;
  for (let ch = 0; ch < nch; ch++) {
    const v = L.hits[ch];
    if (v < 0.3) continue;
    const k = (ch % s.rows) * s.cols + col;
    if (v > s.energy[k]) { s.energy[k] = v; s.ecolor[k] = o.trackColors && idx!.chColor[ch] ? idx!.chColor[ch] : T.amber; }
  }
  // song mode: each playing track lights its row (audio clips too), by its insert's level
  if (idx && L.patStep < 0 && L.playing) {
    const k = activeClips(idx, L.beat, s.active);
    for (let j = 0; j < k; j++) {
      const i = s.active[j], lv = idx.ins[i] >= 0 ? L.lv[idx.ins[i]] : 0;
      if (lv < 0.05) continue;
      const cell = (idx.row[i] % s.rows) * s.cols + col;
      if (lv > s.energy[cell]) { s.energy[cell] = lv; s.ecolor[cell] = o.trackColors ? idx.color[i] : T.blue; }
    }
  }
  // the head column flickers with the mix
  for (let r = 0; r < s.rows; r++) {
    const k = r * s.cols + col;
    if (s.energy[k] < 0.25 * L.master) { s.energy[k] = 0.25 * L.master; s.ecolor[k] = T.green; }
  }
}

// Lit glyphs are drawn from a per-colour sprite strip (every glyph, rendered once at the cell size
// and pixel ratio) instead of a fillText per cell: a busy song lights a few hundred cells a frame.
const strips = new Map<string, HTMLCanvasElement>();
let stripKey = '';
const LIT = GLYPHS.map(gl => (gl === '·' ? '□' : gl));

function strip(col: string, cell: number, dpr: number): HTMLCanvasElement | null {
  const key = `${cell}@${dpr}#${fonts.epoch}t${theme.epoch}`;
  if (key !== stripKey) { stripKey = key; strips.clear(); }
  let c = strips.get(col);
  if (c) return c;
  if (strips.size >= 64) strips.clear();
  const px = Math.ceil(cell * dpr);
  c = document.createElement('canvas');
  c.width = px * LIT.length; c.height = px;
  const g = c.getContext('2d');
  if (!g) return null;
  g.scale(dpr, dpr);
  g.font = '600 13px Geist Mono Variable, monospace'; g.textAlign = 'center'; g.textBaseline = 'middle';
  g.fillStyle = col;
  for (let i = 0; i < LIT.length; i++) g.fillText(LIT[i], i * cell + cell / 2, cell / 2);
  strips.set(col, c);
  return c;
}

export function glyphsOverlay(g: CanvasRenderingContext2D, s: SceneState, L: SceneLive, o: SceneOpts, dpr = 1) {
  const half = s.cell * 0.32, cell = s.cell, px = Math.ceil(cell * dpr);
  g.lineWidth = 1;
  for (let r = 0; r < s.rows; r++) for (let c = 0; c < s.cols; c++) {
    const k = r * s.cols + c, e = s.energy[k];
    if (e < 0.04) continue;
    const x = s.gx0 + c * cell, y = s.gy0 + r * cell;
    const col = s.ecolor[k] || T.blue;
    const sp = strip(col, cell, dpr);
    g.globalAlpha = Math.min(1, e * o.intensity);
    if (sp) g.drawImage(sp, s.glyphOf[k] * px, 0, px, px, x - cell / 2, y - cell / 2, cell, cell);
    if (e > 0.55) { g.strokeStyle = col; g.globalAlpha = Math.min(1, (e - 0.4) * o.intensity); g.strokeRect(x - half, y - half, half * 2, half * 2); }
  }
  if (o.info && (L.playing || L.patStep >= 0)) {
    const step = s.lastStep;
    if (step >= 0) {
      const col = ((step % s.cols) + s.cols) % s.cols;
      g.fillStyle = T.blue; g.globalAlpha = 0.85;
      g.font = '500 11px Geist Mono Variable, monospace'; g.textAlign = 'center'; g.textBaseline = 'middle';
      // a looping pattern counts 4/4 bars of its own; the song, its signature map
      const bar = L.patStep >= 0 ? Math.floor(step / 16) + 1 : L.bar + 1, beat = L.patStep >= 0 ? Math.floor((step % 16) / 4) + 1 : L.barBeat + 1;
      // one short label at the head: [bar.beat]
      if (bar !== s.gBar || beat !== s.gBeat) { s.gBar = bar; s.gBeat = beat; s.gText = `[${String(bar).padStart(2, '0')}.${String(beat).padStart(2, '0')}]`; }
      g.fillText(s.gText, s.gx0 + col * cell, s.gy0 - cell * 0.55 + cell);
    }
  }
  g.globalAlpha = 1; g.textAlign = 'left';
}

// ---------------------------------------------------------------- 5. Schematic

/** The schematic is laid out in a 1000×560 box, scaled to fit. */
function fit(w: number, h: number) {
  const k = Math.min(w / 1000, h / 560) * 0.94;
  return { k, ox: (w - 1000 * k) / 2, oy: (h - 560 * k) / 2 };
}

const MAIN = { x: 560, y: 285, r: 150 };
const DIAL_A = { x: 300, y: 128, r: 54 };
const DIAL_B = { x: 225, y: 285, r: 68 };
const DIAL_C = { x: 805, y: 420, r: 58 };
const BOX_DB = { x: 120, y: 380, w: 112, h: 84 };
const BOX_HZ = { x: 300, y: 330, w: 140, h: 134 };
const BLOCKS = { x: 700, y: 70, w: 200, h: 150 };

function ticks(g: CanvasRenderingContext2D, x: number, y: number, r0: number, r1: number, stepDeg: number, longEvery: number) {
  g.beginPath();
  for (let d = 0, i = 0; d < 360; d += stepDeg, i++) {
    const a = (d * Math.PI) / 180 - Math.PI / 2, rr = i % longEvery === 0 ? r1 + (r1 - r0) * 0.6 : r1;
    g.moveTo(x + Math.cos(a) * r0, y + Math.sin(a) * r0); g.lineTo(x + Math.cos(a) * rr, y + Math.sin(a) * rr);
  }
  g.stroke();
}

export function schematicStatic(g: CanvasRenderingContext2D, w: number, h: number, o: SceneOpts) {
  const { k, ox, oy } = fit(w, h);
  g.save();
  g.translate(ox, oy); g.scale(k, k);
  const line = (a: number) => { g.strokeStyle = T.fg; g.globalAlpha = a * Math.min(1.3, o.intensity); };
  g.lineWidth = 1 / k;
  // crosshair through the main dial
  line(0.16); g.beginPath();
  g.moveTo(MAIN.x - 300, MAIN.y); g.lineTo(MAIN.x + 340, MAIN.y);
  g.moveTo(MAIN.x, MAIN.y - 230); g.lineTo(MAIN.x, MAIN.y + 230); g.stroke();
  // main dial
  line(0.55); g.lineWidth = 1.4 / k; g.beginPath(); g.arc(MAIN.x, MAIN.y, MAIN.r, 0, Math.PI * 2); g.stroke();
  g.lineWidth = 1 / k;
  line(0.3); g.beginPath(); g.arc(MAIN.x, MAIN.y, MAIN.r - 22, 0, Math.PI * 2); g.stroke();
  line(0.4); g.beginPath(); g.arc(MAIN.x, MAIN.y, MAIN.r * 0.62, 0, Math.PI * 2); g.stroke();
  line(0.3); ticks(g, MAIN.x, MAIN.y, MAIN.r + 10, MAIN.r + 17, 3, 10);
  line(0.5); g.beginPath(); g.moveTo(MAIN.x - 8, MAIN.y); g.lineTo(MAIN.x + 8, MAIN.y); g.moveTo(MAIN.x, MAIN.y - 8); g.lineTo(MAIN.x, MAIN.y + 8); g.stroke();
  // dial A (beat), B (pattern), C (song)
  line(0.45); g.beginPath(); g.arc(DIAL_A.x, DIAL_A.y, DIAL_A.r, 0, Math.PI * 2); g.stroke();
  line(0.3); ticks(g, DIAL_A.x, DIAL_A.y, DIAL_A.r - 9, DIAL_A.r - 4, 15, 6);
  g.setLineDash([5 / k, 5 / k]);
  line(0.2); g.beginPath(); g.moveTo(DIAL_A.x - 140, DIAL_A.y); g.lineTo(DIAL_A.x - DIAL_A.r - 6, DIAL_A.y);
  g.moveTo(DIAL_A.x + DIAL_A.r + 6, DIAL_A.y); g.lineTo(MAIN.x - 160, DIAL_A.y); g.lineTo(MAIN.x - 110, MAIN.y - 110); g.stroke();
  g.beginPath(); g.moveTo(DIAL_B.x, DIAL_B.y - 140); g.lineTo(DIAL_B.x, DIAL_B.y - DIAL_B.r - 6); g.stroke();
  g.setLineDash([]);
  line(0.6); g.beginPath(); g.arc(DIAL_B.x, DIAL_B.y, DIAL_B.r, 0, Math.PI * 2); g.stroke();
  line(0.4); g.beginPath(); g.arc(DIAL_B.x, DIAL_B.y, 13, 0, Math.PI * 2); g.stroke();
  line(0.45); g.beginPath(); g.arc(DIAL_C.x, DIAL_C.y, DIAL_C.r * 0.55, 0, Math.PI * 2); g.stroke();
  line(0.3); ticks(g, DIAL_C.x, DIAL_C.y, DIAL_C.r + 8, DIAL_C.r + 14, 6, 5);
  line(0.25); g.beginPath();
  g.moveTo(DIAL_C.x - DIAL_C.r - 30, DIAL_C.y); g.lineTo(DIAL_C.x + DIAL_C.r + 30, DIAL_C.y);
  g.moveTo(DIAL_C.x, DIAL_C.y - DIAL_C.r - 30); g.lineTo(DIAL_C.x, DIAL_C.y + DIAL_C.r + 30);
  g.moveTo(MAIN.x + MAIN.r * 0.7, MAIN.y + MAIN.r * 0.7); g.lineTo(DIAL_C.x - DIAL_C.r * 0.9, DIAL_C.y); g.stroke();
  // boxes
  line(0.4);
  g.strokeRect(BOX_DB.x, BOX_DB.y, BOX_DB.w, BOX_DB.h); g.beginPath(); g.moveTo(BOX_DB.x + 34, BOX_DB.y); g.lineTo(BOX_DB.x + 34, BOX_DB.y + BOX_DB.h); g.stroke();
  g.strokeRect(BOX_HZ.x, BOX_HZ.y, BOX_HZ.w, BOX_HZ.h);
  g.strokeRect(BLOCKS.x, BLOCKS.y, BLOCKS.w, BLOCKS.h);
  line(0.25); g.beginPath(); g.moveTo(BLOCKS.x + BLOCKS.w * 0.66, BLOCKS.y); g.lineTo(BLOCKS.x + BLOCKS.w * 0.66, BLOCKS.y + BLOCKS.h);
  g.moveTo(BLOCKS.x, BLOCKS.y + 30); g.lineTo(BLOCKS.x + BLOCKS.w * 0.66, BLOCKS.y + 30); g.stroke();
  if (o.info) {
    g.font = `500 ${12}px Geist Mono Variable, monospace`; g.fillStyle = T.fg3; g.globalAlpha = 0.8;
    g.textAlign = 'center'; g.textBaseline = 'middle';
    g.fillText('0°', MAIN.x, MAIN.y - MAIN.r - 36);
    g.fillText('180°', MAIN.x, MAIN.y + MAIN.r + 36);
    g.textAlign = 'left'; g.fillText('90°', MAIN.x + MAIN.r + 30, MAIN.y);
    g.fillText('dB', BOX_DB.x + 9, BOX_DB.y + 18);
    g.fillText('Hz', BOX_HZ.x + 9, BOX_HZ.y + BOX_HZ.h - 14);
  }
  g.restore();
}

export interface SchematicText { bpm: string; pattern: string; time: string; tracks: string; bar: string }

export function schematicOverlay(g: CanvasRenderingContext2D, w: number, h: number, p: Project, idx: SongIndex | null, s: SceneState, L: SceneLive, o: SceneOpts, txt: SchematicText) {
  const { k, ox, oy } = fit(w, h);
  g.save();
  g.translate(ox, oy); g.scale(k, k);
  const TAU = Math.PI * 2, UP = -Math.PI / 2;
  const accent = T.amber, blue = T.blue;
  const int = Math.min(1.3, o.intensity);
  // main: the bar as a clock (arm + marker), master level as an arc
  const inBar = L.barFrac;
  const a = UP + inBar * TAU;
  g.lineWidth = 1.2 / k; g.strokeStyle = T.fg; g.globalAlpha = 0.5 * int;
  g.beginPath(); g.moveTo(MAIN.x + Math.cos(a) * MAIN.r * 0.62, MAIN.y + Math.sin(a) * MAIN.r * 0.62); g.lineTo(MAIN.x + Math.cos(a) * (MAIN.r - 22), MAIN.y + Math.sin(a) * (MAIN.r - 22)); g.stroke();
  g.fillStyle = accent; g.globalAlpha = 0.95;
  g.fillRect(MAIN.x + Math.cos(a) * (MAIN.r - 11) - 7, MAIN.y + Math.sin(a) * (MAIN.r - 11) - 7, 14, 14);
  g.strokeStyle = blue; g.lineWidth = 3 / k; g.globalAlpha = Math.min(1, (0.35 + L.master * 0.6) * int);
  g.beginPath(); g.arc(MAIN.x, MAIN.y, MAIN.r * 0.62 + 10, UP, UP + Math.max(0.02, L.master) * TAU); g.stroke();
  // A: beat pulse needle
  const ba = UP + (((L.beat % 1) + 1) % 1) * TAU;
  g.strokeStyle = T.fg; g.lineWidth = 1.2 / k; g.globalAlpha = 0.6 * int;
  g.beginPath(); g.moveTo(DIAL_A.x, DIAL_A.y); g.lineTo(DIAL_A.x + Math.cos(ba) * (DIAL_A.r - 12), DIAL_A.y + Math.sin(ba) * (DIAL_A.r - 12)); g.stroke();
  // B: pattern / section progress arc
  const prog = L.patStep >= 0 && L.patLen > 0 ? (L.patStep % L.patLen) / L.patLen : idx ? ((L.bar % 4) + L.barFrac) / 4 : 0;
  g.strokeStyle = T.fg; g.lineWidth = 2 / k; g.globalAlpha = 0.75 * int;
  g.beginPath(); g.arc(DIAL_B.x, DIAL_B.y, DIAL_B.r - 14, UP, UP + prog * TAU); g.stroke();
  // C: song position marker
  const sp = idx && idx.len > 0 ? Math.max(0, Math.min(1, L.beat / idx.len)) : 0;
  const ca = UP + sp * TAU;
  g.fillStyle = blue; g.globalAlpha = 0.9;
  g.fillRect(DIAL_C.x + Math.cos(ca) * DIAL_C.r * 0.8 - 6, DIAL_C.y + Math.sin(ca) * DIAL_C.r * 0.8 - 6, 12, 12);
  g.strokeStyle = blue; g.lineWidth = 1.2 / k; g.globalAlpha = 0.6 * int;
  g.beginPath(); g.arc(DIAL_C.x, DIAL_C.y, DIAL_C.r * 0.8, UP, ca); g.stroke();
  // dB: master; Hz: low / mid / high
  g.fillStyle = T.fg; g.globalAlpha = 0.16 * int;
  const dbH = (BOX_DB.h - 14) * Math.min(1, L.master);
  g.fillRect(BOX_DB.x + 44, BOX_DB.y + BOX_DB.h - 7 - dbH, BOX_DB.w - 52, dbH);
  const bw = (BOX_HZ.w - 28) / 3;
  for (let i = 0; i < 3; i++) {
    const v = i === 0 ? L.low : i === 1 ? L.mid : L.high;
    const bh = (BOX_HZ.h - 40) * Math.min(1, v);
    g.globalAlpha = (0.14 + v * 0.3) * int;
    g.fillRect(BOX_HZ.x + 10 + i * (bw + 4), BOX_HZ.y + BOX_HZ.h - 30 - bh, bw, bh);
  }
  // blocks: the six loudest inserts right now
  const n = Math.min(p.inserts.length, MAX_INS);
  for (let j = 0; j < 6; j++) {
    let best = -1, bv = 0.01;
    for (let i = 1; i < n; i++) {
      const v = L.lv[i];
      if (v <= bv) continue;
      let used = false;
      for (let q = 0; q < j; q++) if (s.order[q] === i) { used = true; break; }
      if (!used) { best = i; bv = v; }
    }
    s.order[j] = best;
    if (best < 0) continue;
    const cw = (BLOCKS.w * 0.66 - 8) / 3, ch = (BLOCKS.h - 40) / 2;
    const x = BLOCKS.x + 4 + (j % 3) * cw, y = BLOCKS.y + 34 + Math.floor(j / 3) * ch;
    g.fillStyle = o.trackColors ? p.inserts[best].color : T.fg;
    g.globalAlpha = (0.12 + bv * 0.4) * int;
    g.fillRect(x + 2, y + 2, cw - 4, ch - 4);
  }
  if (o.info) {
    g.font = '500 12px Geist Mono Variable, monospace'; g.fillStyle = T.fg3; g.globalAlpha = 0.85; g.textBaseline = 'middle';
    g.textAlign = 'center';
    g.fillText(txt.bpm, DIAL_A.x, DIAL_A.y + DIAL_A.r + 18);
    g.textAlign = 'right'; g.fillText(txt.pattern, DIAL_B.x - DIAL_B.r - 10, DIAL_B.y);
    g.textAlign = 'left'; g.fillText(txt.time, DIAL_C.x + DIAL_C.r + 22, DIAL_C.y + DIAL_C.r + 6);
    g.fillText(txt.bar, BLOCKS.x + BLOCKS.w + 10, BLOCKS.y + 10);
    g.fillText(txt.tracks, BLOCKS.x + BLOCKS.w * 0.66 + 8, BLOCKS.y + BLOCKS.h + 16);
  }
  g.restore();
  g.globalAlpha = 1; g.textAlign = 'left';
}

// ---------------------------------------------------------------- 6–7. Harmonic mesh / Note halo

const FIFTHS = [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5] as const;
const NODE_COUNT = 48;
const nodeBx = new Float32Array(NODE_COUNT), nodeBy = new Float32Array(NODE_COUNT), nodePh = new Float32Array(NODE_COUNT);
const nodeSpd = new Float32Array(NODE_COUNT), nodeBand = new Uint8Array(NODE_COUNT), nodePc = new Uint8Array(NODE_COUNT);
const nodeX = new Float32Array(NODE_COUNT), nodeY = new Float32Array(NODE_COUNT), nodeLit = new Float32Array(NODE_COUNT);
(() => {
  let seed = 0x51a7c0de;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 0x100000000; };
  for (let i = 0; i < NODE_COUNT; i++) {
    // Gaussian-like spread: dense core, wispy stars toward the edges
    const g1 = (rnd() + rnd() + rnd()) / 3 - 0.5, g2 = (rnd() + rnd() + rnd()) / 3 - 0.5;
    const x = 0.5 + g1 * 0.92, y = 0.48 + g2 * 0.72;
    nodeBx[i] = x; nodeBy[i] = y; nodePh[i] = rnd() * Math.PI * 2; nodeSpd[i] = 0.25 + rnd() * 0.55;
    const dist = Math.hypot((x - 0.5) * 1.3, (y - 0.48) * 1.5);
    nodeBand[i] = dist < 0.22 ? 0 : dist < 0.42 ? 1 : 2;
    nodePc[i] = i % 12;
  }
})();

export function constellationDraw(g: CanvasRenderingContext2D, w: number, h: number, ph: number, L: SceneLive, s: SceneState, o: SceneOpts) {
  const { blue, green, amber } = T;
  const cx = w * 0.5, cy = h * 0.48, minD = Math.min(w, h);
  const glowR = minD * (0.36 + L.low * 0.18);
  g.globalAlpha = Math.min(1, (0.08 + L.low * 0.11 + L.mid * 0.05) * o.intensity);
  g.drawImage(glow(hex6(blue)), cx - glowR, cy - glowR, glowR * 2, glowR * 2);
  const panShift = L.pan * 14;
  const linkDist = Math.min(165, Math.max(92, minD * 0.24)), linkDistSq = linkDist * linkDist;
  for (let i = 0; i < NODE_COUNT; i++) {
    const band = nodeBand[i];
    const bLv = band === 0 ? L.low : band === 1 ? L.mid : L.high;
    const drift = ph * nodeSpd[i] + nodePh[i];
    const amp = (band === 2 ? 12 : 8) + bLv * (o.calm ? 6 : 14);
    const breathe = 1 + (band === 0 ? L.low * 0.12 : band === 1 ? L.mid * 0.06 : L.high * 0.04) * (o.calm ? 0.5 : 1);
    nodeX[i] = cx + (nodeBx[i] - 0.5) * w * breathe + Math.cos(drift) * amp + panShift * (band === 2 ? 1.2 : 0.5);
    nodeY[i] = cy + (nodeBy[i] - 0.48) * h * breathe + Math.sin(drift * 0.85) * amp * 0.7;
    nodeLit[i] = Math.min(1, bLv * 0.75 + L.pc[nodePc[i]] * 0.9);
  }
  g.lineWidth = 0.85;
  for (let i = 0; i < NODE_COUNT; i++) {
    const xi = nodeX[i], yi = nodeY[i], li = nodeLit[i];
    for (let j = i + 1; j < NODE_COUNT; j++) {
      const dx = nodeX[j] - xi, dy = nodeY[j] - yi, d2 = dx * dx + dy * dy;
      if (d2 > linkDistSq) continue;
      const alpha = (1 - Math.sqrt(d2) / linkDist) * (0.065 + (li + nodeLit[j]) * 0.1) * o.intensity;
      if (alpha < 0.015) continue;
      g.strokeStyle = nodeBand[i] === 2 || nodeBand[j] === 2 ? green : blue;
      g.globalAlpha = Math.min(1, alpha);
      g.beginPath(); g.moveTo(xi, yi); g.lineTo(nodeX[j], nodeY[j]); g.stroke();
    }
  }
  for (let i = 0; i < NODE_COUNT; i++) {
    const lit = nodeLit[i], band = nodeBand[i];
    const col = band === 0 ? blue : band === 1 ? green : amber;
    const r = (band === 0 ? 1.8 : band === 1 ? 1.45 : 1.15) + lit * 1.4;
    if (lit > 0.22) { g.globalAlpha = lit * 0.16; g.fillStyle = col; g.beginPath(); g.arc(nodeX[i], nodeY[i], r * 3.4, 0, Math.PI * 2); g.fill(); }
    g.globalAlpha = Math.min(1, (0.22 + lit * 0.62) * o.intensity); g.fillStyle = col;
    g.beginPath(); g.arc(nodeX[i], nodeY[i], r, 0, Math.PI * 2); g.fill();
  }
  g.globalAlpha = 1;
  void s;
}

export function harmonyDraw(g: CanvasRenderingContext2D, w: number, h: number, key: { root: number; scale: number; none: boolean }, L: SceneLive, s: SceneState, o: SceneOpts) {
  const { blue, green, amber, line2, fg5 } = T;
  const cx = w * 0.5, cy = h * 0.48;
  const r = Math.min(w, h) * (0.26 + L.low * 0.025);
  const mask = key.none ? 0 : scaleMask(key.scale);
  g.strokeStyle = line2; g.globalAlpha = 0.24 + L.master * 0.16; g.lineWidth = 1;
  g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2); g.stroke();
  let nActive = 0, sumLv = 0;
  for (let idx = 0; idx < 12; idx++) if (L.pc[FIFTHS[idx]] > 0.08) s.active[nActive++] = idx;
  if (nActive >= 2) {
    g.beginPath();
    for (let q = 0; q < nActive; q++) {
      const ang = (s.active[q] / 12) * Math.PI * 2 - Math.PI / 2;
      sumLv += L.pc[FIFTHS[s.active[q]]];
      if (q === 0) g.moveTo(cx + Math.cos(ang) * r, cy + Math.sin(ang) * r); else g.lineTo(cx + Math.cos(ang) * r, cy + Math.sin(ang) * r);
    }
    if (nActive >= 3) { g.closePath(); g.fillStyle = green; g.globalAlpha = Math.min(1, (0.04 + (sumLv / nActive) * 0.1) * o.intensity); g.fill(); }
    g.strokeStyle = nActive >= 3 ? green : blue; g.globalAlpha = Math.min(1, (0.2 + (sumLv / nActive) * 0.42) * o.intensity); g.lineWidth = 1.3; g.stroke();
  }
  g.font = '500 10px Geist Mono Variable, monospace'; g.textAlign = 'center'; g.textBaseline = 'middle';
  for (let idx = 0; idx < 12; idx++) {
    const pc = FIFTHS[idx], ang = (idx / 12) * Math.PI * 2 - Math.PI / 2;
    const x = cx + Math.cos(ang) * r, y = cy + Math.sin(ang) * r, lv = L.pc[pc];
    const inKey = mask !== 0 && ((mask >> ((pc - key.root + 12) % 12)) & 1) !== 0;
    const isRoot = !key.none && pc === key.root;
    if (lv > 0.08) { g.fillStyle = green; g.globalAlpha = lv * 0.22; g.beginPath(); g.arc(x, y, 10 + lv * 8, 0, Math.PI * 2); g.fill(); }
    if (isRoot) { g.strokeStyle = amber; g.globalAlpha = 0.32 + lv * 0.35; g.lineWidth = 1; g.beginPath(); g.arc(x, y, 7.5, 0, Math.PI * 2); g.stroke(); }
    g.fillStyle = lv > 0.08 ? green : isRoot ? amber : inKey ? blue : line2;
    g.globalAlpha = Math.min(1, (lv > 0.08 ? 0.45 + lv * 0.55 : inKey ? 0.36 : 0.16) * o.intensity);
    g.beginPath(); g.arc(x, y, lv > 0.08 ? 3.2 + lv * 2.2 : inKey ? 2.4 : 1.7, 0, Math.PI * 2); g.fill();
    if ((lv > 0.12 || isRoot) && o.info) {
      g.fillStyle = lv > 0.12 ? green : fg5; g.globalAlpha = lv > 0.12 ? 0.4 + lv * 0.5 : 0.28;
      g.fillText(NOTE_NAMES[pc], cx + Math.cos(ang) * (r + 18), cy + Math.sin(ang) * (r + 18));
    }
  }
  g.globalAlpha = 1; g.textAlign = 'left';
}

// ---------------------------------------------------------------- 6. Horizon

/** Envelope samples per second; HZ_N of them reach from the centre to either end (5 s). */
const HZ_RATE = 30;
export const HZ_N = 150;

/** Pushes the mix's level into the envelope ring at a fixed rate, whatever the frame rate. */
export function horizonFeed(s: SceneState, L: SceneLive, dt: number) {
  s.hzAcc += dt;
  let n = Math.floor(s.hzAcc * HZ_RATE + 1e-6);
  s.hzAcc -= n / HZ_RATE;
  if (n > HZ_N) n = HZ_N;
  const loud = L.master > 0 || L.low > 0;
  // stopped and silent: the shape fades out at once rather than draining for five seconds
  if (!loud && !L.playing && L.patStep < 0) {
    s.hzFade = Math.max(0, s.hzFade - dt / 0.6);
    if (s.hzFade === 0) { s.hzQuiet = HZ_N + 1; s.hzMaster.fill(0); s.hzLow.fill(0); }
  } else s.hzFade = 1;
  for (; n > 0; n--) {
    s.hzHead = (s.hzHead + 1) % HZ_N;
    s.hzMaster[s.hzHead] = L.master;
    s.hzLow[s.hzHead] = L.low;
    s.hzQuiet = loud ? 0 : s.hzQuiet > HZ_N ? s.hzQuiet : s.hzQuiet + 1;
  }
}

/** A still envelope for the picker's tile: a few bars of a song breathing out from the centre. */
export function horizonPreview(s: SceneState) {
  for (let i = 0; i < HZ_N; i++) {
    const t = i / HZ_RATE, beat = (t * 2) % 1;
    const v = 0.38 + 0.22 * Math.sin(t * 1.3) + 0.3 * Math.exp(-beat * 5);
    const k = (s.hzHead - i + HZ_N) % HZ_N;
    s.hzMaster[k] = Math.min(1, v);
    s.hzLow[k] = Math.min(1, 0.5 * Math.exp(-beat * 3) + 0.25);
  }
  s.hzQuiet = 0;
}

export interface HorizonText { bpm: number; key: string; sec: number; total: number }

/** A fade-in, fade-out gradient across the ribbon in `col` (cached per colour and geometry). */
function hzGrad(g: CanvasRenderingContext2D, s: SceneState, x0: number, x1: number, col: string): CanvasGradient {
  let gr = s.hzGrad.get(col);
  if (!gr) {
    if (s.hzGrad.size > 32) s.hzGrad.clear();
    const c = hex6(col);
    gr = g.createLinearGradient(x0, 0, x1, 0);
    gr.addColorStop(0, c + '00');
    gr.addColorStop(0.28, c);
    gr.addColorStop(0.72, c);
    gr.addColorStop(1, c + '00');
    s.hzGrad.set(col, gr);
  }
  return gr;
}

/** One side of the envelope, from the left end through the centre to the right end, at `sign`
 *  (-1 above the line, +1 below) and `scale` of the amplitude. `rev` walks right to left. */
function hzEdge(g: CanvasRenderingContext2D, s: SceneState, ring: Float32Array, cx: number, cy: number, half: number, amp: number, sign: number, rev: boolean, move: boolean) {
  const last = HZ_N - 1;
  for (let j = 0; j <= 2 * last; j++) {
    const k = rev ? 2 * last - j : j;
    // k: 0 = left end … last = centre … 2·last = right end
    const i = k <= last ? last - k : k - last;
    const t = i / last;
    const v = ring[(s.hzHead - i + HZ_N) % HZ_N];
    // a cosine taper: the shape closes softly into the line at both ends
    const y = cy + sign * Math.pow(v, 1.15) * amp * (0.5 + 0.5 * Math.cos(Math.PI * t));
    const x = cx + (k <= last ? -t : t) * half;
    if (move && j === 0) g.moveTo(x, y); else g.lineTo(x, y);
  }
}

/**
 * Horizon: one hairline across the workspace and the mix breathing out from its centre: the
 * low end as a soft mass, the master as a crisp contour with a faint reflection below. Five
 * seconds of history run outward, so the shape reads the song's dynamics at a glance; in
 * silence it settles to the line.
 */
export function horizonDraw(g: CanvasRenderingContext2D, w: number, h: number, p: Project, s: SceneState, L: SceneLive, o: SceneOpts, info: HorizonText) {
  const cx = w / 2, cy = Math.round(h * 0.5) + 0.5;
  const half = Math.min(w * 0.42, 760), amp = Math.min(h * 0.22, 180) * s.hzFade * (o.calm ? 0.65 : 1);
  const x0 = cx - half, x1 = cx + half;
  const key = `${w}x${h}|${theme.epoch}`;
  if (key !== s.hzKey) { s.hzKey = key; s.hzGrad.clear(); }
  const k = o.intensity;
  // the colour: the theme's accent, or the insert that leads the mix right now (held until another clearly takes over)
  let col = T.blue;
  if (o.trackColors) {
    const n = Math.min(p.inserts.length, MAX_INS);
    let best = s.hzIns >= 1 && s.hzIns < n ? s.hzIns : -1;
    for (let i = 1; i < n; i++) if (L.lv[i] > 0.05 && (best < 0 || L.lv[i] > L.lv[best] * 1.35)) best = i;
    s.hzIns = best;
    if (best >= 1) col = p.inserts[best].color || T.blue;
  }
  const accent = hzGrad(g, s, x0, x1, col);
  const line = hzGrad(g, s, x0, x1, T.fg3);
  // the hairline
  g.strokeStyle = line; g.lineWidth = 1; g.globalAlpha = Math.min(1, 0.42 * k);
  g.beginPath(); g.moveTo(x0, cy); g.lineTo(x1, cy); g.stroke();
  if (s.hzQuiet <= HZ_N) {
    // the low end: a soft mass both sides of the line
    g.fillStyle = accent; g.globalAlpha = Math.min(1, 0.13 * k);
    g.beginPath();
    hzEdge(g, s, s.hzLow, cx, cy, half, amp * 0.8, -1, false, true);
    hzEdge(g, s, s.hzLow, cx, cy, half, amp * 0.8, 1, true, false);
    g.closePath(); g.fill();
    // the master: a contour above, its reflection below
    g.strokeStyle = accent; g.lineJoin = 'round';
    g.lineWidth = 1.5; g.globalAlpha = Math.min(1, 0.85 * k);
    g.beginPath(); hzEdge(g, s, s.hzMaster, cx, cy, half, amp, -1, false, true); g.stroke();
    g.lineWidth = 1; g.globalAlpha = Math.min(1, 0.28 * k);
    g.beginPath(); hzEdge(g, s, s.hzMaster, cx, cy, half, amp * 0.62, 1, false, true); g.stroke();
  }
  // the now point at the centre
  const now = L.master;
  if (now > 0.02) {
    const r = 18 + now * 34;
    g.globalAlpha = Math.min(1, (0.25 + now * 0.5) * k);
    g.drawImage(glow(hex6(col)), cx - r, cy - r, r * 2, r * 2);
  }
  g.fillStyle = T.fg; g.globalAlpha = Math.min(1, (0.55 + now * 0.45) * k);
  g.beginPath(); g.arc(cx, cy, 2.5, 0, Math.PI * 2); g.fill();
  if (o.info) {
    const sec = Math.floor(info.sec);
    if (sec !== s.hzSec || !s.hzLeft) {
      s.hzSec = sec;
      s.hzLeft = info.key ? `${Math.round(info.bpm)} BPM  ·  ${info.key}` : `${Math.round(info.bpm)} BPM`;
      s.hzRight = info.total > 0 ? `${fmtClock(sec)} / ${fmtClock(info.total)}` : fmtClock(sec);
    }
    g.font = '500 10px Geist Mono Variable, monospace'; g.textBaseline = 'top'; g.fillStyle = T.fg5;
    g.globalAlpha = 0.85;
    g.textAlign = 'left'; g.fillText(s.hzLeft, x0 + half * 0.1, cy + 22);
    g.textAlign = 'right'; g.fillText(s.hzRight, x1 - half * 0.1, cy + 22);
    g.textAlign = 'left'; g.textBaseline = 'alphabetic';
  }
  g.globalAlpha = 1;
}

const fmtClock = (sec: number) => { const v = Math.max(0, Math.round(sec)); return `${Math.floor(v / 60)}:${String(v % 60).padStart(2, '0')}`; };

// ---------------------------------------------------------------- dispatch

export interface SceneCtx {
  p: Project;
  idx: SongIndex;
  bands: readonly ('low' | 'mid' | 'high')[];
  key: { root: number; scale: number; none: boolean };
  s: SceneState;
  L: SceneLive;
  o: SceneOpts;
  tx: SceneText;
  sch: SchematicText;
  /** Horizon's readout (tempo, key, position and length in seconds). */
  hz?: HorizonText;
  /** Idle-drift phase (Harmonic mesh). */
  phase: number;
  /** Device pixels per CSS pixel of the target, for sprites drawn at full sharpness (default 1). */
  dpr?: number;
  /** The looping pattern while one plays (Key & notes lets it fall on its own). */
  pat?: Pattern;
}

/** Pictures that fill the frame and carry no labels: Song info has nothing to show on them, and a
 *  video's cover art would lie unseen behind them. */
export const FULL_PICTURE: ReadonlySet<string> = new Set<SceneId>(['train', 'lighthouse']);

/** Scenes with a cached static layer under their overlay. */
export const HAS_STATIC: ReadonlySet<SceneId> = new Set(['songmap', 'keys', 'stage', 'glyphs', 'schematic', 'train', 'lighthouse']);

export function drawStatic(id: SceneId, g: CanvasRenderingContext2D, w: number, h: number, c: SceneCtx) {
  if (id === 'songmap') songmapStatic(g, w, h, c.p, c.idx, c.s, c.o, c.tx);
  else if (id === 'keys') keysStatic(g, w, h, c.key, c.idx, c.s, c.o);
  else if (id === 'stage') stageStatic(g, w, h, c.o, c.tx);
  else if (id === 'glyphs') glyphsStatic(g, w, h, c.s, c.o);
  else if (id === 'train') trainStatic(g, w, h, c.o);
  else if (id === 'lighthouse') lighthouseStatic(g, w, h, c.o);
  else if (id === 'schematic') schematicStatic(g, w, h, c.o);
}

export function drawOverlay(id: SceneId, g: CanvasRenderingContext2D, w: number, h: number, c: SceneCtx) {
  if (id === 'songmap') songmapOverlay(g, w, h, c.p, c.idx, c.s, c.L, c.o, c.tx);
  else if (id === 'keys') keysOverlay(g, w, h, c.p, c.idx, c.s, c.L, c.o, c.tx, c.pat);
  else if (id === 'stage') stageOverlay(g, w, h, c.p, c.bands, c.s, c.L, c.o);
  else if (id === 'glyphs') { glyphsFeed(c.s, c.idx, c.L, c.o); glyphsOverlay(g, c.s, c.L, c.o, c.dpr ?? 1); }
  else if (id === 'train') trainOverlay(g, w, h, c.L, c.o);
  else if (id === 'lighthouse') lighthouseOverlay(g, w, h, c.L, c.o, c.idx.n ? c.L.beat / c.idx.len : 0);
  else if (id === 'schematic') schematicOverlay(g, w, h, c.p, c.idx, c.s, c.L, c.o, c.sch);
  else if (id === 'horizon') horizonDraw(g, w, h, c.p, c.s, c.L, c.o, c.hz ?? HZ_NONE);
  else if (id === 'constellation') constellationDraw(g, w, h, c.phase, c.L, c.s, c.o);
  else if (id === 'harmony') harmonyDraw(g, w, h, c.key, c.L, c.s, c.o);
}

const HZ_NONE: HorizonText = { bpm: 120, key: '', sec: 0, total: 0 };

/** A still, representative frame for the style picker: the song a third of the way in, the
 *  mixer at its fader levels and a chord of the key sounding. */
export function previewLive(p: Project, idx: SongIndex, key: { root: number; none: boolean; scale: number }): SceneLive {
  const L = newLive();
  L.beat = idx.n ? Math.floor(idx.len * 0.35 / 4) * 4 + 1.5 : 0;
  L.playing = true;
  const n = Math.min(p.inserts.length, MAX_INS);
  for (let i = 1; i < n; i++) { const v = p.inserts[i].muted ? 0 : Math.min(1, p.inserts[i].vol * (0.55 + 0.4 * ((i * 37) % 10) / 10)); L.lv[i] = v; L.loud[i] = v * 0.5; }
  L.master = 0.6; L.low = 0.55; L.mid = 0.45; L.high = 0.3;
  const root = 48 + (key.none ? 0 : key.root);
  const minor = !key.none && (scaleMask(key.scale) & (1 << 3)) !== 0;
  for (const k of [root - 12, root, root + (minor ? 3 : 4), root + 7, root + 12 + (minor ? 3 : 4)]) { L.notes[k] = 0.9; }
  for (let k = 0; k < 128; k++) if (L.notes[k] > L.pc[k % 12]) L.pc[k % 12] = L.notes[k];
  L.patStep = -1;
  return L;
}
