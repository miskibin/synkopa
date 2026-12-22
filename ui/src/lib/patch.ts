// A TS port of crates/engine/src/patch.rs and fx_locate.rs — the Patcher's graph (#679) as the
// browser mock stores, edits and checks it. Error strings are the engine's, word for word:
// ops.json (`crates/engine/tests/ui_ops_fixture`) pins them and mockParity.test.ts replays them.
import { PATCH_MAX_CABLES, PATCH_MAX_GAIN, PATCH_MAX_MODULES, type AutoTarget, type Cable, type Fx, type Id, type Insert, type Patch, type PatchChange, type PatchEnd, type PatchModule, type Project } from '../api/types';

export class PatchError extends Error {}

/** A deep copy that also reads a store proxy (the optimistic mirror edits the store's draft). */
const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

/** Longest name a module can have on the map; how far a duplicate lands from its original. */
export const LABEL_MAX_CHARS = 64;
export const DUPLICATE_OFFSET = 40;

/** Where an effect is: the insert (and its place in `inserts`), the slot, and for an effect
 * inside a Patcher the Patcher's id and the module's place. */
export interface FxAt { insert: Insert; pos: number; slot: number; owner: Id | null; module: number | null; fx: Fx }

/** Every slot effect, insert by insert and slot by slot (never inside a Patcher). */
export function* chainFx(p: Project): Generator<FxAt> {
  for (let pos = 0; pos < p.inserts.length; pos++) {
    const insert = p.inserts[pos];
    for (let slot = 0; slot < insert.fx.length; slot++) yield { insert, pos, slot, owner: null, module: null, fx: insert.fx[slot] };
  }
}

/** Every addressable effect: each slot, a Patcher's modules right after it. */
export function* addressableFx(p: Project): Generator<FxAt> {
  for (const at of chainFx(p)) {
    yield at;
    const mods = at.fx.patch?.modules ?? [];
    for (let i = 0; i < mods.length; i++) yield { ...at, owner: at.fx.id, module: i, fx: mods[i].fx };
  }
}

export function fxSlot(p: Project, id: Id): FxAt | null {
  for (const at of chainFx(p)) if (at.fx.id === id) return at;
  return null;
}

/** Any effect by id; an id inside a Patcher that is also used elsewhere is ambiguous: null. */
export function locateFx(p: Project, id: Id): FxAt | null {
  const hits = [...addressableFx(p)].filter(at => at.fx.id === id);
  if (!hits.length) return null;
  if (hits.length > 1 && hits.some(h => h.owner != null)) return null;
  return hits[0];
}

/** The ids an effect occupies: its own and, for a Patcher, its modules' and cables'. */
export function idsOf(fx: Fx): Id[] {
  return [fx.id, ...(fx.patch?.modules ?? []).map(m => m.fx.id), ...(fx.patch?.cables ?? []).map(c => c.id)];
}

export function moduleIds(fx: Fx): Id[] {
  return (fx.patch?.modules ?? []).map(m => m.fx.id);
}

/** Ids the project's effects, cables and channels use, except Patcher `skip`'s graph. */
export function idsOutside(p: Project, skip: Id | null): Set<Id> {
  const out = new Set<Id>((p.channels ?? []).map(c => c.id));
  for (const at of chainFx(p)) {
    if (at.fx.id === skip) out.add(at.fx.id);
    else for (const id of idsOf(at.fx)) out.add(id);
  }
  return out;
}

const endName = (e: PatchEnd) => e.kind === 'input' ? 'From Synkopa' : e.kind === 'output' ? 'To Synkopa' : e.kind === 'instrument' ? `instrument strip ${e.id}` : `module ${e.id}`;
const endKey = (e: PatchEnd) => 'id' in e ? `${e.kind}:${e.id}` : e.kind;
const sameEnd = (a: PatchEnd, b: PatchEnd) => endKey(a) === endKey(b);
const moduleOf = (e: PatchEnd): Id | null => e.kind === 'module' ? e.id : null;

