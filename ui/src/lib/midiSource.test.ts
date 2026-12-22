// What a learned control is, from the messages it sent: the A-49's knobs (C1/C2) sweep through
// 64 and must read as knobs, its S1/S2 send Program Change, a momentary button sends 127 then 0,
// a latching one only one of them, and the three endless-encoder encodings repeat small steps.
import { describe, expect, it } from 'vitest';
import { classify, classifyCc, learnWait, LEARN_HELD_MS, LEARN_QUIET_MS, controlOf, mapHears, mapKey, parseMidi } from './midiSource';

describe('learnWait', () => {
  it('waits for the release of a button still held', () => {
    expect(learnWait([127])).toBe(LEARN_HELD_MS);
    expect(learnWait([127, 127, 127])).toBe(LEARN_QUIET_MS);
    expect(learnWait([64])).toBe(LEARN_QUIET_MS);
  });
});

describe('parseMidi', () => {
  it('reads the channel-voice messages a controller sends', () => {
    expect(parseMidi([0xb0, 74, 63])).toEqual({ source: { kind: 'cc', channel: 0, number: 74 }, value: 63 });
    expect(parseMidi([0xc0, 5])).toEqual({ source: { kind: 'program', channel: 0, number: 5 }, value: 5 });
    expect(parseMidi([0x93, 60, 100])).toEqual({ source: { kind: 'note', channel: 3, number: 60 }, value: 100 });
    expect(parseMidi([0xe0, 0, 64])?.source.kind).toBe('pitchBend');
    expect(parseMidi([0xd0, 90])?.source.kind).toBe('pressure');
  });
  it('a note-on with velocity 0 is a release, and clock or sysex bytes are nothing', () => {
    expect(parseMidi([0x90, 60, 0])).toBeNull();
    expect(parseMidi([0x80, 60, 40])).toBeNull();
    expect(parseMidi([0xf8])).toBeNull();
  });
});

describe('classify', () => {
  it('a knob sweeping across 64 is a knob, not a button (the A-49 C1 case)', () => {
    expect(classifyCc([60, 62, 63, 64, 65, 67])).toEqual({ kind: 'knob' });
    expect(classifyCc([64])).toEqual({ kind: 'knob' });
    expect(classifyCc([0, 1, 2, 3])).toEqual({ kind: 'knob' });
  });
  it('0/127 only is a button: momentary when the release follows the press, else latching', () => {
    expect(classifyCc([127, 0])).toEqual({ kind: 'button', press: 'momentary' });
    expect(classifyCc([127])).toEqual({ kind: 'button', press: 'latched' });
    expect(classifyCc([0])).toEqual({ kind: 'button', press: 'latched' });
  });
  it('repeating small steps are an endless encoder, per encoding', () => {
    expect(classifyCc([127, 127, 127])).toEqual({ kind: 'encoder', mode: 'twosComplement' });
    expect(classifyCc([1, 1, 1, 127, 127])).toEqual({ kind: 'encoder', mode: 'twosComplement' });
    expect(classifyCc([65, 65, 65, 63])).toEqual({ kind: 'encoder', mode: 'binaryOffset' });
    expect(classifyCc([1, 1, 65, 65, 65])).toEqual({ kind: 'encoder', mode: 'signedBit' });
  });
  it('Program Change and notes are buttons (latched and momentary)', () => {
    expect(classify({ kind: 'program', channel: 0, number: 1 }, [0])).toEqual({ kind: 'button', press: 'latched' });
    expect(classify({ kind: 'note', channel: 0, number: 36 }, [100])).toEqual({ kind: 'button', press: 'momentary' });
  });
  it('a momentary button toggles a parameter, a latching one follows it', () => {
    expect(controlOf({ kind: 'button', press: 'momentary' })).toEqual({ kind: 'button', mode: 'toggle' });
    expect(controlOf({ kind: 'button', press: 'latched' })).toEqual({ kind: 'button', mode: 'follow' });
    expect(controlOf({ kind: 'encoder', mode: 'signedBit' })).toEqual({ kind: 'encoder', mode: 'signedBit' });
  });
});

describe('map keys', () => {
  it('a channel-specific map hears its channel only; an any-channel map hears all', () => {
    expect(mapKey({ cc: 74, channel: 0 })).toBe('0:74');
    expect(mapKey({ cc: 74 })).toBe('*:74');
    expect(mapHears({ cc: 74, channel: 0 }, 0, 74)).toBe(true);
    expect(mapHears({ cc: 74, channel: 0 }, 1, 74)).toBe(false);
    expect(mapHears({ cc: 74, channel: null }, 9, 74)).toBe(true);
    expect(mapHears({ cc: 74 }, 9, 75)).toBe(false);
  });
});
