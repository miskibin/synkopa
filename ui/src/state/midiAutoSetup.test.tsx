// @vitest-environment jsdom
// A keyboard Synkopa knows (Nektar Impact LX+) works when it is first connected: its buttons run
// the app, its fader and pan knob follow the selected channel, and what the user removes stays removed.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

const LX = { id: 'lx', name: 'Impact LX25+' };
const PORTS = [LX, { id: 'lx2', name: 'MIDIIN2 (Impact LX25+)' }, { id: 'keys', name: 'Some Keys' }];
let mock: MockBackend, store: typeof import('./store'), ui: typeof import('./ui'), actions: typeof import('./midiActions'), midi: typeof import('./midi');
let stop = () => {};
const until = (check: () => void) => vi.waitFor(() => { settle(); check(); }, { timeout: 5000, interval: 10 });
const press = (cc: number) => { mock.injectMidi([0xbf, cc, 127]); mock.injectMidi([0xbf, cc, 0]); };

beforeEach(async () => {
  localStorage.clear();
  mock = (await (await import('../api/backend')).getBackend()) as MockBackend;
  store = await import('./store'); ui = await import('./ui'); actions = await import('./midiActions'); midi = await import('./midi');
  await syncEngine(mock, store, await import('./edit'));
  mock.mockMidiInputPorts(PORTS);
  midi.startMidi();
  await mock.midiSelectDevice(null);
  await mock.midiSetActions({ input: null, bindings: [] });
  await mock.setGlobalMidiMaps([]);
  await until(() => expect(midi.midiStatus()?.connected).toBeNull());
  stop = actions.startMidiActions();
  await until(() => expect(actions.actionConfig()?.bindings).toEqual([]));
});
afterEach(() => stop());

it('sets the buttons, the fader and the pan knob up on the first connection', async () => {
  await mock.midiSelectDevice('lx');
  await until(() => expect(actions.actionConfig()!.bindings.map(b => [b.action, b.source.number])).toEqual([
    ['loop', 102], ['rewind', 103], ['forward', 104], ['stop', 105], ['playPause', 106], ['record', 107], ['prevChannel', 109], ['nextChannel', 110],
  ]));
  await until(() => expect(store.S.globalMaps.map(m => [m.cc, m.target.kind])).toEqual([[7, 'selChanVol'], [10, 'selChanPan']]));
  // the buttons act: » moves the start marker to the next bar, « back
  (await import('./pattern')).setPatMode(false);
  ui.setU('start', 5);
  await until(() => expect(midi.midiStatus()?.control?.connected?.id).toBe('lx'));
  press(104);
  await until(() => expect(ui.U.start).toBe(8));
  press(103);
  await until(() => expect(ui.U.start).toBe(4));
});

it('keeps what the user mapped, and a removed mapping stays removed', async () => {
  const own = { action: 'undo' as const, device: LX, source: { kind: 'cc' as const, channel: 15, number: 106 }, press: 'momentary' as const };
  await actions.saveActions({ input: null, bindings: [own] });
  await mock.midiSelectDevice('lx');
  await until(() => expect(actions.actionConfig()!.bindings.length).toBe(8)); // 7 free ones and the user's
  expect(actions.bindingOf('undo')!.source.number).toBe(106);
  expect(actions.bindingOf('playPause')).toBeUndefined();
  await until(() => expect(store.S.globalMaps.length).toBe(2));
  await until(() => expect(localStorage.getItem('wave.midiProfiles')).toContain('nektar'));
  actions.removeActionBinding('stop');
  await until(() => expect(actions.bindingOf('stop')).toBeUndefined());
  await mock.midiSelectDevice(null);
  await until(() => expect(midi.midiStatus()?.connected).toBeNull());
  await mock.midiSelectDevice('lx');
  await until(() => expect(midi.midiStatus()?.connected?.id).toBe('lx'));
  await new Promise(r => setTimeout(r, 50));
  expect(actions.bindingOf('stop')).toBeUndefined();
});

it('arms the new links, so the fader works at once', async () => {
  const arm = vi.spyOn(mock, 'armMidiCc');
  ui.setU('selCh', store.S.project.channels![0].id);
  await mock.midiSelectDevice('lx');
  await until(() => expect(arm.mock.calls.map(c => c[0])).toEqual(expect.arrayContaining([7, 10])));
  arm.mockRestore();
});

it('leaves a control that drives a parameter to it', async () => {
  await mock.setGlobalMidiMaps([{ id: 1, cc: 103, channel: 15, target: { kind: 'insertVol', id: 0 }, min: 0, max: 1, enabled: true }]);
  await mock.midiSelectDevice('lx');
  await until(() => expect(actions.actionConfig()!.bindings.length).toBe(7));
  expect(actions.bindingOf('rewind')).toBeUndefined();
});

it('links that could not be saved are written again on the next connection', async () => {
  const save = vi.spyOn(mock, 'setGlobalMidiMaps').mockRejectedValue(new Error('disk full'));
  await mock.midiSelectDevice('lx');
  await until(() => expect(save).toHaveBeenCalledTimes(1));
  await new Promise(r => setTimeout(r, 60)); settle();
  expect(localStorage.getItem('wave.midiProfiles')).toBeNull();
  save.mockRestore();
  await mock.midiSelectDevice(null);
  await until(() => expect(midi.midiStatus()?.connected).toBeNull());
  await mock.midiSelectDevice('lx');
  await until(() => expect(localStorage.getItem('wave.midiProfiles')).toContain('nektar'));
  expect(store.S.globalMaps.length).toBe(2);
});

it('« and » move the pattern\'s start in PAT mode, not the song\'s', async () => {
  const P = await import('./pattern'), A = await import('./actions');
  const pt = P.patById(P.modePattern()!.id)!, wasPat = P.patMode();
  P.setPatMode(true); settle();
  P.setPatLoop(pt.id, null); P.setPatStart(pt.id, 0); ui.setU('start', 5); settle();
  A.stepBar(1); settle();
  expect(P.patStartOf(pt.id)).toBe(pt.len > 4 ? 4 : 0); // past a one-bar pattern's end it loops
  expect(ui.U.start).toBe(5);
  P.setPatStart(pt.id, pt.len - 1); settle();
  A.stepBar(-1); settle();
  expect(P.patStartOf(pt.id)).toBe(pt.len - 4);
  P.setPatMode(wasPat); settle();
});

it('leaves an unknown keyboard and the second LX port alone', async () => {
  for (const id of ['keys', 'lx2']) {
    await mock.midiSelectDevice(id);
    await until(() => expect(midi.midiStatus()?.connected?.id).toBe(id));
    await new Promise(r => setTimeout(r, 30));
    expect(actions.actionConfig()!.bindings).toEqual([]);
  }
});

it('a save that fails is tried once per connection, and again on the next one', async () => {
  const save = vi.spyOn(mock, 'midiSetActions').mockRejectedValue(new Error('disk full'));
  await mock.midiSelectDevice('lx');
  await until(() => expect(save).toHaveBeenCalled());
  await new Promise(r => setTimeout(r, 60)); settle();
  expect(save).toHaveBeenCalledTimes(1);
  expect(localStorage.getItem('wave.midiProfiles')).toBeNull();
  save.mockRestore();
  await mock.midiSelectDevice(null);
  await until(() => expect(midi.midiStatus()?.connected).toBeNull());
  await mock.midiSelectDevice('lx');
  await until(() => expect(actions.actionConfig()!.bindings.length).toBe(8));
});