/** A unity cable from the Patcher's input to its output: a new Patcher's graph. */
export function passthrough(cableId: Id): Patch {
  return { modules: [], cables: [{ id: cableId, from: { kind: 'input' }, to: { kind: 'output' }, gain: 1 }] };
}

/** The shapes the engine writes: a cable's gain always, its mute only when on; a module's
 * label only when set. */
export function normalizeCable(c: Cable): Cable {
  const out: Cable = { id: c.id, from: { ...c.from }, to: { ...c.to }, gain: c.gain ?? 1 };
  if (c.mute) out.mute = true;
  return out;
}
export function normalizeModule(m: PatchModule): PatchModule {
  const out: PatchModule = { fx: copy(m.fx), x: m.x, y: m.y };
  if (m.label) out.label = m.label;
  return out;
}
export function normalizePatch(g: Patch): Patch {
  return { modules: (g.modules ?? []).map(normalizeModule), cables: (g.cables ?? []).map(normalizeCable) };
}

/** The rules for an effect inside a Patcher, besides the slot rules. */
export function checkModuleFx(fx: Fx): void {
  if (fx.type === 'patcher' || fx.patch) throw new PatchError('a Patcher cannot hold another Patcher');
  if (fx.key != null) throw new PatchError('an effect inside a Patcher takes no sidechain from another insert');
}

/** A whole graph for Patcher `owner`; `outside`: ids the rest of the project uses.
 * `validateFx` is the slot rules (applyOps.ts). */
export function validatePatch(owner: Id, g: Patch, outside: Set<Id>, validateFx: (fx: Fx) => void): void {
  if (g.modules.length > PATCH_MAX_MODULES) throw new PatchError(`a Patcher holds at most ${PATCH_MAX_MODULES} modules`);
  if (g.cables.length > PATCH_MAX_CABLES) throw new PatchError(`a Patcher holds at most ${PATCH_MAX_CABLES} cables`);
  const seen = new Set<Id>([owner]);
  for (const id of [...g.modules.map(m => m.fx.id), ...g.cables.map(c => c.id)]) {
    if (seen.has(id)) throw new PatchError(`id ${id} is used twice in Patcher ${owner}`);
    seen.add(id);
    if (outside.has(id)) throw new PatchError(`id ${id} is already used in the project`);
  }
  for (const m of g.modules) {
    validateFx(m.fx);
    checkModuleFx(m.fx);
    if (!(Number.isFinite(m.x) && Number.isFinite(m.y))) throw new PatchError(`module ${m.fx.id} needs a finite position`);
    if ([...(m.label ?? '')].length > LABEL_MAX_CHARS) throw new PatchError(`a module's name has at most ${LABEL_MAX_CHARS} characters`);
  }
  const modules = new Set(g.modules.map(m => m.fx.id));
  const routes = new Map<string, Id>();
  const feeds = new Map<Id, Id[]>();
  for (const c of g.cables) {
    if (c.from.kind === 'output') throw new PatchError(`cable ${c.id} starts at To Synkopa: a cable leaves From Synkopa or a module`);
    if (c.to.kind === 'instrument') throw new PatchError('an instrument is an output only');
    if (c.to.kind === 'input') throw new PatchError(`cable ${c.id} ends at From Synkopa: a cable reaches To Synkopa or a module`);
    for (const e of [c.from, c.to]) { const id = moduleOf(e); if (id != null && !modules.has(id)) throw new PatchError(`no module with id ${id}`); }
    const gain = c.gain ?? 1;
    if (!(Number.isFinite(gain) && gain >= 0 && gain <= PATCH_MAX_GAIN)) throw new PatchError(`cable ${c.id} needs a level from 0 to ${PATCH_MAX_GAIN}`);
    const key = `${endKey(c.from)}>${endKey(c.to)}`;
    const other = routes.get(key);
    if (other != null) throw new PatchError(`cables ${other} and ${c.id} both connect ${endName(c.from)} to ${endName(c.to)}`);
    routes.set(key, c.id);
    const a = moduleOf(c.from), b = moduleOf(c.to);
    if (a != null && b != null) {
      if (a === b) throw new PatchError(`cable ${c.id} connects module ${a} to itself`);
      if (reaches(feeds, b, a)) throw new PatchError(`cable ${c.id} would close a loop: module ${b} already feeds module ${a}`);
      feeds.set(a, [...(feeds.get(a) ?? []), b]);
    }
  }
}

