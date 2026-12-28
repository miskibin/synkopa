// The engine's state, mirrored. Rust owns the project and undo; this store holds the latest
// StateDto plus local optimistic edits (applied immediately so drags feel instant).
//
// Solid 2: the project lives twice. `S.project` is the reactive store the views read; `M` is a
// plain copy of the same data that only this module writes (every edit is applied to both, and an
// engine state is diffed against `M`). `M` gives what Solid 1's `unwrap` gave for free and Solid 2
// has no public equivalent of: the current project as plain objects, read without a proxy per
// field (`rawOf`, `plain`, `plainNotes`, the arrangement listeners, the canvas views). It also lets
// `replaceState` write only what changed, in place, so store items keep their identity and a held
// reference stays live (Solid 2's `reconcile` swaps in the engine's objects instead: a reference
// taken before reads stale data afterwards). `M` never shares an object with the store.
import { $PROXY, createMemo, createRoot, snapshot, untrack } from 'solid-js';
import type { Catalog, Channel, Clip, Fx, Id, Insert, MidiMap, Op, Project, StateDto, TransportDto } from '../api/types';
import { projectEq as same } from '../lib/projectEq';
import { applyOp, checkClips, finishBatch, innerIds, storedClip, writeClips } from '../lib/applyOps';
import { linkedLanes, releaseEndedLinks, syncInstrumentTracks } from '../lib/instrumentTracks';
import { copyClip } from '../lib/clipOps';
import { compExtent } from '../lib/comp';
import { batch, createSignal, createStore } from '../lib/reactive';
import { audibleInserts } from '../lib/routing';
import { isDefaultInsertName } from '../lib/mixer';
import { copyPattern, followChanges, type FollowReport } from '../lib/pattern';
import { dropSourcePeaks } from './peaks';
import { U } from './ui';

export interface EngineState {
  ready: boolean;
  project: Project;
  revision: number;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  transport: TransportDto;
  path: string | null;
  dirty: boolean;
  catalog: Catalog | null;
  /** Comp id → take auditioned instead of the comp (live only). */
  audition: Record<string, Id>;
  /** Clip id → stretch status: being rendered (`''`) or failed (the message). Live only. */
  stretching: Record<string, string>;
  /** Source id → why its audio is not loaded (it plays silence until relinked). */
  missing: Record<string, string>;
  /** Fx id → why its hosted plugin did not load (the slot passes audio through; its data is kept). */
  fxErrors: Record<string, string>;
  /** Plugin effects whose loaded instance has a sidechain input (`StateDto.fxSidechain`). Live only. */
  fxSidechain: Id[];
  /** Automation ids a manual tweak overrode while playing (knobs show the override; re-enable or stop clears). */
  overriddenAutos: Id[];
  /** Frames between the timeline and the speakers (the applied plugin delay compensation). Live only. */
  playbackLatency: number;
  /** The same, in ms at the audio sample rate. */
  playbackLatencyMs: number;
  /** Delaying effects (look-ahead, hosted plugins): fx id → ms. Live only. */
  fxLatencyMs: Record<string, number>;
  /** The app-level global MIDI links (they survive projects; `global-midi-maps.json`).
   * Not part of the project: no undo, no revision, loaded at boot and replaced on set. */
  globalMaps: MidiMap[];
}

const emptyProject = (): Project => ({ version: 2, bpm: 128, tracks: [], inserts: [], patterns: [], sources: [], clips: [], loop: null, nextId: 1 });

export const [S, setS] = createStore<EngineState>({
  ready: false, project: emptyProject(), revision: 0, canUndo: false, canRedo: false, undoLabel: null, redoLabel: null,
  transport: { playing: false, rec: false, monitor: false, metro: false, countIn: true, startBeat: 0, recAudio: true, recNotes: true, recQuantize: 0, recAutomation: true, recAutoLatch: false },
  path: null, dirty: false, catalog: null, audition: {}, stretching: {}, missing: {}, fxErrors: {}, fxSidechain: [], overriddenAutos: [], playbackLatency: 0, playbackLatencyMs: 0, fxLatencyMs: {}, globalMaps: [],
});

/** The project as plain objects, equal to `S.project` (see the header). Read only: never mutate it. */
let M: Project = emptyProject();

