import { describe, expect, it } from 'vitest';
import { MB_RING } from '../api/types';
import { tineT60 } from './musicbox';

// the ring display draws the engine's own decay law (`fundamental_t60`, crates/engine/src/musicbox.rs)
describe('Music Box ring display', () => {
  it('plays the natural decay at Ring 100 %: 5 s × (180 / f0)^0.35', () => {
    expect(tineT60(261.63, 100)).toBeCloseTo(5 * Math.pow(180 / 261.63, 0.35), 5);
    expect(tineT60(1046.5, 100)).toBeCloseTo(5 * Math.pow(180 / 1046.5, 0.35), 5);
  });

  it('scales the decay from 25 % to 250 % across the Ring range', () => {
    const nat = tineT60(523.25, 100);
    expect(tineT60(523.25, MB_RING.min)).toBeCloseTo(nat * 0.25, 5);
    expect(tineT60(523.25, MB_RING.max)).toBeCloseTo(nat * 2.5, 5);
  });

  it('low tines ring longer than high ones, within the engine clamp', () => {
    expect(tineT60(261.63, 100)).toBeGreaterThan(tineT60(1046.5, 100));
    expect(tineT60(30, MB_RING.max)).toBeLessThanOrEqual(12);
    expect(tineT60(8000, MB_RING.min)).toBeGreaterThanOrEqual(0.15);
  });
});
