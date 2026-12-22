import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import type { Fx, Id } from '../api/types';
import { syncEngine } from '../test/engine';
import { newFx } from '../lib/presets';

// Effects inside a Patcher (#679) are addressed by id like a slot's: the lookup finds them with their
// Patcher, edits go through `putFx` on the Patcher's insert, a type swap keeps the module's place and
// cables, and the slot-only gestures (a sidechain from another insert, a drag to another insert) leave
// them alone.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
beforeAll(() => {
  const noop = () => {};
  const mem = new Map<string, string>();
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, setInterval, clearInterval, clearTimeout });
  vi.stubGlobal('localStorage', { getItem: (k: string) => mem.get(k) ?? null, setItem: (k: string, v: string) => void mem.set(k, v), removeItem: (k: string) => void mem.delete(k) });
  vi.stubGlobal('document', { querySelector: () => null, activeElement: null });
  vi.stubGlobal('requestAnimationFrame', (f: () => void) => setTimeout(f, 0));
});

let mock: MockBackend;
let A: typeof import('./actions');
let store: typeof import('./store');
let edit: typeof import('./edit');
let sc: typeof import('./sidechain');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  A = await import('./actions');
  store = await import('./store');
  sc = await import('./sidechain');
  store.setS('catalog', await mock.fxCatalog());
  await sync();
});

/** A Patcher on the first non-master insert holding a Compressor wired From → Comp → To. */
async function patched(): Promise<{ ins: Id; owner: Id; comp: Id }> {
  const S = store.S;
  const ins = S.project.inserts[1].id;
  const owner = store.allocId();
  const pfx: Fx = { id: owner, type: 'patcher', bypass: false, preset: null, params: {} };
  await edit.commit([{ op: 'putFx', insertId: ins, fx: pfx }], 'add');
  await sync(); // a new Patcher takes the next id for its passthrough cable
  const comp = store.allocId(), a = store.allocId(), b = store.allocId();
  const cfx = newFx(S.catalog!, comp, 'comp', S.project.bpm);
  await edit.commit([{
    op: 'editPatch', patcherId: owner, changes: [
      { change: 'add', module: { fx: cfx, label: '', x: 0, y: 0 } },
      { change: 'connect', cable: { id: a, from: { kind: 'input' }, to: { kind: 'module', id: comp }, gain: 1, mute: false } },
      { change: 'connect', cable: { id: b, from: { kind: 'module', id: comp }, to: { kind: 'output' }, gain: 1, mute: false } },
    ],
  }], 'wire');
  await sync();
  return { ins, owner, comp };
}

const moduleOf = (owner: Id, id: Id) => store.findFx(owner)?.f.patch?.modules.find(m => m.fx.id === id);