function stretchStatus(dto: StateDto): Record<string, string> {
  const out: Record<string, string> = { ...(dto.stretchErrors ?? {}) };
  for (const id of dto.stretching ?? []) out[id] = '';
  return out;
}

/**
 * Bumped on every change to the project (local edit or engine state). Canvas views that draw
 * whole lists (clips, patterns, automations) depend on this one signal instead of subscribing
 * to every field of every item, which cost ~7 ms per clip move on a 1400-clip song.
 */
const [projVersion, setProjVersion] = createSignal(0);
export { projVersion };
/**
 * Like `projVersion`, but not bumped by changes (local edits or engine states) that only touch the
 * mixer, the notebook or the loop range (effects, inserts, lyrics): the arrangement canvases
 * (playlist, pattern editor) skip a full redraw when an effect is added, bypassed or tweaked.
 */
const [arrVersion, setArrVersion] = createSignal(0);
export { arrVersion };
/** For pattern editors that draw from the plain notes and channel settings. */
const [patternDataVersion, setPatternDataVersion] = createSignal(0);
export { patternDataVersion };
const bumpProject = (arrangement: boolean, patternData: boolean) => batch(() => {
  setProjVersion(v => v + 1);
  if (arrangement) setArrVersion(v => v + 1);
  if (patternData) setPatternDataVersion(v => v + 1);
});
const PATTERN_DATA_OPS = new Set<Op['op']>(['putPattern', 'removePattern', 'transformNotes', 'putChannel', 'removeChannel', 'removeSource']);
const MIXER_ONLY = new Set<Op['op']>(['putFx', 'removeFx', 'moveFx', 'putInsert', 'removeInsert', 'moveInsert', 'putNotebook']);
/** Not mixer edits, but nothing an arrangement canvas draws from the clip list either: the loop
 *  range is read directly by the views that show it (a loop drag must not redraw every clip). */
const NOT_ARRANGEMENT = new Set<Op['op']>([...MIXER_ONLY, 'setLoop', 'putMarker', 'removeMarker', 'setTempoPoints', 'setSigPoints', 'setCcMaps']);

type ChangedClip = { index: number; before: Clip; after: Clip };

/** A small engine update can reuse the same damage rectangles as a local clip edit. Adding,
 * removing or reordering clips (z-order), or editing comp lanes, needs the full redraw path. */
function clipChanges(before: Clip[], after: Clip[]): ChangedClip[] | undefined {
  if (before.length !== after.length) return;
  const changes: ChangedClip[] = [];
  for (let i = 0; i < before.length; i++) {
    const a = before[i], b = after[i];
    if (a.id !== b.id) return;
    if (same(a, b)) continue;
    if (a.kind === 'comp' || b.kind === 'comp' || changes.length === 16) return;
    changes.push({ index: i, before: a, after: b });
  }
  return changes;
}

/**
 * Told about every arrangement change before it is applied: the local ops (with the project as it
 * is before them, plain), or `null` when the whole project was replaced from the engine. The
 * playlist uses it to repaint only the clips an edit touched instead of the whole view.
 */
export type ArrangementListener = (ops: readonly Op[] | null, before: Project, changedClips?: readonly ChangedClip[]) => void;
const arrListeners = new Set<ArrangementListener>();
export function onArrangementChange(f: ArrangementListener): () => void {
  arrListeners.add(f);
  return () => { arrListeners.delete(f); };
}
const tellArrangement = (ops: readonly Op[] | null, changedClips?: readonly ChangedClip[]) => {
  if (!arrListeners.size) return;
  for (const f of arrListeners) f(ops, M, changedClips);
};

// ---- plain copies ----
type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => v !== null && typeof v === 'object';
const isProxy = (v: unknown): boolean => isObj(v) && !!(v as Record<symbol, unknown>)[$PROXY];

/**
 * An item of `M` and where it is in the project: `list[i]`, or `list[i][sub][j]` for an effect or a
 * take (the same place in `S.project` holds its store proxy). Flat fields, no array per item: the
 * index is rebuilt on the first lookup after every edit (a drag frame).
 */
interface Indexed { r: object; list: string; i: number; sub: string | null; j: number }
/**
 * Project items by id: rebuilt on the first lookup after a change of `M`. New ids come from one
 * counter (`nextId`), but a project can still use one id in several lists (the engine's demo song
 * numbers its patterns, clips and inserts from 1 each), so an id can hold several places.
 */
