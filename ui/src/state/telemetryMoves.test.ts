// @vitest-environment jsdom
// Which telemetry frames keep the shared frame loop running.
import { describe, expect, it } from 'vitest';
import { encodeFrame } from '../api/telemetry';
import { frameMoves, noteAudioRec, recLayout, recState, tele } from './telemetry';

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

it('owns completed loop peaks, counts a partial first pass and bounds the preview', () => {
  const peaks = new Float32Array([-1, 1]);
  const frame = { track: 0, clipStart: 6, seconds: 0.01, peakOffset: 0, nPeaks: 1, peaks };
  try {
    noteAudioRec(frame);
    peaks.fill(0);
    const empty = { ...frame, clipStart: 2, seconds: 0, nPeaks: 0, peaks: new Float32Array() };
    noteAudioRec(empty);
    noteAudioRec(empty);
    expect(recState.history[0].clipStart).toBe(6);
    expect([...recState.history[0].peaks]).toEqual([-1, 1]);
    expect(recLayout()?.numbers).toEqual([1, 2]);
    for (let i = 0; i < 35; i++) noteAudioRec({ ...frame, clipStart: 2 });
    expect(recState.history).toHaveLength(31);
    expect(recLayout()?.numbers.at(-1)).toBe(36);
    noteAudioRec({ ...frame, track: 1 });
    expect(recLayout()?.numbers).toEqual([1]);
  } finally {
    noteAudioRec(null);
  }
  expect(recLayout()).toBeNull();
  expect(recState.history).toHaveLength(0);
});
