import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import type { Id, PluginParam } from '../api/types';
// Last tweaked (issue #360): the tracker records the control a tweak touched — a knob's drag or
// wheel, a plugin parameter written through the parameter list, one moved in the plugin's own
// window (the poll over `pluginParams`) — and the act makes the clip; undo owns it afterwards.

const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, setInterval: () => 0, clearInterval: noop, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: noop, removeItem: noop });
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
let A: typeof import('./automation');
let lib: typeof import('../lib/automation');
let libClip: typeof import('../lib/clipOps');
let LT: typeof import('./lastTweaked');

const chanVol = (id: Id) => ({ kind: 'chanVol' as const, id });
const trackVol = (id: Id) => ({ kind: 'trackVol' as const, id });
const pluginParam = (fxId: Id, paramId: number) => ({ kind: 'plugin' as const, fxId, paramId });

beforeEach(async () => {
  vi.resetModules();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('./store');
  ui = await import('./ui');
  edit = await import('./edit');
  A = await import('./automation');
  lib = await import('../lib/automation');
  libClip = await import('../lib/clipOps');
  LT = await import('./lastTweaked');
  await mock.on('state', edit.onStateEvent); // main.tsx wires this in the app
  await mock.projectOpen();
  store.replaceState(await mock.getState());
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
  LT.setParamsReaderForTests(null);
  A.setBeatSourceForTests(null);
});

describe('the tracker', () => {
  it('records a control tweak (drag) and keeps the colour a re-note does not carry', () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    const t = A.autoTweak(chanVol(ch), 'Volume', () => null, { color: '#e0a44a' });
    t.move(0.5);
    t.end();
    expect(LT.lastTweaked()?.target).toEqual(chanVol(ch));
    expect(LT.lastTweaked()?.color).toBe('#e0a44a');
    // the override path re-notes the same control with nothing but the target: what the first note knew stays
    A.noteManualTweak(chanVol(ch));
    expect(LT.lastTweaked()?.color).toBe('#e0a44a');
  });

  it('records a wheel tweak of a plugin parameter with its value and name, and follows the value', () => {
    A.autoWheel(pluginParam(42, 7), 'k42:7', 'Cutoff', 0.5, () => null, { current: 0.5, paramLabel: 'Cutoff' });
    expect(LT.lastTweaked()?.target).toEqual(pluginParam(42, 7));
    expect(LT.lastTweaked()?.current).toBe(0.5);
    expect(LT.lastTweaked()?.paramLabel).toBe('Cutoff');
    A.autoWheel(pluginParam(42, 7), 'k42:7', 'Cutoff', 0.9, () => null, { current: 0.9, paramLabel: 'Cutoff' });
    expect(LT.lastTweaked()?.current).toBe(0.9);
  });

  it('the same control at the same value is one note: the record keeps its identity', () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    LT.noteLastTweaked(chanVol(ch));
    const first = LT.lastTweaked();
    LT.noteLastTweaked(chanVol(ch)); // every pointermove of a drag notes again
    expect(LT.lastTweaked()).toBe(first);
  });

  it('never records a global-only selection target (it is a binding, not a control)', () => {
    LT.noteLastTweaked({ kind: 'selChanVol' });
    LT.noteLastTweaked({ kind: 'selChanPan' });
    LT.noteLastTweaked(null);
    expect(LT.lastTweaked()).toBeNull();
  });

  it('notes never touch the store or the arrangement redraw signals', () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    const before = { proj: store.projVersion(), arr: store.arrVersion() };
    for (let i = 0; i < 200; i++) LT.noteLastTweaked(i % 2 ? chanVol(ch) : trackVol(store.S.project.tracks[0]?.id ?? 1), { current: i / 200 });
    expect(store.projVersion()).toBe(before.proj);
    expect(store.arrVersion()).toBe(before.arr);
  });

  it('a note does not dirty the project', () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    expect(store.S.dirty).toBe(false);
    LT.noteLastTweaked(chanVol(ch), { current: 0.5 });
    expect(store.S.dirty).toBe(false);
  });
});