let byId: Map<Id, Indexed | Indexed[]> | null = null;
/**
 * Store proxy of a project item → its object in `M`, filled by `rawOf` once the proxy was found at
 * that object's place in `S.project` (so a hit needs no check). Valid while `M` is unchanged: it is
 * dropped with the id index by `mChanged`, which every writer of `M` calls.
 */
let rawCache = new WeakMap<object, object>();
/** `M` (and the store's project) change: the id index and the `rawOf` cache are stale. */
function mChanged(): void {
  byId = null;
  rawCache = new WeakMap();
}
function idIndex(): Map<Id, Indexed | Indexed[]> {
  if (byId) return byId;
  const m = new Map<Id, Indexed | Indexed[]>();
  const add = (xs: readonly { id: Id }[] | undefined, list: string, i = -1, sub: string | null = null) => {
    if (xs) for (let k = 0; k < xs.length; k++) {
      const e: Indexed = sub ? { r: xs[k], list, i, sub, j: k } : { r: xs[k], list, i: k, sub, j: -1 };
      const was = m.get(xs[k].id);
      m.set(xs[k].id, was === undefined ? e : Array.isArray(was) ? (was.push(e), was) : [was, e]);
    }
  };
  add(M.tracks, 'tracks'); add(M.inserts, 'inserts'); M.inserts.forEach((ins, i) => add(ins.fx, 'inserts', i, 'fx'));
  add(M.patterns, 'patterns'); add(M.sources, 'sources'); add(M.clips, 'clips');
  add(M.automations, 'automations'); add(M.channels, 'channels'); add(M.notebook?.pages, 'notebook.pages');
  if (M.comps) { add(M.comps, 'comps'); M.comps.forEach((c, i) => add(c.takes, 'comps', i, 'takes')); }
  return (byId = m);
}
/** The store proxy at an indexed item's place in `S.project` (read untracked by the caller). */
function storeAt(e: Indexed): unknown {
  const p = S.project as unknown as Obj;
  const xs = (e.list === 'notebook.pages' ? (p.notebook as Obj | undefined)?.pages : p[e.list]) as Obj[] | undefined;
  const x = xs?.[e.i];
  return e.sub ? (x?.[e.sub] as Obj[] | undefined)?.[e.j] : x;
}
const sameKeys = (a: object, b: object) => {
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every(k => k in b);
};

/**
 * The plain, current data behind store data (Solid 1's `unwrap`): `S.project` and its items with
 * an id come from `M` without a copy (read only: never mutate them); anything else in a store is
 * copied (`snapshot`, a walk of it); plain data comes back as is. Does not track.
 * A project item's proxy seen before (and `S.project`) is a WeakMap hit until the next change.
 */
export function rawOf<T>(x: T): T {
  if (!isObj(x)) return x;
  const hit = rawCache.get(x);
  if (hit) return hit as T;
  if (!isProxy(x)) return x;
  return untrack(() => {
    if ((x as unknown) === S.project) { rawCache.set(x, M); return M as T; }
    const id = (x as Obj).id;
    if (typeof id === 'number') {
      const hit = idIndex().get(id);
      const es = hit === undefined ? [] : Array.isArray(hit) ? hit : [hit];
      // the store's own item at one of the id's places: certain, and cached
      for (const e of es) if (Array.isArray(e.r) === Array.isArray(x) && storeAt(e) === x) { rawCache.set(x, e.r); return e.r as T; }
      // A detached store draft can share an id and every key with a live item
      // but hold different values. Only substitute the live read-only object
      // when the snapshot really matches; never cache this foreign proxy.
      if (es.length) {
        const copy = snapshot(x);
        for (const e of es) if (Array.isArray(e.r) === Array.isArray(copy) && sameKeys(e.r, copy as object) && same(e.r, copy)) return e.r as T;
        return copy;
      }
    }
    // a list of items with ids (clips, tracks): each from `M`; else one copy (notes, points)
    if (Array.isArray(x) && x.length && typeof (x[0] as Obj | undefined)?.id === 'number') return x.map(rawOf) as T;
    return snapshot(x);
  });
}

