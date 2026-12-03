// The Half-Speed visualisation: the smooth-knob → crossfade curve, the loop geometry and band-edge
// hit boxes, the write/read head behaviour over the loop phase (bins filled, window change clears
// the loop), the idle/bypass/read messages, and the band labels.
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t } from '../../lib/i18n';
import { tele } from '../../state/telemetry';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { HalfViz, halfFx, halfGeom, halfHit, halfXf, smoothMs } from './half';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

beforeEach(() => {
  tele.frame.playing = false;
  tele.frame.patBeat = -1;
  tele.frame.beat = 0;
});

const fx = (opts: { bypass?: boolean; params?: Record<string, number> } = {}): Fx =>
  ({ type: 'half', bypass: opts.bypass ?? false, params: opts.params ?? {}, name: 'Half' } as unknown as Fx);

const frame = (seq: number, inPeak = 0.5, outPeak = 0.4): FxFrame => {
  const spec = new Float32Array(128).fill(-40);
  return {
    id: 1, inPeak, outPeak, grDb: 0,
    meters: new Float32Array(32), specIn: spec, specOut: new Float32Array(128),
    scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
    xy: new Float32Array(2048), xyN: 0, seq, at: 0,
  };
};

const draw = (f: Fx, v0?: HalfViz) => {
  const v = v0 ?? new HalfViz();
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 640, 300, f);
  return ctx;
};

/** The transport playing the song at `beat`. */
const playing = (beat: number) => {
  tele.frame.playing = true;
  tele.frame.beat = beat;
};

describe('smoothMs (the knob → crossfade curve)', () => {
  it('runs 1…500 ms to the right of centre and 1…300 ms to the left', () => {
    expect(smoothMs(0)).toBe(1);
    expect(smoothMs(100)).toBe(500);
    expect(smoothMs(-100)).toBe(300);
    expect(smoothMs(-100)).toBeLessThan(smoothMs(100)); // the FX side crossfades faster
    expect(smoothMs(50)).toBeGreaterThan(smoothMs(-50));
  });
});

describe('loop geometry and band hit boxes', () => {
  it('maps frequency to the log axis and back', () => {
    const W = 640;
    expect(halfFx(20, W)).toBeCloseTo(halfGeom(W, 100).x0, 5);
    expect(halfXf(halfFx(1000, W), W)).toBeCloseTo(1000, 3);
    expect(halfFx(20000, W)).toBeCloseTo(halfGeom(W, 100).x0 + halfGeom(W, 100).w, 5);
  });
  it('points at the band edge under the pointer, and to the nearer edge outside the band', () => {
    const f = fx({ params: { lo: 1000, hi: 4000 } });
    const W = 640, H = 300, g = halfGeom(W, H), y = g.bandY + 5;
    expect(halfHit(f, halfFx(1000, W), y, W, H)).toBe('lo');
    expect(halfHit(f, halfFx(4000, W), y, W, H)).toBe('hi');
    expect(halfHit(f, halfFx(2000, W), y, W, H)).toBeNull(); // inside the band, off the handles
    expect(halfHit(f, 2, y, W, H)).toBe('lo');
    expect(halfHit(f, W - 2, y, W, H)).toBe('hi');
  });
});

