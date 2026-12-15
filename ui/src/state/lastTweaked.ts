import type { AutoTarget, Id, Op, PluginParam, Project } from '../api/types';
// Last tweaked (issue #360): the app remembers the control the user changed last — a built-in knob
// or fader, or a hosted plugin parameter — so one click on the toolbar's "Last tweaked" item (or
// Ctrl+Shift+E) makes an automation clip for it, like FL's Tools → Last tweaked.
//
// The record is session-only UI state: never in the project, no undo, cleared when another project
// opens (its ids would point at the wrong things). Only the created clip is project state. When the
// project's lanes are inserted, moved or swapped, track ids follow their slot — the record follows
// the lane, exactly like the engine's own track-volume automations are remapped.
import { createRoot } from 'solid-js';
import { createSignal, effect } from '../lib/reactive';
import { pluginHostId, targetKey } from '../lib/automation';
import { be } from '../api/backend';
import { onArrangementChange, S } from './store';
import { openEditors, pluginOf } from './pluginWindows';

/** What it takes to make the automation clip again: the target, plus what a hosted plugin's
 * parameter needs beyond the project (`current` is its live normalized value, `paramLabel`
 * its name — the project does not know plugin parameter names). */
export interface LastTweaked {
  target: AutoTarget;
  color?: string;
  /** A plugin parameter's value at the tweak (built-in controls read theirs from the project). */
  current?: number;
  paramLabel?: string;
}

/** Equal records tell nothing new: the same control at the same value (a drag's hundred moves
 * between two value changes, a re-note through a second entry point) must not re-render the chip. */
const sameNote = (a: LastTweaked | null | undefined, b: LastTweaked | null | undefined) =>
  (!a && !b)
  || (!!a && !!b && targetKey(a.target) === targetKey(b.target) && a.current === b.current && a.paramLabel === b.paramLabel && a.color === b.color);

const [last, setLast] = createSignal<LastTweaked | null>(null, { equals: sameNote });

/** The control tweaked last, or null before the first tweak of this session. */
export const lastTweaked = () => last();

/** The global-only selection targets are bindings, not controls a clip can follow. */
const notAutomatable = (t: AutoTarget | null): t is null | Extract<AutoTarget, { kind: 'selChanVol' | 'selChanPan' }> =>
  t == null || t.kind === 'selChanVol' || t.kind === 'selChanPan';

/** Remember `target` as the control tweaked last. Ungated: it records while stopped, playing and
 * recording alike (capture deciding otherwise is the record filter's business, not this one).
 * A re-note of the same control keeps what the first one knew (a knob's clip colour, a plugin
 * parameter's name and value) unless the call says better. */
export function noteLastTweaked(target: AutoTarget | null, opts?: { current?: number; paramLabel?: string; color?: string }): void {
  if (notAutomatable(target)) return;
  // the poll compares against the values it last saw: a value the UI itself wrote (the parameter
  // list's `set`, a capture drag's last move) must become the new baseline, or the next read would
  // replay the write as if a hand in the plugin's window had made it
  if ((target.kind === 'plugin' || target.kind === 'pluginInst') && opts?.current != null) {
    const snap = seen.get(pluginHostId(target));
    if (snap?.has(target.paramId)) snap.set(target.paramId, opts.current);
  }
  setLast(prev => {
    const keep = prev && targetKey(prev.target) === targetKey(target) ? prev : null;
    return { target, color: opts?.color ?? keep?.color, current: opts?.current ?? keep?.current, paramLabel: opts?.paramLabel ?? keep?.paramLabel };
  });
}

/** The project changed: ids the record holds belong to the previous project now. */
export function clearLastTweaked(): void {
  setLast(null);
}

// ---- lane inserts, moves and swaps ----
//
// Track ids belong to their slot: inserting a lane above, moving or swapping lanes re-homes the
// lane contents under other ids, and the engine remaps every track-volume automation it holds to
// follow its lane. The record follows the same way, judged from the very ops that do the work:
// a putAutomation whose previous target was another id IS that remap, exact for every op shape;
// an insert (the only shape that mints a fresh id) shifts every lane from the insert slot down,
// and the mapping follows from the project before the edit alone.