describe('targetAlive', () => {
  it('says what a deleted channel, effect, track or clip leaves behind', () => {
    const p = store.S.project;
    const ch = p.channels?.[0]?.id ?? 1;
    expect(lib.targetAlive(p, chanVol(ch))).toBe(true);
    expect(lib.targetAlive(p, chanVol(999_999))).toBe(false);
    expect(lib.targetAlive(p, { kind: 'fx', fxId: 999_999, param: 'mix' })).toBe(false);
    expect(lib.targetAlive(p, trackVol(p.tracks[0]?.id ?? 1))).toBe(true);
    expect(lib.targetAlive(p, trackVol(999_999))).toBe(false);
    // a plugin instrument target wants a channel that still hosts a plugin
    expect(lib.targetAlive(p, { kind: 'pluginInst', chanId: ch, paramId: 0 })).toBe(false);
    expect(lib.targetAlive(p, { kind: 'clipGain', id: 999_999 })).toBe(false);
    expect(lib.targetAlive(p, { kind: 'selChanVol' })).toBe(false);
  });

  it('an instrument target dies when the channel under the id plays another instrument', () => {
    const p = store.S.project;
    const keys = p.channels!.find(c => c.kind === 'keys');
    const sample = p.channels!.find(c => c.kind === 'sample');
    if (keys && sample) {
      // Replace keeps the channel's id while swapping the instrument: the family decides, not the id
      expect(lib.targetAlive(p, { kind: 'keys', chanId: keys.id, param: 'release' })).toBe(true);
      expect(lib.targetAlive(p, { kind: 'keys', chanId: sample.id, param: 'release' })).toBe(false);
      expect(lib.targetAlive(p, { kind: 'synth', chanId: sample.id, param: 'cutoff' })).toBe(false);
    }
    const anyOther = p.channels!.find(c => c.kind !== 'resonator');
    expect(lib.targetAlive(p, { kind: 'resonator', chanId: anyOther!.id, param: 'decay' })).toBe(false);
  });

  it('a synth target wants the parameter to exist on the channel that Replace left behind', async () => {
    const synthLib = await import('../lib/synth');
    const pattern = await import('./pattern');
    const cat = await mock.fxCatalog(); // the mock serves the engine catalog: synth + hybrid sides
    store.setS('catalog', cat);
    const hybrid = pattern.pickedChannel({ kind: 'hybrid', preset: null });
    const plainSynth = pattern.pickedChannel({ kind: 'synth', preset: null });
    expect(hybrid, 'the mock catalog builds a Hybrid channel').toBeTruthy();
    expect(plainSynth, 'the mock catalog builds a Synth channel').toBeTruthy();
    // pickedChannel builds detached channels (id 0): distinct ids, and into the project they go
    const hybridId = 424_243, synthId = 424_244;
    await mock.applyOps([
      { op: 'putChannel', channel: { ...store.plain(hybrid!), id: hybridId } },
      { op: 'putChannel', channel: { ...store.plain(plainSynth!), id: synthId } },
    ]);
    store.replaceState(await mock.getState());
    const p = store.rawOf(store.S.project);
    // a Hybrid-only section parameter (smp_level) exists on the Hybrid, not on the plain Synth
    expect(lib.targetAlive(p, { kind: 'synth', chanId: hybridId, param: 'smp_level' }, cat)).toBe(true);
    expect(lib.targetAlive(p, { kind: 'synth', chanId: synthId, param: 'smp_level' }, cat)).toBe(false);
    // a core synth parameter exists on both
    const core = Object.keys(synthLib.synthDefaults(cat.synth))[0];
    expect(lib.targetAlive(p, { kind: 'synth', chanId: synthId, param: core }, cat)).toBe(true);
    expect(lib.targetAlive(p, { kind: 'synth', chanId: hybridId, param: core }, cat)).toBe(true);
    // without the catalog the family check still answers
    expect(lib.targetAlive(p, { kind: 'synth', chanId: synthId, param: 'smp_level' })).toBe(true);
  });
});