describe('effects inside a Patcher', () => {
  it('are found with their Patcher and the insert it sits on', async () => {
    const { ins, owner, comp } = await patched();
    const ff = store.findFx(comp)!;
    expect(ff.m.id).toBe(ins);
    expect(ff.owner?.id).toBe(owner);
    expect(ff.f.type).toBe('comp');
    expect(store.findFx(owner)?.owner).toBeUndefined();
    expect(store.findFx(987654)).toBeNull();
  });

  it('take edits by id (bypass, preset) on the Patcher’s insert', async () => {
    const { owner, comp } = await patched();
    A.toggleBypass(comp);
    await sync();
    expect(moduleOf(owner, comp)?.fx.bypass).toBe(true);
    A.loadPreset(comp, 1);
    await sync();
    expect(moduleOf(owner, comp)?.fx.preset).toBe(1);
  });

  it('swap type in place: same position and cables, a fresh id', async () => {
    const { owner, comp } = await patched();
    A.swapFxType(comp, 'fet');
    await sync();
    const g = store.findFx(owner)!.f.patch!;
    expect(g.modules.length).toBe(1);
    const now = g.modules[0].fx;
    expect(now.type).toBe('fet');
    expect(now.id).not.toBe(comp);
    expect(g.cables.filter(c => (c.to.kind === 'module' && c.to.id === now.id) || (c.from.kind === 'module' && c.from.id === now.id)).length).toBe(2);
    expect(store.S.project.inserts.some(m => m.fx.some(f => f.type === 'fet'))).toBe(false);
  });

  it('take no sidechain from another insert and do not drag to another insert', async () => {
    const { owner, comp } = await patched();
    expect(sc.keyMenu(comp)).toEqual([]);
    const other = store.S.project.inserts[2].id;
    await sc.setKey(comp, other);
    await sync();
    expect(moduleOf(owner, comp)?.fx.key ?? null).toBeNull();
    const before = structuredClone(store.S.project.inserts.map(m => m.fx.map(f => f.id)));
    expect(await A.moveFxTo([comp], other, false)).toBeUndefined();
    expect(store.S.project.inserts.map(m => m.fx.map(f => f.id))).toEqual(before);
  });

  it('copied to another insert, a Patcher takes new ids throughout and the copy is wired the same', async () => {
    const { owner, comp } = await patched();
    const other = store.S.project.inserts[2].id;
    await A.moveFxTo([owner], other, true);
    await sync();
    const copy = store.S.project.inserts.find(m => m.id === other)!.fx.find(f => f.type === 'patcher')!;
    expect(copy, 'the engine took the copy').toBeTruthy();
    const orig = store.findFx(owner)!.f.patch!, g = copy.patch!;
    const ids = (p: typeof g) => [...p.modules.map(m => m.fx.id), ...p.cables.map(c => c.id)];
    expect(copy.id).not.toBe(owner);
    expect(ids(g).filter(id => ids(orig).includes(id) || id === owner)).toEqual([]);
    const m = g.modules[0].fx.id;
    expect(m).not.toBe(comp);
    expect(g.cables.map(c => [c.from.kind === 'module' ? 'm' : c.from.kind, c.to.kind === 'module' ? 'm' : c.to.kind]).sort())
      .toEqual(orig.cables.map(c => [c.from.kind === 'module' ? 'm' : c.from.kind, c.to.kind === 'module' ? 'm' : c.to.kind]).sort());
    expect(g.cables.every(c => (c.from.kind !== 'module' || c.from.id === m) && (c.to.kind !== 'module' || c.to.id === m))).toBe(true);
  });

  it('moved to another insert, a Patcher keeps the automation and bindings of its effects', async () => {
    const { owner, comp } = await patched();
    const lane = store.allocId();
    await edit.commit([{ op: 'putAutomation', automation: { id: lane, name: 'thr', color: '#fff', target: { kind: 'mix', fxId: comp }, points: [] } }], 'lane');
    await sync();
    const other = store.S.project.inserts[2].id;
    await A.moveFxTo([owner], other, false);
    await sync();
    expect(store.findFx(comp)?.m.id).toBe(other);
    expect((store.S.project.automations ?? []).map(a => a.id)).toContain(lane);
    // removed for good, its effects' lanes go
    A.removeFx(owner);
    await sync();
    expect((store.S.project.automations ?? []).map(a => a.id)).not.toContain(lane);
  });

  it('a knob on an effect inside a Patcher moves that effect at once, adding no slot', async () => {
    const { ins, owner, comp } = await patched();
    const slots = store.S.project.inserts.find(m => m.id === ins)!.fx.length;
    const fx = { ...store.plain(moduleOf(owner, comp)!.fx), params: { ...store.plain(moduleOf(owner, comp)!.fx.params), thr: -31 } };
    const done = edit.commit([{ op: 'putFx', insertId: ins, fx }], 'knob');
    // the local mirror, before the engine replies (replies are held during a drag)
    expect(moduleOf(owner, comp)?.fx.params.thr).toBe(-31);
    expect(store.S.project.inserts.find(m => m.id === ins)!.fx.length).toBe(slots);
    await done;
    await sync();
    expect(moduleOf(owner, comp)?.fx.params.thr).toBe(-31);
    expect(store.S.project.inserts.find(m => m.id === ins)!.fx.length).toBe(slots);
  });
});

describe('Instrument Patcher', () => {
  it('creates six independent patches and clones the note input, layers and graph in one step', async () => {
    const { sounds, makePatch } = await import('./instrumentPatch');
    const { cloneChannel } = await import('./pattern');
    for (const sound of sounds) {
      await makePatch(sound);
      await sync();
      const p = store.S.project;
      const bus = p.inserts.find(m => m.name === sound.name)!;
      const voices = p.channels!.filter(c => c.func?.layer?.bus === bus.id);
      expect(voices).toHaveLength(sound.voices.length);
      expect(voices.every(c => c.func?.layer?.input === voices[0].id)).toBe(true);
      expect(voices.map(c => c.kind === 'synth' && c.synth.preset)).toEqual(sound.voices.map(v => v[0]));
      expect(bus.fx[0].patch?.cables.filter(c => c.to.kind === 'output' && c.from.kind === 'instrument').map(c => c.from))
        .toEqual(voices.map(c => ({ kind: 'instrument', id: c.insert })));
    }
    const root = store.S.project.channels!.find(c => c.name === 'Left Bank')!;
    await cloneChannel(root);
    await sync();
    const p = store.S.project;
    const clone = p.channels!.find(c => c.name === 'Left Bank 2')!;
    const voices = p.channels!.filter(c => c.func?.layer?.input === clone.id);
    expect(voices.map(c => c.func!.layer!.keyLo)).toEqual([0,60,60]);
    expect(voices[2].func!.layer!.velLo).toBe(89);
    const fx = (id: Id) => p.inserts.find(m => m.id === id)!.fx[0];
    const patch = fx(clone.func!.layer!.bus).patch!;
    expect(patch.modules[0].fx.id).not.toBe(fx(root.func!.layer!.bus).patch!.modules[0].fx.id);
    expect(patch.cables.every(({ from }) => from.kind !== 'instrument' || voices.some(v => v.insert === from.id))).toBe(true);
    await mock.undo();
    await sync();
    expect(store.S.project.channels!.some(c => c.func?.layer?.input === clone.id)).toBe(false);
    await mock.redo();
    await sync();
    expect(store.S.project.channels!.filter(c => c.func?.layer?.input === clone.id)).toHaveLength(3);
  });
});

