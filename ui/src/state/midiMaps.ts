// Parameter links (FL Studio's "Link to controller"): the project's CC maps and the app-wide
// global ones, their pickup anchors, and every edit of either list. The learn that creates a
// link is state/midiLearn.ts; the list that shows them is views/MidiMappingsDialog.tsx.
import { be } from '../api/backend';
import { isGlobalTarget, type AutoTarget, type Id, type MidiMap } from '../api/types';
import { isPluginTarget, normalize, pluginHostId, readTarget, resolveSelTarget, targetKey } from '../lib/automation';
import { t } from '../lib/i18n';
import { mapHears, mapKey, sameKey } from '../lib/midiSource';
import { commit, projectRevision, replacedAtOf } from './edit';
import { S, setS } from './store';
import { say, U } from './ui';

export type MapScope = 'project' | 'global';

const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);
const plain = (m: MidiMap): MidiMap => ({ ...m, target: { ...m.target }, ...(m.control ? { control: { ...m.control } } : {}) });
/** The project's maps as plain objects (a store proxy does not survive being cloned into an op). */
export const projectMaps = (): MidiMap[] => (S.project.ccMaps ?? []).map(plain);
export const globalMaps = (): MidiMap[] => (S.globalMaps ?? []).map(plain);

/** The bindings that drive now: the project's maps win per (channel, CC) key; the app-level
 *  global maps fill the keys no enabled project map holds (FL: a project link shadows the
 *  global one until it is gone). */
export function activeCcMaps(): MidiMap[] {
  const out = projectMaps();
  for (const m of globalMaps()) if (m.enabled && !out.some(x => x.enabled && sameKey(x, m))) out.push(m);
  return out;
}

/** A global row whose key an enabled project map holds right now: the project link wins. */
export const shadowed = (m: MidiMap) => (S.project.ccMaps ?? []).some(x => x.enabled && sameKey(x, m));

/** The global-scope target a control's target maps to (`null`: it cannot take a global link):
 *  the master insert's targets are themselves; a channel fader becomes the selected-channel
 *  target — the link follows whatever channel the rack selects. */
export function globalLearnTarget(target: AutoTarget): AutoTarget | null {
  const g: AutoTarget = target.kind === 'chanVol' ? { kind: 'selChanVol' } : target.kind === 'chanPan' ? { kind: 'selChanPan' } : target;
  return isGlobalTarget(g) ? g : null;
}
/** The project map that drives `target` (the parameter menu shows its source and a remove item). */
export const ccMapOf = (target: AutoTarget) => S.project.ccMaps?.find(m => targetKey(m.target) === targetKey(target));
/** The global map that drives `target`. */
export const ccMapOfGlobal = (target: AutoTarget) =>
  (S.globalMaps ?? []).find(m => targetKey(m.target) === targetKey(globalLearnTarget(target) ?? target));

/** Maps on the CC a message on (channel, cc) reaches — the action rows' conflict note. */
export const mapsHearing = (channel: number, cc: number) => activeCcMaps().filter(m => m.enabled && mapHears(m, channel, cc));

// ---------------------------------------------------------------- pickup anchors

/** What identifies a binding: an anchor is the position of ONE binding. */
const bindingKey = (m: MidiMap) => `${m.id}:${mapKey(m)}:${targetKey(m.target)}:${m.min}:${m.max}:${m.enabled}`;
/** The active bindings by key (see `armArrivedCcBindings`). */
export const ccBindings = (): Map<string, string> => new Map(activeCcMaps().map(m => [mapKey(m), bindingKey(m)]));
/** Per key, how many times the binding on it came, went or changed: a plugin value whose fetch
 *  is still out from an earlier incarnation is not applied. */
const incarnation = new Map<string, number>();

/**
 * Arms one binding's pickup anchor: the normalized value of its parameter. A binding is INERT on
 * the audio thread until this arrives, so no controller move takes a parameter over from a
 * guessed position. `projRev` is the revision the value was read at (the engine drops the anchor
 * once a project was opened or created after it). A hosted plugin parameter keeps its value out
 * of the project: it is fetched, and re-checked after the fetch.
 */
