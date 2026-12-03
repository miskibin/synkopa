import { describe, expect, it } from 'vitest';
import type { Project } from '../api/types';
import { insertSound, parseUsage, recordUse, suggest, type Usage } from './fxSuggest';

const DAY = 24 * 3600e3, NOW = 1_800_000_000_000;
const BUILTINS = ['eq', 'comp', 'sat', 'gate', 'reverb', 'delay', 'filter', 'multiband', 'tune', 'deess', 'rider', 'limit', 'master', 'stereo', 'analyzer', 'chorus', 'warp'];

const project = (p: Partial<Project>): Project => ({
  version: 1, bpm: 120, tracks: [], inserts: [], patterns: [], sources: [], clips: [], loop: null, nextId: 100, ...p,
} as Project);
const ins = (id: number, name: string, extra = {}) => ({ id, name, color: '#888', vol: 1, pan: 0, muted: false, solo: false, fx: [], ...extra });

describe('insertSound', () => {
  it('reads the insert name first, the master is the master', () => {
    const p = project({ inserts: [ins(0, 'Master'), ins(1, 'Lead Vox'), ins(2, 'Snare')] });
    expect(insertSound(p, 0)).toBe('master');
    expect(insertSound(p, 1)).toBe('vocal');
    expect(insertSound(p, 2)).toBe('drums');
  });
  it('an unnamed insert takes what its channels and tracks play', () => {
    const p = project({
      inserts: [ins(0, 'Master'), ins(3, 'Insert 3'), ins(4, 'Insert 4'), ins(5, 'Insert 5'), ins(6, 'Insert 6')],
      channels: [
        { id: 10, name: 'Kick', kind: 'sample', source: 1, insert: 3 } as never,
        { id: 11, name: 'Hat', kind: 'sample', source: 1, insert: 3 } as never,
      ],
      sources: [{ id: 1, name: 'take 3', path: 'C:/rec/take 3.wav' } as never, { id: 2, name: 'my bass line', path: 'C:/rec/b.wav' } as never],
      tracks: [{ id: 50, name: 'Track 1', insert: 4 } as never, { id: 51, name: 'Track 2', insert: 6 } as never],
      clips: [{ id: 60, track: 0, kind: 'audio', ref: 2 } as never],
    });
    expect(insertSound(p, 3)).toBe('drums');
    expect(insertSound(p, 4)).toBe('bass');
    expect(insertSound(p, 6)).toBe('other');
  });
  it('follows routing: a clip or channel with its own insert sounds there, not on its track insert', () => {
    const p = project({
      inserts: [ins(0, 'Master'), ins(3, 'Insert 3'), ins(4, 'Insert 4'), ins(5, 'Insert 5')],
      channels: [
        { id: 10, name: 'Kick', kind: 'sample', source: 1, insert: 5 } as never,
        { id: 11, name: 'Pluck', kind: 'synth', insert: null } as never,
      ],
      sources: [{ id: 1, name: 'take', path: 'C:/rec/t.wav' } as never, { id: 2, name: 'Lead Vox take', path: 'C:/rec/v.wav' } as never],
      tracks: [{ id: 50, name: 'Track 1', insert: 3 } as never, { id: 51, name: 'Track 2', insert: 4 } as never],
      patterns: [{ id: 70, name: 'Beat', notes: [{ ch: 10 }, { ch: 11 }] } as never],
      clips: [
        // the vocal clip plays into insert 4 although its track goes to 3
        { id: 60, track: 0, kind: 'audio', ref: 2, insert: 4 } as never,
        // the pattern's kick goes to insert 5 by its channel; only the pluck sounds on track 2's insert
        { id: 61, track: 1, kind: 'pat', ref: 70 } as never,
      ],
    });
    expect(insertSound(p, 3)).toBe('other');
    expect(insertSound(p, 4)).toBe('vocal');
    expect(insertSound(p, 5)).toBe('drums');
  });
  it('a comp clip counts by its comp name, else its takes', () => {
    const p = project({
      inserts: [ins(0, 'Master'), ins(3, 'Insert 3'), ins(4, 'Insert 4')],
      sources: [{ id: 1, name: 'Bass DI', path: 'C:/rec/b1.wav' } as never],
      tracks: [{ id: 50, name: 'Track 1', insert: 3 } as never, { id: 51, name: 'Track 2', insert: 4 } as never],
      comps: [{ id: 80, name: 'Lead vocal comp', takes: [], regions: [], xfade: 0.01 }, { id: 81, name: 'Comp 2', takes: [{ id: 1, name: 't', ref: 1, start: 0, len: 4, offset: 0 }], regions: [], xfade: 0.01 }],
      clips: [{ id: 60, track: 0, kind: 'comp', ref: 80 } as never, { id: 61, track: 1, kind: 'comp', ref: 81 } as never],
    });
    expect(insertSound(p, 3)).toBe('vocal');
    expect(insertSound(p, 4)).toBe('bass');
  });
  it('an insert others send to, with nothing of its own, is a bus', () => {
    const p = project({ inserts: [ins(0, 'Master'), ins(1, 'Insert 1', { sends: [{ to: 2, gain: 1 }] }), ins(2, 'Insert 2')] });
    expect(insertSound(p, 2)).toBe('bus');
  });
});