describe('create from the last tweaked control', () => {
  it('makes the clip at the start marker, seeded from the current value — one undo step round-trips it', async () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    const vol = store.S.project.channels?.find(c => c.id === ch)?.vol ?? 0.8;
    const clipsBefore = store.S.project.clips.length;
    ui.setU('start', 8);
    LT.noteLastTweaked(chanVol(ch));

    await A.automateLastTweaked();
    await edit.settled();

    const clip = store.S.project.clips.at(-1);
    expect(store.S.project.clips.length, 'one clip added').toBe(clipsBefore + 1);
    expect(clip?.kind).toBe('auto');
    expect(clip?.start).toBe(8);
    const auto = store.S.project.automations?.find(a => a.id === clip?.ref);
    expect(auto?.points[0].v, 'the envelope starts from the channel fader where it stands').toBeCloseTo(vol, 5);
    expect(auto?.target).toEqual(chanVol(ch));

    await mock.undo();
    store.replaceState(await mock.getState());
    expect(store.S.project.clips.length, 'one undo removes the clip').toBe(clipsBefore);
    expect(store.S.project.automations?.some(a => a.id === auto?.id)).toBe(false);
    await mock.redo();
    store.replaceState(await mock.getState());
    expect(store.S.project.clips.length, 'redo brings it back').toBe(clipsBefore + 1);
    // the tracker survives undo/redo untouched: it is session state, not project state
    expect(LT.lastTweaked()?.target).toEqual(chanVol(ch));
  });

  it('the loop, when there is one, is the region the clip covers', async () => {
    const ch = store.S.project.channels?.[0]?.id ?? 1;
    ui.setU('start', 0);
    await mock.applyOps([{ op: 'setLoop', loop: { a: 16, b: 32 } }]);
    store.replaceState(await mock.getState());
    LT.noteLastTweaked(chanVol(ch));
    await A.automateLastTweaked();
    await edit.settled();
    const clip = store.S.project.clips.at(-1);
    expect(clip?.start).toBe(16);
    expect(clip?.len).toBe(16);
  });

  it('refuses a target whose control is gone, says so, and clears the record', async () => {
    expect(store.S.project.tracks.length, 'the mock project has tracks to spare').toBeGreaterThan(1);
    const track = store.S.project.tracks[0];
    LT.noteLastTweaked(trackVol(track.id));
    await mock.applyOps([{ op: 'removeTrack', id: track.id }]);
    store.replaceState(await mock.getState());
    const clipsAfterRemoval = store.S.project.clips.length;

    await A.automateLastTweaked();
    await edit.settled();

    expect(store.S.project.clips.length, 'nothing dangles').toBe(clipsAfterRemoval);
    expect(LT.lastTweaked(), 'the dead record is gone').toBeNull();
    // with the track gone its name is gone with it: the truthful label is "? · Track volume"
    expect(ui.U.readout).toContain('Track volume');
  });

  it('says what is missing when nothing was tweaked yet', async () => {
    const i18n = await import('../lib/i18n');
    await A.automateLastTweaked();
    expect(ui.U.readout).toBe(i18n.t('a.au.lastNone'));
  });

  it('aborts when the project switches while a plugin parameter is read live', async () => {
    const fxId = Math.max(0, ...store.S.project.inserts.flatMap(m => m.fx.map(f => f.id))) + 1;
    const insert = store.S.project.inserts.find(m => m.id !== 0) ?? store.S.project.inserts[0];
    const fx = { id: fxId, type: 'plugin' as const, bypass: false, mix: 1, params: {}, preset: null, plugin: { format: 'vst3' as const, cid: 'test-cid', name: 'Testenser', vendor: '', path: '/test.vst3' } };
    await mock.applyOps([{ op: 'putFx', insertId: insert.id, fx }]);
    store.replaceState(await mock.getState());
    const clipsBefore = store.S.project.clips.length;
    LT.noteLastTweaked(pluginParam(fxId, 5), { current: 0.4, paramLabel: 'Cutoff' });
    // the read is in flight when the project switches: the record clears, the ids would name the new project
    LT.setParamsReaderForTests(async () => { LT.clearLastTweaked(); return [{ id: 5, name: 'Cutoff', value: 0.9, display: '', def: 0.5 }, { id: 6, name: 'Reso', value: 0.2, display: '', def: 0.2 }]; });
    await A.automateLastTweaked();
    await edit.settled();
    expect(store.S.project.clips.length, 'no clip for the old project in the new one').toBe(clipsBefore);
    expect(ui.U.readout.length).toBeGreaterThan(0);
  });
});

