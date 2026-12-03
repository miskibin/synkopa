// The Analyzer visualisation: the redraw gate's ninety-frame parking, which loudness meters it
// keeps (and what "no data yet" looks like), the scrolling loudness history, the numbers column
// against a streaming target, the note cursor over the spectrum, and the layout mapping.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { Fx } from '../../api/types';
import { t } from '../../lib/i18n';
import { patchCanvasRecording, texts } from '../../test/canvasRecorder';
import { AnalyzerViz, TARGETS, analyzerLayout } from './analyzer';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const fx = (opts: { bypass?: boolean; params?: Record<string, number> } = {}): Fx =>
  ({ type: 'analyzer', bypass: opts.bypass ?? false, params: opts.params ?? {}, name: 'Analyzer' } as unknown as Fx);

const frame = (seq: number, meters: Float32Array = new Float32Array(10), loud = true, specLevel = -30): FxFrame => {
  const spec = new Float32Array(128).fill(specLevel);
  return {
    id: 1, inPeak: loud ? 0.5 : 0, outPeak: loud ? 0.4 : 0, grDb: 0,
    meters, specIn: spec, specOut: spec, scopeIn: new Float32Array(256), scopeOut: new Float32Array(256),
    xy: new Float32Array(2048), xyN: 0, seq, at: 0,
  };
};

const draw = (v: AnalyzerViz, f: Fx, now = 1000) => {
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, 900, 420, f, null, { now });
  return ctx;
};

describe('AnalyzerViz.update (the redraw gate)', () => {
  it('lets a new telemetry seq through, blocks a repeated one, and nothing at all on null', () => {
    const v = new AnalyzerViz();
    const f = fx();
    expect(v.update(f, null, 0)).toBe(false);
    expect(v.update(f, frame(1, new Float32Array(10), true, -140), 16)).toBe(true);
    expect(v.update(f, frame(1, new Float32Array(10), true, -140), 32)).toBe(false);
  });
  it('holds the picture open for ninety silent frames after sound, then parks it', () => {
    const v = new AnalyzerViz();
    const f = fx();
    v.update(f, frame(1, new Float32Array(10), true, -140), 16);
    expect(v.update(f, frame(2, new Float32Array(10), false, -140), 32)).toBe(true);
    // the last one that still gets through, then the parking lot
    let last = 0;
    for (let k = 3; k <= 95; k++) if (v.update(f, frame(k, new Float32Array(10), false, -140), 16 * k)) last = k;
    expect(last).toBe(91); // the loud frame, then ninety quiet ones (frames 2..91)
  });
  it('keeps scrolling the loudness history while sound plays, even on a repeated frame', () => {
    // gate-silent frames (no peaks) with real meters and a black spectrum, so a repeated frame
    // can only redraw because the history scrolls — not because of a fresh frame or the spectrum
    const meters = new Float32Array(10).fill(-12);
    const quiet = (seq: number) => frame(seq, meters, false, -140);
    const v = new AnalyzerViz();
    const f = fx();
    v.ingest(quiet(1), 1000); // the decoded frames filled the loudness history
    expect(v.update(f, quiet(1), 16)).toBe(true);
    expect(v.update(f, quiet(1), 32)).toBe(true); // the history glides, not just the spectrum
    expect(v.update(f, null, 60000)).toBe(true); // one last goodbye as it goes quiet
    // control: the same repeated frame on a viz whose history is empty does not redraw
    const empty = new AnalyzerViz();
    expect(empty.update(fx(), quiet(1), 16)).toBe(true); // still a fresh frame
    expect(empty.update(fx(), quiet(1), 32)).toBe(false); // nothing to scroll
  });
  it('copies the ten loudness meters, keeping "no data" for the slots the frame lacks', () => {
    const v = new AnalyzerViz();
    const m = new Float32Array(2); // the frame only carried the first two meters
    m[0] = -14.2; m[1] = -12.8;
    v.update(fx(), frame(1, m), 16);
    const mm = (v as unknown as { m: Float32Array }).m;
    expect(mm[0]).toBeCloseTo(-14.2, 5);
    expect(mm[1]).toBeCloseTo(-12.8, 5);
    expect(mm[2]).toBe(-150); // never measured, not zero
  });
});

