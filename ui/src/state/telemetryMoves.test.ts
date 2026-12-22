// @vitest-environment jsdom
// Which telemetry frames keep the shared frame loop running.
import { describe, expect, it } from 'vitest';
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
