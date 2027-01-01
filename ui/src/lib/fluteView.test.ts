import { describe, expect, it, vi } from 'vitest';
import { fluteKey } from './fluteView';
import { encodeFrame, TelemetryDecoder } from '../api/telemetry';
import { GUITAR_BYTES } from './guitar';
import { MockFlutes } from '../api/mockFlutes';
import { FLUTE, fluteBodies } from './flute';
import type { Project } from '../api/types';

describe('the flute panel', () => {
  it('plays all three octaves, including accidentals, with velocity by depth', () => {
    const keys = new Set<number>();
    for (let x = 116; x < 864; x++) keys.add(fluteKey(x, 265)!.key);
    expect([...keys]).toEqual(Array.from({ length: 37 }, (_, i) => i + 60));
    expect(fluteKey(125, 320)!.vel).toBeGreaterThan(fluteKey(125, 256)!.vel);
    expect(fluteKey(58, 81)?.key).toBe(96);
    expect(fluteKey(922, 191)?.key).toBe(60);
    expect(fluteKey(500, 220)).toBeNull();
  });

  it('maps every key and both limits of each body in the panel and mock', () => {
    fluteBodies.forEach(({ lo, hi }, body) => {
      const keys = new Set<number>();
      for (let x = 116; x < 864; x++) keys.add(fluteKey(x, 265, body)!.key);
      expect([...keys]).toEqual(Array.from({ length: hi - lo + 1 }, (_, i) => lo + i));
      const mock = new MockFlutes();
      mock.step({ channels: [{ kind: 'flute', id: 8, flute: { ...FLUTE.defaults(), body }, root: 60 }] } as Project, null, null, []);
      mock.strike(8, 0, .8, 1);
      mock.strike(8, 127, .8, 1);
      const frame = mock.frame()[0].keys;
      expect([frame[0], frame[2]]).toEqual([lo, hi]);
    });
  });

  it('returns to the last held live key on the original body and forgets released keys', () => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(100);
    try {
      const mock = new MockFlutes();
      const flute = FLUTE.defaults();
      const p = { channels: [{ kind: 'flute', id: 8, flute, root: 60 }] } as Project;
      const frame = (...keys: number[]) => {
        mock.step(p, null, null, keys.map(key => ({ ch: 8, key })));
        return mock.frame()[0]?.keys;
      };
      frame();
      mock.strike(8, 52, .45, Infinity);
      clock.mockReturnValue(200);
      mock.strike(8, 67, .7, Infinity);
      clock.mockReturnValue(300);
      mock.strike(8, 62, .8, Infinity);
      expect(frame(52, 67, 62)[0]).toBe(62);
      flute.body = 3;
      expect(frame(52, 67)[0]).toBe(67);
      expect(frame(52)[0]).toBe(60);
      mock.syncKeys([]);
      clock.mockReturnValue(1800);
      expect(frame(52)).toBeUndefined();
      flute.legato = 0;
      mock.strike(8, 76, .6, Infinity);
      clock.mockReturnValue(1900);
      mock.strike(8, 78, .7, Infinity);
      const chord = frame(76, 78);
      expect([chord[0], chord[2]]).toEqual([76, 78]);
    } finally { clock.mockRestore(); }
  });

  it('keeps a piccolo slur on one player and tapers long notes', () => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(100);
    try {
      const mock = new MockFlutes();
      const p = { channels: [{ kind: 'flute', id: 8, flute: FLUTE.preset('Piccolo')!, root: 60 }] } as Project;
      const frame = () => { mock.step(p, null, null, []); return mock.frame()[0]?.keys; };
      frame();
      mock.strike(8, 81, .7, .195);
      clock.mockReturnValue(250);
      mock.strike(8, 83, .7, 3);
      const start = frame();
      expect([start[0], start[2]]).toEqual([83, 0]);
      clock.mockReturnValue(3200);
      expect(frame()[1]).toBeLessThan(start[1] * .6);
      clock.mockReturnValue(4100);
      expect(frame()).toBeUndefined();
    } finally { clock.mockRestore(); }
  });

  it('draws up to four players, rejects truncated frames and clears released channels', () => {
    const mock = new MockFlutes();
    const p = { channels: [{ kind: 'flute', id: 8, flute: FLUTE.defaults(), root: 60 }] } as Project;
    mock.step(p, null, null, []);
    for (const key of [0, 60, 64, 67, 110]) mock.strike(8, key, .8, 1);
    mock.step(p, null, null, []);
    const d = new TelemetryDecoder();
    const base = { seq: 1, beat: 0, playing: false, recording: false, previewing: false, inLevel: 0, previewPos: -1, cpu: 0, ins: [], fx: [], rec: null };
    const strings = new Uint8Array(GUITAR_BYTES).fill(7);
    const guitars = [{ chan: 9, strings }];
    const f = encodeFrame({ ...base, guitars, flutes: mock.frame() });
    expect(d.decode(f)).toBe(true);
    expect(d.frame.guitars.get(9)).toEqual(strings);
    const keys = d.frame.flutes.get(8)!;
    expect([...keys.filter((_, i) => i % 2 === 0)]).toEqual([60, 64, 67, 96]);
    expect(keys[1]).toBeGreaterThan(100);
    expect(d.decode(f.slice(0, -1))).toBe(false);
    expect(d.decode(encodeFrame({ ...base, guitars }))).toBe(true);
    expect(d.frame.flutes.size).toBe(0);
    expect(d.frame.guitars.get(9)).toEqual(strings);
  });
});