describe('the plugin window poll', () => {
  const params = (list: PluginParam[]) => async () => list;
  const list = (v: number): PluginParam[] => [{ id: 5, name: 'Cutoff', value: v, display: '', def: 0.5 }, { id: 6, name: 'Reso', value: 0.2, display: '', def: 0.2 }];

  it('seeds on first sight, then notes what moved in the plugin window', async () => {
    LT.setParamsReaderForTests(params(list(0.3)));
    await LT.editorTick([77]);
    expect(LT.lastTweaked(), 'the first read only seeds').toBeNull();

    LT.setParamsReaderForTests(params(list(0.6)));
    await LT.editorTick([77]);
    expect(LT.lastTweaked()?.target).toEqual(pluginParam(77, 5));
    expect(LT.lastTweaked()?.current).toBe(0.6);
    expect(LT.lastTweaked()?.paramLabel).toBe('Cutoff');
  });

  it('a parameter an envelope drives while the song plays is the automation, not the user', async () => {
    // a hosted plugin in the project: the poll reads the mock the way the engine answers
    const fxId = Math.max(0, ...store.S.project.inserts.flatMap(m => m.fx.map(f => f.id))) + 1;
    const insert = store.S.project.inserts.find(m => m.id !== 0) ?? store.S.project.inserts[0];
    const fx = { id: fxId, type: 'plugin' as const, bypass: false, mix: 1, params: {}, preset: null, plugin: { format: 'vst3' as const, cid: 'test-cid', name: 'Testenser', vendor: '', path: '/test.vst3' } };
    await mock.applyOps([{ op: 'putFx', insertId: insert.id, fx }]);
    store.replaceState(await mock.getState());
    // an envelope on parameter 5 (a real mock parameter), and the song playing
    const r = lib.createAutomationOps(store.S.project, null, pluginParam(fxId, 5), 'Env', '#e0a44a', 0, 8, () => 600, 0.5);
    await mock.applyOps(r.ops);
    store.replaceState(await mock.getState());

    await LT.editorTick([fxId]); // seeds through the real reader
    store.setS('transport', { ...store.S.transport, playing: true });
    await mock.pluginSetParam(fxId, 5, 0.95); // the "plugin window" moved the enveloped parameter
    await mock.pluginSetParam(fxId, 6, 0.85); // … and one without an envelope
    await LT.editorTick([fxId]);
    expect(LT.lastTweaked()?.target, 'the envelope moved it, not a hand').toEqual(pluginParam(fxId, 6));
    expect(LT.lastTweaked()?.current).toBe(0.85);
  });

  it('a failed read (the window closing) drops the snapshot instead of guessing', async () => {
    LT.setParamsReaderForTests(params(list(0.3)));
    await LT.editorTick([77]);
    LT.setParamsReaderForTests(async () => { throw new Error('gone'); });
    await LT.editorTick([77]);
    expect(LT.lastTweaked()).toBeNull();
    // back again: it re-seeds, it does not diff against the stale snapshot
    LT.setParamsReaderForTests(params(list(0.5)));
    await LT.editorTick([77]);
    expect(LT.lastTweaked()).toBeNull();
    LT.setParamsReaderForTests(params(list(0.9)));
    await LT.editorTick([77]);
    expect(LT.lastTweaked()?.current).toBe(0.9);
  });

  it('a closed editor drops its snapshot: reopening re-seeds instead of replaying a stale diff', async () => {
    LT.setParamsReaderForTests(params(list(0.3)));
    await LT.editorTick([77]);
    // the window closed; the parameter moved through the list while it was shut
    LT.setParamsReaderForTests(params(list(0.7)));
    await LT.editorTick([78]); // 77 is not open any more: its snapshot goes
    expect(LT.lastTweaked()).toBeNull();
    await LT.editorTick([77]); // reopened: the first read re-seeds at 0.7, no stale diff fires
    expect(LT.lastTweaked()).toBeNull();
    LT.setParamsReaderForTests(params(list(0.8)));
    await LT.editorTick([77]);
    expect(LT.lastTweaked()?.current, 'a change after the reopening is the hand again').toBe(0.8);
  });

  it('a parameter an envelope holds but no clip plays does not swallow the hand', async () => {
    const fxId = Math.max(0, ...store.S.project.inserts.flatMap(m => m.fx.map(f => f.id))) + 1;
    const insert = store.S.project.inserts.find(m => m.id !== 0) ?? store.S.project.inserts[0];
    const fx = { id: fxId, type: 'plugin' as const, bypass: false, mix: 1, params: {}, preset: null, plugin: { format: 'vst3' as const, cid: 'test-cid', name: 'Testenser', vendor: '', path: '/test.vst3' } };
    await mock.applyOps([{ op: 'putFx', insertId: insert.id, fx }]);
    store.replaceState(await mock.getState());
    // an envelope whose clip was deleted: the engine builds no drive for it
    const r = lib.createAutomationOps(store.S.project, null, pluginParam(fxId, 5), 'Env', '#e0a44a', 0, 8, () => 600, 0.5);
    await mock.applyOps(r.ops);
    await mock.applyOps([{ op: 'removeClips', ids: [r.clipId] }]);
    store.replaceState(await mock.getState());
    await LT.editorTick([fxId]);
    store.setS('transport', { ...store.S.transport, playing: true });
    await mock.pluginSetParam(fxId, 5, 0.95);
    await LT.editorTick([fxId]);
    expect(LT.lastTweaked()?.target, 'nothing drives the envelope: the move is the hand').toEqual(pluginParam(fxId, 5));
  });

  it('a value the UI itself wrote does not come back as a hand in the plugin window', async () => {
    LT.setParamsReaderForTests(params(list(0.3)));
    await LT.editorTick([77]);
    // the list's set(): it notes the parameter and its value becomes the poll's new baseline
    LT.noteLastTweaked(pluginParam(77, 5), { current: 0.6, paramLabel: 'Cutoff' });
    expect(LT.lastTweaked()?.target).toEqual(pluginParam(77, 5));
    // another control tweaked before the next read lands
    LT.noteLastTweaked(chanVol(store.S.project.channels?.[0]?.id ?? 1));
    LT.setParamsReaderForTests(params(list(0.6)));
    await LT.editorTick([77]); // reads 0.6 — already noted, no replay
    expect(LT.lastTweaked()?.target, 'B stays: the list write is not replayed as a plugin-window hand').toEqual(chanVol(store.S.project.channels?.[0]?.id ?? 1));
  });
});