describe('AnalyzerViz.ingest (the loudness history)', () => {
  it('only stores frames while the momentary reading is real', () => {
    const v = new AnalyzerViz();
    const quiet = new Float32Array(10).fill(-200);
    v.ingest(frame(1, quiet), 16);
    expect((v as unknown as { ring: { n: number } }).ring.n).toBe(0);
    v.ingest(frame(2, new Float32Array(10)), 32);
    expect((v as unknown as { ring: { n: number } }).ring.n).toBe(1);
  });
});

describe('AnalyzerViz.draw', () => {
  it('reads the short-term number big, dashes when there is none yet', () => {
    const v = new AnalyzerViz();
    const m = new Float32Array(10);
    m[1] = -12.8;
    v.update(fx(), frame(1, m), 16);
    const live = texts(draw(v, fx()));
    expect(live).toContain(t('c.an.short'));
    expect(live).toContain('-12.8');
    const idle = texts(draw(new AnalyzerViz(), fx()));
    expect(idle).toContain('—');
    expect(idle).not.toContain('-12.8');
  });
  it('labels integrated with how long it has measured', () => {
    const v = new AnalyzerViz();
    const m = new Float32Array(10);
    m[2] = -14.1; m[8] = 95;
    v.update(fx(), frame(1, m), 16);
    const out = texts(draw(v, fx()));
    expect(out).toContain(t('c.an.integrated'));
    expect(out.some(s => s.includes('-14.1') && s.includes('LUFS'))).toBe(true);
    expect(out).toContain('1:35');
  });
  it('translates the integrated loudness against the streaming target', () => {
    const v = new AnalyzerViz();
    const m = new Float32Array(10);
    m[2] = -9.5; // 4.5 dB over the −14 default target
    v.update(fx(), frame(1, m), 16);
    expect(texts(draw(v, fx()))).toContain(t('c.an.turnedDown', { v: '4.5' }));
    const m2 = new Float32Array(10);
    m2[2] = -15; // 1 dB under: the other verdict
    v.update(fx(), frame(2, m2), 32);
    expect(texts(draw(v, fx()))).toContain(t('c.an.below', { v: '1.0' }));
    // target off: no verdict at all
    const off = texts(draw(new AnalyzerViz(), fx({ params: { target: 0 } })));
    expect(off).not.toContain('dB quieter');
  });
  it('marks the true peak over 0 dBTP as over, dashes when never measured', () => {
    const v = new AnalyzerViz();
    const m = new Float32Array(10);
    m[4] = 0.4;
    v.update(fx(), frame(1, m), 16);
    expect(texts(draw(v, fx()))).toContain('+0.4 dBTP');
    const idle = texts(draw(new AnalyzerViz(), fx()));
    expect(idle.filter(s => s === '—').length).toBeGreaterThan(0);
    expect(idle).not.toContain('dBTP');
  });
  it('draws the target line in the history when a target is set, and none when it is off', () => {
    const v = new AnalyzerViz();
    v.update(fx(), frame(1), 16);
    expect(texts(draw(v, fx()))).toContain('-14 LUFS');
    expect(texts(draw(v, fx({ params: { target: 0 } })))).not.toContain('-14 LUFS');
  });
  it('names the frequency and nearest note under the cursor', () => {
    const v = new AnalyzerViz();
    const L = analyzerLayout(900, 420);
    v.hover = { x: L.specX + L.specW / 2, y: L.specY + L.specH / 2 };
    v.update(fx(), frame(1), 16);
    const out = texts(draw(v, fx()));
    const cursor = out.find(s => / Hz| kHz/.test(s) && /\d+c/.test(s));
    expect(cursor).toBeTruthy();
    expect(cursor).toMatch(/\d+ dB/); // the level there, from the smoothed spectrum
  });
  it('survives no telemetry, an empty history and extreme knobs', () => {
    expect(() => texts(draw(new AnalyzerViz(), fx()))).not.toThrow();
    expect(() => texts(draw(new AnalyzerViz(), fx({ params: { slope: 0, target: 3 } })))).not.toThrow();
    expect(() => texts(draw(new AnalyzerViz(), fx({ bypass: true })))).not.toThrow();
  });
});

describe('analyzer layout and targets', () => {
  it('the loudness column keeps its width and sits right of the plots', () => {
    const L = analyzerLayout(900, 420);
    expect(L.colW).toBeLessThanOrEqual(250);
    expect(L.colX).toBe(900 - L.colW - 12);
    expect(L.histY).toBe(L.specY + L.specH + 10);
    expect(TARGETS).toEqual([null, -14, -9, -23]);
  });
});