/** Follow lane moves: the same remap the project's own track-volume automations get. */
function watchLaneMoves(): void {
  onArrangementChange((ops, before) => {
    if (!ops) return;
    const map = new Map<Id, Id>();
    const putTracks = ops.filter((op): op is Extract<Op, { op: 'putTrack' }> => op.op === 'putTrack');
    for (const op of ops) {
      if (op.op !== 'putAutomation') continue;
      const was = before.automations?.find(a => a.id === op.automation.id);
      if (was?.target.kind === 'trackVol' && op.automation.target.kind === 'trackVol') map.set(was.target.id, op.automation.target.id);
    }
    // an insert mints a fresh id (moves and swaps re-home lanes under existing ids only)
    const fresh = putTracks.find(op => !before.tracks.some(t => t.id === op.track.id));
    if (fresh) {
      const i = before.tracks.findIndex(t => putTracks.some(op => op.track.id === t.id));
      const n = before.tracks.length;
      for (let k = i; k >= 0 && k < n; k++) map.set(before.tracks[k].id, k + 1 < n ? before.tracks[k + 1].id : fresh.track.id);
    }
    if (!map.size) return;
    // one mapping application: the record's lane moves to where THIS edit re-homes it (never chained)
    setLast(prev => {
      if (!prev || prev.target.kind !== 'trackVol') return prev;
      const to = map.get(prev.target.id);
      return to != null && to !== prev.target.id ? { ...prev, target: { kind: 'trackVol', id: to } } : prev;
    });
  });
}
watchLaneMoves();

// ---- knobs turned in a plugin's own window ----
//
// Those tweaks happen in the plugin's own process: nothing reports them one by one. But a
// parameter list read (`pluginParams`) drains what the plugin pushed back, so polling it while
// a plugin window is open sees the value move — the same thing the generic parameter list does
// to follow along (FxWindow's one-second poll). A parameter an envelope's clip drives while the
// song plays is skipped: its movement is the automation, not the user's hand.

/** Values seen per plugin, so a tick only notes what moved since the last one. */
const seen = new Map<Id, Map<number, number>>();
/** Injectable for tests; the real read goes to the engine (which drains the plugin's feedback). */
let readParams: (id: Id) => Promise<PluginParam[]> = id => be().pluginParams(id);
/** The live parameter list of a hosted plugin — the poll's read, and the one the create act
 * refreshes a plugin parameter's value with before it makes the clip. */
export const readPluginParams = (id: Id): Promise<PluginParam[]> => readParams(id);
/** Test hook: swap the parameter read the poll and the create act use. Returns the previous reader. */
export function setParamsReaderForTests(fn: ((id: Id) => Promise<PluginParam[]>) | null): (id: Id) => Promise<PluginParam[]> {
  const prev = readParams;
  readParams = fn ?? (id => be().pluginParams(id));
  return prev;
}

/** The target keys whose envelope a clip actually plays (a clip-less envelope drives nothing). */
function drivenKeys(p: Project): Set<string> {
  const clips = new Set(p.clips.filter(c => c.kind === 'auto' && !c.muted).map(c => c.ref));
  const out = new Set<string>();
  for (const a of p.automations ?? []) if (clips.has(a.id)) out.add(targetKey(a.target));
  return out;
}

/** One poll over `ids` (the plugins whose own window is open): seed on first sight, then note
 * every parameter whose value moved. Snapshots of plugins that are no longer open are dropped,
 * so a reopened window re-seeds instead of replaying a stale diff. A failed read (the window
 * may be closing) drops that plugin's snapshot; the next tick re-seeds. */
export async function editorTick(ids: readonly Id[]): Promise<void> {
  const open = new Set(ids);
  for (const id of [...seen.keys()]) if (!open.has(id)) seen.delete(id);
  const driven = S.transport.playing ? drivenKeys(S.project) : null;
  for (const id of ids) {
    const params = await readParams(id).catch(() => null);
    if (!params) {
      seen.delete(id);
      continue;
    }
    const before = seen.get(id);
    if (!before) {
      seen.set(id, new Map(params.map(p => [p.id, p.value])));
      continue;
    }
    for (const p of params) {
      const was = before.get(p.id);
      before.set(p.id, p.value);
      if (was === undefined || Math.abs(p.value - was) < 1e-9) continue;
      const target = pluginTarget(id, p.id);
      // an automated parameter's movement while playing is the envelope's, not the user's
      if (driven?.has(targetKey(target))) continue;
      noteLastTweaked(target, { current: p.value, paramLabel: p.name });
    }
  }
}
const pluginTarget = (id: Id, paramId: number): AutoTarget => {
  const pl = pluginOf(id);
  return pl?.instrument ? { kind: 'pluginInst', chanId: id, paramId } : { kind: 'plugin', fxId: id, paramId };
};

// A freshly opened plugin window seeds at once — before a hand can reach its knobs — instead of
// at the next tick, so an edit made right after opening is seen as a change, not as the baseline.
createRoot(() => effect(() => {
  const fresh = [...openEditors()].filter(id => !seen.has(id));
  if (fresh.length) void editorTick(fresh);
}));

if (typeof window !== 'undefined' && typeof window.setInterval === 'function') {
  window.setInterval(() => { const ids = [...openEditors()]; if (ids.length) void editorTick(ids); }, 1000);
}
