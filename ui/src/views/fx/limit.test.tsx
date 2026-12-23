// The limiter window: what is over 0 dB must be seen and said, on and off, and the Ceiling line is where the mouse finds it.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { limDb, limGeom, limHit, LimitViz, limY } from './limit';

beforeAll(() => { patchCanvasRecording(); });

const W = 760, H = 300;
const fx = (params: Record<string, number> = {}, bypass = false): Fx =>
  ({ type: 'limit', bypass, params: { gain: 0, ceil: -1, ...params }, name: 'Limiter' } as unknown as Fx);
const lin = (db: number) => Math.pow(10, db / 20);
const frame = (seq: number, inDb: number, outDb: number): FxFrame => ({
  id: 1, inPeak: lin(inDb), outPeak: lin(outDb), grDb: Math.min(0, outDb - inDb), meters: new Float32Array(4),
  specIn: new Float32Array(128), specOut: new Float32Array(128), scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 0, seq, at: 0,
});
/** Half a second of steady sound at 60 frames a second, then the picture. */
const show = (f: Fx, inDb: number, outDb: number, v = new LimitViz(), from = 1000) => {
  let now = from;
  for (let i = 0; i < 30; i++, now += 1000 / 60) { const a = frame(Math.round(now * 0.06), inDb, outDb); v.ingest(a, now); v.update(f, a, now); }
  const ctx = patchCanvasRecording();
  v.draw(document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D, W, H, f, null, { now });
  return { t: texts(ctx), ctx, v, now };
};

describe('LimitViz in words', () => {
  it('says how far over 0 dB the voice would have gone, and where it was held', () => {
    const { t } = show(fx(), 4, -1);
    expect(t).toContain(tr('c.viz.limSaved', { over: '+4.0', out: '−1.0' }));
    for (const s of ['+4.0', '−1.0', '−5.0']) expect(t).toContain(s); // IN, OUT, GR
  });
  it('counts Gain into the input', () => {
    expect(show(fx({ gain: 6 }), -3, -1).t).toContain(tr('c.viz.limSaved', { over: '+3.0', out: '−1.0' }));
  });
  it('tells limiting under 0 dB and nothing to limit apart', () => {
    expect(show(fx({ ceil: -6 }), -2, -6).t).toContain(tr('c.viz.limWorks', { gr: '4.0' }));
    expect(show(fx(), -13, -13).t).toContain(tr('c.viz.limClear', { room: '12.0' }));
  });
  it('switched off, it reports the clipping itself, and forgets it once it is on again', () => {
    const off = show(fx({ gain: 6 }, true), 4, 4); // Gain does nothing while bypassed
    expect(off.t).toContain(tr('c.viz.limClips', { over: '+4.0' }));
    expect(show(fx(), 4, -1, off.v, off.now).t).toContain(tr('c.viz.limSaved', { over: '+4.0', out: '−1.0' }));
  });
  it('asks for sound before there is any', () => {
    const ctx = patchCanvasRecording();
    new LimitViz().draw(document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D, W, H, fx(), null, { now: 1000 });
    expect(texts(ctx)).toContain(tr('c.viz.limIdle'));
  });
});

describe('LimitViz.update', () => {
  it('scrolls the last sound out of the window after a stop, then parks', () => {
    const { v, now } = show(fx(), 0, -1);
    expect(v.update(fx(), null, now + 3000)).toBe(true);
    expect(v.update(fx(), null, now + 7000)).toBe(false);
  });
});

describe('the picture', () => {
  it('has room above 0 dB, and a scale that reads back', () => {
    expect(limY(6, H)).toBeGreaterThan(limY(12, H));
    expect(limY(0, H)).toBeGreaterThan(limY(6, H));
    expect(limDb(limY(-7.5, H), H)).toBeCloseTo(-7.5, 6);
  });
  it('finds the Ceiling line in the plot only', () => {
    const G = limGeom(W, H), y = limY(-1, H);
    expect(limHit(-1, G.x + 50, y + 3, W, H)).toBe(true);
    expect(limHit(-1, G.x + 50, y + 30, W, H)).toBe(false);
    expect(limHit(-1, G.mx + 5, y, W, H)).toBe(false);
  });
  it('draws only finite numbers, whatever comes in', () => {
    const { ctx } = show(fx({ gain: 24, ceil: -12 }), 60, 40);
    for (const [name, args] of ctx.calls) for (const a of args) if (typeof a === 'number') expect(Number.isFinite(a), name).toBe(true);
  });
});
