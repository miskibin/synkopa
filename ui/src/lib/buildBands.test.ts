import { describe, expect, it } from 'vitest';
import type { Fx, Insert, Marker } from '../api/types';
import { buildBands, dropBeats, isDropName, lengthFor } from './buildBands';

const fx = (id: number, params: Record<string, number>, type: Fx['type'] = 'build'): Fx => ({ id, type, bypass: false, params });
const ins = (id: number, f: Fx[]) => ({ id, name: 'I' + id, color: '#fff', vol: 1, pan: 0, muted: false, solo: false, fx: f }) as Insert;
const mk = (id: number, at: number, name: string): Marker => ({ id, at, name });

describe('Build bands', () => {
  it('reads drops the way the engine does', () => {
    expect(isDropName('Drop')).toBe(true);
    expect(isDropName('  drop 2')).toBe(true);
    expect(isDropName('Breakdown')).toBe(false);
    expect(dropBeats({ markers: [mk(1, 128, 'Drop 2'), mk(2, 64, 'Drop'), mk(3, 32, 'Intro')], loop: { a: 0, b: 16 } })).toEqual([64, 128]);
    expect(dropBeats({ markers: [mk(3, 32, 'Intro')], loop: { a: 0, b: 16 } })).toEqual([16]);
    expect(dropBeats({ markers: [], loop: null })).toEqual([]);
  });
  it('draws one band per drop for each Build in Bars mode, stacked per instance', () => {
    const p = { markers: [mk(1, 64, 'Drop'), mk(2, 192, 'Drop 2')], loop: null,
      inserts: [ins(0, [fx(10, { mode: 0, length: 3 }), fx(11, { mode: 1 }), fx(12, {}, 'eq')]), ins(1, [fx(20, { mode: 0, length: 1, gap: 0 })])] };
    const b = buildBands(p);
    expect(b.map(x => [x.fxId, x.row, x.a, x.drop])).toEqual([[10, 0, 32, 64], [10, 0, 160, 192], [20, 1, 56, 64], [20, 1, 184, 192]]);
    expect(b[0].gap).toBe(2);
    expect(b[2].gap).toBe(0);
  });
  it('turns a dragged edge into the nearest Length', () => {
    expect(lengthFor(32, 64)).toBe(3);
    expect(lengthFor(0, 64)).toBe(4);
    expect(lengthFor(60, 64)).toBe(0);
    expect(lengthFor(40, 64)).toBe(3);
  });
});
