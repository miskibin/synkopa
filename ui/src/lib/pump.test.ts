// Pump's curve maths must match dsp::pump: the window draws what the engine plays.
import { describe, expect, it } from 'vitest';
import type { PumpCurve } from '../api/types';
import curvesJson from '../../../crates/engine/src/pump_curves.json?raw';
import { buttonOrder, curveGain, kneeAt, pumpGain, remap, slopeFor } from './pump';

const curves = JSON.parse(curvesJson) as PumpCurve[];
const linear = curves.find(c => c.name === 'Linear')!;

describe('Pump curves', () => {
  it('ships 16 curves, 8 of them for sidechaining, each inside one cycle', () => {
    expect(curves).toHaveLength(16);
    expect(curves.filter(c => c.group === 'Sidechain')).toHaveLength(8);
    for (const c of curves) {
      expect(c.points.every(p => p.t >= 0 && p.t <= 1 && p.v >= 0 && p.v <= 1)).toBe(true);
      expect(c.knee).toBeGreaterThan(0);
      expect(c.knee).toBeLessThan(1);
    }
  });
  it('sidechain curves duck on the beat and are back up by the end of the cycle', () => {
    for (const c of curves.filter(c => c.group === 'Sidechain')) {
      expect(curveGain(c, 0, 0)).toBeLessThan(0.05);
      expect(curveGain(c, 0.99, 0)).toBeGreaterThan(0.95);
    }
  });
  it('Mix scales the depth', () => {
    expect(pumpGain(linear, 0, 0, 0.5)).toBeCloseTo(0.5);
    expect(pumpGain(linear, 0, 0, 0)).toBe(1);
  });
  it('Slope moves the knee (dsp::pump::knee_at / remap) and dragging finds the slope back', () => {
    expect(kneeAt(0.5, 0)).toBe(0.5);
    expect(kneeAt(0.5, 1)).toBe(0.95);
    expect(remap(kneeAt(0.5, -0.4), 0.5, kneeAt(0.5, -0.4))).toBeCloseTo(0.5);
    expect(curveGain(linear, 0.4, -0.5)).toBe(1); // a shorter slope is done by 0.4
    expect(slopeFor(linear, kneeAt(linear.knee, 0.3))).toBeCloseTo(0.3);
  });
  it('lays the buttons out Kickstart-style: sidechain 1–4 over 5–8, then one column per group', () => {
    const [top, bottom] = buttonOrder(curves);
    expect(top).toEqual([0, 1, 2, 3, 8, 10, 12, 14]);
    expect(bottom).toEqual([4, 5, 6, 7, 9, 11, 13, 15]);
  });
});
