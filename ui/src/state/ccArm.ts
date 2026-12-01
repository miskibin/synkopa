import { be } from '../api/backend';
import type { MidiMap } from '../api/types';
import { normalize, readTarget, targetKey } from '../lib/automation';
import { S } from './store';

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

/** The project's bindings as one comparable key (see `armArrivedCcBindings`). */
export const ccMapsKey = () => (S.project.ccMaps ?? []).map(bindingKey).sort().join('|');

/** Arms one binding. `projRev` is the revision its value was read at: the engine drops the
 * anchor once a project was opened or created after it. A hosted plugin parameter keeps its
 * value out of the project, so it is fetched — the binding stays inert meanwhile, and is
 * re-checked after the fetch. */
function armBinding(m: MidiMap, projRev: number) {
  const cur = readTarget(S.project, m.target);
  if (cur != null) {
    const anchor = normalize(S.project, S.catalog, m.target, cur);
    if (Number.isFinite(anchor)) void be().armMidiCc(m.cc, clamp01(anchor), projRev);
    return;
  }
  if (m.target.kind !== 'plugin') return;
  const t = m.target;
  void be()
    .pluginParams(t.fxId)
    .then(ps => {
      const p = ps.find(q => q.id === t.paramId);
      if (!p || !Number.isFinite(p.value)) return;
      // the binding may have changed while the fetch was out (removed, re-learned, or its
      // whole project replaced by one holding the same binding): this value is then not its
      // anchor — the flow that changed it armed its own. `projRev` is the revision read
      // BEFORE the fetch: one read now would vouch for whatever project is on screen
      const live = (S.project.ccMaps ?? []).some(q => bindingKey(q) === bindingKey(m));
      if (live) void be().armMidiCc(m.cc, clamp01(p.value), projRev);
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
export function armArrivedCcBindings(prev: string, all = false) {
  if (!all && ccMapsKey() === prev) return;
  const known = new Set(prev ? prev.split('|') : []);
  const projRev = S.revision;
  for (const m of S.project.ccMaps ?? []) {
    if (m.enabled && (all || !known.has(bindingKey(m)))) armBinding(m, projRev);
  }
}