/**
 * A plain deep copy (JSON semantics) of store data or of anything built from it. Store data is
 * copied from `M` (the native fast path, instead of a proxy trap and a tracked read per field:
 * ~0.5 s per drag on a 2000-note pattern); a fresh container that holds proxies is unwrapped item
 * by item.
 */
export function plain<T>(v: T): T {
  if (v === undefined) return v;
  const r = rawOf(v);
  return JSON.parse(r !== v ? JSON.stringify(r) : JSON.stringify(v, (_k, x) => rawOf(x)));
}

/** A copy of notes (flat objects) taken from the store or built from its notes: a spread per note, ~10× faster than `plain`. */
export function plainNotes<T extends object>(notes: readonly T[]): T[] {
  return rawOf(notes).map(n => ({ ...rawOf(n) }));
}

// ---- ids ----
let localNext = 1;
/** Allocate a new id (project.nextId, increased locally). */
export function allocId(): Id {
  const id = Math.max(localNext, M.nextId);
  localNext = id + 1;
  return id;
}

// ---- replacing from the engine ----
/** A copy for the store: an object handed to it must never be one of `M`'s. */
function own<T>(v: T): T {
  if (!isObj(v)) return v;
  if (Array.isArray(v)) {
    const n = v.length, out = new Array(n);
    for (let i = 0; i < n; i++) out[i] = own(v[i]);
    return out as unknown as T;
  }
  if (ArrayBuffer.isView(v)) return structuredClone(v);
  const out: Obj = {};
  for (const k in v) out[k] = own(v[k]);
  return out as unknown as T;
}
/**
 * Write into the draft `d[key]` what changed from `prev` (what it holds, as plain data) to `next`:
 * Solid 1's `reconcile(next, { key: 'id', merge: true })`. Objects with the same id (or both
 * without one) are merged in place, so they keep their identity; arrays of items with ids are
 * reordered by id; anything else is replaced. Only changed leaves are written (and notify).
 */
function mergeInto(d: Obj, key: string | number, prev: unknown, next: unknown): void {
  if (prev === next) return;
  if (!isObj(prev) || !isObj(next) || Array.isArray(prev) !== Array.isArray(next) || (!Array.isArray(next) && prev.id !== next.id)) {
    if (next === undefined) delete d[key]; else d[key] = own(next);
    return;
  }
  let dd: Obj | undefined;
  const draft = () => (dd ??= d[key] as Obj);
  if (Array.isArray(next)) {
    const p = prev as unknown as unknown[], n = next as unknown[];
    let aligned = p.length === n.length;
    if (aligned) for (let i = 0; i < n.length; i++) { const a = p[i], b = n[i]; if (isObj(a) && isObj(b) && a.id !== b.id) { aligned = false; break; } }
    const keyed = !aligned && n.length > 0 && n.every(x => isObj(x) && x.id != null);
    if (!keyed) {
      // positional (Solid 1 too, when the items have no ids): merge the common part, then grow or cut
      const common = Math.min(p.length, n.length);
      for (let i = 0; i < common; i++) if (p[i] !== n[i] && !same(p[i], n[i])) mergeInto(draft(), i, p[i], n[i]);
      if (n.length > p.length) for (let i = p.length; i < n.length; i++) (draft() as unknown as unknown[])[i] = own(n[i]);
      else if (n.length < p.length) (draft() as unknown as unknown[]).length = n.length;
      return;
    }
    // keyed: items keep their store identity by id, in the new order
    const at = new Map<unknown, number>();
    p.forEach((x, i) => { if (isObj(x) && x.id != null && !at.has(x.id)) at.set(x.id, i); });
    const dArr = draft() as unknown as unknown[];
    const order = n.map(x => at.get((x as Obj).id));
    d[key] = n.map((x, i) => (order[i] !== undefined ? dArr[order[i]!] : own(x)));
    dd = undefined;
    n.forEach((x, i) => { const j = order[i]; if (j !== undefined && !same(p[j], x)) mergeInto(draft(), i, p[j], x); });
    return;
  }
  for (const k of Object.keys(next)) { const a = prev[k], b = next[k]; if (a !== b && !same(a, b)) mergeInto(draft(), k, a, b); }
  for (const k of Object.keys(prev)) if (next[k] === undefined && prev[k] !== undefined) delete draft()[k];
}
/** Replace the transport or a live-only map (`audition`, `missing`, ...) in place, its removed keys too. */
function setLive<K extends 'transport' | 'audition' | 'stretching' | 'missing' | 'fxErrors' | 'fxSidechain' | 'overriddenAutos' | 'playbackLatency' | 'playbackLatencyMs' | 'fxLatencyMs'>(key: K, next: EngineState[K]) {
  const prev = untrack(() => snapshot(S[key]));
  if (!same(prev, next)) setS(d => { mergeInto(d as unknown as Obj, key, prev, next); });
}
function setMeta(dto: StateDto) {
  setS({ revision: dto.revision, canUndo: dto.canUndo, canRedo: dto.canRedo, undoLabel: dto.undoLabel ?? null, redoLabel: dto.redoLabel ?? null, path: dto.path, dirty: dto.dirty, ready: true });
  setLive('transport', dto.transport);
  setLive('audition', dto.audition ?? {});
  setLive('stretching', stretchStatus(dto));
  setLive('missing', dto.missing ?? {});
  setLive('fxErrors', dto.fxErrors ?? {});
  setLive('fxSidechain', dto.fxSidechain ?? []);
  setLive('overriddenAutos', dto.overriddenAutos ?? []);
  setLive('playbackLatency', dto.playbackLatency ?? 0);
  setLive('playbackLatencyMs', dto.playbackLatencyMs ?? 0);
  setLive('fxLatencyMs', dto.fxLatencyMs ?? {});
}

