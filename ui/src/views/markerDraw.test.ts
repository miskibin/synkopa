import { describe, expect, it } from 'vitest';
import type { Marker } from '../api/types';
import { markerBoxes } from './markerDraw';

describe('markerBoxes', () => {
  const mk = (id: number, at: number, name: string): Marker => ({ id, at, name }) as Marker;

  it('tracks in-place colour changes, clearing and removal', () => {
    const m = mk(1, 0, 'Intro');
    const before = markerBoxes([m], 24);
    m.color = '#000000';
    const tinted = markerBoxes([m], 24);
    expect(tinted).not.toBe(before);
    expect(tinted[0].color).toBe('#000000');
    expect(markerBoxes([{ ...m }], 24)).toBe(tinted);
    delete m.color;
    expect(markerBoxes([m], 24)[0].color).toBeUndefined();
    expect(markerBoxes(undefined, 24)).toEqual([]);
  });

  it('reuses the layout while nothing changed and redoes it when a marker or the zoom does', () => {
    const ms = [mk(1, 0, 'Intro'), mk(2, 8, 'Drop')];
    const a = markerBoxes(ms, 20);
    expect(markerBoxes(ms, 20)).toBe(a);
    // changed in place (the store may keep the array): never the stale layout
    ms[1] = mk(2, 16, 'Drop');
    const b = markerBoxes(ms, 20);
    expect(b).not.toBe(a);
    expect(b[1].x).toBe(16 * 20);
    ms[0].name = 'A much longer intro name';
    expect(markerBoxes(ms, 20)).not.toBe(b);
    expect(markerBoxes(ms, 40)[1].x).toBe(16 * 40);
  });
});
