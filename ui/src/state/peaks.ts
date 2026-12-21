// Waveform peaks from `source_peaks`, cached per (source, norm, rev). Consumers poll `getPeaks`
// while drawing; a finished load bumps `peaksVersion` so canvases redraw.
import { createSignal } from '../lib/reactive';
import { be } from '../api/backend';
import type { Clip, Id } from '../api/types';
import { tuneIsNeutral } from '../lib/pitch';

/** A request that failed: tried again after a growing pause, at most `RETRY_ATTEMPTS` times in all. */
interface Failed { fails: number; retryAt: number }
const cache = new Map<string, Float32Array | 'loading' | Failed>();
const [peaksVersion, setVersion] = createSignal(0);
export { peaksVersion };

/**
 * A failed waveform (the engine was busy, a file was briefly locked, a render errored) is not
 * cached for good: it is asked again after 1 s, 2 s, 4 s … (at most 30 s), `RETRY_ATTEMPTS`
 * requests in all, so a source that stays broken does not hit the backend on every redraw.
 * Dropping or relinking the source, or opening a project, starts over.
 */
export const RETRY_ATTEMPTS = 5;
export const retryDelay = (fails: number) => Math.min(30_000, 1000 * 2 ** Math.max(0, fails - 1));

/**
 * The drawn-waveform working set is bounded (the engine bounds its decoded-audio caches the
 * same way): a long file's peaks are ~3 MB an hour at 100 Hz pairs, but a session browsing
 * many long files adds up. Least recently drawn go first; entries without a payload (loading,
 * failed, rendered-clip bookkeeping) take no room. Rendered clip peaks share the budget.
 */
const PEAKS_CACHE_BYTES = 256 * 1024 * 1024;
let used = 0;
/** Requests in flight, by key: a completion applies only while it still owns its key's
 *  request — an entry evicted while loading is drawn again and the newer request supersedes
 *  the older one, whose late rejection must not turn a good answer into a failure. */
const inflight = new Map<string, number>();
/** Keys evicted recently: a fresh draw does not re-request them right away, or a view whose
 *  visible set is over the budget would reload its waveforms in a loop. */
const evictedAt = new Map<string, number>();
export const reloadCooldown = { ms: 5000 };

function keep(key: string, v: Float32Array | 'loading' | Failed) {
  const old = cache.get(key);
  if (old instanceof Float32Array) used -= old.byteLength;
  if (v instanceof Float32Array) used += v.byteLength;
  cache.delete(key);
  cache.set(key, v);
  while (used > PEAKS_CACHE_BYTES && cache.size > 1) {
    const oldestKey = cache.keys().next().value as string;
    const oldest = cache.get(oldestKey);
    if (oldest instanceof Float32Array) { used -= oldest.byteLength; evictedAt.set(oldestKey, Date.now()); }
    cache.delete(oldestKey);
  }
  if (evictedAt.size > 1024) for (const [k, at] of evictedAt) if (Date.now() - at >= reloadCooldown.ms) evictedAt.delete(k);
}

export function getPeaks(id: Id, norm = false, rev = false): Float32Array | null {
  const key = id + (norm ? 'n' : '') + (rev ? 'r' : '');
  const v = cache.get(key);
  if (v instanceof Float32Array) { if (used > (PEAKS_CACHE_BYTES >> 1)) keep(key, v); return v; }
  if (v === 'loading') return null;
  if (v && (v.fails >= RETRY_ATTEMPTS || Date.now() < v.retryAt)) return null;
  const at = evictedAt.get(key);
  if (at != null) {
    if (Date.now() - at < reloadCooldown.ms) return null;
    evictedAt.delete(key);
  }
  const fails = v ? v.fails : 0;
  const seq = (inflight.get(key) ?? 0) + 1;
  inflight.set(key, seq);
  keep(key, 'loading');
  const ep = epoch;
  be().sourcePeaks(id, norm, rev)
    .then(p => {
      if (ep !== epoch || inflight.get(key) !== seq) return;
      inflight.delete(key);
      keep(key, p);
      setVersion(x => x + 1);
    })
    .catch(e => {
      if (ep !== epoch || inflight.get(key) !== seq) return;
      inflight.delete(key);
      console.warn('[wave] source_peaks', id, e);
      const failed: Failed = { fails: fails + 1, retryAt: Date.now() + retryDelay(fails + 1) };
      keep(key, failed);
      // canvases only ask while they redraw: wake them when the pause is over
      if (failed.fails < RETRY_ATTEMPTS) setTimeout(() => { if (ep === epoch && cache.get(key) === failed) setVersion(x => x + 1); }, retryDelay(failed.fails));
    });
  return null;
}

