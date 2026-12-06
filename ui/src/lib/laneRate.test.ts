// A Channel Rack row's lane: its step size (1/8 … 1/32, triplets) and its loop counted in its
// own steps — the mirror of model.rs `Pattern::set_lane_rate` / `loop_16ths`.
import { describe, expect, it } from 'vitest';
import type { Note, Pattern } from '../api/types';
import {
  burnChannelLoop, channelStepsOf, fillEvery, isRollRow, laneFieldsOf, laneRateName, laneRateOf, laneStepAt, laneStepsOf, laneUnitOf,
  autoLoop, fitAutoLoops, loopModeOf, setLoopMode,
  loop16Of, loops16Of, posAt, rotate, setChannelLoop, setLaneRate, setStep, setVelAt, shiftOf, stepX, stepSpans,
} from './pattern';
import { playedNotes } from './projectKey';

const HAT = 7;
const pat = (notes: Note[], extra: Partial<Pattern> = {}): Pattern => ({ id: 1, name: 'P', color: '#fff', len: 4, minLen: 4, notes, ...extra });
const hat = { id: HAT, name: 'Hat', color: '#fff', kind: 'sample', source: 1, vol: 1, pan: 0, mute: false, solo: false, insert: null, root: 60 } as never;

describe('lane step size', () => {
  it('reads the rate, its unit and step count, and names it', () => {
    const p = pat([], { channelRates: { [HAT]: 6 } });
    expect(laneRateOf(p, HAT)).toBe(6);
    expect(laneUnitOf(p, HAT)).toBeCloseTo(2 / 3);
    expect(laneStepsOf(p, HAT)).toBe(24);
    expect(laneRateOf(p, 99)).toBe(4);
    expect([2, 3, 4, 6, 8].map(laneRateName)).toEqual(['1/8', '1/8T', '1/16', '1/16T', '1/32']);
    // an unknown stored value reads as the default (the engine refuses it on write)
    expect(laneRateOf(pat([], { channelRates: { [HAT]: 5 } }), HAT)).toBe(4);
  });

  it('a change keeps the step numbers: notes stretch, and back again lands on the same floats', () => {
    const p0 = pat([{ ch: HAT, step: 3, len: 1, trig: true }, { ch: 1, step: 3, len: 1, trig: true }]);
    const eighth = setLaneRate(p0, HAT, 2);
    expect(eighth.notes[0]).toMatchObject({ step: 6, len: 2 });
    expect(eighth.notes[1]).toMatchObject({ step: 3, len: 1 }); // other channels untouched
    expect(eighth.channelRates).toEqual({ [HAT]: 2 });
    const back = setLaneRate(setLaneRate(eighth, HAT, 6), HAT, 4);
    expect(back.notes[0]).toMatchObject({ step: 3, len: 1 });
    expect(back.channelRates).toBeUndefined();
    // a rate that is not one of the lane sizes changes nothing
    expect(setLaneRate(p0, HAT, 5)).toBe(p0);
  });

  it('a slower lane keeps room for its whole loop cell', () => {
    const p = setLaneRate(pat([], { channelLoops: { [HAT]: 12 } }), HAT, 2);
    expect(loop16Of(p, HAT)).toBe(24);
    expect(p.minLen).toBe(6); // the engine rounds it up to whole bars
  });

  it('a loop counts lane steps: trim, burn and the played notes agree', () => {
    const u = 2 / 3;
    const notes: Note[] = [0, 1, 2, 4].map(k => ({ ch: HAT, step: laneStepAt(k, u), len: laneStepAt(1, u), trig: true }));
    const p = setChannelLoop(pat(notes, { channelRates: { [HAT]: 6 } }), HAT, 3);
    // lane step 4 is past the 3-step loop: it goes
    expect(p.notes.map(n => n.step)).toEqual([0, 0.6667, 1.3333]);
    expect(loop16Of(p, HAT)).toBeCloseTo(2);
    expect(loops16Of(p)[HAT]).toBeCloseTo(2);
    expect(channelStepsOf(p, HAT)).toBeCloseTo(2);
    // 8 repeats of the 3-step cell fill the 16 sixteenths: 24 hits, every triplet step
    const played = playedNotes(p).filter(n => n.ch === HAT).map(n => n.step).sort((a, b) => a - b);
    expect(played).toHaveLength(24);
    played.forEach((s, i) => expect(s).toBeCloseTo(i * u, 3));
    const burnt = burnChannelLoop(p, HAT);
    expect(burnt.notes.filter(n => n.ch === HAT)).toHaveLength(24);
    expect(burnt.channelLoops).toBeUndefined();
  });

  it('steps, fills, shifts and velocities work in lane cells', () => {
    const u = 4 / 3;
    let ns = setStep([], HAT, laneStepAt(2, u), true, u);
    expect(ns).toEqual([{ ch: HAT, step: 2.6667, len: 1.3333, trig: true }]);
    // the same cell again keeps it; off clears it
    expect(setStep(ns, HAT, laneStepAt(2, u), true, u)).toBe(ns);
    expect(setStep(ns, HAT, laneStepAt(2, u), false, u)).toEqual([]);
    ns = fillEvery([], HAT, 16, 2, u);
    expect(ns.map(n => n.step)).toEqual([0, 2.6667, 5.3333, 8, 10.6667, 13.3333]);
    expect(rotate(ns, HAT, 16, 1, u).map(n => n.step)).toEqual([1.3333, 4, 6.6667, 9.3333, 12, 14.6667]);
    expect(setVelAt(ns, HAT, laneStepAt(2, u), 0.5, u).filter(n => n.v === 0.5)).toHaveLength(1);
    expect(stepSpans(ns, u)).toEqual(ns.map(() => u));
    expect(shiftOf({ ch: HAT, step: 2, len: 1 }, u)).toBeCloseTo(0.5);
    // a triplet lane's steps are steps, not a melodic line
    expect(isRollRow(ns, hat, u)).toBe(false);
  });

  it('maps grid pixels to a continuous 16th position', () => {
    const cw = 20;
    for (const s of [0, 1, 2.5, 4, 6.6667, 13.3333]) expect(posAt(stepX(s, cw), cw)).toBeCloseTo(s, 3);
  });

  it('copies of a channel keep its loop and step size', () => {
    const p = pat([], { channelLoops: { [HAT]: 5 }, channelRates: { [HAT]: 3 } });
    expect(laneFieldsOf(p, HAT, 42)).toEqual({ channelLoops: { 42: 5 }, channelRates: { 42: 3 } });
    expect(laneFieldsOf(pat([]), HAT)).toEqual({});
  });
});

describe('automatic loops (FL loop points)', () => {
  it('a Bar loop ends at the next bar after the last note and grows with the notes', () => {
    const p = pat([{ ch: HAT, step: 0, len: 1 }, { ch: HAT, step: 6, len: 1 }], { len: 16, minLen: 16 });
    expect(autoLoop(p, HAT, 'bar')).toBe(16);
    expect(autoLoop(p, HAT, 'beat')).toBe(8);
    expect(autoLoop(p, HAT, 'step')).toBe(7);
    // no notes: one unit
    expect(autoLoop(p, 99, 'bar')).toBe(16);
    const on = setLoopMode(p, HAT, 'bar');
    expect(on.channelLoops).toEqual({ [HAT]: 16 });
    on.notes = [...on.notes, { ch: HAT, step: 20, len: 1 }];
    expect(fitAutoLoops(on).channelLoops).toEqual({ [HAT]: 32 });
    // a length set by hand ends the mode; off clears both
    const manual = setChannelLoop(on, HAT, 3);
    expect(loopModeOf(manual, HAT)).toBeNull();
    const off = setLoopMode(on, HAT, null);
    expect(off.channelLoops).toBeUndefined();
    expect(off.channelLoopModes).toBeUndefined();
  });
});