/** Project fields no arrangement canvas draws from (what `NOT_ARRANGEMENT` ops change, and the id counter). */
const NOT_ARRANGEMENT_KEYS = new Set<string>(['inserts', 'notebook', 'loop', 'nextId', 'tempoPoints', 'ccMaps'] satisfies (keyof Project)[]);

export function replaceState(dto: StateDto) {
  const old = M as unknown as Obj, next = dto.project as unknown as Obj;
  // Most engine states are the reply to an edit already applied here, or carry only a mixer change:
  // only the fields that differ are merged and announced, so the arrangement canvases are not
  // redrawn in full (and nothing re-runs) for a state that does not change what they draw.
  const changed: string[] = [];
  for (const k of new Set([...Object.keys(old), ...Object.keys(next)])) if (old[k] !== next[k] && !same(old[k], next[k])) changed.push(k);
  const arrangement = changed.some(k => !NOT_ARRANGEMENT_KEYS.has(k));
  const changedClips = changed.length === 1 && changed[0] === 'clips' ? clipChanges(M.clips, dto.project.clips) : undefined;
  if (arrangement) tellArrangement(null, changedClips);
  // a relink (or its undo) gives a source other audio under the same id: its waveform is redrawn
  const was = new Map(M.sources.map(s => [s.id, s.path]));
  for (const s of dto.project.sources) { const p = was.get(s.id); if (p != null && p !== s.path) dropSourcePeaks(s.id); }
  mChanged();
  // `M` keeps its own objects where nothing changed: what was read from it (a canvas's lookup
  // tables, kept while `arrVersion` holds) stays current, and the previous project is not kept alive
  const kept: Obj = { ...next };
  for (const k of Object.keys(old)) if (!changed.includes(k)) kept[k] = old[k];
  M = kept as unknown as Project;
  batch(() => {
    if (changedClips) {
      // The scan above already proved every other clip equal and at the same index.
      setS(d => {
        const clips = d.project.clips as unknown as Obj;
        for (const c of changedClips) mergeInto(clips, c.index, c.before, c.after);
      });
    } else if (changed.length) {
      setS(d => { const p = d.project as unknown as Obj; for (const k of changed) mergeInto(p, k, old[k], next[k]); });
    }
    mChanged(); // nothing cached while the store was half merged
    if (changed.length) bumpProject(arrangement, changed.includes('patterns') || changed.includes('channels'));
    setMeta(dto);
  });
  localNext = Math.max(localNext, dto.project.nextId);
}

/** Everything but the project (whose edits are already applied locally). */
export function replaceMeta(dto: StateDto) {
  batch(() => setMeta(dto));
  localNext = Math.max(localNext, dto.project.nextId);
}