function reaches(feeds: Map<Id, Id[]>, from: Id, to: Id): boolean {
  const stack = [from], seen = new Set<Id>();
  while (stack.length) {
    const n = stack.pop()!;
    if (n === to) return true;
    if (seen.has(n)) continue;
    seen.add(n);
    stack.push(...(feeds.get(n) ?? []));
  }
  return false;
}

/** A new Patcher (not yet in `p`): a graph is made when none is given, a given one is checked. */
export function createPatcher(p: Project, fx: Fx, outside: Set<Id>, validateFx: (fx: Fx) => void): Fx {
  if (outside.has(fx.id)) throw new PatchError(`id ${fx.id} is already used in the project`);
  const out = copy(fx);
  out.patch = out.patch ? normalizePatch(out.patch) : passthrough(Math.max(p.nextId, fx.id + 1));
  validatePatch(out.id, out.patch, outside, validateFx);
  return out;
}

/** A copy of `fx` under new ids, from `alloc`: the effect's own and, for a Patcher, every module's
 *  and cable's (cable ends follow their modules), so the copy can sit beside the original. */
export function copyWithNewIds(fx: Fx, alloc: () => Id): Fx {
  const out = copy(fx);
  out.id = alloc();
  if (out.patch) {
    const map = new Map<Id, Id>();
    for (const m of out.patch.modules) { const id = alloc(); map.set(m.fx.id, id); m.fx.id = id; }
    const end = (e: PatchEnd): PatchEnd => e.kind === 'module' ? { kind: 'module', id: map.get(e.id) ?? e.id } : e;
    for (const c of out.patch.cables) { c.id = alloc(); c.from = end(c.from); c.to = end(c.to); }
  }
  return out;
}

/** Leaves out a graph's hosted plugins and their cables (an embedded insert brings none). */
export function dropHosted(g: Patch): void {
  const gone = new Set(g.modules.filter(m => m.fx.type === 'plugin').map(m => m.fx.id));
  if (!gone.size) return;
  g.modules = g.modules.filter(m => !gone.has(m.fx.id));
  g.cables = g.cables.filter(c => ![c.from, c.to].some(e => { const id = moduleOf(e); return id != null && gone.has(id); }));
}

/** What addresses the effects `ids` (automation lanes with their clips, MIDI bindings) goes. */
export function dropFxTargets(p: Project, ids: Set<Id>): void {
  if (!ids.size) return;
  const hit = (t: AutoTarget) => (t.kind === 'fx' || t.kind === 'mix' || t.kind === 'plugin') && ids.has(t.fxId);
  const gone = new Set((p.automations ?? []).filter(a => hit(a.target)).map(a => a.id));
  if (gone.size) {
    p.automations = (p.automations ?? []).filter(a => !gone.has(a.id));
    p.clips = p.clips.filter(c => !(c.kind === 'auto' && gone.has(c.ref)));
  }
  if (p.ccMaps?.some(m => hit(m.target))) {
    const left = p.ccMaps.filter(m => !hit(m.target));
    if (left.length) p.ccMaps = left; else delete p.ccMaps;
  }
}

function moduleIn(g: Patch, id: Id): PatchModule {
  const m = g.modules.find(x => x.fx.id === id);
  if (!m) throw new PatchError(`no module with id ${id}`);
  return m;
}
function cableIn(g: Patch, id: Id): Cable {
  const c = g.cables.find(x => x.id === id);
  if (!c) throw new PatchError(`no cable with id ${id}`);
  return c;
}