export function armBinding(m: MidiMap, projRev: number) {
  const key = mapKey(m);
  const incarnationAtRead = incarnation.get(key) ?? 0;
  // a global selected-channel target arms against the selected channel; none = dormant
  const tg = resolveSelTarget(S.project, m.target, U.selCh);
  if (!tg) return;
  const cur = readTarget(S.project, tg);
  if (cur != null) {
    const anchor = normalize(S.project, S.catalog, tg, cur);
    if (Number.isFinite(anchor)) void be().armMidiCc(m.cc, m.channel ?? null, clamp01(anchor), projRev);
    return;
  }
  if (!isPluginTarget(tg)) return;
  void be()
    .pluginParams(pluginHostId(tg))
    .then(ps => {
      const p = ps.find(q => q.id === tg.paramId);
      if (!p || !Number.isFinite(p.value)) return;
      // the binding may have changed while the fetch was out: this value is then not its anchor
      const live = activeCcMaps().some(q => q.enabled && mapKey(q) === key && bindingKey(q) === bindingKey(m));
      if (live && (incarnation.get(key) ?? 0) === incarnationAtRead) void be().armMidiCc(m.cc, m.channel ?? null, clamp01(p.value), projRev);
    })
    .catch(() => {});
}

/** After a whole state landed. `prev` is `ccBindings()` taken before it was installed; `all` when
 *  another project replaced this one — the engine made every binding inert at the switch, so all
 *  are armed. Otherwise only the bindings that are new or changed since `prev`. */
export function armArrivedCcBindings(prev: Map<string, string>, all = false) {
  const now = ccBindings();
  if (!all && prev.size === now.size && [...prev].every(([k, v]) => now.get(k) === v)) return;
  for (const k of new Set([...prev.keys(), ...now.keys()])) {
    if (prev.get(k) !== now.get(k)) incarnation.set(k, (incarnation.get(k) ?? 0) + 1);
  }
  const projRev = S.revision;
  for (const m of activeCcMaps()) if (m.enabled && (all || prev.get(mapKey(m)) !== now.get(mapKey(m)))) armBinding(m, projRev);
}

// ---------------------------------------------------------------- edits

/**
 * Every edit of either list runs on ONE queue: each is a wholesale list replacement built from
 * the list its predecessor left (two rapid edits outside the queue would both read the old list
 * and the second would drop the first).
 */
let chain: Promise<unknown> = Promise.resolve();
export function enqueueMaps<T>(task: () => Promise<T>): Promise<T> {
  const run = chain.then(task, task);
  chain = run.catch(() => {});
  return run;
}

/** Writes the store's copy of the global list from a backend reply (the engine's normalized word). */
export const setGlobal = (maps: MidiMap[]) => setS('globalMaps', maps);

/** Global maps live outside the project: their ids come from their own counter over the list. */
export const allocGlobalId = (maps: MidiMap[]): Id => (maps.reduce((x, m) => Math.max(x, m.id), 0) + 1) as Id;

const errText = (e: unknown) => String(e).replace(/^Error:\s*/, '');

/**
 * Replaces the project's list with `f(list)`: one `setCcMaps` op, one undo step, dropped when
 * the project was replaced since the edit was asked for (`proj`, captured by the caller) or
 * when the revision moved under the queued op. Resolves to whether the engine accepted it.
 */
export function editProject(f: (maps: MidiMap[]) => MidiMap[] | null, label: string, proj = replacedAtOf()): Promise<boolean> {
  return enqueueMaps(async () => {
    if (replacedAtOf() !== proj) return false;
    const next = f(projectMaps());
    if (!next) return false;
    const rev = S.revision;
    return commit([{ op: 'setCcMaps', maps: next }], label, { guard: () => S.revision === rev, ifRevision: projectRevision() });
  });
}

/** Replaces the app-level list with `f(list)` (no undo: it is app state, like the settings).
 *  A failed save re-reads the engine's list and says why. Resolves to the stored list or null. */