/**
 * Another project was loaded: forget everything. Source and clip ids start again in every
 * project, so a cached waveform would be drawn for whatever new sample got the same id (a clap
 * showing the previous project's file). Answers still on their way for the old project are dropped.
 */
let epoch = 0;
export function clearPeaks() {
  epoch++;
  used = 0;
  cache.clear();
  inflight.clear();
  evictedAt.clear();
  clearTiles();
  for (const e of clipCache.values()) clearTimeout(e.timer);
  clipCache.clear();
  setVersion(x => x + 1);
}

/** Forget cached peaks of a source (e.g. after trim, the id changes anyway). */
export function dropPeaks(id: Id) {
  dropTiles(id);
  for (const k of [...cache.keys()]) {
    if (k.replace(/[nr]+$/, '') === String(id)) {
      const v = cache.get(k);
      if (v instanceof Float32Array) used -= v.byteLength;
      cache.delete(k);
    }
  }
}

/** A source now plays other audio (relinked, or that undone): forget its waveforms, the source's
 *  and those rendered for its clips, and redraw. */
export function dropSourcePeaks(id: Id) {
  dropPeaks(id);
  for (const [cid, e] of clipCache) if (e.ref === id) { clearTimeout(e.timer); if (e.pk) used -= e.pk.byteLength; clipCache.delete(cid); }
  setVersion(x => x + 1);
}

const rangeScratch: [number, number] = [0, 0];
/** Min/max of peaks over pair indices [i0, i1). Reuses a scratch tuple: destructure immediately. */
export function peakRange(pk: Float32Array, i0: number, i1: number, out: [number, number] = rangeScratch): [number, number] {
  const n = pk.length >> 1;
  let mn = 0, mx = 0;
  const a = Math.max(0, i0), b = Math.min(n, Math.max(i0 + 1, i1));
  for (let j = a; j < b; j++) { const lo = pk[2 * j], hi = pk[2 * j + 1]; if (lo < mn) mn = lo; if (hi > mx) mx = hi; }
  out[0] = mn; out[1] = mx;
  return out;
}

// ---- detail finer than the overview: one implementation for every waveform view ----
//
// The overview is 100 [min,max] pairs a second: a one-shot gets a few dozen, and a zoomed-in
// clip spreads each over many pixels, a blocky staircase. Where a device pixel would show less
// than one overview column, the engine is asked for detail from the samples (`sourceWaveTile`):
// level L splits each overview column into 2^L, the coarsest level that still gives every device
// pixel its own column, in tiles of 1024 columns. Only tiles a draw touches are asked for; the
// overview is drawn where a tile has not arrived yet (no blank flash), and an arrival redraws.

/** Detail columns per tile (the engine's `WAVE_TILE`). */
export const TILE = 1024;
/** The finest level (the engine's `MAX_WAVE_LEVEL`): 1024 columns per 10 ms, finer than a sample. */
export const MAX_LEVEL = 10;
/** Tile working set: 8 KB a tile, so ~4000 tiles — dozens of zoomed-in clips across a 4K screen. */
const TILES_BYTES = 32 * 1024 * 1024;
/** Tile requests in flight at once: a fast scroll asks for what it still shows when one returns. */
export const MAX_TILE_REQUESTS = 8;

