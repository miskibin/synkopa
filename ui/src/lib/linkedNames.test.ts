import { describe, expect, it } from 'vitest';
import { VOL_UNITY, type Channel, type Clip, type Insert, type Pattern, type Project, type Track } from '../api/types';
import { linkedNames, type Named } from './linkedNames';

// Renaming a track, a channel or an insert renames the other two when they are one sound, and never
// reaches into anything shared.
const track = (id: number, insert = 0, extra: Partial<Track> = {}): Track => ({ id, name: 'Track ' + id, color: '#888888', muted: false, solo: false, arm: false, vol: VOL_UNITY, h: 56, insert, ...extra });
const insert = (id: number, extra: Partial<Insert> = {}): Insert => ({ id, name: 'Insert ' + id, color: '#888888', vol: VOL_UNITY, pan: 0, muted: false, solo: false, fx: [], ...extra });
const chan = (id: number, ins: number | null = null): Channel => ({ id, name: 'Ch ' + id, color: '#888888', kind: 'synth', synth: { preset: null, params: {} }, vol: VOL_UNITY, pan: 0, mute: false, solo: false, insert: ins, root: 60 });
const pat = (id: number, ...chs: number[]): Pattern => ({ id, name: 'P' + id, color: '#888888', len: 4, notes: chs.map(ch => ({ ch, step: 0, len: 1 })) });
const clip = (id: number, lane: number, kind: Clip['kind'], ref: number, extra: Partial<Clip> = {}) => ({ id, track: lane, start: 0, len: 4, offset: 0, kind, ref, muted: false, gain: 1, ...extra }) as Clip;
const project = (p: Partial<Project>) => ({ tracks: [], inserts: [insert(0)], channels: [], patterns: [], clips: [], sources: [], ...p }) as unknown as Project;
const ids = (p: Project, kind: Named['kind'], id: number) => { const g = linkedNames(p, { kind, id }); return [g.track?.id, g.channel?.id, g.insert?.id]; };
const same = (p: Project, t: number, c: number, m: number) => {
  expect(ids(p, 'track', t)).toEqual([t, c, m]);
  expect(ids(p, 'channel', c)).toEqual([t, c, m]);
  expect(ids(p, 'insert', m)).toEqual([t, c, m]);
};

describe('one sound', () => {
  it('an Instrument track, even with other sounds on its lane', () => {
    same(project({ tracks: [track(10, 1, { instrumentChannel: 20 })], inserts: [insert(0), insert(1)], channels: [chan(20, 1), chan(21)],
      patterns: [pat(30, 20, 21)], clips: [clip(40, 0, 'pat', 30)] }), 10, 20, 1);
  });
  it('a channel and a track alone on one insert, before any note is written', () => {
    same(project({ tracks: [track(10, 1), track(11)], inserts: [insert(0), insert(1)], channels: [chan(20, 1), chan(21)] }), 10, 20, 1);
  });
  it('a channel that plays through its track, and one with an insert of its own', () => {
    const base = { tracks: [track(10, 1), track(11, 2)], inserts: [insert(0), insert(1), insert(2), insert(3)], patterns: [pat(30, 20)], clips: [clip(40, 0, 'pat', 30), clip(41, 0, 'auto', 99)] };
    same(project({ ...base, channels: [chan(20)] }), 10, 20, 1);
    const own = project({ ...base, channels: [chan(20, 3)] });
    same(own, 10, 20, 3);
    expect(ids(own, 'insert', 1)).toEqual([undefined, undefined, 1]); // the lane's own insert carries nothing of it
  });
  it('a channel with its insert, or an audio track with its insert', () => {
    const p = project({ tracks: [track(10, 2)], inserts: [insert(0), insert(1), insert(2)], channels: [chan(20, 1)], clips: [clip(40, 0, 'audio', 50)] });
    expect(ids(p, 'channel', 20)).toEqual([undefined, 20, 1]);
    expect(ids(p, 'insert', 2)).toEqual([10, undefined, 2]);
  });
});

describe('shared things keep their names', () => {
  it('a bus of several channels', () => {
    const p = project({ inserts: [insert(0), insert(1)], channels: [chan(20, 1), chan(21, 1)] });
    expect(ids(p, 'channel', 20)).toEqual([undefined, 20, undefined]);
    expect(ids(p, 'insert', 1)).toEqual([undefined, undefined, 1]);
  });
  it('an insert other inserts send to, or that a clip of another track plays into', () => {
    const sent = project({ inserts: [insert(0), insert(1), insert(2, { sends: [{ to: 1, gain: 1 }] })], channels: [chan(20, 1)] });
    expect(ids(sent, 'channel', 20)).toEqual([undefined, 20, undefined]);
    const clips = project({ tracks: [track(10, 1), track(11)], inserts: [insert(0), insert(1)], clips: [clip(40, 1, 'audio', 50, { insert: 1 })] });
    expect(ids(clips, 'track', 10)).toEqual([10, undefined, undefined]);
  });
  it('a drum track, a channel heard on two tracks, a track that also has audio', () => {
    const drums = project({ tracks: [track(10, 1)], inserts: [insert(0), insert(1)], channels: [chan(20), chan(21)], patterns: [pat(30, 20, 21)], clips: [clip(40, 0, 'pat', 30)] });
    expect(ids(drums, 'channel', 20)).toEqual([undefined, 20, undefined]);
    expect(ids(drums, 'track', 10)).toEqual([10, undefined, 1]);
    const two = project({ tracks: [track(10), track(11)], channels: [chan(20)], patterns: [pat(30, 20)], clips: [clip(40, 0, 'pat', 30), clip(41, 1, 'pat', 30)] });
    expect(ids(two, 'channel', 20)).toEqual([undefined, 20, undefined]);
    const mixed = project({ tracks: [track(10)], channels: [chan(20)], patterns: [pat(30, 20)], clips: [clip(40, 0, 'pat', 30), clip(41, 0, 'audio', 50)] });
    expect(ids(mixed, 'track', 10)).toEqual([10, undefined, undefined]);
  });
  it('a track with more on it than the channel routed to its insert', () => {
    const base = { tracks: [track(10, 1)], inserts: [insert(0), insert(1)] };
    // 20 is routed to the track's insert itself, 21 gets there through the track
    const two = project({ ...base, channels: [chan(20, 1), chan(21)], patterns: [pat(30, 20, 21)], clips: [clip(40, 0, 'pat', 30)] });
    const audio = project({ ...base, channels: [chan(20, 1)], clips: [clip(40, 0, 'audio', 50)] });
    for (const p of [two, audio]) {
      expect(ids(p, 'channel', 20)).toEqual([undefined, 20, undefined]);
      expect(ids(p, 'track', 10)).toEqual([10, undefined, undefined]);
      expect(ids(p, 'insert', 1)).toEqual([undefined, undefined, 1]);
    }
  });
  it('the Master is only itself, and what is gone is nothing', () => {
    const p = project({ tracks: [track(10)], channels: [chan(20, 0)] });
    expect(ids(p, 'insert', 0)).toEqual([undefined, undefined, 0]);
    expect(ids(p, 'track', 10)).toEqual([10, undefined, undefined]);
    expect(linkedNames(p, { kind: 'channel', id: 99 })).toEqual({});
  });
});
