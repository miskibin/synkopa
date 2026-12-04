import { describe, expect, it } from 'vitest';
import type { Automation } from '../api/types';
import { valueAt } from './automation';
import { lfoPoints, lfoRand, lfoValueAt, type LfoParams } from './lfo';

const P: LfoParams = { shape: 'sine', rate: 1, depth: 1, center: 0.5, phase: 0, fade: 0, seed: 7 };
const env = (len: number, p: LfoParams): Automation => ({ id: 1, name: '', color: '', target: { kind: 'mix', fxId: 900 }, points: lfoPoints(len, p) });

describe('lfoPoints', () => {
  it('sine: wave segments between half-cycle extrema, ends closed', () => {
    const pts = lfoPoints(4, { ...P, rate: 1 });
    // opening at the low, peaks/troughs every half beat, trailing point at the end
    expect(pts[0]).toMatchObject({ t: 0, v: 0 });
    const extrema = pts.slice(1, -1).filter(q => q.shape === 'wave');
    expect(extrema.map(q => [q.t, q.v])).toEqual([
      [0.5, 1], [1, 0], [1.5, 1], [2, 0], [2.5, 1], [3, 0], [3.5, 1],
    ]);
    expect(extrema.every(q => q.tension === -1)).toBe(true);
    expect(pts[pts.length - 1].t).toBe(4);
    expect(pts[pts.length - 1].v).toBeCloseTo(0, 5); // 4 full cycles back at the low
  });

  it('phase shifts the opening value and the boundary grid', () => {
    const pts = lfoPoints(1, { ...P, phase: 0.5 });
    expect(pts[0].v).toBe(1); // starts at the peak
    expect(pts[1].t).toBeCloseTo(0.5, 9); // next trough half a beat in
  });

  it('triangle: straight segments between extrema', () => {
    const pts = lfoPoints(2, { ...P, shape: 'tri', rate: 2 }); // one cycle: low, high, low
    expect(pts.every(q => q.shape === undefined)).toBe(true);
    expect(pts.map(q => q.v)).toEqual([0, 1, 0]); // pure corner values
  });

  it('saw up: linear rise then a same-beat hold jump back', () => {
    const pts = lfoPoints(2, { ...P, shape: 'sawUp', rate: 1 });
    const at1 = pts.filter(q => q.t === 1);
    expect(at1.map(q => [q.v, q.shape])).toEqual([[1, undefined], [0, 'hold']]);
    expect(pts[0]).toMatchObject({ t: 0, v: 0 });
  });

  it('square: holds flip every half cycle', () => {
    const pts = lfoPoints(1, { ...P, shape: 'square' });
    expect(pts.map(q => [Math.round(q.t * 100) / 100, q.v, q.shape])).toEqual([
      [0, 1, undefined], [0.5, 0, 'hold'], [1, 1, 'hold'],
    ]);
  });

  it('random: one reproducible draw per cycle, different per seed', () => {
    const a = lfoPoints(4, { ...P, shape: 'random' });
    const b = lfoPoints(4, { ...P, shape: 'random' });
    expect(a).toEqual(b);
    const c = lfoPoints(4, { ...P, shape: 'random', seed: 8 });
    expect(a.map(q => q.v)).not.toEqual(c.map(q => q.v));
    // one hold per cycle: each point carries its cycle's draw
    expect(a[0].v).toBeCloseTo(0.5 + (lfoRand(7, 0) - 0.5) * 1, 6);
    expect(a[1].v).toBeCloseTo(0.5 + (lfoRand(7, 1) - 0.5) * 1, 6);
    expect(lfoRand(41, 1)).toBe(lfoRand(41, 1));
  });

  it('fade ramps the depth in', () => {
    const pts = lfoPoints(4, { ...P, shape: 'square', fade: 4 });
    expect(pts[0].v).toBe(0.5); // amp 0 at the start: no swing yet
    const half = pts.find(q => Math.abs(q.t - 2) < 1e-9)!; // amp .5 → the high sits at .75
    expect(half.v).toBe(0.75);
  });

  it('the written points replay the shape (the preview cannot lie)', () => {
    for (const shape of ['sine', 'tri', 'sawUp', 'sawDown', 'square'] as const) {
      // unfaded: the baked curve matches the formula everywhere (during a fade-in the
      // amplitude moves inside each segment, so there it matches within the ramp's slack)
      const p = { ...P, shape, rate: 0.5, phase: 0.3, fade: 0 };
      const a = env(8, p);
      for (let i = 1; i < 56; i++) {
        const t = (i / 64) * 8; // away from the trailing close-in segment
        const want = lfoValueAt(p, t);
        const got = valueAt(a.points, t) ?? NaN;
        // hold flips land on exact boundaries; away from them the curve matches the formula
        expect(Math.abs(got - want)).toBeLessThan(0.02);
      }
      const faded = env(8, { ...p, fade: 1.5 });
      for (let i = 4; i < 56; i++) {
        const t = (i / 64) * 8;
        expect(Math.abs((valueAt(faded.points, t) ?? NaN) - lfoValueAt({ ...p, fade: 1.5 }, t))).toBeLessThan(0.1) // endpoints bake the ramp at boundary times;
      }
    }
  });

  it('fade samples between oscillator boundaries when a cycle outlasts the ramp', () => {
    // the reviewed case: square at 16 beats per cycle over a 4-beat region — no boundary
    // lands inside, so without fade samples the ramp would be one jump at the end
    const pts = lfoPoints(4, { ...P, shape: 'square', rate: 16, fade: 4 });
    const ramp = pts.filter(q => q.t > 0 && q.t < 4).map(q => [Math.round(q.t * 100) / 100, Math.round(q.v * 1000) / 1000]);
    expect(ramp.length).toBeGreaterThanOrEqual(3);
    expect(ramp[0]).toEqual([1, 0.625]); // amp .25: 0.5 + 0.5·.25
    expect(ramp[2][0]).toBe(3);
    expect(ramp[2][1]).toBeGreaterThan(ramp[0][1]); // the ramp climbs
    // with fade 0 the same settings keep the pure two-point hold (no sampling)
    const plain = lfoPoints(4, { ...P, shape: 'square', rate: 16 });
    expect(plain.map(q => q.t)).toEqual([0, 4]);
  });

  it('guards absurd point counts with an empty list', () => {
    expect(lfoPoints(400, { ...P, rate: 0.25 }).length).toBeGreaterThan(2000); // ~3 200 points
    expect(lfoPoints(20000, { ...P, rate: 0.25 })).toEqual([]); // 160 000 cycles: refuse
  });

  it('degenerate params still produce a sane envelope', () => {
    const pts = lfoPoints(4, { ...P, rate: Number.NaN, depth: 5, center: 2, phase: Number.NaN, fade: -3 });
    expect(pts.length).toBeGreaterThan(2);
    expect(pts.every(q => q.v >= 0 && q.v <= 1 && Number.isFinite(q.t))).toBe(true);
  });
});