/** The detail level for `colsPerPx` overview columns under one device pixel: 0 when the overview
 *  is fine enough, else the coarsest level with at least one column per device pixel. */
export function detailLevel(colsPerPx: number): number {
  if (!(colsPerPx > 0) || colsPerPx >= 1) return 0;
  return Math.min(MAX_LEVEL, Math.ceil(Math.log2(1 / colsPerPx) - 1e-9));
}

const tiles = new Map<string, Float32Array | 'loading' | Failed>();
let tileBytes = 0, tileRequests = 0;
const tileKey = (id: Id, norm: boolean, rev: boolean, level: number, i: number) => `${id}|${norm ? 1 : 0}${rev ? 1 : 0}|${level}|${i}`;

function keepTile(key: string, v: Float32Array | 'loading' | Failed) {
  const old = tiles.get(key);
  if (old instanceof Float32Array) tileBytes -= old.byteLength;
  if (v instanceof Float32Array) tileBytes += v.byteLength;
  tiles.delete(key);
  tiles.set(key, v);
  while (tileBytes > TILES_BYTES && tiles.size > 1) {
    const k = tiles.keys().next().value as string, o = tiles.get(k);
    if (o === 'loading') { tiles.delete(k); tiles.set(k, o); continue; } // in flight: not evicted
    if (o instanceof Float32Array) tileBytes -= o.byteLength;
    tiles.delete(k);
  }
}

/** Per tile key, the sequence number of its request in flight (see `getTile`). */
const tileAsked = new Map<string, number>();
let tileSeq = 0;

let versionQueued = false;
function bumpPeaks() {
  if (versionQueued) return;
  versionQueued = true;
  queueMicrotask(() => { versionQueued = false; setVersion(x => x + 1); });
}

/** Tile `i` of a source at `level`, or null while it loads (asked for here, at most
 *  `MAX_TILE_REQUESTS` at once; a failure is asked again after a pause, a few times). */
export function getTile(id: Id, norm: boolean, rev: boolean, level: number, i: number): Float32Array | null {
  const key = tileKey(id, norm, rev, level, i);
  const v = tiles.get(key);
  if (v instanceof Float32Array) { if (tileBytes > (TILES_BYTES >> 1)) keepTile(key, v); return v; }
  if (v === 'loading' || tileRequests >= MAX_TILE_REQUESTS) return null;
  if (v && (v.fails >= RETRY_ATTEMPTS || Date.now() < v.retryAt)) return null;
  const fails = v ? v.fails : 0, ep = epoch, seq = ++tileSeq;
  keepTile(key, 'loading');
  tileAsked.set(key, seq);
  tileRequests++;
  // only the latest request of a key may land: a reply to one asked before a relink dropped
  // the source's tiles would otherwise store the old file's detail over the new request
  const current = () => ep === epoch && tiles.get(key) === 'loading' && tileAsked.get(key) === seq;
  be().sourceWaveTile(id, norm, rev, level, i)
    .then(t => { if (current()) { tileAsked.delete(key); keepTile(key, t); bumpPeaks(); } })
    .catch(e => {
      if (!current()) return;
      tileAsked.delete(key);
      console.warn('[wave] source_wave_tile', id, e);
      keepTile(key, { fails: fails + 1, retryAt: Date.now() + retryDelay(fails + 1) }); // the overview stays
      bumpPeaks(); // a slot is free: tiles skipped while all were busy are asked now
    })
    .finally(() => { if (ep === epoch) tileRequests--; });
  return null;
}

function clearTiles() { tiles.clear(); tileAsked.clear(); tileBytes = 0; tileRequests = 0; }
function dropTiles(id: Id) {
  const p = id + '|';
  for (const [k, v] of tiles) if (k.startsWith(p)) { if (v instanceof Float32Array) tileBytes -= v.byteLength; tiles.delete(k); tileAsked.delete(k); }
}

