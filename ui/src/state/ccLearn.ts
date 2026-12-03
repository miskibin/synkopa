import { be } from '../api/backend';
import { RESERVED_CCS, isGlobalTarget, type AutoTarget, type Id, type MidiMap } from '../api/types';
import { commit, projectRevision, settled } from './edit';
import { ccLearning, setCcLearning, type ArmedCcLearn } from './ccArm';
import { allocId, setS, S } from './store';
import { U, say } from './ui';
import { readTarget, normalize, resolveSelTarget, targetKey } from '../lib/automation';
import { t as tl } from '../lib/i18n';

/**
 * MIDI learn (FL Studio's "Link to controller"): the shared parameter menu arms a learn,
 * the next controller the user moves binds to that parameter, and the binding is saved
 * with the project. The engine owns pickup + glide; this module only chooses the target
 * and builds the `setCcMaps` op.
 */
export { cancelCcLearn, ccLearning } from './ccArm';

/** The CC map that drives `target` (the menu shows its number and a remove item). */
export const ccMapOf = (target: AutoTarget) => S.project.ccMaps?.find(m => targetKey(m.target) === targetKey(target));

/** The global-scope target a control's target maps to (`null`: this control cannot take a
 * global link): the master insert's targets are themselves (`inserts[0]` is the master in
 * every project); a channel fader becomes the selected-channel target — the link follows
 * whatever channel the rack selects. */
export function globalLearnTarget(target: AutoTarget): AutoTarget | null {
  const t: AutoTarget = target.kind === 'chanVol' ? { kind: 'selChanVol' } : target.kind === 'chanPan' ? { kind: 'selChanPan' } : target;
  return isGlobalTarget(t) ? t : null;
}

/** The GLOBAL map that drives `target` (the menu's global tag + remove item). */
export const ccMapOfGlobal = (target: AutoTarget) => (S.globalMaps ?? []).find(m => targetKey(m.target) === targetKey(globalLearnTarget(target) ?? target));

/** Every mutation of the global list runs on ONE queue — the learn, the menu's remove and
 * the mappings dialog's edits alike. Each edit is a WHOLESALE list replacement built from
 * the list its predecessor left: two rapid global learns outside the queue would both read
 * the old list and the second would drop the first's binding. */
let globalChain: Promise<unknown> = Promise.resolve();
export function enqueueGlobal<T>(task: () => Promise<T>): Promise<T> {
  const run = globalChain.then(task, task);
  globalChain = run.catch(() => {});
  return run;
}

/** Global maps live outside the project: their ids come from their own counter over the
 * list (stability across edits is what the engine's pickup state keys on). */
const allocGlobalId = (maps: MidiMap[]): Id => (maps.reduce((x, m) => Math.max(x, m.id), 0) + 1) as Id;

let started = false;
/** Call once at app start (App onMount): listens for controller changes. Esc is App's own
 * key chain's business (it owns menus, modals and renames). */
export async function startCcLearn() {
  if (started) return; started = true;
  // the mock's `on` resolves async: an awaited subscription is part of the contract a
  // test relies on (a CC sent before it resolves would be dropped, like a deviceless app)
  await be().on('midi-cc', (ev: { cc: number; value: number }) => {
    const arm = ccLearning();
    if (!arm) return;
    void finish(arm, ev.cc);
  });
}

/** Arms the learn for one parameter: the banner waits for a controller move. A hosted
 * plugin parameter keeps its value out of the project, so its menu passes the live
 * normalized value as `anchor` (project targets read their own). `scope` 'global' binds
 * the next controller app-wide (the link survives projects; the target must be one
 * `globalLearnTarget` allows). */
export function armCcLearn(target: AutoTarget, label: string, anchor?: number, scope: 'project' | 'global' = 'project') {
  // the project scope stays the shape it always was (tests key on it); the global one tags it
  setCcLearning(scope === 'global' ? { target, label, anchor, scope } : { target, label, anchor });
}

/** The plain-object CC maps of the current project (store proxies do not survive being
 * cloned into an op on their way to the engine). */
function plainMaps(): MidiMap[] {
  return (S.project.ccMaps ?? []).map(m => ({ ...m, target: { ...m.target } }));
}

