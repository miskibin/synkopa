import type { AutoTarget, Id, PluginParam, Project } from '../api/types';
// Last tweaked (issue #360): the app remembers the control the user changed last — a built-in knob
// or fader, or a hosted plugin parameter — so one click on the toolbar's "Last tweaked" item (or
// Ctrl+Shift+E) makes an automation clip for it, like FL's Tools → Last tweaked.
//
// The record is session-only UI state: never in the project, no undo, cleared when another project
// opens (its ids would point at the wrong things). Only the created clip is project state. Track
// ids belong to their slot, so a track-fader record keeps a content signature of its lane and is
// dropped the moment the lane under its id is no longer that lane (inserts and moves are still
// followed exactly — see watchLaneMoves); an item that says "the control you touched last" never
// quietly names another lane.
import { createRoot } from 'solid-js';
import { createSignal, effect } from '../lib/reactive';
import { pluginHostId, targetKey } from '../lib/automation';
import { be } from '../api/backend';
import { onArrangementChange, projVersion, S } from './store';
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
  /** A track-fader record's lane content signature (name, colour, routing…): whenever the project
   * changes, the lane under the record's id must still look like this, or the record is dropped. */
  lane?: string;
}

const laneSigOf = (p: Project, id: Id): string | undefined => {
  const t = p.tracks.find(t => t.id === id);
  if (!t) return undefined;
  return JSON.stringify([t.name, t.color, t.insert, t.arm, t.muted, t.solo, !!('grouped' in t && (t as { grouped?: boolean }).grouped)]);
};

/** Equal records tell nothing new: the same control at the same value (a drag's hundred moves
 * between two value changes, a re-note through a second entry point) must not re-render the chip. */
const sameNote = (a: LastTweaked | null | undefined, b: LastTweaked | null | undefined) =>
  (!a && !b)
  || (!!a && !!b && targetKey(a.target) === targetKey(b.target) && a.current === b.current && a.paramLabel === b.paramLabel && a.color === b.color);

const [last, setLast] = createSignal<LastTweaked | null>(null, { equals: sameNote });

/** The control tweaked last, or null before the first tweak of this session. */
export const lastTweaked = () => last();

// Every tweak counts, a re-tweak of the same control too (the record itself stays equal): the
// status line shows the tweak in its slot when a tweak is newer than the last status message.
const [tweaks, setTweaks] = createSignal(0);
/** How many tweaks this session has noted: it changes on every one. */
export const tweakCount = () => tweaks();

/** The global-only selection targets are bindings, not controls a clip can follow. */
const notAutomatable = (t: AutoTarget | null): t is null | Extract<AutoTarget, { kind: 'selChanVol' | 'selChanPan' }> =>
  t == null || t.kind === 'selChanVol' || t.kind === 'selChanPan';

/** Remember `target` as the control tweaked last. Ungated: it records while stopped, playing and
 * recording alike (capture deciding otherwise is the record filter's business, not this one).
 * A re-note of the same control keeps what the first one knew (a knob's clip colour, a plugin
 * parameter's name and value) unless the call says better. */
export function noteLastTweaked(target: AutoTarget | null, opts?: { current?: number; paramLabel?: string; color?: string }): void {
  if (notAutomatable(target)) return;
  setTweaks(n => n + 1);
  // the poll compares against the values it last saw: a value the UI itself wrote (the parameter
  // list's `set`, a capture drag's last move) must become the new baseline, or the next read would
  // replay the write as if a hand in the plugin's window had made it
  if ((target.kind === 'plugin' || target.kind === 'pluginInst') && opts?.current != null) {
    const snap = seen.get(pluginHostId(target));
    if (snap?.has(target.paramId)) snap.set(target.paramId, opts.current);
  }
  setLast(prev => {
    const keep = prev && targetKey(prev.target) === targetKey(target) ? prev : null;
    return {
      target,
      color: opts?.color ?? keep?.color,
      current: opts?.current ?? keep?.current,
      paramLabel: opts?.paramLabel ?? keep?.paramLabel,
      lane: target.kind === 'trackVol' ? laneSigOf(S.project, target.id) : undefined,
    };
  });
}

/** The project changed: ids the record holds belong to the previous project now — and so do the
 * poll's per-plugin baselines (a new project may reuse a host id) and any read still in flight. */