// ---- optimistic local application (mutates in place so identities and signals stay fine-grained) ----
// Every op is applied once, to the plain mirror `M`, by the port the mock backend runs and the
// engine's fixtures pin (lib/applyOps.ts); the store then takes over what came out different. An op
// the engine would refuse changes nothing here (its reply says why). storeParity.test.ts replays the
// fixtures through this path.

/** Clips are the hot path (a drag frame): each edited one is resolved once and only its changed
 *  fields are written, including deletions when an edit resets an optional property. */
function putClips(draft: Project, clips: Clip[]) {
  try { checkClips(M, clips); } catch { return; }
  writeClips(M.clips, clips, (c, i) => {
    const clip = storedClip(c);
    if (i < 0) {
      draft.clips.push(copyClip(clip));
      M.clips.push(clip);
    } else {
      const current = M.clips[i] as unknown as Obj, next = clip as unknown as Obj;
      const target = draft.clips[i] as unknown as Obj;
      for (const k in current) if (!(k in next)) { delete target[k]; delete current[k]; }
      for (const k in next) if (!same(current[k], next[k])) {
        target[k] = own(next[k]);
        current[k] = next[k];
      }
    }
    const top = Math.max(clip.id, clip.group ?? 0);
    if (top >= M.nextId) draft.nextId = M.nextId = top + 1;
  });
}

type NoteOp = Extract<Op, { op: 'putPattern' | 'transformNotes' }>;

/** Fit, transform and follow clips once on plain data. The draft gets its own detached
 * notes while the pattern object and unchanged metadata stay live for Browser rows. */
function editPattern(draft: Project, op: NoteOp) {
  const id = op.op === 'putPattern' ? op.pattern.id : op.pattern;
  const i = M.patterns.findIndex(p => p.id === id);
  const { notes: _oldNotes, ...before } = M.patterns[i] ?? {};
  try { applyOp(M, op); } catch { return; }
  if (draft.nextId !== M.nextId) draft.nextId = M.nextId;
  if (i < 0) {
    draft.patterns.push(copyPattern(M.patterns[M.patterns.length - 1]));
    return;
  }
  const { notes, ...after } = M.patterns[i];
  draft.patterns[i].notes = notes.map(n => ({ ...n }));
  mergeInto(draft.patterns as unknown as Obj, i, before, after);
  if (before.len !== after.len) M.clips.forEach((c, j) => {
    if (c.kind === 'pat' && c.ref === id) draft.clips[j].len = c.len;
  });
}

type OtherOp = Exclude<Op, NoteOp | { op: 'putClips' }>;
/** The project lists an op writes into in place: copied first, so the change can be told. A list it
 *  replaces, or a plain field, needs no entry (storeParity.test.ts fails on a missing one). */
const WRITES: Record<OtherOp['op'], readonly (keyof Project)[]> = {
  removeClips: [], putTrack: ['tracks'], removeTrack: ['tracks', 'clips'],
  putInsert: ['inserts'], removeInsert: ['inserts', 'tracks', 'clips', 'channels'], moveInsert: ['inserts'],
  putFx: ['inserts'], removeFx: ['inserts'], moveFx: ['inserts'], editPatch: ['inserts'],
  putChannel: ['channels'], removeChannel: ['patterns', 'clips', 'channels'], removePattern: ['channels'],
  putSource: ['sources'], removeSource: ['patterns', 'clips', 'comps', 'channels'],
  putComp: ['comps', 'clips'], removeComp: ['comps', 'clips'],
  putAutomation: ['automations'], removeAutomation: [], editTune: ['clips'],
  putNotebook: ['notebook'], putMarker: ['markers'], removeMarker: ['markers'],
  setBpm: ['clips'], setTempoPoints: [], setSigPoints: [], setLoop: [], setKey: [], setCcMaps: [], setMaskIgnore: [], setProjectMeta: [],
};
/** Runs `edit` on `M` and brings the draft in step with it. A refused edit leaves both as they were.
 *  Returns the project fields that changed. */
