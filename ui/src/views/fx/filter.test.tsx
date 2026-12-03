// The filter window: which frames get through the gate, what the live meters hold, and what the
// picture says (grid, DJ-off note, clip warning, the modulated response and its sweep range).
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, count, texts } from '../../test/canvasRecorder';
import { FilterViz, filterShape } from './filter';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'filter', bypass, params, name: 'Filter' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array, loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const filterMeters = (l = 800, r = 1200, env = 0.5, clip = 0, softClip = 0, sc = 0) => {
  const m = new Float32Array(7); m[0] = l; m[1] = r; m[2] = env; m[3] = 0; m[4] = 0; m[5] = clip; m[6] = sc; return m;
};

const draw = (meters: Float32Array | null, params: Record<string, number> = {}, bypass = false) => {
  const v = new FilterViz();
  if (meters) v.update(fx(bypass, params), frame(1, meters));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx(bypass, params));
  return ctx;
};

describe('filterShape (what the curve draws from the parameters)', () => {
  it('defaults to a 12 dB ladder-ish SVF at 1600 Hz with mild resonance', () => {
    const s = filterShape(fx());
    expect(s.type).toBe(1);
    expect(s.fc).toBe(1600);
    expect(s.slope24).toBe(true);
    expect(s.wet).toBe(1);
  });
  it('keeps the DJ side sign through the cutoff: low-pass left of centre reads negative', () => {
    const left = filterShape(fx(false, { type: 5, dj: -50 }));
    const right = filterShape(fx(false, { type: 5, dj: 50 }));
    expect(left.fc).toBeLessThan(0);
    expect(right.fc).toBeGreaterThan(0);
    expect(left.wet).toBe(1); // halfway, fully wet
    const centre = filterShape(fx(false, { type: 5, dj: 0 }));
    expect(centre.wet).toBe(0);
  });
});

describe('FilterViz.update (the redraw gate)', () => {
  it('lets a new telemetry seq through, blocks a repeated one, and draws once more when the frames stop', () => {
    const v = new FilterViz();
    const a = frame(1, filterMeters());
    expect(v.update(fx(), a)).toBe(true);
    expect(v.update(fx(), a)).toBe(false);
    expect(v.update(fx(), null)).toBe(true); // one last draw to fade out
    expect(v.update(fx(), null)).toBe(false);
  });
  it('holds the picture open for four silent frames, then parks', () => {
    const v = new FilterViz();
    expect(v.update(fx(), frame(1, filterMeters()))).toBe(true);
    for (let s = 2; s <= 5; s++) expect(v.update(fx(), frame(s, new Float32Array(7), false))).toBe(true);
    expect(v.update(fx(), frame(6, new Float32Array(7), false))).toBe(false);
  });
  it('keeps the live cutoffs and envelope, falling back to 1 kHz when the meters are missing', () => {
    const v = new FilterViz();
    v.update(fx(), frame(1, new Float32Array(7)));
    const s = v as unknown as { fc: [number, number]; env: number; live: boolean };
    expect(s.fc).toEqual([1000, 1000]);
    expect(s.env).toBe(0);
    expect(s.live).toBe(true);
    const v2 = new FilterViz();
    v2.update(fx(), frame(1, filterMeters(800, 1600, 0.7, 1)));
    const s2 = v2 as unknown as { fc: [number, number]; env: number; clip: boolean };
    expect(s2.fc).toEqual([800, 1600]);
    expect(s2.env).toBeCloseTo(0.7, 5);
    expect(s2.clip).toBe(true);
  });
});

describe('FilterViz.draw', () => {
  it('draws the dB grid and the log frequency axis', () => {
    const t = texts(draw(filterMeters()));
    for (const d of ['-24 dB', '-12 dB', '0 dB', '+12 dB']) expect(t).toContain(d);
    for (const f of ['30', '100', '1k', '10k']) expect(t).toContain(f);
  });
  it('tells you the DJ filter is off at centre, and not otherwise', () => {
    const off = texts(draw(filterMeters(), { type: 5, dj: 0 }));
    expect(off).toContain(tr('c.fx.filter.djOff'));
    const on = texts(draw(filterMeters(), { type: 5, dj: 80 }));
    expect(on).not.toContain(tr('c.fx.filter.djOff'));
  });
  it('warns about clipping only while the soft clipper is actually working', () => {
    const clipping = texts(draw(filterMeters(800, 1200, 0.5, 1), { clip: 1 }));
    expect(clipping).toContain(tr('c.fx.filter.clip').toUpperCase());
    const clean = texts(draw(filterMeters(800, 1200, 0.5, 0), { clip: 1 }));
    expect(clean).not.toContain(tr('c.fx.filter.clip').toUpperCase());
  });
  it('marks the sweep range of the modulation on the axis, and the envelope level while live', () => {
    const still = count(draw(filterMeters()), 'fillRect');
    const sweeping = count(draw(filterMeters(800, 1200, 0), { lfo: 50 }), 'fillRect');
    const withEnv = count(draw(filterMeters(800, 1200, 0.8), { lfo: 50, env: 30 }), 'fillRect');
    expect(sweeping).toBe(still + 1); // the sweep bar
    expect(withEnv).toBe(sweeping + 1); // plus the envelope level bar
  });
  it('draws the static response twice when nothing modulates (fill + outline)', () => {
    const c = draw(filterMeters());
    expect(c.calls.filter(([n]) => n === 'stroke').length).toBeGreaterThan(2);
  });
  it('survives an all-zero frame and extreme modulation depths', () => {
    const v = new FilterViz();
    v.update(fx(), frame(1, new Float32Array(7), false));
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    expect(() => v.draw(g, 600, 240, fx(false, { lfo: 100, env: 100, cutoff: 20000, res: 100 }))).not.toThrow();
    expect(() => v.draw(g, 600, 240, fx(false, { type: 5, dj: -100 }))).not.toThrow();
  });
});
