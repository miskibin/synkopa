import { describe, expect, it } from 'vitest';
import engine from '../../lib/__fixtures__/fx-catalog.json';
import { mockCatalog } from '../../api/mockData';
import type { Fx } from '../../api/types';
import { activeLanes, buildBars, buildHit, buildShape, laneAt, laneEntry } from './build';

const fx = (params: Record<string, number>): Fx => ({ id: 1, type: 'build', bypass: false, params });

// The Horizon panel draws from mirrors of crates/engine/src/dsp/build (driver.rs shape and
// module_progress); the expected values are the engine's.
describe('Build', () => {
  it('the mock catalog matches the engine (params and presets)', () => {
    const eng = engine as unknown as { types: Record<string, { name: string; params: { id: string; label: string; def: number; min: number; max: number; unit: string; log: boolean; options?: string[] }[] }>; presets: Record<string, { name: string; params: Record<string, number> }[]> };
    const mine = mockCatalog();
    const row = (p: { id: string; label: string; def: number; min: number; max: number; unit: string; log: boolean; options?: string[] }) => [p.id, p.label, p.def, p.min, p.max, p.unit, p.log, p.options ?? null];
    expect(mine.types.build!.params.map(row)).toEqual(eng.types.build.params.map(row));
    expect(mine.types.build!.name).toBe(eng.types.build.name);
    expect(mine.presets.build!.map(p => [p.name, p.params])).toEqual(eng.presets.build.map(p => [p.name, p.params]));
  });

  it('draws the curves the engine runs', () => {
    expect(buildShape(0, 0.5)).toBeCloseTo(0.5);
    expect(buildShape(1, 0.5)).toBeCloseTo((Math.sqrt(8) - 1) / 7);
    expect(buildShape(2, 0.25)).toBeCloseTo(0.15625);
    expect(buildShape(3, 0.75)).toBeCloseTo(0.2);
    expect(buildShape(3, 1)).toBeCloseTo(1);
    expect(buildShape(1, Number.NaN)).toBe(0);
  });

  it('ramps each lane from its entry, by its own knob and curve', () => {
    const f = fx({ curve: 0, sweep: 80, sweep_in: 50, sweep_curve: 0, space: 0 });
    expect(laneEntry(f, 'sweep')).toBeCloseTo(0.5);
    expect(laneAt(f, 'sweep', 0.4)).toBe(0);
    expect(laneAt(f, 'sweep', 0.75)).toBeCloseTo(0.4);
    expect(laneAt(f, 'sweep', 1)).toBeCloseTo(0.8);
    expect(activeLanes(f).map(l => l.id)).toEqual(['sweep']);
    expect(buildBars(fx({ length: 3 }))).toBe(8);
  });

  it('the Wash face keeps only the three things it moves, and has no lanes to drag', () => {
    const f = fx({ mode: 2, sweep: 50, space: 50, air: 50, width: 50 });
    expect(activeLanes(f).map(l => l.id)).toEqual(['sweep', 'space', 'width']);
    expect(buildHit(f, 100, 200, 800, 260)).toBeNull();
  });
});