it('replacing a muted channel keeps the mix and group across all layers', async () => {
  const { sounds, makePatch } = await import('./instrumentPatch');
  const original = { ...store.plain(store.S.project.channels![0]), group: 'Band', mute: true, solo: true, vol: .42, pan: -.3 };
  await edit.commit([{ op: 'putChannel', channel: original }], 'Mix');
  await sync();
  await makePatch(sounds.find(x => x.name === 'Left Bank')!, store.S.project.channels![0]);
  await sync();
  const p = store.S.project;
  const voices = p.channels!.filter(c => c.func?.layer?.input === original.id);
  expect(voices).toHaveLength(3);
  expect(voices[0]).toMatchObject({ mute: true, solo: true });
  for (const c of voices.slice(1)) expect(c).toMatchObject({ mute: false, solo: false, group: 'Band', color: original.color });
  expect(p.inserts.find(m => m.id === voices[0].func!.layer!.bus)).toMatchObject({ vol: .42, pan: -.3 });
});

it('removing a wrapped sample detaches surviving instruments', async () => {
  const { makePatch, addLayer } = await import('./instrumentPatch');
  const c = store.S.project.channels!.find(x => x.kind === 'sample')!;
  const source = c.source;
  await makePatch(undefined, c);
  await sync();
  addLayer(store.S.project.channels!.find(x => x.id === c.id)!, { kind: 'synth', preset: 'Keys Soft' });
  await sync();
  const id = store.S.project.channels!.find(x => x.id !== c.id && x.func?.layer?.input === c.id)!.id;
  await edit.commit([{ op: 'removeSource', id: source }], 'Remove source');
  await sync();
  const layer = store.S.project.channels!.find(x => x.id === id)!;
  expect(layer.func?.layer).toBeUndefined();
  expect(await edit.commit([{ op: 'putChannel', channel: { ...store.plain(layer), pan: .3 } }], 'Pan')).toBe(true);
});

it('separates a legacy bus without losing its cables, then detaches a voice in one undo step', async () => {
  const { splitInputs, disconnectLayer } = await import('./instrumentPatch');
  const { ins, owner } = await patched();
  const channels = store.S.project.channels!.slice(0, 2);
  const input = channels[0].id;
  const { chanFuncDefault } = await import('../api/types');
  const layer = { input, bus: ins, keyLo: 0, keyHi: 127, velLo: 1, velHi: 127, transpose: 0 };
  await edit.commit(channels.map(c => ({ op: 'putChannel', channel: { ...store.plain(c), insert: ins, func: { ...chanFuncDefault(), layer } } })), 'Legacy');
  await sync();
  const fx = () => store.S.project.inserts.find(m => m.id === ins)!.fx.find(f => f.id === owner)!;
  const members = () => store.S.project.channels!.filter(c => c.func?.layer?.input === input);
  expect(await splitInputs(fx(), members())).toBe(true);
  await sync();
  const routes = () => fx().patch!.cables.filter(c => c.from.kind === 'instrument');
  expect(routes()).toHaveLength(4);
  expect(new Set(members().map(c => c.insert)).size).toBe(2);
  const source = members()[1].insert;
  expect(await disconnectLayer(members()[1])).toBe(true);
  await sync();
  expect(routes()).toHaveLength(2);
  expect(store.S.project.inserts.find(m => m.id === source)).toMatchObject({ master: true, sends: [] });
  await mock.undo();
  await sync();
  expect(routes()).toHaveLength(4);
  expect(members()).toHaveLength(2);
});