/** Bytes of detail tiles held now (tests). */
export const tileBytesHeld = () => tileBytes;

/** Min/max of the waveform over overview columns [c0, c1) (fractional; 100 a second). */
export type WaveRange = (c0: number, c1: number) => [number, number];

/** Reads overview peaks only: what a view without detail (a pitch-edited render) draws. */
export function overviewRange(pk: Float32Array): WaveRange {
  const n = pk.length >> 1;
  return (c0, c1) => {
    const i0 = Math.floor(c0), i1 = Math.floor(c1);
    const a = i0 > 0 ? i0 : 0;
    const b0 = i1 > i0 + 1 ? i1 : i0 + 1;
    const b = b0 < n ? b0 : n;
    let mn = 0, mx = 0;
    for (let j = a; j < b; j++) {
      const lo = pk[j << 1], hi = pk[(j << 1) + 1];
      if (lo < mn) mn = lo;
      if (hi > mx) mx = hi;
    }
    rangeScratch[0] = mn; rangeScratch[1] = mx;
    return rangeScratch;
  };
}

/**
 * The waveform reader every view draws with: `colsPerPx` overview columns fall under one device
 * pixel (the view's zoom). Zoomed out it reads the overview; zoomed in, or a short sound over a
 * wide view, it reads detail tiles at `detailLevel`, falling back to the overview for a pixel
 * whose tile has not arrived. Bounded per pixel: one or two detail columns, at most two tiles.
 */
const waveScratch: [number, number] = [0, 0];
export function waveRange(id: Id, norm: boolean, rev: boolean, overview: Float32Array, colsPerPx: number): WaveRange {
  const ov = overviewRange(overview), level = detailLevel(colsPerPx);
  if (!level) return ov;
  const s = 1 << level, end = (overview.length >> 1) * s;
  let lastI = -1, last: Float32Array | null = null;
  return (c0, c1) => {
    const d0 = c0 > 0 ? Math.floor(c0 * s) : 0;
    if (d0 >= end) { waveScratch[0] = 0; waveScratch[1] = 0; return waveScratch; }
    let d1 = Math.floor(c1 * s);
    if (d1 <= d0) d1 = d0 + 1;
    if (d1 > end) d1 = end;
    const i0 = d0 >> 10, iEnd = (d1 - 1) >> 10;
    let mn = 0, mx = 0;
    for (let i = i0; i <= iEnd; i++) {
      if (i !== lastI) { lastI = i; last = getTile(id, norm, rev, level, i); }
      const t = last;
      if (!t) return ov(c0, c1);
      const base = i << 10;
      const tn = t.length >> 1;
      const a = d0 > base ? d0 - base : 0;
      const b0 = d1 - base;
      const b1 = b0 > a + 1 ? b0 : a + 1;
      const b = b1 < tn ? b1 : tn;
      for (let j = a; j < b; j++) {
        const lo = t[j << 1], hi = t[(j << 1) + 1];
        if (lo < mn) mn = lo;
        if (hi > mx) mx = hi;
      }
    }
    waveScratch[0] = mn; waveScratch[1] = mx;
    return waveScratch;
  };
}

/** The reader for an audio clip: detail of its source, or the overview of its pitch-edited render
 *  (`getClipPeaks`), which has no detail. Null while the peaks load. */
export function clipWave(c: Clip, colsPerPx: number): WaveRange | null {
  const pk = getClipPeaks(c);
  if (!pk) return null;
  return tuneIsNeutral(c.tune) ? waveRange(c.ref, c.norm, c.rev, pk, colsPerPx) : overviewRange(pk);
}

// ---- clips with pitch edits: what the clip actually plays (`clip_peaks`) ----