describe('HalfViz.update (the loop window)', () => {
  it('redraws when the phase moves or a new telemetry frame arrives, parks when stopped', () => {
    const v = new HalfViz();
    const f = fx();
    expect(v.update(f, frame(1))).toBe(true); // a fresh frame still counts while stopped
    expect(v.update(f, frame(1))).toBe(false); // but nothing moves, so no further redraws
    playing(0);
    expect(v.update(f, frame(2))).toBe(true); // phase 0: heads drawn
    expect(v.update(f, frame(2))).toBe(false); // same beat, same frame
    playing(0.5);
    expect(v.update(f, frame(2))).toBe(true); // the beat moved on
    tele.frame.playing = false; // the transport stops
    expect(v.update(f, null)).toBe(true); // one last picture without the heads
    expect(v.update(f, null)).toBe(false);
  });
  it('writes the loop envelope into the bins the playhead passed', () => {
    const v = new HalfViz();
    const f = fx();
    playing(0);
    v.update(f, frame(1));
    playing(2); // beat 2 of a 4-beat loop: bin 80 of 160
    v.update(f, frame(2));
    const s = v as unknown as { envIn: Float32Array; envOut: Float32Array };
    expect(s.envIn[0]).toBeCloseTo(0.5, 5);
    expect(s.envIn[80]).toBeCloseTo(0.5, 5);
    expect(s.envIn[40]).toBeCloseTo(0.5, 5); // the bins between were filled too
    expect(s.envOut[80]).toBeCloseTo(0.4, 5);
    expect(s.envIn[120]).toBe(0); // not reached yet
  });
  it('forgets the loop when the window length or speed changes', () => {
    const v = new HalfViz();
    const f = fx();
    playing(0.5);
    v.update(f, frame(1));
    const s = v as unknown as { envIn: Float32Array };
    expect(s.envIn[20]).toBeCloseTo(0.5, 5); // beat 0.5 of a 4-beat window: bin 20 of 160
    f.params.loop = 2; // one beat window now
    v.update(f, frame(2));
    expect(s.envIn[0]).toBe(0); // the old loop is gone
    expect(s.envIn[20]).toBe(0); // the old window's bin, too
    expect(s.envIn[80]).toBeCloseTo(0.5, 5); // the new window starts writing at the head
  });
});

describe('HalfViz.draw', () => {
  it('labels both lanes and says how much slower the loop plays', () => {
    const out = texts(draw(fx()));
    expect(out).toContain(t('c.fx.half.in'));
    expect(out).toContain(t('c.fx.half.out'));
    expect(out.some(s => s.includes('2× slower'))).toBe(true);
  });
  it('names the loop position in the bar and the pitch interval', () => {
    const out = texts(draw(fx({ params: { loop: 4, speed: 0 } })));
    expect(out.some(s => s.includes('1 bar') && s.includes('1.5× slower'))).toBe(true); // the window name is translated
  });
  it('says what the crossfade will do, with its milliseconds', () => {
    const sustain = texts(draw(fx({ params: { smooth: 10 } })));
    expect(sustain.some(s => s.includes('ms'))).toBe(true);
    const fxmode = texts(draw(fx({ params: { smooth: -80 } })));
    expect(fxmode.some(s => s.includes('ms'))).toBe(true);
  });
  it('shows the idle message until something plays, and "bypass" when bypassed', () => {
    expect(texts(draw(fx()))).toContain(t('c.fx.half.idle'));
    expect(texts(draw(fx({ bypass: true })))).toContain(t('c.fx.half.bypass'));
    playing(0.25);
    const v = new HalfViz();
    v.update(fx(), frame(1));
    const out = texts(draw(fx(), v));
    expect(out).toContain(t('c.fx.half.read'));
    expect(out).not.toContain(t('c.fx.half.idle'));
  });
  it('labels the band edges, or admits they are wide open', () => {
    const open = texts(draw(fx()));
    expect(open).toContain(t('c.fx.half.allLow'));
    expect(open).toContain(t('c.fx.half.allHigh'));
    const cut = texts(draw(fx({ params: { lo: 500, hi: 5000 } })));
    expect(cut).toContain('500 Hz');
    expect(cut).toContain('5.0 kHz');
  });
  it('reads the band strip as slowed or soloed', () => {
    expect(texts(draw(fx({ params: { lo: 500, hi: 5000 } }))).some(s => /slowed/i.test(s))).toBe(true);
    expect(texts(draw(fx({ params: { lo: 500, hi: 5000, solo: 1 } }))).some(s => /SOLO/i.test(s))).toBe(true);
  });
  it('survives an all-zero frame and every extreme knob value', () => {
    expect(() => texts(draw(fx({ params: { loop: 0, speed: 0, smooth: -100, lo: 20, hi: 20000 } })))).not.toThrow();
    expect(() => texts(draw(fx({ params: { loop: 7, speed: 2, smooth: 100 } })))).not.toThrow();
    const v = new HalfViz();
    playing(3.999);
    v.update(fx(), frame(1, 0, 0));
    expect(() => texts(draw(fx(), v))).not.toThrow();
  });
});
