// The Reverb visualisation: the hit detection that starts the measured tail trace, the trace's
// ten-second life, the decay-per-frequency numbers the DSP itself uses, the axis rounding, the
// handle hit boxes and the drag mappings, and what the picture says.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { ReverbViz, rt60At, verbDrag, verbHit, verbLayout, verbView } from './reverb';
import { dragFactor, roomGeom } from './reverbRoom';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const fx = (opts: { bypass?: boolean; params?: Record<string, number> } = {}): Fx =>
  ({ type: 'reverb', bypass: opts.bypass ?? false, params: opts.params ?? {}, name: 'Reverb' } as unknown as Fx);

const frame = (seq: number, outPeak: number, specFill = -140): FxFrame => {
  const spec = new Float32Array(128).fill(specFill);
  return {
    id: 1, inPeak: outPeak, outPeak, grDb: 0,
    meters: new Float32Array(32), specIn: spec, specOut: spec,
    scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
    xy: new Float32Array(2048), xyN: 0, seq, at: 0,
  };
};

/** A display on its Tone tab. */
const TONE = 77;
const tone = () => { verbView.set(TONE, 'tone'); return new ReverbViz(TONE); };

const draw = (f: Fx, v0?: ReverbViz) => {
  const v = v0 ?? tone();
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 640, 380, f);
  return ctx;
};

describe('ReverbViz.update (the tail trace)', () => {
  it('restarts the trace on a hit that jumps well above the running floor', () => {
    const v = new ReverbViz();
    const f = fx();
    expect(v.update(f, frame(1, 0.5), 1000)).toBe(true); // −6 dB after silence: a hit
    const trace = (v as unknown as { trace: [number, number][] }).trace;
    expect(trace.length).toBe(1);
    expect(trace[0][1]).toBeCloseTo(-6, 1);
  });
  it('keeps following the decay after the hit, and lets it go after ten seconds', () => {
    const v = new ReverbViz();
    const f = fx();
    v.update(f, frame(1, 0.5), 1000);
    v.update(f, frame(2, 0.05), 1100); // the tail decays; no new hit
    expect((v as unknown as { trace: [number, number][] }).trace.length).toBe(2);
    v.update(f, frame(3, 0.0001), 11500); // past ten seconds: the trace is dropped
    expect((v as unknown as { hitAt: number }).hitAt).toBe(-1);
    expect((v as unknown as { trace: [number, number][] }).trace).toEqual([]);
  });
  it('stays quiet between frames once the trace is gone and the spectrum has settled', () => {
    const v = new ReverbViz();
    const f = fx();
    expect(v.update(f, frame(1, 0.001), 0)).toBe(false); // −60 dB: not a hit, nothing to trace
    expect(v.update(f, frame(2, 0.0000001), 60000)).toBe(false); // deep silence, nothing moving
    expect(v.update(f, null, 61000)).toBe(false);
  });
  it('will not mistake a slowly swelling floor for a new hit within 150 ms of the last one', () => {
    const v = new ReverbViz();
    const f = fx();
    v.update(f, frame(1, 0.5), 1000);
    const hitAt = (v as unknown as { hitAt: number }).hitAt;
    v.update(f, frame(2, 0.9), 1100); // louder, but only 100 ms after the first hit
    expect((v as unknown as { hitAt: number }).hitAt).toBe(hitAt);
  });
});

describe('the decay numbers (lib/reverbSpace through rt60At)', () => {
  it('mid frequencies ring for the Decay knob, bass longer with Bass up, dark Tone shortens the highs', () => {
    expect(rt60At(fx().params as never, 1000)).toBeCloseTo(1, 1); // the treble blend keeps 1 kHz a touch under the knob
    expect(rt60At({ size: 2, bass: 1.5 }, 40)).toBeCloseTo(3, 2);
    expect(rt60At({ size: 2, tone: -100 }, 10000)).toBeCloseTo(0.5, 2); // hf ratio 0.25
    expect(rt60At({ size: 2, tone: 100 }, 10000)).toBeCloseTo(1.7, 1); // hf ratio 0.85
  });
  it('rounds the decay axis up to a clean top', () => {
    const L = verbLayout(640, 380, fx({ params: { size: 3 } }));
    expect(L.top).toBe(6); // 3 × 1.35 = 4.05 → next tick
    const small = verbLayout(640, 380, fx({ params: { size: 0.3 } }));
    expect(small.top).toBe(0.5);
  });
});

describe('handle hit boxes and drags', () => {
  it('finds the three decay dots, the cut lines and the pre-delay line', () => {
    const f = fx();
    const L = verbLayout(640, 380, f);
    const [sx, sy] = L.handles.size;
    expect(verbHit(f, sx, sy, 640, 380)).toBe('size');
    expect(verbHit(f, L.loX, L.fy0 + 10, 640, 380)).toBe('lo');
    expect(verbHit(f, L.hiX, L.fy0 + 10, 640, 380)).toBe('hi');
    expect(verbHit(f, L.preX, (L.ty0 + L.ty1) / 2, 640, 380)).toBe('pre');
    expect(verbHit(f, 5, 5, 640, 380)).toBeNull();
  });
  it('drags clamp where the sound is: pre-delay to 150 ms, decay to 0.2…20 s, bass to half…1.5×', () => {
    const L = verbLayout(640, 380, fx());
    expect(verbDrag('pre', L, -500, 0, {})).toEqual({ id: 'pre', value: 0 });
    expect(verbDrag('pre', L, 5000, 0, {}).value).toBe(150);
    const tall = verbLayout(640, 2000, fx()); // a tall canvas reaches the 20 s top of the drag
    expect(verbDrag('size', tall, 0, -30000, {}).value).toBe(20);
    expect(verbDrag('size', L, 0, -500, {}).value).toBeCloseTo(5.22, 1); // inside the range: follows the pointer
    expect(verbDrag('size', L, 0, 5000, {}).value).toBe(0.2);
    expect(verbDrag('bass', L, 0, 5000, {}).value).toBe(0.5);
    expect(verbDrag('bass', L, 0, -500, {}).value).toBe(1.5);
  });
  it('the tone dot maps to −100 (dark) through 0 at the mid decay line', () => {
    const L = verbLayout(640, 380, fx());
    const yMid = L.ys(0.5 * L.d.tMid); // half the mid decay's height is the neutral tone
    expect(verbDrag('tone', L, 0, yMid, {}).value).toBe(0);
    const dark = verbDrag('tone', L, 0, L.ys(0.25 * L.d.tMid), {}).value;
    expect(dark).toBeLessThanOrEqual(-99);
  });
});

