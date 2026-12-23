// The saturator window: which frames get through, how much harmonics the stage is judged to add
// (after the measured lag is taken out), the level the drawing follows, and the readouts.
import { beforeAll, describe, expect, it } from 'vitest';
import { SCOPE_LEN, type FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { SatViz } from './sat';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} roundRect() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'sat', bypass, params, name: 'Saturator' } as unknown as Fx);

const sine = (shift = 0, bend: (x: number) => number = x => x) => {
  const a = new Float32Array(SCOPE_LEN);
  for (let i = 0; i < SCOPE_LEN; i++) a[i] = bend(Math.sin(2 * Math.PI * (i - shift) / 32));
  return a;
};

const frame = (seq: number, out = sine(), loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters: new Float32Array(32),
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: sine(), scopeOut: out,
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const draw = (params: Record<string, number> = {}, out = sine(), bypass = false, loud = true) => {
  const v = new SatViz();
  v.update(fx(bypass, params), frame(1, out, loud));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx(bypass, params));
  return { ctx, v };
};

describe('SatViz.update (the redraw gate)', () => {
  it('holds the picture open for two silent frames after sound, then parks it', () => {
    const v = new SatViz();
    expect(v.update(fx(), frame(1, sine(), true))).toBe(true);
    const silent = frame(2, sine(), false);
    expect(v.update(fx(), silent)).toBe(true);
    expect(v.update(fx(), frame(3, sine(), false))).toBe(true);
    expect(v.update(fx(), frame(4, sine(), false))).toBe(false);
  });
});

const inner = (v: SatViz) => v as unknown as { amount: number; levelDb: number };

describe('what the update measures', () => {
  it('judges a clean (only delayed) stage as adding no harmonics and a bent one as working', () => {
    const clean = new SatViz();
    clean.update(fx(), frame(1, sine(4)));
    expect(inner(clean).amount).toBeLessThan(0.01);
    const bent = new SatViz();
    bent.update(fx(), frame(1, sine(4, x => Math.tanh(2.5 * x))));
    expect(inner(bent).amount).toBeGreaterThan(0.03);
  });
  it('stops counting harmonics when the input goes silent', () => {
    const v = new SatViz();
    v.update(fx(), frame(1, sine(4, x => Math.tanh(2.5 * x))));
    const working = inner(v).amount;
    v.update(fx(), frame(2, sine(4, x => Math.tanh(2.5 * x)), false));
    expect(inner(v).amount).toBeLessThan(working); // smoothed toward zero
  });
  it('follows a louder peak at once and a quieter one slowly', () => {
    const v = new SatViz(), at = (seq: number, inPeak: number) => { v.update(fx(), { ...frame(seq), inPeak }); return inner(v).levelDb; };
    expect(at(1, 0.1)).toBeCloseTo(-20, 3);
    expect(at(2, 1)).toBeCloseTo(0, 3);
    expect(at(3, 0.1)).toBeCloseTo(-0.25, 3);
  });
});

describe('SatViz.draw', () => {
  it('titles the three panels and names the drive', () => {
    const { ctx } = draw({ drive: 40 }, sine(), false, false); // no signal yet: the share reads —
    const t = texts(ctx);
    expect(t.some(s => /^Drive \+5\.8 dB$/.test(s))).toBe(true);
    expect(t).toContain(tr('c.viz.addedHarmonics') + ' —'); // nothing judged before a signal
    for (const k of ['c.viz.satCurve', 'c.viz.satWave', 'c.viz.satSpec'] as const) expect(t).toContain(tr(k));
    expect(t).toContain(tr('c.viz.satIdle', { db: -6 }));
    expect(t).toContain(tr('c.viz.in') + ' →');
    expect(t).toContain(tr('c.viz.out') + ' ↑');
  });
  it('shows the measured harmonic share once a signal runs, but not when bypassed', () => {
    const live = texts(draw({ drive: 40 }, sine(4, x => Math.tanh(2.5 * x))).ctx);
    expect(live.some(s => s.includes(tr('c.viz.addedHarmonics')) && !s.endsWith('—'))).toBe(true);
    const bypassed = texts(draw({ drive: 40 }, sine(4, x => Math.tanh(2.5 * x)), true).ctx);
    expect(bypassed.some(s => s.includes(tr('c.viz.addedHarmonics')) && s.endsWith('—'))).toBe(true);
  });
  it('draws the log frequency grid behind the spectrum', () => {
    const { ctx } = draw();
    const t = texts(ctx);
    for (const f of ['30', '100', '1k', '10k']) expect(t).toContain(f);
  });
  it('survives an all-zero frame and extreme parameters', () => {
    const v = new SatViz();
    v.update(fx(), frame(1, new Float32Array(SCOPE_LEN), false));
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    expect(() => v.draw(g, 600, 240, fx(false, { drive: 100, style: 4 }))).not.toThrow();
    expect(texts(ctx).length).toBeGreaterThan(0);
  });
});