// `key`: the edits `pk` was rendered for; `want`: the edits asked for; `fails`: failed renders of
// `want` in a row; `failed`: the edits whose render was given up on (the source's peaks show).
interface ClipEntry { key: string; pk: Float32Array | null; want: string; timer: number; busy: boolean; ref: Id; fails: number; failed: string }
const clipCache = new Map<Id, ClipEntry>();
let gestureOpen: () => boolean = () => false;
/** edit.ts tells us when a drag is in progress (the engine re-renders only at its end). */
export function setGestureProbe(f: () => boolean) { gestureOpen = f; }

const clipKey = (c: Clip) => c.ref + '|' + (c.norm ? 1 : 0) + (c.rev ? 1 : 0) + '|' + JSON.stringify(c.tune ?? null);

/** Stores a rendered array against the budget: the oldest rendered clips drop first (their
 *  `key` clears, so the next draw asks for the render again). */
function setRendered(e: ClipEntry, p: Float32Array) {
  if (e.pk) used -= e.pk.byteLength;
  e.pk = p;
  used += p.byteLength;
  while (used > PEAKS_CACHE_BYTES) {
    const oldest = [...clipCache.values()].find(v => v.pk);
    if (!oldest) break;
    used -= oldest.pk!.byteLength;
    oldest.pk = null;
    oldest.key = '';
  }
}

/**
 * Peaks to draw for an audio clip: the source's, or — when the clip has pitch edits — the
 * rendered result from `clip_peaks`. While a new render is pending the previous peaks stay
 * on screen (no flicker); requests are debounced and never sent during a gesture.
 */
export function getClipPeaks(c: Clip): Float32Array | null {
  if (tuneIsNeutral(c.tune)) {
    const e = clipCache.get(c.id);
    if (e) { clearTimeout(e.timer); if (e.pk) used -= e.pk.byteLength; clipCache.delete(c.id); }
    return getPeaks(c.ref, c.norm, c.rev);
  }
  const key = clipKey(c);
  let e = clipCache.get(c.id);
  if (!e) { e = { key: '', pk: null, want: '', timer: 0, busy: false, ref: c.ref, fails: 0, failed: '' }; clipCache.set(c.id, e); }
  e.ref = c.ref;
  if (e.key !== key && e.want !== key) {
    e.want = key;
    e.fails = 0;
    clearTimeout(e.timer);
    const ent = e, id = c.id;
    const fire = () => {
      if (gestureOpen() || ent.busy) { ent.timer = window.setTimeout(fire, 120); return; }
      const k = ent.want; ent.busy = true;
      be().clipPeaks(id)
        .then(p => { if (clipCache.get(id) === ent && ent.want === k) { ent.key = k; ent.fails = 0; setRendered(ent, p); setVersion(x => x + 1); } })
        .catch(err => {
          console.warn('[wave] clip_peaks', id, err);
          // a failed render is not the current one: try it again later, a bounded number of times
          if (clipCache.get(id) !== ent || ent.want !== k) return;
          ent.fails++;
          if (ent.fails >= RETRY_ATTEMPTS) { ent.failed = k; ent.key = ''; ent.pk = null; setVersion(x => x + 1); }
        })
        .finally(() => {
          ent.busy = false;
          // an entry dropped meanwhile (project closed, source relinked, edits undone) asks no more
          if (clipCache.get(id) !== ent || ent.want === ent.key || ent.want === ent.failed) return;
          ent.timer = window.setTimeout(fire, ent.fails ? retryDelay(ent.fails) : 60);
        });
    };
    e.timer = window.setTimeout(fire, 90);
  }
  return e.pk ?? getPeaks(c.ref, c.norm, c.rev);
}

/** True while the rendered peaks of a tuned clip lag behind its current edits (engine re-rendering). */
export function clipPeaksPending(c: Clip): boolean {
  if (tuneIsNeutral(c.tune)) return false;
  const e = clipCache.get(c.id);
  const key = clipKey(c);
  return !e || (e.key !== key && e.failed !== key);
}
