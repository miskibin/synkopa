// The vocal rider window: which frames get through the gate, the four-sample history it keeps,
// and what the picture says (level grid, gain readout, the three-entry legend).
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { RiderViz } from './rider';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const fx = (bypass = false): Fx => ({ type: 'rider', bypass, params: {}, name: 'Rider' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array, loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});

const riderMeters = (gain = 2, word = -20, phrase = -18, conf = 1) => {
  const m = new Float32Array(4); m[0] = gain; m[1] = word; m[2] = phrase; m[3] = conf; return m;
};

const draw = (frames: Float32Array[] = [riderMeters()], bypass = false) => {
  const v = new RiderViz();
  frames.forEach((m, i) => v.update(fx(bypass), frame(i + 1, m)));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx(bypass));
  return ctx;
};

describe('RiderViz.update (the redraw gate)', () => {
  it('lets a new telemetry seq through, blocks a repeated one, and nothing at all on null', () => {
    const v = new RiderViz();
    const a = frame(1, riderMeters());
    expect(v.update(fx(), a)).toBe(true);
    expect(v.update(fx(), a)).toBe(false);
    expect(v.update(fx(), null)).toBe(false);
  });
  it('keeps drawing through a long silent stretch (the rider history is long)', () => {
    const v = new RiderViz();
    expect(v.update(fx(), frame(1, riderMeters()))).toBe(true);
    for (let s = 2; s <= 100; s++) expect(v.update(fx(), frame(s, new Float32Array(4), false))).toBe(true);
    expect(v.update(fx(), frame(101, new Float32Array(4), false))).toBe(true); // keep = the whole window
  });
  it('copies the four meters, falling back to −90 dB levels and zero gain when missing', () => {
    const v = new RiderViz();
    const m = new Float32Array(2); m[0] = -3; m[1] = -22;
    v.update(fx(), frame(1, m));
    const s = v as unknown as { gain: Float32Array; word: Float32Array; phrase: Float32Array; conf: Float32Array };
    expect(s.gain[0]).toBe(-3);
    expect(s.word[0]).toBe(-22);
    expect(s.phrase[0]).toBe(-90);
    expect(s.conf[0]).toBe(0);
    // the ring wraps after 360 samples: a later sample lands back at slot 0
    for (let i = 2; i <= 361; i++) v.update(fx(), frame(i, riderMeters()));
    expect(s.word[0]).toBe(-20);
  });
});

describe('RiderViz.draw', () => {
  it('draws the dB grid of the level lane and the gain lane', () => {
    const t = texts(draw());
    for (const d of ['-48 dB', '-36 dB', '-24 dB', '-12 dB']) expect(t).toContain(d);
    for (const d of ['-6', '0', '+6']) expect(t).toContain(d);
  });
  it('always names the three traces, even before the first frames', () => {
    const t = texts(draw([]));
    expect(t).toContain(tr('c.viz.words'));
    expect(t).toContain(tr('c.viz.phrase'));
    expect(t).toContain(tr('c.viz.correction'));
    // with no samples yet there is nothing else to read
    expect(t.length).toBe(3 + 7); // legend + grid labels
  });
  it('reads the applied gain, signed, once two samples exist', () => {
    const t = texts(draw([riderMeters(-2.5), riderMeters(-2.5)]));
    expect(t).toContain('-2.5 dB');
    const up = texts(draw([riderMeters(3), riderMeters(3)]));
    expect(up).toContain('+3.0 dB');
  });
  it('survives an all-zero frame, and never throws', () => {
    expect(() => texts(draw([new Float32Array(4), new Float32Array(4)]))).not.toThrow();
  });
});
