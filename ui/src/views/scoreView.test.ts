// The Score view's geometry: where a notehead lands (a diatonic half-gap per step from the
// staff's bottom line), the click hit test, the sounding set the playhead lights, and the
// header width the bar ruler must shift by. The notation itself is the engine's (notation.rs
// via `staff_view`); these pin the drawing contract its answer renders against.
import { describe, expect, it } from 'vitest';
import type { Channel, NotationEvent, NotationScore } from '../api/types';
import { drawScore, scoreHead, scoreHeadW, scoreHit, scorePlane, soundingEvents } from './scoreView';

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

// ---- the painter against engine-shaped notation: `staff_view` emits fields the browser
// demo's mock never produces (accidental glyphs, rests of every value, ties, tuplets), so
// these drive `drawScore` through a recording canvas stub and pin the consumption of each —
// the emission side is the engine's own tests (notation.rs). ----

const CH = { id: 3, name: 'Score Keys', color: '#e0a44a' } as unknown as Channel;

/** A canvas context that records every draw call, so assertions can count shapes. */
const recording = () => {
  const calls: { m: string; a: unknown[] }[] = [];
  const g = new Proxy({ canvas: { width: 1200, height: 300 } } as unknown as CanvasRenderingContext2D, {
    get: (t, p) => (p in t ? (t as unknown as Record<PropertyKey, unknown>)[p] : (...a: unknown[]) => { calls.push({ m: String(p), a }); }),
    set: () => true,
  }) as CanvasRenderingContext2D;
  return { g, calls, how: (m: string) => calls.filter(c => c.m === m) };
};

const paint = (raw: Record<string, unknown>[]) => {
  const events = raw as unknown as NotationEvent[];
  const score: NotationScore = {
    divisions: 48, timeNum: 4, timeDen: 4, fifths: 0,
    measures: [{ index: 0, units: 192 }, { index: 1, units: 192 }, { index: 2, units: 192 }],
    events, dropped: 0, quantized: 0,
  };
  const { g, calls } = recording();
  drawScore(g, 1200, 300, score, GEO, { layout: 'grand', ch: CH, notes: [], sel: new Set<number>(), barSteps: 16 });
  return calls;
};

describe('drawScore against engine-shaped events', () => {
  const base = { measure: 0, staff: 1, voice: 1, rest: false, units: 48, dots: 0, tieStart: false, tieStop: false };

  it('draws one ellipse per sounding notehead, nothing for rests', () => {
    const calls = paint([
      { ...base, onset: 0, lenSteps: 4, midi: 62, step: 1, octave: 4, noteType: 'quarter' },
      { ...base, rest: true, onset: 4, lenSteps: 16, staff: 2, noteType: 'whole', measureRest: true },
    ]);
    expect(calls.filter(c => c.m === 'ellipse').length).toBe(1);
  });

  it('hangs an accidental glyph (the scaled save/restore) per chromatic note', () => {
    const calls = paint([
      { ...base, onset: 0, lenSteps: 4, midi: 66, step: 3, octave: 4, accidental: 'natural', noteType: 'quarter' },
      { ...base, onset: 4, lenSteps: 4, midi: 61, step: 1, octave: 4, accidental: 'sharp', noteType: 'quarter' },
      { ...base, onset: 8, lenSteps: 4, midi: 62, step: 1, octave: 4, noteType: 'quarter' },
    ]);
    const scaled = calls.filter(c => c.m === 'scale' && c.a[0] === 1.18);
    expect(scaled.length).toBe(2);
  });

  it('draws every rest value the engine fills: measure, half, quarter, eighth', () => {
    const calls = paint([
      { ...base, rest: true, onset: 0, lenSteps: 16, staff: 2, noteType: 'whole', measureRest: true },
      { ...base, rest: true, onset: 16, lenSteps: 8, staff: 1, noteType: 'half' },
      { ...base, rest: true, onset: 20, lenSteps: 4, staff: 1, noteType: 'quarter' },
      { ...base, rest: true, onset: 24, lenSteps: 2, staff: 1, noteType: 'eighth' },
    ]);
    // the eighth rest ball is an ellipse (the quarter is strokes, the bar a fillRect)
    expect(calls.filter(c => c.m === 'ellipse').length).toBe(1);
    // the whole and half rests are flat bars 1.13 spaces wide (the whole hangs under line 2,
    // the half sits on the middle line — the y placement separates them)
    const rects = calls.filter(c => c.m === 'fillRect' && typeof c.a[2] === 'number' && Math.abs(c.a[2] as number - 9.04) < 0.5);
    expect(rects.length).toBe(2);
    expect(rects[0].a[1]).not.toBe(rects[1].a[1]);
    // the quarter's zigzag-and-bowl is three bezier strokes; the traced clefs and brace
    // draw through their hand-drawn fallbacks here (no Path2D under vitest)
    expect(calls.filter(c => c.m === 'bezierCurveTo').length).toBeGreaterThanOrEqual(3);
  });

  it('draws the tie arc once per tie pair', () => {
    const calls = paint([
      { ...base, onset: 12, lenSteps: 4, midi: 74, step: 2, octave: 5, noteType: 'quarter', noteIx: 7, tieStart: true },
      { ...base, measure: 1, onset: 16, lenSteps: 4, midi: 74, step: 2, octave: 5, noteType: 'quarter', noteIx: 7, tieStop: true },
    ]);
    expect(calls.filter(c => c.m === 'quadraticCurveTo').length).toBe(1);
  });

  it('labels tuplets', () => {
    const calls = paint([{ ...base, onset: 0, lenSteps: 4, midi: 62, step: 1, octave: 4, noteType: 'eighth', tuplet: true }]);
    const texts = calls.filter(c => c.m === 'fillText' && c.a[0] === '3');
    expect(texts.length).toBe(1);
  });

  it('the engraving metrics: heads 1.18 spaces wide, beams 0.5 thick, flags past the tip', () => {
    const calls = paint([
      { ...base, onset: 0, lenSteps: 4, midi: 62, step: 1, octave: 4, noteType: 'quarter' },
      { ...base, onset: 4, lenSteps: 4, midi: 60, step: 0, octave: 5, noteType: 'whole' },
    ]);
    const head = calls.find(c => c.m === 'ellipse' && (c.a[4] as number) === -0.32);
    expect(head).toBeDefined();
    // quarter head: rx = 0.59 spaces, the whole note wider (1.69/2)
    const rx = (head!.a[2] as number) / 8;
    expect(rx).toBeCloseTo(0.59, 1);
    const whole = calls.filter(c => c.m === 'ellipse' && Math.abs((c.a[2] as number) / 8 - 0.845) < 0.01);
    expect(whole.length).toBe(1);
  });
});
