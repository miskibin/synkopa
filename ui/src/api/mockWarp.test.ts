// The mock's Warp meters follow the engine's timing (dsp::warp): queued slot changes, Trigger
// position, one-shot, Hold recording before looping.
import { describe, expect, it } from 'vitest';
import { WarpSim } from './mockWarp';

const run = (sim: WarpSim, pr: Record<string, number>, from: number, to: number, step = 0.05) => {
  const m = new Float32Array(32);
  for (let b = from; b <= to + 1e-9; b += step) sim.step(pr, b, 120, m);
  return m;
};

describe('mock Warp timing', () => {
  it('a slot picked mid-bar with Switch at Bar waits for the bar, then starts there in Trigger', () => {
    const sim = new WarpSim();
    run(sim, {}, 0, 2);
    let m = run(sim, { tslot: 4, trig: 5, pos: 1 }, 2.05, 3);
    expect(m[1]).toBe(0);
    expect(m[3]).toBe(4); // queued
    m = run(sim, { tslot: 4, trig: 5, pos: 1 }, 3.05, 4.5);
    expect(m[1]).toBe(4);
    expect(m[3]).toBe(-1);
    expect(m[0]).toBeCloseTo(0.5, 5); // half a beat after the bar it started on
  });
  it('a one-shot returns to slot 1 after one Length', () => {
    const sim = new WarpSim();
    run(sim, {}, 0, 1);
    let m = run(sim, { tslot: 2, oneshot: 1, len: 1 }, 1.05, 2.9); // 1/2 bar = 2 beats
    expect(m[1]).toBe(2);
    m = run(sim, { tslot: 2, oneshot: 1, len: 1 }, 2.95, 3.2);
    expect(m[1]).toBe(0);
  });
  it('Hold: Next bar records until the bar after next, then loops; a jump clears it', () => {
    const sim = new WarpSim();
    run(sim, {}, 0, 1);
    let m = run(sim, { hold: 2 }, 1.05, 7.9);
    expect(m[9]).toBe(1);
    m = run(sim, { hold: 2 }, 7.95, 8.2);
    expect(m[9]).toBe(2);
    m = run(sim, { hold: 2 }, 20, 20);
    expect(m[9]).toBe(1); // the jump re-arms it: recording again
  });
  it('stopped: no position, the parameter slots shown', () => {
    const m = run(new WarpSim(), { tslot: 3 }, -1, -1);
    expect([m[0], m[1]]).toEqual([-1, 3]);
  });
});
