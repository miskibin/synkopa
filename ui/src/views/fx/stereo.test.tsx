// The stereo window: which frames keep the vectorscope fed, what the meters hold, and what the
// correlation / balance / bass-mono readouts say when the signal is live, gone or bypassed.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t as tr } from '../../lib/i18n';
import { T } from '../../ui/theme';
import { patchCanvasRecording, count, texts } from '../../test/canvasRecorder';
import { StereoViz, Vectorscope, corrColor } from './stereo';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const fx = (bypass = false): Fx => ({ type: 'stereo', bypass, params: {}, name: 'Stereo' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array, loud = true): FxFrame => ({
  id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0, meters,
  specIn: new Float32Array(128), specOut: new Float32Array(128),
  scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
  xy: new Float32Array(2048), xyN: 8, seq, at: 0,
});

const meters8 = (corr = 0.9, balance = 0, bassCorr = 0.95, bassPresent = 1) => {
  const m = new Float32Array(8);
  m[0] = corr; m[1] = balance; m[3] = bassCorr; m[4] = corr; m[7] = bassPresent;
  return m;
};

const draw = (m: Float32Array | null) => {
  const v = new StereoViz();
  if (m) v.update(fx(), frame(1, m));
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 600, 240, fx());
  return ctx;
};

describe('StereoViz.update (the redraw gate)', () => {
  it('lets a new telemetry seq through, blocks a repeated one, and draws once more when the frames stop', () => {
    const v = new StereoViz();
    const a = frame(1, meters8());
    expect(v.update(fx(), a)).toBe(true);
    expect(v.update(fx(), a)).toBe(false);
    expect(v.update(fx(), null)).toBe(true); // one last draw to fade the readouts out
    expect(v.update(fx(), null)).toBe(false);
  });
  it('holds the scope open for thirty silent frames, then parks', () => {
    const v = new StereoViz();
    expect(v.update(fx(), frame(1, meters8()))).toBe(true);
    for (let s = 2; s <= 31; s++) expect(v.update(fx(), frame(s, new Float32Array(8), false))).toBe(true);
    expect(v.update(fx(), frame(32, new Float32Array(8), false))).toBe(false);
  });
  it('drops the meters to their idle picture once the frames stop', () => {
    const v = new StereoViz();
    v.update(fx(), frame(1, meters8(0.1, 0.6)));
    expect(v.update(fx(), null)).toBe(true); // one last draw to fade the readouts out
    expect(v.update(fx(), null)).toBe(false);
    const s = v as unknown as { live: boolean; m: Float32Array };
    expect(s.live).toBe(false);
    expect(s.m[0]).toBeCloseTo(0.1, 5); // history stays; the draw decides what is idle
  });
  it('copies the eight meters, reading missing slots as zero', () => {
    const v = new StereoViz();
    const m = new Float32Array(3); m[0] = -0.2; m[1] = 0.4;
    v.update(fx(), frame(1, m));
    const s = (v as unknown as { m: Float32Array }).m;
    expect(s[0]).toBeCloseTo(-0.2, 5);
    expect(s[1]).toBeCloseTo(0.4, 5);
    expect(s[3]).toBe(0);
    expect(s[7]).toBe(0);
  });
});

describe('StereoViz.draw', () => {
  it('shows the correlation, balance and bass readouts while live', () => {
    const t = texts(draw(meters8(0.9, 0.5, 0.95, 1)));
    expect(t).toContain(tr('c.st.corr'));
    expect(t).toContain(tr('c.st.balance'));
    expect(t).toContain('+0.90');
    expect(t).toContain('R 4.8 dB'); // balance 0.5 (right) → 10·log10(1.5/0.5)
    expect(t).toContain(tr('c.st.bassMono'));
  });
  it('marks the bass as stereo when its correlation is low', () => {
    const t = texts(draw(meters8(0.9, 0, 0.4, 1)));
    expect(t).toContain(tr('c.st.bassWide'));
    expect(t).not.toContain(tr('c.st.bassMono'));
  });
  it('shows the idle picture (+1 correlation, centred balance) before any signal', () => {
    const t = texts(draw(null));
    expect(t).toContain('+1.00');
    expect(t).toContain('C');
    expect(t).not.toContain(tr('c.st.bassMono'));
  });
  it('points back at where the correlation was, when the effect changed it', () => {
    const t = texts(draw(meters8(0.9, 0, 0.95, 0))); // in-correlation slot 0.9, out slot 0.9
    const changed = texts(draw((() => { const m = meters8(0.9, 0, 0.95, 0); m[0] = 0.3; return m; })()));
    expect(changed.some(s => s.includes(tr('c.st.from', { v: '+0.90' })))).toBe(true);
    expect(t.some(s => s.includes(tr('c.st.from', { v: '+0.90' })))).toBe(false);
  });
  it('draws with an all-zero frame and an empty point list, and never throws', () => {
    const v = new StereoViz();
    v.update(fx(), frame(1, new Float32Array(8), true));
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    expect(() => v.draw(g, 600, 240, fx())).not.toThrow();
    expect(texts(ctx).length).toBeGreaterThan(0);
  });
});

describe('Vectorscope', () => {
  it('plots one dot per L/R pair on its persistent layer', () => {
    const s = new Vectorscope();
    const ctx = patchCanvasRecording();
    const xy = new Float32Array([0.5, -0.5, 0.3, 0.3, 0.1, 0.1, -0.2, 0.4]);
    s.feed(xy, 4, 120, 120, '#fff');
    expect(count(ctx, 'fillRect')).toBe(5); // one fade pass + four dots
    const fresh = patchCanvasRecording();
    s.feed(xy, 0, 120, 120, '#fff'); // no points: only the fade pass
    expect(count(fresh, 'fillRect')).toBe(1);
  });
  it('keeps quiet material filling the disc: zoom creeps in, never past full size', () => {
    const s = new Vectorscope();
    const loud = new Float32Array([1.5, 0]);
    s.feed(loud, 1, 120, 120, '#fff');
    expect(s['scale']).toBe(1); // a loud passage sits at the smallest zoom
    const quiet = new Float32Array([0.05, 0.05]);
    for (let i = 0; i < 10; i++) s.feed(quiet, 1, 120, 120, '#fff');
    expect(s['scale']).toBeGreaterThan(1); // creeping towards filling the disc again
    expect(s['scale']).toBeLessThan(0.9 / 0.05);
  });
  it('lays the grid and the L/M/R axes over the dots', () => {
    const s = new Vectorscope();
    const ctx = patchCanvasRecording();
    const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    s.draw(g, 0, 0, 120, 120);
    expect(texts(ctx)).toEqual(['L', 'R', 'M']);
    expect(count(ctx, 'arc')).toBe(3); // three radial rings
  });
});

describe('corrColor', () => {
  it('is red out of phase, amber borderline, green safe', () => {
    expect(corrColor(-0.5)).toBe(T.red);
    expect(corrColor(0.1)).toBe(T.amber);
    expect(corrColor(0.25)).toBe(T.green);
    expect(corrColor(1)).toBe(T.green);
  });
});
