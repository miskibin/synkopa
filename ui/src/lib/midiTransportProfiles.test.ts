import { expect, test } from 'vitest';
import { applyTransportProfile, detectAkaiControlPort, detectProfilePort, transportProfiles } from './midiTransportProfiles';
import type { MidiActionConfig } from '../api/types';

const port = (id: string, name: string) => ({ id, name });

test('detection identifies the model and role without guessing between ambiguous ports', () => {
  const keys = port('a', 'IMPACT LX25+ MIDI1'), second = port('b', 'MIDIIN2 (IMPACT LX25+)');
  const [nektar, korg] = transportProfiles;
  expect(detectProfilePort([keys, second], nektar)).toEqual(keys);
  expect(detectProfilePort([port('a', 'Impact LX25+ MIDI2'), port('b', 'Impact LX25 mk3')], nektar)).toBeUndefined();
  expect(detectProfilePort([keys, { ...keys, id: 'b' }], nektar)).toBeUndefined();
  expect(detectProfilePort([port('k', 'nanoKONTROL2:nanoKONTROL2 SLIDER/KNOB 24:0')], korg)?.id).toBe('k');
  expect(detectAkaiControlPort([port('m', 'MPK mini IV MIDI Port'), port('d', 'MPK mini IV DAW Port'),
    port('s', '2- MPK mini IV Software Control Port')])?.id).toBe('s');
});

test('the profile fills empty controls without overriding a learned button or action', () => {
  const device = port('a', 'Impact LX25+');
  const cfg: MidiActionConfig = { input: null, bindings: [
    { action: 'undo', device, source: { channel: 15, kind: 'cc', number: 102 }, press: 'momentary' },
    { action: 'stop', device, source: { channel: 2, kind: 'note', number: 10 }, press: 'momentary' },
  ] };
  const out = applyTransportProfile(cfg, transportProfiles[0], device, device);
  expect(out.input).toBeNull();
  expect(out.bindings.slice(0, 2)).toEqual(cfg.bindings);
  expect(out.bindings.slice(2).map(b => [b.action, b.source])).toEqual([
    ['rewind', { channel: 15, kind: 'cc', number: 103 }],
    ['forward', { channel: 15, kind: 'cc', number: 104 }],
    ['playPause', { channel: 15, kind: 'cc', number: 106 }],
    ['record', { channel: 15, kind: 'cc', number: 107 }],
    ['prevChannel', { channel: 15, kind: 'cc', number: 109 }],
    ['nextChannel', { channel: 15, kind: 'cc', number: 110 }],
  ]);
});
