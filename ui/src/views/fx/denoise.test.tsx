// The denoiser window: which frames get through, what the 32 meters hold (noise floor and gain
// per band), and the picture a user reads (grid, legend, total reduction, learn/listen notes).
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, count, texts } from '../../test/canvasRecorder';
import { DenoiseViz } from './denoise';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} roundRect() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'denoise', bypass, params, name: 'Denoiser' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array, loud = true, grDb = 0): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const dnMeters = (floor = -55, gain = -6) => {
  const m = new Float32Array(32);
  for (let b = 0; b < 16; b++) { m[b] = floor; m[16 + b] = gain; }
  return m;
};

const draw = (meters = new Float32Array(32), params: Record<string, number> = {}, loud = true, grDb = 0) => {
  const v = new DenoiseViz();
  v.update(fx(false, params), frame(1, meters, loud, grDb), 1000);
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx(false, params), null, { selBand: null, fxId: 1, now: 1000 });
  return ctx;
};

describe('DenoiseViz.update', () => {
  it('lets a new telemetry seq through, and keeps drawing a repeated one while things fall into place', () => {
    const v = new DenoiseViz();
    const a = frame(1, dnMeters(), true, -5);
    expect(v.update(fx(), a, 0)).toBe(true);
    expect(v.update(fx(), a, 16)).toBe(true); // spectra and gain smoothing still moving
  });
  it('parks once the sound stops and the spectra have emptied', () => {
    const v = new DenoiseViz();
    let now = 0;
    for (let i = 0; i < 40; i++) { v.update(fx(), frame(1, dnMeters(), true, -5), now); now += 16; }
    let live = true, steps = 0;
    while (live && steps++ < 300) { now += 50; live = v.update(fx(), frame(steps + 1, dnMeters(), false), now); }
    expect(live).toBe(false);
    expect(now).toBeGreaterThan(1000); // it did not stop on a dime
    expect(now).toBeLessThan(20000); // but parked eventually
  });
  it('holds the learned noise floor and the per-band gain, and the total reduction', () => {
    const v = new DenoiseViz();
    v.update(fx(), frame(1, dnMeters(-55, -6), true, -5), 0);
    const s = v as unknown as { noise: Float32Array; gain: Float32Array; grNow: number; live: boolean };
    expect(s.noise[0]).toBe(-55);
    expect(s.noise[15]).toBe(-55);
    expect(s.gain[3]).toBe(-6);
    expect(s.grNow).toBe(-5);
    expect(s.live).toBe(true);
  });
  it('reads a silent frame as nothing to show', () => {
    const v = new DenoiseViz();
    v.update(fx(), frame(1, dnMeters(), true, -5), 0);
    v.update(fx(), frame(2, dnMeters(), false), 16);
    const s = v as unknown as { grNow: number; live: boolean };
    expect(s.live).toBe(false);
    expect(s.grNow).toBe(0);
  });
});

describe('DenoiseViz.draw', () => {
  it('draws the frequency and dB grid a user reads the spectra against', () => {
    const t = texts(draw(new Float32Array(32)));
    for (const f of ['50', '100', '200', '500', '1k', '2k', '5k', '10k']) expect(t).toContain(f);
    for (const d of ['-24', '-48', '-72']) expect(t).toContain(d);
  });
  it('labels the three traces: input, denoised, noise profile', () => {
    const t = texts(draw(dnMeters()));
    expect(t).toContain(tr('c.viz.input'));
    expect(t).toContain(tr('c.viz.denoised'));
    expect(t).toContain(tr('c.viz.noiseProfile'));
  });
  it('hatches the learned noise floor once the meters carry it', () => {
    const quietCtx = draw(new Float32Array(32).fill(-120), {}, false);
    expect(count(quietCtx, 'setLineDash')).toBe(0);
    const learned = draw(dnMeters(-55));
    expect(count(learned, 'setLineDash')).toBeGreaterThan(0); // the dashed profile outline
  });
  it('reads the total reduction, in red numbers while it works', () => {
    const t = texts(draw(dnMeters(), {}, true, -5));
    expect(t.some(s => /^−\d+\.\d dB$/.test(s))).toBe(true); // a signed reduction readout
    expect(texts(draw(new Float32Array(32)))).toContain('0.0 dB');
  });
  it('notes a frozen profile and noise listening, only when switched on', () => {
    const off = texts(draw(new Float32Array(32)));
    expect(off).not.toContain(tr('c.viz.profileFrozen'));
    expect(off).not.toContain(tr('c.viz.listenNoise'));
    const on = texts(draw(new Float32Array(32), { learn: 1, listen: 1 }));
    expect(on).toContain(tr('c.viz.profileFrozen'));
    expect(on).toContain(tr('c.viz.listenNoise'));
  });
  it('survives an all-zero frame and extreme meters', () => {
    expect(() => texts(draw(new Float32Array(32)))).not.toThrow();
    expect(() => texts(draw(dnMeters(-120, -30)))).not.toThrow();
  });
});