async function finish(arm: ArmedCcLearn, cc: number) {
  if (RESERVED_CCS.includes(cc)) {
    // keep the arm: the pedal and the wheels keep their fixed meanings, the user should
    // move the control they meant
    say(tl('a.au.ccReserved', { cc }));
    return;
  }
  setCcLearning(null);
  if (arm.scope === 'global') return finishGlobal(arm, cc);
  // the pickup anchor: the engine keeps it per CC number until the binding's first event,
  // so queueing it after the op is as good as before (no S.project read past an await —
  // a project change mid-learn cannot poison the op)
  let anchor = arm.anchor;
  if (anchor == null) {
    const cur = readTarget(S.project, arm.target);
    if (cur != null) anchor = normalize(S.project, S.catalog, arm.target, cur);
  }
  const rest = plainMaps().filter(m => m.cc !== cc && targetKey(m.target) !== targetKey(arm.target));
  const maps: MidiMap[] = [...rest, { id: allocId(), cc, target: { ...arm.target }, min: 0, max: 1, enabled: true }];
  // the guard drops the queued op if the project was replaced while it sat in the queue
  // (a projectOpen in flight): the maps were read from the old project and die with it
  const projRev = S.revision;
  const accepted = await commit([{ op: 'setCcMaps', maps }], tl('a.au.ccLearned', { label: arm.label, cc }), {
    guard: () => S.revision === projRev,
    ifRevision: projectRevision(),
  });
  // the anchor follows the binding: no op (dropped or refused), no anchor. It names the
  // revision the anchor was READ at — before the learn's own edit, which moves the revision
  // too: the engine drops an anchor only once a project was opened or created after the
  // revision it names, so a delayed arm cannot poison the same CC's binding in a project
  // loaded since (that project's load path armed its own).
  if (accepted && anchor != null && Number.isFinite(anchor)) {
    await be().armMidiCc(cc, Math.min(Math.max(anchor, 0), 1), projRev);
  }
  await settled();
  // only a backend-accepted edit may say so: a refusal already resynced (and the engine's
  // error was shown), and a dropped op belongs to a project that no longer exists
  if (accepted) say(tl('a.au.ccLearned', { label: arm.label, cc }));
}

/** Removes the binding that drives `target` (the parameter menu's remove item). */
export function removeCcMap(target: AutoTarget, label: string) {
  const rest = plainMaps().filter(m => targetKey(m.target) !== targetKey(target));
  const rev = S.revision;
  void commit([{ op: 'setCcMaps', maps: rest }], tl('a.au.ccRemoved', { label }), {
    guard: () => S.revision === rev,
    ifRevision: projectRevision(),
  });
}

/** The global learn's landing: no op, no undo — the list is app state (like the settings),
 * replaced wholesale on the backend and mirrored into the store from its normalized reply. */
async function finishGlobal(arm: ArmedCcLearn, cc: number) {
  // the anchor: the selected channel's position right now (dormant without one — the
  // binding arms nothing and the first crossing picks up instead)
  let anchor = arm.anchor;
  if (anchor == null) {
    const concrete = resolveSelTarget(S.project, arm.target, U.selCh);
    if (concrete) {
      const cur = readTarget(S.project, concrete);
      if (cur != null) anchor = normalize(S.project, S.catalog, concrete, cur);
    }
  }
  await enqueueGlobal(async () => {
    const rest = (S.globalMaps ?? []).map(m => ({ ...m, target: { ...m.target } })).filter(m => m.cc !== cc && targetKey(m.target) !== targetKey(arm.target));
    const maps: MidiMap[] = [...rest, { id: allocGlobalId(rest), cc, target: { ...arm.target }, min: 0, max: 1, enabled: true }];
    // the anchor's revision is read NOW, before the send: the engine drops an anchor whose
    // project was replaced after the revision it names, and the list's await can span a
    // project switch — pairing the new revision with the old project's value would vouch
    // for an anchor it never read
    const anchorRev = S.revision;
    try {
      const next = await be().setGlobalMidiMaps(maps).catch(async e => {
        // the engine may hold the new list while the FILE could not be saved (a read-only
        // disk): re-sync the store from the engine's truth, then surface the save failure
        setGlobal(await be().globalMidiMaps());
        throw e;
      });
      setGlobal(next);
      // a shadowed global twin drives nothing while the project link holds the CC: arming
      // its anchor here would hand the PROJECT binding this target's position (the engine
      // arms the per-CC winner) — arm only when the global binding is the active one
      const shadowed = (S.project.ccMaps ?? []).some(m => m.enabled && m.cc === cc);
      if (!shadowed && anchor != null && Number.isFinite(anchor)) await be().armMidiCc(cc, Math.min(Math.max(anchor, 0), 1), anchorRev);
      say(tl('a.au.ccLearned', { label: arm.label, cc }));
    } catch (e) {
      say(String(e).replace(/^Error:\s*/, ''));
    }
  });
}

/** Writes the store's copy of the global list from a backend reply (the engine normalized
 * it — clamped endpoints, deduped CCs — and the UI keeps the engine's word). */
export function setGlobal(maps: MidiMap[]) {
  setS('globalMaps', maps);
}

/** Removes the GLOBAL binding that drives `target` (the parameter menu's global remove
 * item; the target is the converted one `globalLearnTarget` built). */
export function removeCcMapGlobal(target: AutoTarget, label: string) {
  void enqueueGlobal(async () => {
    const rest = (S.globalMaps ?? []).map(m => ({ ...m, target: { ...m.target } })).filter(m => targetKey(m.target) !== targetKey(target));
    try {
      const next = await be().setGlobalMidiMaps(rest);
      setGlobal(next);
      say(tl('a.au.ccRemoved', { label }));
    } catch (e) {
      say(String(e).replace(/^Error:\s*/, ''));
    }
  });
}