export function editGlobal(f: (maps: MidiMap[]) => MidiMap[] | null): Promise<MidiMap[] | null> {
  return enqueueMaps(async () => {
    const next = f(globalMaps());
    if (!next) return null;
    try {
      const out = await be().setGlobalMidiMaps(next);
      setGlobal(out);
      return out;
    } catch (e) {
      // the engine may hold the new list while the FILE could not be saved: resync, then say so
      await be().globalMidiMaps().then(setGlobal, () => {});
      say(errText(e));
      return null;
    }
  });
}

/** Reads the global list from the engine. */
export const loadGlobalMaps = () => be().globalMidiMaps().then(setGlobal, () => {});

/** Links for every project that a known controller brings (`midiTransportProfiles.ts`), on any channel.
 *  A control or a parameter that already has a global link keeps it. False: they could not be saved. */
export async function addGlobalLinks(links: readonly { cc: number; target: AutoTarget }[]): Promise<boolean> {
  let added: MidiMap[] = [], wrote = false;
  const out = await editGlobal(maps => {
    const free = links.filter(l => !maps.some(m => m.cc === l.cc || targetKey(m.target) === targetKey(l.target)));
    // after a failed save the engine holds the links but the file does not: write them again
    if (!free.length && !linksUnsaved) return null;
    wrote = true;
    added = free.map((l, i) => ({ id: allocGlobalId(maps) + i, cc: l.cc, target: { ...l.target }, min: 0, max: 1, enabled: true }));
    return [...maps, ...added];
  });
  linksUnsaved = wrote && !out;
  // a link does nothing until it knows where its parameter is; a project link on the control drives it instead
  if (out) for (const m of added) if (!shadowed(m)) armBinding(m, S.revision);
  return !linksUnsaved;
}
let linksUnsaved = false;

/** The fields a row edits; a same-value edit spins no undo step. */
const sameRow = (a: MidiMap, b: MidiMap) =>
  a.min === b.min && a.max === b.max && a.enabled === b.enabled && (a.curve ?? 'linear') === (b.curve ?? 'linear')
  && (a.timeMs ?? 0) === (b.timeMs ?? 0) && (a.channel ?? null) === (b.channel ?? null)
  && JSON.stringify(a.control ?? { kind: 'knob' }) === JSON.stringify(b.control ?? { kind: 'knob' });

/**
 * One row's edit in either scope. The engine resets an edited binding's pickup, so an accepted
 * edit re-arms it from the parameter's current position (off parks it: nothing to arm). A
 * channel change that would land on a key another map holds is refused with a message.
 */
export function editMap(id: Id, scope: MapScope, f: (m: MidiMap) => MidiMap, label: string) {
  let edited: MidiMap | null = null;
  const apply = (maps: MidiMap[]) => {
    const at = maps.findIndex(m => m.id === id);
    if (at < 0) return null;
    const next = f(maps[at]);
    if (sameRow(next, maps[at])) return null;
    if (maps.some((m, i) => i !== at && sameKey(m, next))) { say(t('d.mm.keyTaken')); return null; }
    maps[at] = next;
    edited = next;
    return maps;
  };
  if (scope === 'global') {
    void editGlobal(apply).then(out => { if (out && edited?.enabled && !shadowed(edited)) armBinding(edited, S.revision); });
    return;
  }
  const rev = S.revision;
  void editProject(apply, label).then(ok => { if (ok && edited?.enabled) armBinding(edited, rev); });
}

/** Removes one binding in either scope. */
export function removeMap(id: Id, scope: MapScope, label: string) {
  const drop = (maps: MidiMap[]) => (maps.some(m => m.id === id) ? maps.filter(m => m.id !== id) : null);
  if (scope === 'global') void editGlobal(drop).then(out => { if (out) say(t('a.au.ccRemoved', { label })); });
  else void editProject(drop, t('a.au.ccRemoved', { label }));
}

/** The parameter menu's remove items: the binding that drives `target` in that scope. */
export function removeCcMap(target: AutoTarget, label: string) {
  const m = ccMapOf(target);
  if (m) removeMap(m.id, 'project', label);
}
export function removeCcMapGlobal(target: AutoTarget, label: string) {
  const m = (S.globalMaps ?? []).find(x => targetKey(x.target) === targetKey(target));
  if (m) removeMap(m.id, 'global', label);
}
