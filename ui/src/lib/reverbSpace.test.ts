import { describe, expect, it } from 'vitest';
import data from '../api/reverbSpaces.json';
import { decayAt, derive, envelope, MAX_ROOM, MIN_ROOM, place, resizeRoom, roomDims, roomM, SPACES, timeSpan, walls } from './reverbSpace';

const P = (o: Record<string, number>) => ({ size: 1, pre: 25, space: 0, tone: 0, bass: 1, early: 50, ...o });

describe('reverb display model', () => {
  it('reproduces the engine for every sample in the fixture (decay per band, scale, room size)', () => {
    for (const s of data.samples) {
      const p = P({ space: s.space, size: s.size, tone: s.tone, bass: s.bass, room: s.room });
      const d = derive(p);
      expect(d.tLow).toBeCloseTo(s.tLow, 4);
      expect(d.tMid).toBeCloseTo(s.tMid, 4);
      expect(d.tHigh).toBeCloseTo(s.tHigh, 4);
      expect(d.scale).toBeCloseTo(s.scale, 4);
      expect(roomM(p)).toBeCloseTo(s.roomM, 2);
    }
  });

  it('draws a hall bigger than a room, and a room bigger with a longer decay', () => {
    expect(roomM(P({ space: 2, size: 2 }))).toBeGreaterThan(roomM(P({ space: 1, size: 2 })) * 1.5);
    expect(roomM(P({ space: 1, size: 1.2 }))).toBeGreaterThan(roomM(P({ space: 1, size: 0.6 })));
    // the box keeps the equivalent volume
    const [l, w, h] = roomDims(P({ space: 2, size: 2 })), side = roomM(P({ space: 2, size: 2 }));
    expect(l * w * h).toBeCloseTo(side ** 3, 0);
    expect(l).toBeGreaterThan(w);
  });

  it('places the early reflections in the space\'s span after the pre-delay, falling with time', () => {
    const e = envelope(P({ space: 2, pre: 40, early: 50 }));
    expect(e.early).toHaveLength(24);
    expect(Math.min(...e.early.map(r => r.t))).toBeGreaterThanOrEqual(0.04);
    expect(Math.max(...e.early.map(r => r.t))).toBeLessThanOrEqual(0.04 + SPACES[2].erMs / 1000);
    expect(e.early[0].db).toBeGreaterThan(e.early[23].db);
    // Early at 0 and the plate have none
    expect(envelope(P({ space: 2, early: 0 })).early).toEqual([]);
    expect(envelope(P({ space: 0 })).early).toEqual([]);
  });

  it('maps a drag of the tail end back to the decay, within its range', () => {
    const p = P({ space: 1, pre: 30 }), e = envelope(p);
    expect(decayAt(p, e.onset + 2.5)).toBeCloseTo(2.5, 6);
    expect(decayAt(p, 0)).toBe(0.2);
    expect(decayAt(p, 99)).toBe(20);
    expect(decayAt(p, e.onset + 14)).toBeCloseTo(14, 6);
  });

  it('shows the whole tail on a round time axis', () => {
    for (const size of [0.2, 1, 2.5, 6]) for (const bass of [0.5, 1.5]) {
      const p = P({ space: 2, size, bass, pre: 150 });
      expect(timeSpan(p)).toBeGreaterThanOrEqual(envelope(p).end);
    }
    expect(timeSpan(P({ size: 0.2, pre: 0 }))).toBe(0.5);
  });

  it('a reverb without Size is the space at its own size', () => {
    expect(derive(P({ space: 2, room: undefined as never }))).toEqual(derive(P({ space: 2, room: 100 })));
  });

  it('resizing the room keeps the walls: the decay grows with the size, and back again', () => {
    const p = P({ space: 1, size: 0.7, room: 100 }), big = { ...p, ...resizeRoom(p, 2) };
    expect(roomM(big) / roomM(p)).toBeCloseTo(2, 1);
    expect(big.size).toBeCloseTo(1.4, 2);
    expect(walls(big)).toBe(walls(p));
    const back = { ...big, ...resizeRoom(big, 0.5) };
    expect(back.size).toBeCloseTo(0.7, 1);
    expect(roomM(back)).toBeCloseTo(roomM(p), 0);
  });

  it('resizing stops at the ranges of both parameters', () => {
    for (const space of [0, 1, 2, 3]) for (const size of [0.2, 1, 20]) for (const k of [0.001, 0.5, 3, 1000]) {
      const r = resizeRoom(P({ space, size, room: 100 }), k);
      expect(r.room).toBeGreaterThanOrEqual(MIN_ROOM); expect(r.room).toBeLessThanOrEqual(MAX_ROOM);
      expect(r.size).toBeGreaterThanOrEqual(0.2); expect(r.size).toBeLessThanOrEqual(20);
    }
  });

  it('names what the size and the decay sound like', () => {
    expect(place(P({ space: 1, size: 0.3, room: 25 }))).toBe('closet');
    expect(place(P({ space: 1, size: 0.7 }))).toBe('room');
    expect(place(P({ space: 2, size: 2.2 }))).toBe('hall');
    expect(place(P({ space: 2, size: 7, room: 110 }))).toBe('cathedral');
    // a shorter decay in the same room means softer walls
    expect(walls(P({ space: 1, size: 0.25, room: 150 }))).toBe('soft');
    expect(walls(P({ space: 2, size: 7, room: 110 }))).toBe('stone');
  });

  it('spreads the early reflections as the room grows', () => {
    const last = (room: number) => Math.max(...envelope(P({ space: 1, size: 1, pre: 0, room })).early.map(r => r.t));
    expect(last(200)).toBeCloseTo(last(100) * 2, 3);
  });
});