function mirrored(draft: Project, writes: readonly (keyof Project)[], edit: () => void): string[] {
  const was = { ...M } as unknown as Obj;
  for (const k of writes) was[k] = own(was[k]);
  const now = M as unknown as Obj;
  try { edit(); } catch {
    for (const k of Object.keys(now)) if (!(k in was)) delete now[k];
    Object.assign(now, was);
    return [];
  }
  const changed: string[] = [];
  for (const k of new Set([...Object.keys(was), ...Object.keys(now)])) {
    if (was[k] !== now[k] && !same(was[k], now[k])) { mergeInto(draft as unknown as Obj, k, was[k], now[k]); changed.push(k); }
  }
  return changed;
}
/** `M` must not share objects with an op the caller may keep. */
const copyOp = (op: OtherOp): OtherOp => {
  try { return structuredClone(op); } catch { return plain(op); } // an op holding store proxies
};
/** Ops that cannot change what the end of a batch looks at (clip groups, folded tracks, frozen
 *  channels, what drives a Patcher's modules): knob and fader drags skip it. */
const NO_FINISH = new Set<Op['op']>(['putFx', 'moveFx', 'putInsert', 'moveInsert', 'putNotebook', 'setLoop', 'putMarker', 'removeMarker', 'setTempoPoints', 'setSigPoints', 'setCcMaps', 'setKey', 'setProjectMeta', 'setMaskIgnore', 'putAutomation', 'putSource']);

/**
 * Told when a local edit changed a pattern's length and with it the Playlist clips that show it
 * (they follow it, or stop at the next clip): the edit may come from a view that hides the Playlist.
 */
export type FollowListener = (reports: FollowReport[]) => void;
const followListeners = new Set<FollowListener>();
export function onPatternFollow(f: FollowListener): () => void {
  followListeners.add(f);
  return () => { followListeners.delete(f); };
}
/** The patterns whose notes or length `ops` may change, with their length now; null if none. */
function patternLens(ops: readonly Op[]): Map<Id, number> | null {
  let out: Map<Id, number> | null = null;
  for (const op of ops) {
    const id = op.op === 'putPattern' ? op.pattern.id : op.op === 'transformNotes' ? op.pattern : null;
    const pt = id == null ? undefined : M.patterns.find(x => x.id === id);
    if (pt && !out?.has(pt.id)) (out ??= new Map()).set(pt.id, pt.len);
  }
  return out;
}

export function applyLocal(ops: Op[]) {
  if (!ops.length) return;
  const arrangement = ops.some(op => !NOT_ARRANGEMENT.has(op.op));
  if (arrangement) tellArrangement(ops);
  // the length of the clips of edited patterns, to say which ones the edit resized
  const lens = followListeners.size ? patternLens(ops) : null;
  const clipLens = lens && new Map(M.clips.filter(c => c.kind === 'pat' && lens.has(c.ref)).map(c => [c.id, c.len]));
  // What an edit takes along without naming it (a Patcher's automation clips, a frozen channel it
  // plays): its ops do not say so to the canvases, and the engine's reply finds the mirror already
  // equal, so a full redraw is asked for here.
  let redraw = false, patternData = ops.some(op => PATTERN_DATA_OPS.has(op.op));
  // one batch: memos that follow `arrVersion` are current before any effect of the edit runs
  batch(() => {
    mChanged();
    const inner = innerIds(M), links = linkedLanes(M);
    setS(d => {
      for (const op of ops) {
        if (op.op === 'putClips') putClips(d.project, op.clips);
        else if (op.op === 'putPattern' || op.op === 'transformNotes') editPattern(d.project, op);
        else if (mirrored(d.project, WRITES[op.op], () => applyOp(M, copyOp(op))).includes('clips') && op.op !== 'removeClips') redraw = true;
      }
      const finish = ops.some(op => !NO_FINISH.has(op.op));
      if (finish || ops.some(op => op.op === 'putInsert' && M.tracks.some(t => t.instrumentChannel != null && t.insert === op.insert.id))) {
        const changed = mirrored(d.project, [], () => {
          syncInstrumentTracks(M, ops);
          releaseEndedLinks(links, M);
          if (finish) finishBatch(M, inner);
        });
        if (changed.some(k => !NOT_ARRANGEMENT_KEYS.has(k))) redraw = true;
        if (changed.includes('channels')) patternData = true;
      }
    });
    mChanged(); // nothing cached while the edit was half applied
    if (redraw) tellArrangement(null);
    bumpProject(arrangement || redraw, patternData);
    setS('dirty', true);
  });
  if (lens && clipLens!.size) {
    const reports = followChanges(lens, clipLens!, M);
    if (reports.length) for (const f of followListeners) f(reports);
  }
}