let epoch = 0;
export const recordEpoch = (): number => epoch;
export function clearLastTweaked(): void {
  epoch++;
  seen.clear();
  setLast(null);
}

// ---- lane inserts, moves and swaps ----
//
// Inserting a lane above, moving or swapping lanes re-homes the lane contents under other ids, and
// the engine remaps every track-volume automation it holds to follow its lane. The record follows
// the same way where the ops prove the mapping (a putAutomation whose previous target was another
// id IS that remap, exact for every op shape; an insert — the only shape that mints a fresh id —
// shifts every lane from the insert slot down, derivable from the project before the edit alone).
// Everything else keeps-or-invalidates by content through the lane signature: after a move with no
// envelope to carry a remap, after an undo or redo (a whole snapshot, no ops), after a recovery —
// if the lane under the record's id is another one now, the record is dropped. Stepping aside is
// the honest answer, and a tweak brings the item back.

/** Follow lane moves where the ops prove the mapping. */
function watchLaneMoves(): void {
  onArrangementChange((ops, before) => {
    if (!ops) return;
    const map = new Map<Id, Id>();
    for (const op of ops) {
      if (op.op !== 'putAutomation') continue;
      const was = before.automations?.find(a => a.id === op.automation.id);
      if (was?.target.kind === 'trackVol' && op.automation.target.kind === 'trackVol') map.set(was.target.id, op.automation.target.id);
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

// the keep-or-invalidate judge: after every project change, the lane under the record's id must
// still have the content the record remembers
createRoot(() => effect(() => {
  projVersion(); // the judge re-runs on every project change
  setLast(prev => {
    if (!prev || prev.target.kind !== 'trackVol' || prev.lane == null) return prev;
    return laneSigOf(S.project, (prev.target as { id: Id }).id) === prev.lane ? prev : null;
  });
}));

// ---- knobs turned in a plugin's own window ----
//
// Those tweaks happen in the plugin's own process: nothing reports them one by one. But a
// parameter list read (`pluginParams`) drains what the plugin pushed back, so polling it while
// a plugin window is open sees the value move — the same thing the generic parameter list does
// to follow along (FxWindow's one-second poll). A parameter an envelope's clip actually plays
// while the song runs is skipped (a clip-less envelope drives nothing, and one a hand overrode
// rests until re-enabled): its movement is the automation, not the user's hand.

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

/** The target keys whose envelope a clip actually plays while the song runs. */
function drivenKeys(p: Project): Set<string> {
  const clips = new Set(p.clips.filter(c => c.kind === 'auto' && !c.muted).map(c => c.ref));
  const overridden = new Set(S.overriddenAutos);
  const out = new Set<string>();
  for (const a of p.automations ?? []) if (clips.has(a.id) && !overridden.has(a.id)) out.add(targetKey(a.target));
  return out;
}

/** Drop the snapshots of plugins that are no longer open, so a reopened window re-seeds instead of
 * replaying a stale diff. Separate from the tick: seeding one freshly opened editor must not prune
 * the others. */
export function pruneSeen(ids: readonly Id[]): void {
  const open = new Set(ids);
  for (const id of [...seen.keys()]) if (!open.has(id)) seen.delete(id);
}

/** One poll over `ids` (the plugins whose own window is open): seed on first sight, then note
 * every parameter whose value moved. A failed read (the window may be closing) drops that
 * plugin's snapshot; the next tick re-seeds. Abandons itself when the project switches
 * mid-read (the epoch moved): the values would name the new project's things. */
export async function editorTick(ids: readonly Id[]): Promise<void> {
  const started = epoch;
  const driven = S.transport.playing ? drivenKeys(S.project) : null;
  for (const id of ids) {
    const params = await readParams(id).catch(() => null);
    if (started !== epoch) return; // the project switched while the read was in flight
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
// Seeding only: the other editors' snapshots stay.
createRoot(() => effect(() => {
  const fresh = [...openEditors()].filter(id => !seen.has(id));
  if (fresh.length) void editorTick(fresh);
}));

if (typeof window !== 'undefined' && typeof window.setInterval === 'function') {
  window.setInterval(() => {
    const ids = [...openEditors()];
    pruneSeen(ids);
    if (ids.length) void editorTick(ids);
  }, 1000);
}
