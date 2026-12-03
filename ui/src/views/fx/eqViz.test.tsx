// The EQ graph beyond the covered edge geometry: the update gate (nothing on null, one draw per
// hover bump, true while a dynamic band's gain is still moving), numbered handles per band, the
// LEFT curve and tag of a channel-placed band, the live dynamic response dropped when bypassed,
// and the spectrum-grab label for the resonance under the cursor.
import { beforeAll, describe, expect, it } from 'vitest';
import type { FxFrame } from '../../api/telemetry';
import type { EqBand, Fx } from '../../api/types';
import { hzText } from '../../lib/format';
import { hzToMidi, noteName } from '../../lib/pitch';
import { eqInnerW, EqViz } from './eq';
import type { EqViz as EqVizT } from './eq';
import { patchCanvasRecording, texts, type RecCtx } from '../../test/canvasRecorder';

beforeAll(() => {
  patchCanvasRecording();
  (globalThis as Record<string, unknown>).Path2D ??= class {
    moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {}
  };
});

const W = 600, H = 240, Wi = eqInnerW(W);
const band = (over: Partial<EqBand> = {}): EqBand =>
  ({ on: true, type: 'peak', f: 1000, g: 0, q: 1, slope: 12, place: 'stereo', ...over });
const fx = (over: { bypass?: boolean; bands?: EqBand[] } = {}): Fx =>
  ({ type: 'eq', bypass: over.bypass ?? false, params: {}, bands: over.bands ?? [band()] } as unknown as Fx);

const frame = (seq: number, over: Partial<FxFrame> = {}): FxFrame => ({
  id: 1,
  inPeak: 0.5, outPeak: 0.4, grDb: 0,
  meters: new Float32Array(32),
  specIn: new Float32Array(128).fill(-120),
  specOut: new Float32Array(128).fill(-120),
  scopeIn: new Float32Array(256),
  scopeOut: new Float32Array(256),
  xy: new Float32Array(2048),
  xyN: 0,
  seq,
  at: 0,
  ...over,
});

const draw = (f: Fx, v: EqVizT = new EqViz()): RecCtx => {
  const ctx = patchCanvasRecording(); // fresh recording per draw, so texts are this picture only
  const g = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
  v.draw(g, W, H, f, frame(1), { selBand: null, fxId: 1, now: 0 });
  return ctx;
};

describe('EqViz.update (the redraw gate)', () => {
  it('nothing at all on null, and the picture opens once for a hover bump, not twice', () => {
    const v = new EqViz();
    const f = fx();
    // until the first draw, the pending hover keeps every frame worth drawing
    draw(f, v);
    expect(v.update(f, null, 0)).toBe(false);
    expect(v.update(f, null, 16)).toBe(false);
    // silent frames beyond the gate's keep: nothing moving
    v.update(f, frame(1, { inPeak: 0, outPeak: 0 }), 32);
    v.hoverVersion++;
    expect(v.update(f, frame(2, { inPeak: 0, outPeak: 0 }), 48)).toBe(true);
    draw(f, v); // the hover layer re-rendered: the bump is consumed
    // the gate keeps three silent frames open, then parks
    expect(v.update(f, frame(3, { inPeak: 0, outPeak: 0 }), 64)).toBe(true);
    expect(v.update(f, frame(9, { inPeak: 0, outPeak: 0 }), 144)).toBe(false);
  });

  it('keeps redrawing while a dynamic band\u2019s gain is still moving, then parks', () => {
    const v = new EqViz();
    const f = fx({ bands: [band({ g: -4, dynamic: { range: -6, thr: -30 } })] });
    const meters = new Float32Array(32);
    meters[0] = -6;
    draw(f, v); // sync the hover bookkeeping so the gate speaks for the animation alone
    expect(v.update(f, frame(1, { meters }), 0)).toBe(true);
    // the gain glides toward the telemetry: the SAME frame (same seq) keeps redrawing
    // while the dynamic gain moves, then the viz settles and parks
    const again = frame(1, { meters });
    let live = 0, n = 0;
    for (; n < 200; n++) {
      if (!v.update(f, again, (n + 1) * 16)) break;
      live++;
    }
    expect(live).toBeGreaterThan(0); // it glided, it did not just park
    expect(live).toBeLessThanOrEqual(30); // …and settled in bounded time
    expect(v.update(f, again, 9999)).toBe(false); // converged: nothing new to draw
  });
});

describe('EqViz.draw', () => {
  it('draws a numbered handle per band', () => {
    const t = texts(draw(fx({ bands: [band({ f: 200 }), band({ f: 3000 })] })));
    expect(t).toContain('1');
    expect(t).toContain('2');
  });

  it('a channel-placed band gets its dashed curve, labelled, and an L tag on its handle', () => {
    const t = texts(draw(fx({ bands: [band({ place: 'left' })] })));
    expect(t).toContain('LEFT');
    expect(t.some(s => s.includes('L') && s !== 'LEFT')).toBe(true); // the handle's placement tag
    const stereo = texts(draw(fx()));
    expect(stereo).not.toContain('LEFT');
  });

  it('the live dynamic response is drawn while active and dropped when bypassed', () => {
    const meters = new Float32Array(32);
    meters[0] = -6;
    const live = new EqViz();
    const f = fx({ bands: [band({ g: -4, dynamic: { range: -6, thr: -30 } })] });
    live.update(f, frame(1, { meters }), 0);
    live.update(f, frame(2, { meters }), 16);
    const arcs = (ctx: RecCtx) => ctx.calls.filter(([n, a]) => n === 'arc' && a[2] === 4).length;
    expect(arcs(draw(f, live))).toBeGreaterThanOrEqual(1); // the live handle at the moved gain
    const bypassed = new EqViz();
    const bf = fx({ bypass: true, bands: f.bands });
    bypassed.update(bf, frame(1, { meters }), 0);
    bypassed.update(bf, frame(2, { meters }), 16);
    expect(arcs(draw(bf, bypassed))).toBe(0);
  });

  it('hovering open water labels the nearest resonance with its frequency and note', () => {
    const v = new EqViz();
    const spec = new Float32Array(128).fill(-120);
    spec[60] = -20; // one resonance
    const f = fx();
    v.update(f, frame(1, { specOut: spec }), 0);
    v.hover = { x: (60 / 127) * Wi, y: 100, band: null, inside: true };
    v.hoverVersion++;
    const t = texts(draw(f, v));
    const expected = hzText(20 * Math.pow(1000, 60 / 127)) + ' · ' + noteName(hzToMidi(20 * Math.pow(1000, 60 / 127)));
    expect(t).toContain(expected);
  });

  it('no resonance, no grab: a flat silent spectrum finds no peak', () => {
    const v = new EqViz();
    expect(v.findPeak((60 / 127) * Wi, Wi, H)).toBeNull();
  });
});
