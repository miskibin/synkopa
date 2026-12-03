import { describe, expect, it } from 'vitest';
import { notePatRec, patRecState, patRecSteps } from './telemetry';

const n = (step: number, len: number, key = 60) => ({ ch: 1, key, vel: 1, step, len });

describe('the live pattern recording the Piano roll draws', () => {
  it('collects finished notes by their index in the take, keeps held ones as sent, and clears when the take ends', () => {
    notePatRec({ pattern: 5, serial: 1, offset: 0, done: [n(4, 2)], held: [n(8, 1)] }, 2.25);
    expect(patRecState).toMatchObject({ active: true, pattern: 5, serial: 1 });
    expect(patRecState.notes).toEqual([n(4, 2)]);
    expect(patRecState.held).toEqual([n(8, 1)]);
    expect(patRecSteps()).toBe(16);
    const v = patRecState.version;
    // nothing new and nothing held: nothing to redraw
    notePatRec({ pattern: 5, serial: 1, offset: 1, done: [], held: [n(8, 3)] }, 2.75);
    notePatRec({ pattern: 5, serial: 1, offset: 1, done: [n(8, 3), n(22, 1)], held: [] }, 5.6);
    expect(patRecState.version).toBeGreaterThan(v);
    expect(patRecState.notes.map(x => x?.step)).toEqual([4, 8, 22]);
    expect(patRecSteps()).toBe(32); // the take reaches into bar 2: the view may scroll there
    const still = patRecState.version;
    notePatRec({ pattern: 5, serial: 1, offset: 3, done: [], held: [] }, 5.7);
    expect(patRecState.version).toBe(still);
    // a new take starts over
    notePatRec({ pattern: 5, serial: 2, offset: 0, done: [n(0, 1)], held: [] }, 0.3);
    expect(patRecState.notes).toEqual([n(0, 1)]);
    notePatRec(null, -1);
    expect(patRecState).toMatchObject({ active: false, notes: [], held: [] });
    expect(patRecSteps()).toBe(0);
  });
});