// ---- lookups ----
/** Shared by every lane header / mixer strip (each one walked the whole list per update). */
export const anyTrackSolo = createRoot(() => createMemo(() => S.project.tracks.some(t => t.solo)));
export const anyInsertSolo = createRoot(() => createMemo(() => S.project.inserts.some(x => x.id !== 0 && x.solo)));
/** The inserts heard (mute, and solo along the routing: lib/routing.ts). */
export const heardInserts = createRoot(() => createMemo(() => audibleInserts(S.project, U.patPlaying)));
/**
 * Any effect the project can name by id (crates/engine/src/fx_locate.rs `locate_fx`): a slot of
 * an insert's chain, or a module inside a Patcher (#679), with `owner` the Patcher's slot. `m` is
 * the insert whose chain holds the effect (or its Patcher): a `putFx` names it either way.
 */
export function findFx(fxId: Id): { m: Insert; f: Fx; owner?: Fx } | null {
  for (const m of S.project.inserts) {
    for (const f of m.fx) {
      if (f.id === fxId) return { m, f };
      const mod = f.patch?.modules.find(x => x.fx.id === fxId);
      if (mod) return { m, f: mod.fx, owner: f };
    }
  }
  return null;
}
// Keep engine indices (meters, automation and ops) intact. Only the public
// projections omit dedicated strips and child voices of a live Patcher.
const patchBuses = createRoot(() => createMemo(() => {
  const buses = new Map<Id, Id>();
  for (const m of S.project.inserts) for (const f of m.fx) if (f.type === 'patcher') buses.set(f.id, m.id);
  return buses;
}));
export function patchBus(c: Channel) {
  const z = c.func?.layer, owner = c.func?.patchOwner;
  return z && owner != null && patchBuses().get(owner) === z.bus ? z.bus : undefined;
}
export const publicChannels = createRoot(() => createMemo(() =>
  (S.project.channels ?? []).filter(c => patchBus(c) == null || c.func?.layer?.input === c.id)));
export const mixerInserts = createRoot(() => createMemo(() => {
  const hidden = new Set<Id>();
  for (const c of S.project.channels ?? []) {
    const bus = patchBus(c);
    if (bus != null && c.insert && c.insert !== bus) hidden.add(c.insert);
  }
  return hidden.size ? S.project.inserts.filter(m => !hidden.has(m.id)) : S.project.inserts;
}));
export const insertById = (id: Id) => S.project.inserts.find(m => m.id === id);
export const srcOf = (c: Clip) => c.kind === 'pat' ? S.project.patterns.find(p => p.id === c.ref) : c.kind === 'auto' ? S.project.automations?.find(a => a.id === c.ref) : c.kind === 'comp' ? S.project.comps?.find(a => a.id === c.ref) : S.project.sources.find(s => s.id === c.ref);
export const autoById = (id: Id) => S.project.automations?.find(a => a.id === id);
export const spb = () => 60 / S.project.bpm;
export function srcLenBeats(kind: Clip['kind'], ref: Id): number {
  if (kind === 'pat') return S.project.patterns.find(p => p.id === ref)?.len ?? 4;
  if (kind === 'comp') { const cp = S.project.comps?.find(x => x.id === ref); return cp ? compExtent(cp)[1] : 4; }
  if (kind === 'auto') return Infinity; // an envelope holds its last value: auto clips can be any length
  const s = S.project.sources.find(x => x.id === ref);
  return s ? s.dur / spb() : 4;
}
/** How long clip `c` can be, in beats: its source as the clip plays it (audio stretched). */
export function clipSrcLen(c: Clip): number {
  return srcLenBeats(c.kind, c.ref) * (c.kind === 'audio' ? c.stretch ?? 1 : 1);
}
export function insName(m: Insert): string {
  const i = mixerInserts().indexOf(m);
  // a default name ("Insert 7") is the number it was given: after a move it would name another place
  return m.id === 0 ? 'Master' : 'Ins ' + i + ' · ' + (isDefaultInsertName(m.name) || !m.name.trim() ? 'Insert ' + i : m.name);
}
export function setTransport(t: Partial<TransportDto>) { setS('transport', t); }
