import { be } from '../api/backend';
import type { AutoTarget, MidiMap } from '../api/types';
import { createSignal } from '../lib/reactive';
import { isPluginTarget, normalize, pluginHostId, readTarget, resolveSelTarget, targetKey } from '../lib/automation';
import { S } from './store';
import { U } from './ui';

export type ArmedCcLearn = { target: AutoTarget; label: string; anchor?: number; scope?: 'project' | 'global' };
const [ccLearning, setArmed] = createSignal<ArmedCcLearn | null>(null);
export { ccLearning };
/** Arms (or with `null` cancels) the learn. The app forwards controller moves to the UI
 * only while one is armed, so it is told here, on every change. */
export function setCcLearning(arm: ArmedCcLearn | null) {
  const was = ccLearning() != null;
  setArmed(arm);
  if (was !== (arm != null)) void be().midiLearnListen(arm != null).catch(() => {});
}
export const cancelCcLearn = () => setCcLearning(null);

/**
 * Pickup anchors of the learned CC bindings. A binding is INERT on the audio thread until
 * the UI arms its anchor — the normalized value of its parameter — so no controller move
 * can take a parameter over from a guessed position: not while a learn lands, not in the
 * window after a project opens, not on a rebuilt audio stream (the engine hands the armed
 * anchors to each new stream). Every path that makes a binding live arms it here.
 */

const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);

/** What identifies a binding: an anchor is the position of ONE binding. */
const bindingKey = (m: MidiMap) => `${m.id}:${m.cc}:${targetKey(m.target)}:${m.min}:${m.max}:${m.enabled}`;

/** The bindings that drive now: the project's maps win per CC; the app-level global maps
 * fill the CCs no enabled project map holds (FL: a project link shadows the global one
 * until it is gone). Plain objects: a store proxy does not survive a clone. */
export const activeCcMaps = (): MidiMap[] => {
  const out = (S.project.ccMaps ?? []).map(m => ({ ...m, target: { ...m.target } }));
  for (const m of S.globalMaps ?? []) {
    if (m.enabled && !out.some(x => x.enabled && x.cc === m.cc)) out.push({ ...m, target: { ...m.target } });
  }
  return out;
};

/** The active bindings by CC number (see `armArrivedCcBindings`). */
export const ccBindings = (): Map<number, string> => new Map(activeCcMaps().map(m => [m.cc, bindingKey(m)]));

/** Per CC, how many times the binding on it came, went or changed between two states. A
 *  binding removed and restored by undo has the same key as before but is another
 *  incarnation: a plugin value whose fetch is still out from before it is not applied. */
const incarnation = new Map<number, number>();

/** Arms one binding. `projRev` is the revision its value was read at: the engine drops the
 * anchor once a project was opened or created after it. A hosted plugin parameter keeps its
 * value out of the project, so it is fetched — the binding stays inert meanwhile, and is
 * re-checked after the fetch. */
export function armBinding(m: MidiMap, projRev: number) {
  const incarnationAtRead = incarnation.get(m.cc) ?? 0;
  // a global map's selected-channel target arms against the selected channel's position;
  // with none the binding is dormant and arms nothing
  const t = resolveSelTarget(S.project, m.target, U.selCh);
  if (!t) return;
  const cur = readTarget(S.project, t);
  if (cur != null) {
    const anchor = normalize(S.project, S.catalog, t, cur);
    if (Number.isFinite(anchor)) void be().armMidiCc(m.cc, clamp01(anchor), projRev);
    return;
  }
  if (!isPluginTarget(t)) return;
  void be()
    .pluginParams(pluginHostId(t))
    .then(ps => {
      const p = ps.find(q => q.id === t.paramId);
      if (!p || !Number.isFinite(p.value)) return;
      // the binding may have changed while the fetch was out (removed, re-learned, removed
      // and restored by undo, or its whole project replaced by one holding the same
      // binding): this value is then not its anchor — the flow that changed it armed its
      // own. `projRev` is the revision read BEFORE the fetch: one read now would vouch for
      // whatever project is on screen
      const live = activeCcMaps().some(q => q.enabled && q.cc === m.cc && bindingKey(q) === bindingKey(m));
      const sameIncarnation = (incarnation.get(m.cc) ?? 0) === incarnationAtRead;
      if (live && sameIncarnation) void be().armMidiCc(m.cc, clamp01(p.value), projRev);
    })
    .catch(() => {});
}

/** After a whole state landed. `prev` is the bindings' key taken before the state was
 * installed; `all` when another project replaced this one.
 *
 * On a project landing EVERY enabled binding is armed, whatever it was in the project
 * before: the engine made them all inert at the switch, so a binding the new project holds
 * unchanged would otherwise never wake up. Otherwise (the state the app boots with, a
 * binding restored by undo, one a CLI edit added, a read-back after a refusal) the bindings
 * that are new or changed since `prev` are armed — an unchanged one still holds its anchor.
 * Bindings the state took away are armed by nobody; the engine clears what belonged to them. */
export function armArrivedCcBindings(prev: Map<number, string>, all = false) {
  const now = ccBindings();
  if (!all && sameBindings(prev, now)) return;
  for (const cc of new Set([...prev.keys(), ...now.keys()])) {
    if (prev.get(cc) !== now.get(cc)) incarnation.set(cc, (incarnation.get(cc) ?? 0) + 1);
  }
  const projRev = S.revision;
  for (const m of activeCcMaps()) {
    if (m.enabled && (all || prev.get(m.cc) !== now.get(m.cc))) armBinding(m, projRev);
  }
}

function sameBindings(a: Map<number, string>, b: Map<number, string>) {
  return a.size === b.size && [...a].every(([cc, key]) => b.get(cc) === key);
}