it('moves and copies an instrument slot with its private sources and leaves the audio input alone', async () => {
  const { startInstrument, addLayer } = await import('./instrumentPatch');
  const { owner } = await patched();
  const strips = store.mixerInserts().length, rows = store.publicChannels().length;
  await startInstrument(owner, { kind: 'musicbox' });
  await sync();
  const root = store.publicChannels().find(c => c.func?.patchOwner === owner)!;
  addLayer(root, { kind: 'resonator' });
  await sync();
  expect(store.publicChannels()).toHaveLength(rows + 1);
  expect(store.mixerInserts()).toHaveLength(strips);
  const target = store.mixerInserts()[2].id;
  await A.moveFxTo([owner], target, false);
  await sync();
  const check = (id: Id, bus: Id) => {
    const voices = store.S.project.channels!.filter(c => c.func?.patchOwner === id);
    expect(voices).toHaveLength(2);
    expect(voices.every(c => c.func?.layer?.bus === bus)).toBe(true);
    const cables = store.findFx(id)!.f.patch!.cables;
    expect(cables.filter(c => c.from.kind === 'input')).toHaveLength(2);
    for (const c of voices) expect(cables.some(k => k.from.kind === 'instrument' && k.from.id === c.insert)).toBe(true);
  };
  check(owner, target);
  await A.moveFxTo([owner], 0, true);
  await sync();
  const copy = store.S.project.inserts[0].fx.find(f => f.type === 'patcher')!;
  check(copy.id, 0);
  expect(store.publicChannels()).toHaveLength(rows + 2);
  expect(store.mixerInserts()).toHaveLength(strips);
  await mock.undo();
  await sync();
  expect(store.publicChannels()).toHaveLength(rows + 1);
  check(owner, target);
});

it('clones a shared legacy strip once and separates both voices without duplicate routes', async () => {
  const { splitInputs, strip } = await import('./instrumentPatch');
  const { cloneChannel } = await import('./pattern');
  const { chanFuncDefault } = await import('../api/types');
  const { ins, owner } = await patched();
  const channels = store.S.project.channels!.slice(0, 2);
  const input = channels[0].id, shared = store.allocId();
  const layer = { input, bus: ins, keyLo: 0, keyHi: 127, velLo: 1, velHi: 127, transpose: 0 };
  await edit.commit([
    { op: 'putInsert', insert: { ...strip(shared, 'Shared', '#468'), master: false, sends: [{ to: ins, gain: 1 }] } },
    ...channels.map(c => ({ op: 'putChannel' as const, channel: { ...store.plain(c), insert: shared, func: { ...chanFuncDefault(), layer } } })),
  ], 'Shared voices');
  await sync();
  const members = () => store.S.project.channels!.filter(c => c.func?.layer?.input === input);
  await cloneChannel(members()[0]);
  await sync();
  const copies = store.S.project.channels!.filter(c => c.func?.layer && c.func.layer.input !== input);
  expect(copies).toHaveLength(2);
  expect(copies[0].insert).toBe(copies[1].insert);
  expect(copies[0].insert).not.toBe(shared);
  expect(await splitInputs(store.findFx(owner)!.f, members())).toBe(true);
  await sync();
  expect(members()[0].insert).not.toBe(members()[1].insert);
  expect(store.findFx(owner)!.f.patch!.cables.filter(c => c.from.kind === 'instrument')).toHaveLength(4);
});

it('keeps the private strips of a patch out of the sidechain menus', async () => {
  const { startInstrument, addLayer } = await import('./instrumentPatch');
  const { owner } = await patched();
  await startInstrument(owner, { kind: 'musicbox' });
  await sync();
  addLayer(store.publicChannels().find(c => c.func?.patchOwner === owner)!, { kind: 'resonator' });
  await sync();
  expect(store.S.project.inserts.length).toBeGreaterThan(store.mixerInserts().length);
  const menu = sc.sidechainItems(store.mixerInserts()[2]);
  const rows = menu.t === 'sub' ? menu.items.flatMap(i => (i.t === 'item' ? [i.label] : [])) : [];
  expect(rows.length).toBeGreaterThan(0);
  expect(rows.filter(l => l.includes('-1'))).toEqual([]);
});

it('shows a module’s own look-ahead, not an envelope an older file has for it', async () => {
  const au = await import('./automation');
  const { flush } = await import('solid-js');
  const { owner, comp } = await patched();
  A.swapFxType(comp, 'limit');
  await sync();
  const id = store.findFx(owner)!.f.patch!.modules[0].fx.id;
  const auto = (aid: Id, param: string) => ({ id: aid, name: param, color: '#fff', target: { kind: 'fx' as const, fxId: id, param }, points: [{ t: 0, v: 1 }, { t: 4, v: 1 }] });
  const clip = (cid: Id, ref: Id) => ({ ...store.rawOf(store.S.project).clips[0], id: cid, kind: 'auto' as const, ref, track: 7, start: 0, len: 4, offset: 0, muted: false });
  const p = structuredClone(store.rawOf(store.S.project));
  store.setS('project', { ...p, automations: [auto(9001, 'look'), auto(9002, 'ceil')], clips: [...p.clips, clip(9003, 9001), clip(9004, 9002)] });
  flush();
  const target = (param: string) => ({ kind: 'fx' as const, fxId: id, param });
  expect([au.isAutomated(target('look')), au.isAutomated(target('ceil'))]).toEqual([false, true]);
  expect(au.autoDisplay(target('look'))).toBeNull();
});