describe('suggest', () => {
  const base = { chain: [], available: BUILTINS, usage: {}, pins: [], now: NOW };
  it('starts from what is common on that kind of sound', () => {
    expect(suggest({ ...base, sound: 'vocal' }).map(s => s.key).slice(0, 4)).toEqual(['tune', 'eq', 'comp', 'deess']);
    expect(suggest({ ...base, sound: 'master' })[0].key).toBe('master');
    expect(suggest({ ...base, sound: 'drums' })).toHaveLength(6);
  });
  it('learns what this user adds to this kind of sound', () => {
    let u: Usage = {};
    for (let i = 0; i < 5; i++) u = recordUse(u, 'drums', 'vst:ott', NOW - i * DAY);
    const s = suggest({ ...base, sound: 'drums', usage: u, available: [...BUILTINS, 'vst:ott'] });
    expect(s[0]).toEqual({ key: 'vst:ott', why: { kind: 'sound', n: 5 } });
    // on vocals the drum habit counts less than what vocals need
    const v = suggest({ ...base, sound: 'vocal', usage: u, available: [...BUILTINS, 'vst:ott'] });
    expect(v[0].key).toBe('tune');
    expect(v.find(x => x.key === 'vst:ott')?.why).toEqual({ kind: 'often', n: 5 });
  });
  it('old habits fade: a month-old use counts half', () => {
    let old: Usage = {}, fresh: Usage = {};
    for (let i = 0; i < 4; i++) old = recordUse(old, 'synth', 'chorus', NOW - 120 * DAY);
    for (let i = 0; i < 2; i++) fresh = recordUse(fresh, 'synth', 'warp', NOW);
    const u: Usage = { synth: { ...old.synth, ...fresh.synth }, '*': { ...old['*'], ...fresh['*'] } };
    const keys = suggest({ ...base, sound: 'synth', usage: u }).map(s => s.key);
    expect(keys.indexOf('warp')).toBeLessThan(keys.indexOf('chorus'));
  });
  it('leaves out what is on the insert, and prefers what fits after its last effect', () => {
    const s = suggest({ ...base, sound: 'drums', chain: ['eq', 'comp'] });
    expect(s.map(x => x.key)).not.toContain('eq');
    expect(s.map(x => x.key)).not.toContain('comp');
    expect(s[0].key).toBe('sat');
    expect(s[0].why).toEqual({ kind: 'after', key: 'comp' });
    // the chain is named once; the rest say why they fit drums
    expect(s.slice(1).every(x => x.why.kind === 'common')).toBe(true);
  });
  it('never fills up with effects that do not belong on the sound', () => {
    const s = suggest({ ...base, sound: 'drums', chain: ['comp'] }).map(x => x.key);
    expect(s).not.toContain('deess');
    expect(s).not.toContain('rider');
    expect(s).not.toContain('tune');
  });
  it('a late chain reorders what fits, but never drops what the sound needs', () => {
    const s = suggest({ ...base, sound: 'vocal', chain: ['eq', 'comp', 'reverb'] }).map(x => x.key);
    expect(s).toEqual(expect.arrayContaining(['tune', 'deess', 'delay', 'rider', 'sat']));
    // what fits after the reverb moves ahead of what usually comes before it
    expect(s.indexOf('delay')).toBeLessThan(s.indexOf('sat'));
  });
  it('pinned effects come first, in pin order; missing ones are skipped', () => {
    const s = suggest({ ...base, sound: 'vocal', pins: ['vst:gone', 'reverb', 'limit'] });
    expect(s.slice(0, 2)).toEqual([{ key: 'reverb', why: { kind: 'pinned' } }, { key: 'limit', why: { kind: 'pinned' } }]);
  });
});

describe('usage store', () => {
  it('keeps a bounded number of effects per kind of sound', () => {
    let u: Usage = {};
    for (let i = 0; i < 80; i++) u = recordUse(u, 'drums', 'vst:' + i, NOW + i);
    expect(Object.keys(u.drums!).length).toBeLessThanOrEqual(48);
    expect(u.drums!['vst:79']).toBeDefined();
  });
  it('drops malformed stored data', () => {
    expect(parseUsage('nope')).toEqual({});
    expect(parseUsage({ drums: { eq: { s: 1, n: 1, t: 5 }, bad: { s: 'x' } }, nonsense: {} })).toEqual({ drums: { eq: { s: 1, n: 1, t: 5 } } });
  });
});