describe('ReverbViz.draw', () => {
  it('names the space, explains the axes, and labels the cut frequencies', () => {
    const out = texts(draw(fx({ params: { space: 0 } })));
    expect(out.some(s => s.startsWith('PLATE  ·'))).toBe(true); // the space name, uppercased
    expect(out.some(s => s.includes(t('c.verb.decayAxis')))).toBe(true);
    expect(out.some(s => s.startsWith('LO '))).toBe(true);
    expect(out.some(s => s.startsWith('HI '))).toBe(true);
  });
  it('reads the three decay dots: size in seconds, bass and treble as fractions of it', () => {
    const f = fx({ params: { size: 2, bass: 1.5, tone: 0 } });
    const out = texts(draw(f));
    expect(out).toContain('2.00 s');
    expect(out.some(s => /bass 3\.00 s/.test(s))).toBe(true);
  });
  it('shows the pre-delay in milliseconds', () => {
    const out = texts(draw(fx({ params: { pre: 25 } })));
    expect(out).toContain(t('c.verb.pre', { ms: 25 }));
  });
  it('labels the measured output only while a trace exists', () => {
    const v = tone();
    const f = fx();
    expect(texts(draw(f, v))).not.toContain(t('c.verb.lastHit'));
    v.update(f, frame(1, 0.5), 1000);
    v.update(f, frame(2, 0.05), 1100); // two points: the trace can be drawn
    expect(texts(draw(f, v))).toContain(t('c.verb.lastHit'));
  });
  it('survives no telemetry, an empty trace and extreme knob values', () => {
    expect(() => texts(draw(fx()))).not.toThrow();
    expect(() => texts(draw(fx({ params: { size: 20, pre: 150, bass: 1.5, tone: 100, lo: 20, hi: 16000 } })))).not.toThrow();
    expect(() => texts(draw(fx({ bypass: true })))).not.toThrow();
  });
});

describe('the Size view (the room itself)', () => {
  const W = 700, H = 340;
  const roomFx = (params: Record<string, number>) => fx({ params: { space: 1, size: 0.7, pre: 5, room: 100, ...params } });
  it('is what a new window shows: the place, its metres and its walls', () => {
    const out = texts(draw(roomFx({}), new ReverbViz(501)));
    expect(out).toContain(t('c.verb.place.room'));
    expect(out.filter(s => /^[\d.]+ m$/.test(s))).toHaveLength(3); // length, width, height at their edges
    expect(out).toContain(t('c.verb.wallsAre', { walls: t('c.verb.walls.wood') }));
    expect(out).toContain(t('c.verb.dragHint'));
  });
  it('shows the plate as a plate, without metres', () => {
    const out = texts(draw(roomFx({ space: 0 }), new ReverbViz(501)));
    expect(out).toContain(t('c.verb.plate'));
    expect(out.some(s => s.endsWith(' m'))).toBe(false);
  });
  it('is grabbed anywhere on the room, and the tail under it by its end', () => {
    const f = roomFx({}), L = verbLayout(W, H, f, 'room'), G = roomGeom(f.params, W, L.roomH);
    expect(verbHit(f, G.cx, G.cy, W, H, 'room')).toBe('room');
    expect(verbHit(f, ...G.handle, W, H, 'room')).toBe('room');
    expect(verbHit(f, 4, 80, W, H, 'room')).toBeNull();
    expect(verbHit(f, L.endX, (L.ty0 + L.ty1) / 2, W, H, 'room')).toBe('tail');
    expect(verbDrag('tail', L, L.endX, 0, f.params)).toEqual({ id: 'size', value: 0.7 });
  });
  it('the picture grows with the size and stays inside its area', () => {
    const area = verbLayout(W, H, roomFx({}), 'room').roomH;
    let last = 0;
    for (const room of [25, 50, 100, 200, 400]) {
      const G = roomGeom({ space: 2, size: 20, room }, W, area);
      expect(G.box.w).toBeGreaterThanOrEqual(last); last = G.box.w;
      expect(G.box.x).toBeGreaterThan(0); expect(G.box.x + G.box.w).toBeLessThan(W);
      expect(G.box.y).toBeGreaterThan(0); expect(G.box.y + G.box.h).toBeLessThan(area);
    }
  });
  it('dragging the corner outwards grows the room so the corner follows the pointer, inwards shrinks it', () => {
    const G = roomGeom(roomFx({}).params, W, 262), [x, y] = G.handle;
    expect(dragFactor(G, x, y, x, y)).toBeCloseTo(1, 6);
    const k = dragFactor(G, x, y, x + 20, y);
    expect(k).toBeGreaterThan(1);
    expect(dragFactor(G, x, y, x - 20, y)).toBeLessThan(1);
  });
});
