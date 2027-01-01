import { describe, expect, it } from 'vitest';
import type { Channel, Clip, Insert, Project, Track } from '../api/types';
import { planGroupTracks, unusedChannels, unusedInserts, unusedTracks } from './bulk';
import { freeRun } from './recTarget';

const tracks = (spec: string) => [...spec].map((c, i) => ({ id: 100 + i, name: c, grouped: c === '-', insert: 0 }) as Track);
const clip = (track: number, start = 0, len = 4) => ({ id: 900 + track * 10 + start, track, start, len, kind: 'pat', ref: 1 }) as Clip;
const ins = (id: number, more: Partial<Insert> = {}) => ({ id, name: 'Insert ' + id, fx: [], ...more }) as Insert;
const project = (p: Partial<Project>) => ({ tracks: [], clips: [], inserts: [ins(0)], patterns: [], channels: [], sources: [], ...p }) as Project;

describe('unused items', () => {
  it('tracks: no clips; a group leader counts with its sub-tracks; one track always stays', () => {
    expect(unusedTracks(project({ tracks: tracks('A--BC'), clips: [clip(2), clip(4)] }))).toEqual([101, 103]);
    expect(unusedTracks(project({ tracks: tracks('AB') }))).toEqual([101]);
    const linked = tracks('AB'); linked[1].instrumentChannel = 5;
    expect(unusedTracks(project({ tracks: linked, clips: [clip(0)] }))).toEqual([]);
  });
  it('inserts: renamed ones too, never the Master, a used bus or one with effects', () => {
    const p = project({ inserts: [ins(0), ins(1, { name: 'Old bass', vol: 0.3 }), ins(2, { sends: [{ to: 3, gain: 1 }] }), ins(3), ins(4, { fx: [{ id: 9 }] as Insert['fx'] }), ins(5)],
      channels: [{ id: 1, insert: 5 } as Channel] });
    expect(unusedInserts(p)).toEqual([1, 2]);
  });
  it('keeps linked instruments, Patcher buses, automation and MIDI targets even before recording', () => {
    const lanes = tracks('ABCD');
    lanes[0].instrumentChannel = 1;
    const chans = [1, 2, 3, 4].map(id => ({ id }) as Channel);
    const layer = { id: 5, func: { layer: { input: 5, bus: 8 } } } as Channel;
    const p = project({
      tracks: lanes, channels: [...chans, layer], inserts: [ins(0), ins(7), ins(8), ins(9)],
      automations: [{ target: { kind: 'trackVol', id: 101 } }, { target: { kind: 'piano', chanId: 2 } }] as Project['automations'],
      ccMaps: [{ target: { kind: 'chanPan', id: 3 } }, { target: { kind: 'trackVol', id: 102 } },
        { target: { kind: 'insertVol', id: 7 } }] as Project['ccMaps'],
    });
    expect(unusedChannels(p, chans)).toEqual([4]);
    expect(unusedTracks(p)).toEqual([103]);
    expect(unusedInserts(p)).toEqual([9]);
  });
  it('channels: no notes in any pattern', () => {
    const chans = [1, 2, 3].map(id => ({ id }) as Channel);
    const p = project({ patterns: [{ id: 1, notes: [{ ch: 2, step: 0, len: 1 }] }] as Project['patterns'], channels: chans });
    expect(unusedChannels(p, chans)).toEqual([1, 3]);
  });
});

describe('planGroupTracks', () => {
  const plan = (spec: string, sel: number[]) => {
    const r = planGroupTracks(tracks(spec), sel);
    return r && r.order.map((k, i) => (r.grouped[i] ? '-' : '') + k).join(' ');
  };
  it('gathers the tracks under the topmost', () => {
    expect(plan('ABCD', [3, 1])).toBe('0 1 -3 2');
  });
  it('brings a selected group whole and leaves the others whole', () => {
    expect(plan('A-B-C', [2, 4])).toBe('0 -1 2 -3 -4');
    expect(plan('AB-', [0, 1])).toBe('0 -1 -2');
  });
  it('takes a sub-track out of its group, to below it', () => {
    expect(plan('A--B', [1, 3])).toBe('0 -2 1 -3');
  });
  it('needs two tracks', () => { expect(plan('AB', [0])).toBeNull(); });
});

describe('freeRun', () => {
  it('finds neighbouring free tracks, running on below the last one', () => {
    const p = project({ tracks: tracks('ABCD'), clips: [clip(1), clip(3, 40)] });
    expect(freeRun(p, 0, 4, 1)).toBe(0);
    expect(freeRun(p, 0, 4, 2)).toBe(2);
    expect(freeRun(p, 0, 4, 3)).toBe(2);
    expect(freeRun(p, 0, 48, 2)).toBe(4);
  });
});
