// The Score view's geometry: where a notehead lands (a diatonic half-gap per step from the
// staff's bottom line), the click hit test, the sounding set the playhead lights, and the
// header width the bar ruler must shift by. The notation itself is the engine's (notation.rs
// via `staff_view`); these pin the drawing contract its answer renders against.
import { describe, expect, it } from 'vitest';
import type { NotationEvent, NotationScore } from '../api/types';
import { scoreHead, scoreHeadW, scoreHit, scorePlane, soundingEvents } from './scoreView';

const GEO = { pps: 16, sx: 0, sy: 0, rowH: 18, kw: 108, steps: 64 };

const ev = (over: Partial<NotationEvent>): NotationEvent => ({
  measure: 0, staff: 1, voice: 1, rest: false, step: 0, alter: 0, octave: 4,
  units: 48, noteType: 'quarter', dots: 0, tieStart: false, tieStop: false,
  onset: 0, lenSteps: 4, midi: 60, noteIx: 0, ...over,
});

const score = (events: NotationEvent[]): NotationScore => ({
  divisions: 48, timeNum: 4, timeDen: 4, fifths: 0,
  measures: [{ index: 0, units: 192 }, { index: 1, units: 192 }],
  events, dropped: 0, quantized: 0,
});

describe('scorePlane', () => {
  it('a grand layout draws the staves the events use, the bass a fixed separation below', () => {
    const both = scorePlane(400, 'grand', score([ev({}), ev({ staff: 2, step: 4, octave: 2, midi: 43 })]));
    expect(both.staves.map(s => s.staff)).toEqual([1, 2]);
    expect(both.staves[1].top - both.staves[0].top).toBe(32 + 40);
    expect(both.blockTop).toBeGreaterThan(0);
    expect(both.blockTop + both.blockH).toBeLessThanOrEqual(400);
    // every event on one staff: the other staff does not exist (single-staff split)
    const trebleOnly = scorePlane(400, 'treble', score([ev({ midi: 72, octave: 5, step: 0 })]));
    expect(trebleOnly.staves.map(s => s.staff)).toEqual([1]);
    // nothing notated at all: the layout's own staves, so an empty grand still shows both
    expect(scorePlane(400, 'grand', score([])).staves.map(s => s.staff)).toEqual([1, 2]);
    expect(scorePlane(400, 'bass', score([])).staves.map(s => s.staff)).toEqual([2]);
  });
});

describe('scoreHead', () => {
  const P = scorePlane(400, 'grand', score([ev({}), ev({ staff: 2, step: 4, octave: 2, midi: 43 })]));
  it('the bottom line is E4 on the treble staff, x on the shared time axis', () => {
    const e4 = scoreHead(GEO, P, ev({ step: 2, octave: 4, midi: 64 }));
    expect(e4.y).toBe(P.staves[0].top + 32);
    expect(e4.x).toBe(GEO.kw);
    const f5 = scoreHead(GEO, P, ev({ step: 3, octave: 5, midi: 77 })); // the top line
    expect(f5.y).toBe(P.staves[0].top);
    const c4 = scoreHead(GEO, P, ev({ step: 0, octave: 4, midi: 60 })); // a ledger below
    expect(c4.y).toBe(P.staves[0].top + 40);
  });
  it('the bass staff reads an octave and a sixth lower: G2 on its bottom line', () => {
    const g2 = scoreHead(GEO, P, ev({ staff: 2, step: 4, octave: 2, midi: 43 }));
    expect(g2.y).toBe(P.staves[1].top + 32);
  });
  it('scrolling moves x by sx', () => {
    expect(scoreHead({ ...GEO, sx: 40 }, P, ev({ onset: 8 })).x).toBe(GEO.kw + 8 * GEO.pps - 40);
  });
});

describe('scoreHit and soundingEvents', () => {
  const sc = score([
    ev({ onset: 4, midi: 67, step: 4, octave: 4, noteIx: 2 }),
    ev({ onset: 8, midi: 72, step: 0, octave: 5, noteIx: 3, staff: 1 }),
    ev({ rest: true, onset: 0, lenSteps: 4, noteType: 'whole', measureRest: true }),
  ]);
  const P = scorePlane(400, 'grand', sc);
  it('the click lands on the nearest notehead, rests are not hit', () => {
    const h = scoreHead(GEO, P, sc.events[0]);
    const hit = scoreHit(GEO, P, sc, h.x + 3, h.y + 2);
    expect(hit?.midi).toBe(67);
    expect(hit?.onset).toBe(4);
    expect(scoreHit(GEO, P, sc, h.x + 90, h.y)).toBeNull();
  });
  it('the sounding set is the notes under the playhead step, not the rests', () => {
    expect(soundingEvents(sc, 0).map(e => e.midi)).toEqual([]);
    expect(soundingEvents(sc, 5).map(e => e.midi)).toEqual([67]);
    expect(soundingEvents(sc, 9).map(e => e.midi)).toEqual([72]);
    expect(soundingEvents(sc, 12).map(e => e.midi)).toEqual([]);
  });
});

describe('scoreHeadW', () => {
  it('grows with the key signature, never with the music', () => {
    expect(scoreHeadW(0)).toBe(60);
    expect(scoreHeadW(7)).toBeGreaterThan(scoreHeadW(3));
    expect(scoreHeadW(-3)).toBe(scoreHeadW(3));
  });
});
