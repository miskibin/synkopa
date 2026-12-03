// The Delay visualisation: which frames get through the redraw gate, and what the picture says —
// the beat grid vs millisecond readout, taps vs the no-echo note, the self-oscillation warning,
// and the live ducking readout.
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { delayMs, loopGain } from '../../lib/delay';
import { t } from '../../lib/i18n';
import { setS } from '../../state/store';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { DelayViz } from './delay';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

beforeEach(() => {
  setS('project', 'bpm', 120);
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'delay', bypass, params, name: 'Delay' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array = new Float32Array(32), loud = true): FxFrame => ({
  id: 1,
  inPeak: loud ? 0.5 : 0,
  outPeak: loud ? 0.4 : 0,
  grDb: 0,
  meters,
  specIn: new Float32Array(128),
  specOut: new Float32Array(128),
  scopeIn: new Float32Array(256),
  scopeOut: new Float32Array(256),
  xy: new Float32Array(2048),
  xyN: 0,
  seq,
  at: 0,
});

const draw = (f: Fx, meters = new Float32Array(32)) => {
  const v = new DelayViz();
  v.update(f, frame(1, meters));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, f);
  return ctx;
};

describe('DelayViz.update (the redraw gate)', () => {
  it('lets a new telemetry seq through, blocks a repeated one, and nothing at all on null', () => {
    const v = new DelayViz();
    const f = fx();
    expect(v.update(f, null)).toBe(false);
    const a = frame(1);
    expect(v.update(f, a)).toBe(true);
    expect(v.update(f, a)).toBe(false);
  });
  it('holds the picture open for two silent frames after sound, then parks it', () => {
    const v = new DelayViz();
    const f = fx();
    expect(v.update(f, frame(1))).toBe(true);
    // the echo tail is still ringing: keep redrawing
    expect(v.update(f, frame(2, new Float32Array(32), false))).toBe(true);
    expect(v.update(f, frame(3, new Float32Array(32), false))).toBe(true);
    // two silent frames past the tail: nothing is moving any more
    expect(v.update(f, frame(4, new Float32Array(32), false))).toBe(false);
    expect(v.update(f, frame(5, new Float32Array(32), false))).toBe(false);
  });
  it('copies the nine delay meters, reading missing ones as zero', () => {
    const v = new DelayViz();
    const meters = new Float32Array(3);
    meters[0] = 321;
    meters[1] = 444;
    meters[2] = -1.5;
    v.update(fx(), frame(1, meters));
    const m = (v as unknown as { m: Float32Array }).m;
    expect(m[0]).toBe(321);
    expect(m[1]).toBe(444);
    expect(m[2]).toBe(-1.5);
    expect(m[3]).toBe(0);
    expect(m[8]).toBe(0);
  });
});

describe('DelayViz.draw', () => {
  it('marks a beat grid when synced, milliseconds when not', () => {
    const synced = texts(draw(fx()));
    expect(synced.some(s => /375 ms/.test(s))).toBe(true);
    const unsynced = texts(draw(fx(false, { sync: 1, time: 500 })));
    expect(unsynced.some(s => s.includes('500 ms'))).toBe(true);
    // sanity: the maths behind those readouts
    expect(delayMs({ sync: 1, time: 500 }, 120)).toBe(500);
    expect(loopGain({ fb: 100, res: 95 })).toBeGreaterThanOrEqual(1);
  });
  it('model 3 draws no taps, model 1 does', () => {
    const noEcho = texts(draw(fx(false, { model: 3 })));
    expect(noEcho).toContain(t('c.fx.dly.noEcho'));
    const c = draw(fx(false, { model: 1 }));
    expect(texts(c)).not.toContain(t('c.fx.dly.noEcho'));
    // the dry click is one 3-wide bar; echo taps add several 4-wide bars
    expect(c.calls.filter(([n, a]) => n === 'fillRect' && a[2] === 4).length).toBeGreaterThan(1);
  });
  it('warns about self-oscillation when loop gain reaches 1, not at defaults', () => {
    const runaway = texts(draw(fx(false, { fb: 100, res: 95 })));
    expect(runaway.some(s => s.startsWith('∞'))).toBe(true);
    const calm = texts(draw(fx()));
    expect(calm.some(s => s.startsWith('∞'))).toBe(false);
  });
  it('shows ducking while it happens, nothing when bypassed', () => {
    const meters = new Float32Array(32);
    meters[8] = -3.2;
    const active = texts(draw(fx(false), meters));
    // the readout is one string: "DUCK -3.2 dB"
    expect(active.some(s => s.includes(t('c.fx.dly.duck')) && s.includes('-3.2'))).toBe(true);
    const bypassed = texts(draw(fx(true), meters));
    expect(bypassed.some(s => s.includes(t('c.fx.dly.duck')) || s.includes('-3.2'))).toBe(false);
  });
});