/** `editPatch`: all of `changes` to Patcher `patcherId`'s graph, or none. */
export function editPatch(p: Project, patcherId: Id, changes: PatchChange[], validateFx: (fx: Fx) => void): void {
  const owner = fxSlot(p, patcherId);
  if (!owner) {
    const at = locateFx(p, patcherId);
    if (at) throw new PatchError(`effect ${patcherId} is inside Patcher ${at.owner ?? 0}: a Patcher cannot hold another Patcher`);
    throw new PatchError(`no effect with id ${patcherId}`);
  }
  if (owner.fx.type !== 'patcher') throw new PatchError(`effect ${patcherId} is not a Patcher`);
  const before = idsOutside(p, null);
  for (const id of idsOf(owner.fx)) before.add(id);
  const g: Patch = owner.fx.patch ? copy(owner.fx.patch) : { modules: [], cables: [] };
  const fresh: Id[] = [];
  for (const ch of changes) {
    switch (ch.change) {
      case 'add': fresh.push(ch.module.fx.id); g.modules.push(normalizeModule(ch.module)); break;
      case 'remove': {
        const i = g.modules.findIndex(m => m.fx.id === ch.id);
        if (i < 0) throw new PatchError(`no module with id ${ch.id}`);
        g.modules.splice(i, 1);
        g.cables = g.cables.filter(c => moduleOf(c.from) !== ch.id && moduleOf(c.to) !== ch.id);
        break;
      }
      case 'replace': {
        if (ch.fx.id === ch.id) throw new PatchError(`a replacement takes a new id (module ${ch.id} keeps its own until it is gone)`);
        const m = moduleIn(g, ch.id);
        m.fx = copy(ch.fx);
        delete m.label;
        const old: PatchEnd = { kind: 'module', id: ch.id }, now: PatchEnd = { kind: 'module', id: ch.fx.id };
        for (const c of g.cables) {
          if (sameEnd(c.from, old)) c.from = { ...now };
          if (sameEnd(c.to, old)) c.to = { ...now };
        }
        fresh.push(ch.fx.id);
        break;
      }
      case 'duplicate': {
        const m = moduleIn(g, ch.id);
        const dup = copy(m);
        dup.fx.id = ch.newId;
        dup.x = ch.x ?? m.x + DUPLICATE_OFFSET;
        dup.y = ch.y ?? m.y + DUPLICATE_OFFSET;
        g.modules.push(dup);
        fresh.push(ch.newId);
        break;
      }
      case 'rename': { const m = moduleIn(g, ch.id); if (ch.label) m.label = ch.label; else delete m.label; break; }
      case 'move': { const m = moduleIn(g, ch.id); m.x = ch.x; m.y = ch.y; break; }
      case 'connect': fresh.push(ch.cable.id); g.cables.push(normalizeCable(ch.cable)); break;
      case 'disconnect': {
        const i = g.cables.findIndex(c => c.id === ch.id);
        if (i < 0) throw new PatchError(`no cable with id ${ch.id}`);
        g.cables.splice(i, 1);
        break;
      }
      case 'level': cableIn(g, ch.id).gain = ch.gain; break;
      case 'mute': { const c = cableIn(g, ch.id); if (ch.mute) c.mute = true; else delete c.mute; break; }
    }
  }
  const taken = fresh.find(id => before.has(id));
  if (taken != null) throw new PatchError(`id ${taken} is already used in the project`);
  validatePatch(patcherId, g, idsOutside(p, patcherId), validateFx);
  owner.insert.fx[owner.slot] = { ...owner.fx, patch: g };
  const ids = [...g.modules.map(m => m.fx.id), ...g.cables.map(c => c.id)];
  if (ids.length) p.nextId = Math.max(p.nextId, Math.max(...ids) + 1);
}