describe('lane moves', () => {
  it('the record follows its lane when an insert above re-homes it under another id — the same way the engine remaps its own track-volume automations', () => {
    let p = store.rawOf(store.S.project);
    const oldId = p.tracks[2].id;
    LT.noteLastTweaked(trackVol(oldId), { color: '#e0a44a' });
    // a track-volume envelope on another lane rides along through the engine's remap
    const other = p.tracks[1].id;
    const r = lib.createAutomationOps(p, null, trackVol(other), 'Vol', '#e0a44a', 0, 8, () => 700);
    store.applyLocal(r.ops);
    // the ops always read the live project: where does the tweaked lane sit now?
    p = store.rawOf(store.S.project);
    const slot = p.tracks.findIndex(t => t.id === (LT.lastTweaked()!.target as { kind: 'trackVol'; id: number }).id);
    expect(slot, 'the record followed the automation lane\'s insert').toBeGreaterThan(0);

    store.applyLocal(libClip.insertTrackOps(p, 1, 424_242)); // a lane inserted above both

    const tracks = store.rawOf(store.S.project).tracks;
    expect(LT.lastTweaked()?.target, 'one slot down, like every lane below the insert').toEqual({ kind: 'trackVol', id: tracks[slot + 1].id });
    expect(LT.lastTweaked()?.color, 'what the note knew rides along').toBe('#e0a44a');
    // the engine's own remap stays consistent: the envelope follows its target lane (`other`,
    // slot 1 before the insert), the same rule the record just followed for its own lane
    const otherSlot = p.tracks.findIndex(t => t.id === other);
    expect(store.S.project.automations!.find(a => a.id === 700)!.target).toEqual({ kind: 'trackVol', id: store.S.project.tracks[otherSlot + 1].id });
  });
});
