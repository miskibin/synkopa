// The FET compressor's backlit VU: which frames keep the meter live, what the needle state holds
// (GR vs output reading, peak bars), and what each meter mode writes on the face.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { FetViz, VU_REF, fetModes, vuPos } from './fet';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} ellipse() {}
  };
});

const fx = (bypass = false, params: Record<string, number> = {}): Fx =>
  ({ type: 'fet', bypass, params, name: 'FET' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array = new Float32Array(32), loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const grMeters = (gr: number, inDb = -10, outDb = -8) => {
  const m = new Float32Array(32); m[0] = gr; m[1] = inDb; m[2] = outDb; return m;
};

const draw = (fxId: number, meters = new Float32Array(32), mode?: 'gr' | 'out', bypass = false) => {
  if (mode) fetModes.set(fxId, mode);
  const v = new FetViz(fxId);
  v.update(fx(bypass), frame(1, meters), 1000);
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx(bypass), null, { selBand: null, fxId, now: 1000 });
  return ctx;
};

describe('vuPos (the VU scale law)', () => {
  it('pins −20 dB to the left end, +3 dB to the right end, and rises monotonically', () => {
    expect(vuPos(-20)).toBe(0);
    expect(vuPos(3)).toBe(1);
    expect(vuPos(-10)).toBeGreaterThan(vuPos(-14));
    expect(vuPos(-1)).toBeGreaterThan(vuPos(-3));
  });
  it('lets the needle travel just past the printed ends, but no further', () => {
    expect(vuPos(-40)).toBeCloseTo(vuPos(-22), 10); // pinned at the clamp
    expect(vuPos(-40)).toBeLessThan(0);
    expect(vuPos(12)).toBeGreaterThan(1);
    expect(vuPos(12)).toBeLessThan(1.1);
  });
  it('reads output with 0 VU at −18 dBFS', () => {
    expect(VU_REF).toBe(-18);
  });
});

describe('FetViz.update', () => {
  it('moves the needle on a new frame and stays live while the picture is still moving', () => {
    const v = new FetViz(1);
    expect(v.update(fx(), frame(1, grMeters(-6)), 0)).toBe(true);
    // the picture is still moving: ballistics and the level bars are off their floor
    expect(v.update(fx(), frame(1, grMeters(-6)), 20)).toBe(true);
  });
  it('copies the three meters, and parks at silence: GR zero, bars at the floor', () => {
    const v = new FetViz(1);
    v.update(fx(), frame(1, grMeters(-6, -10, -8)), 0);
    const s = v as unknown as { gr: number; inDb: number; outDb: number; inBar: number; outBar: number };
    expect(s.gr).toBe(-6);
    expect(s.inDb).toBe(-10);
    expect(s.outDb).toBe(-8);
    // digital silence: the meters read no sound at all
    v.update(fx(), frame(2, new Float32Array(32), false), 100);
    expect(s.gr).toBe(0);
    expect(s.inDb).toBe(-120);
    expect(s.outDb).toBe(-120);
  });
  it('reads missing meter slots as zero gain reduction', () => {
    const v = new FetViz(1);
    v.update(fx(), frame(1, new Float32Array(2)), 0);
    expect((v as unknown as { gr: number }).gr).toBe(0);
  });
  it('keeps the peak bars falling long after the sound stops, then parks', () => {
    const v = new FetViz(1);
    let now = 0;
    v.update(fx(), frame(1, grMeters(-6)), now);
    // silence: the bars fall 20 dB/s and the peak hold waits its second
    let live = true, steps = 0;
    while (live && steps++ < 300) { now += 100; live = v.update(fx(), frame(steps + 1, new Float32Array(32), false), now); }
    expect(live).toBe(false);
    expect(now).toBeGreaterThan(3000); // the bars did not vanish instantly
    expect(now).toBeLessThan(15000); // but parked eventually
  });
});

describe('FetViz.draw', () => {
  it('labels the face as gain reduction in GR mode and as output in VU mode', () => {
    const gr = texts(draw(3, grMeters(-6), 'gr'));
    expect(gr).toContain('GAIN REDUCTION');
    expect(gr).toContain('GR  dB');
    expect(gr).toContain('dB');
    const out = texts(draw(4, grMeters(-6, -10, -8), 'out'));
    expect(out).toContain('OUTPUT');
    expect(out).toContain('VU (0 = −18 dBFS)');
    expect(out).not.toContain('GAIN REDUCTION');
  });
  it('always draws the in/out bars with their scale numbers and the history strip', () => {
    const t = texts(draw(5));
    expect(t).toContain('IN');
    expect(t).toContain('OUT');
    for (const d of ['0', '-12', '-24', '-48']) expect(t).toContain(d);
    expect(t).toContain('GR · 6 s');
    expect(t).toContain('−12');
  });
  it('draws with an all-zero frame and never throws', () => {
    expect(() => texts(draw(6, new Float32Array(32)))).not.toThrow();
  });
});
