// The multiband window: hit-testing the draggable crossovers and thresholds, which frames get
// through the gate, what the eleven meters hold, and the zone picture (grid, thresholds, arrows).
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { MultibandViz, dbOf, mbGeom, mbHit } from './multiband';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} roundRect() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'multiband', bypass, params, name: 'Multiband' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array, loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const mbMeters = (b0 = -20, gain = 2) => {
  const m = new Float32Array(11);
  m[0] = b0; m[1] = -30; m[2] = -40; m[3] = gain; m[4] = 0; m[5] = 0;
  m[6] = b0 + gain; m[7] = -30; m[8] = -40; m[9] = 88.3; m[10] = 2500;
  return m;
};

const G = mbGeom(600, 240);

describe('multiband geometry and hit-testing', () => {
  it('maps the top of the plot to +6 dB and the bottom to −84', () => {
    expect(dbOf(G.y0, G)).toBe(6);
    expect(dbOf(G.y0 + G.h, G)).toBe(-84);
    expect(dbOf(G.y0 + G.h / 2, G)).toBeCloseTo(-39, 5);
  });
  it('hits a crossover when the pointer is on its line, nothing far away', () => {
    const e = [20, 88.3, 2500, 20000] as const;
    const xOf = (f: number) => G.x0 + Math.log(f / 20) / Math.log(1000) * G.w;
    expect(mbHit(fx(), xOf(e[1]), 120, 600, 240)).toBe('xlo');
    expect(mbHit(fx(), xOf(e[2]) + 2, 120, 600, 240)).toBe('xhi');
    expect(mbHit(fx(), xOf(e[1]), 120, 600, 240)).not.toBe('dl');
  });
  it('hits a threshold inside its zone, and nothing outside the plot', () => {
    const xOf = (f: number) => G.x0 + Math.log(f / 20) / Math.log(1000) * G.w;
    const yOf = (db: number) => G.y0 + (1 - (db + 84) / 90) * G.h;
    // mid zone, downward threshold at the hit-tester's default −40
    expect(mbHit(fx(), (xOf(88.3) + xOf(2500)) / 2, yOf(-40), 600, 240)).toBe('dm');
    // outside the axis: no zone, no hit
    expect(mbHit(fx(), G.x0 - 10, yOf(-40), 600, 240)).toBe(null);
    expect(mbHit(fx(), (xOf(88.3) + xOf(2500)) / 2, G.y0 - 20, 600, 240)).toBe(null);
  });
});

describe('MultibandViz.update', () => {
  it('lets a new telemetry seq through, keeps a repeated one while the spectrum settles, and draws once more when the frames stop', () => {
    const v = new MultibandViz();
    const a = frame(1, mbMeters());
    expect(v.update(fx(), a, 0)).toBe(true);
    expect(v.update(fx(), a, 16)).toBe(true); // the smoothed spectrum is still moving
    expect(v.update(fx(), null, 32)).toBe(true); // one last draw to fade out
  });
  it('parks once the frames stop and the smoothed spectrum has emptied', () => {
    const v = new MultibandViz();
    let now = 0;
    for (let i = 0; i < 30; i++) { v.update(fx(), frame(1, mbMeters()), now); now += 16; }
    let live = true, steps = 0;
    while (live && steps++ < 300) { now += 50; live = v.update(fx(), null, now); }
    expect(live).toBe(false);
    expect(now).toBeLessThan(20000);
  });
  it('copies the eleven meters, reading missing slots as zero', () => {
    const v = new MultibandViz();
    const m = new Float32Array(4); m[1] = -25;
    v.update(fx(), frame(1, m), 0);
    const s = (v as unknown as { m: Float32Array }).m;
    expect(s[1]).toBe(-25);
    expect(s[3]).toBe(0);
    expect(s[10]).toBe(0);
  });
  it('goes quiet when the frames stop, and silences the spectrum', () => {
    const v = new MultibandViz();
    v.update(fx(), frame(1, mbMeters()), 0);
    expect(v.update(fx(), null, 16)).toBe(true); // one last draw to fade out
    const s = v as unknown as { live: boolean };
    expect(s.live).toBe(false);
  });
});

describe('MultibandViz.draw', () => {
  it('draws the dB and frequency grid a user reads the zones against', () => {
    const v = new MultibandViz();
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    v.draw(g, 600, 240, fx());
    const t = texts(ctx);
    for (const d of ['-72', '-60', '-48', '-36', '-24', '-12', '0']) expect(t).toContain(d);
    for (const f of ['50', '100', '200', '500', '1k', '2k', '5k', '10k']) expect(t).toContain(f);
  });
  it('labels both thresholds of a zone with their dB value', () => {
    const v = new MultibandViz();
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    v.draw(g, 600, 240, fx());
    const t = texts(ctx);
    expect(t).toContain('↓ -34'); // default dl −33.8
    expect(t).toContain('↑ -41'); // default ul −40.8
  });
  it('shows the band move in dB while live, nothing before the first frame', () => {
    const drawNow = (m: Float32Array | null) => {
      const v = new MultibandViz();
      if (m) v.update(fx(), frame(1, m), 0);
      const ctx = patchCanvasRecording();
      const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
      v.draw(g, 600, 240, fx());
      return texts(ctx);
    };
    const live = drawNow(mbMeters(-20, 2));
    expect(live.some(s => s === '+2.0')).toBe(true);
    const idle = drawNow(null);
    expect(idle.some(s => s === '+2.0')).toBe(false);
  });
  it('prints the crossover frequency under the pointer', () => {
    const v = new MultibandViz();
    v.hover = 'xlo';
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    v.draw(g, 600, 240, fx());
    expect(texts(ctx)).toContain('88 Hz');
  });
  it('survives an all-zero frame and extreme crossovers', () => {
    const v = new MultibandViz();
    v.update(fx(), frame(1, new Float32Array(11)), 0);
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    expect(() => v.draw(g, 600, 240, fx(false, { xlo: 30, xhi: 19000, dl: -80, uh: 0 }))).not.toThrow();
  });
});
