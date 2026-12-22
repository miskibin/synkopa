// @vitest-environment jsdom
// Which telemetry frames keep the shared frame loop running.
import { describe, expect, it } from 'vitest';
import { encodeFrame } from '../api/telemetry';
import { frameMoves, tele } from './telemetry';

describe('what counts as moving in a telemetry frame', () => {
  it('playback and sound do, silence and the processor load do not', () => {
    const f = { ...tele.frame, ins: new Map([[0, { l: 0, r: 0, rl: 0, rr: 0 }]]), cpu: 0.4 };
    expect(frameMoves(f)).toBe(false);
    expect(frameMoves({ ...f, playing: true })).toBe(true);
    expect(frameMoves({ ...f, patBeat: 0 })).toBe(true);
    expect(frameMoves({ ...f, previewing: true })).toBe(true);
    expect(frameMoves({ ...f, inLevel: 0.1 })).toBe(true);
    expect(frameMoves({ ...f, ins: new Map([[3, { l: 0, r: 0.2, rl: 0, rr: 0 }]]) })).toBe(true);
  });
});

describe('an insert that is gone', () => {
  it('leaves no level behind that would keep the loop awake', () => {
    const f = { seq: 1, beat: 0, playing: false, recording: false, previewing: false, inLevel: 0, previewPos: -1, cpu: 0, fx: [], rec: null };
    const ins = (id: number, l: number) => ({ id, l, r: l, rl: l, rr: l });
    expect(tele.decode(encodeFrame({ ...f, ins: [ins(0, 0), ins(7, 0.5)] }))).toBe(true);
    expect(frameMoves(tele.frame)).toBe(true);
    expect(tele.decode(encodeFrame({ ...f, seq: 2, ins: [ins(0, 0)] }))).toBe(true);
    expect([...tele.frame.ins.keys()]).toEqual([0]);
    expect(frameMoves(tele.frame)).toBe(false);
  });
});
