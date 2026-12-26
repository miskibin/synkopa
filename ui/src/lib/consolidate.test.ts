// Consolidate track / Unfreeze in the mock, against the rules of the engine's
// crates/engine/tests/consolidate_track.rs (the mock renders no audio, so only the edit is compared).
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import fixture from './__fixtures__/ops.json';
import { MockBackend } from '../api/mock';
import type { Project } from '../api/types';
import { applyAll } from './applyOps';
import { planSplitByChannel } from './splitPattern';
import { consolidateClips, consolidatedTrack, freezableChannels, thawPlayed, unfreezeOps } from './consolidate';

const main = (fixture.bases as unknown as Record<string, Project>).main;
const made: MockBackend[] = [];
beforeAll(() => { vi.stubGlobal('window', {}); });
afterEach(() => { for (const b of made.splice(0)) b.dispose(); });

function mock(p: Project = main): MockBackend {
  vi.stubGlobal('window', { __waveFixture: structuredClone(p) });
  const b = new MockBackend();
  b.consolidateStepMs = 1;
  made.push(b);
  return b;
}

describe('Consolidate track', () => {
  it('renders the playing clips of the track, mutes them and freezes what only they played', async () => {
    const be = mock();
    // track 0 (Drums) plays pattern 20 (channels 30 and 31) and an automation clip, which is not rendered
    expect(consolidateClips(main, 0).map(c => c.id)).toEqual([40]);
    const r = await be.consolidateTrack(0, false);
    if ('cancelled' in r) throw new Error('cancelled');
    const p = (await be.getState()).project as Project;
    expect(r.track).toBe(1);
    expect(p.tracks[1].name).toBe('Drums (consolidated)');
    expect(p.tracks[1].insert).toBe(0);
    expect(p.tracks[1].consolidated).toEqual({ track: main.tracks[0].id, clips: [40], channels: [30, 31] });
    expect(p.clips.find(c => c.id === 40)!.muted).toBe(true);
    expect(p.clips.find(c => c.id === r.clipId)).toMatchObject({ track: 1, kind: 'audio', start: 0 });
    expect(p.channels!.filter(c => c.frozen).map(c => c.id)).toEqual([30, 31]);
    expect(r.frozen).toEqual([30, 31]);
    // the Vocal track moved down one, with its clips
    expect(p.tracks[2].name).toBe('Vocal');
    expect(p.clips.find(c => c.id === 41)!.track).toBe(2);
  });

  it('unfreezes every replacement clip after splitting a consolidated pattern by channel', async () => {
    const be = mock();
    await be.consolidateTrack(0, false);
    const p = (await be.getState()).project;
    let id = p.nextId;
    const plan = planSplitByChannel(p, p.patterns.find(pt => pt.id === 20)!, () => id++)!;
    await be.applyOps(plan.ops);
    await be.unfreezeTrack(0);
    const after = (await be.getState()).project;
    const parts = after.clips.filter(c => c.kind === 'pat' && plan.made.some(pt => pt.id === c.ref));
    expect(parts.map(c => c.muted)).toEqual([false, false]);
  });

  it('reports progress, and a cancel changes nothing', async () => {
    const be = mock();
    const seen: number[] = [];
    await be.on('consolidate-progress', ({ frac }) => seen.push(frac));
    const r = await be.consolidateTrack(0, false);
    expect('cancelled' in r).toBe(false);
    await new Promise(res => setTimeout(res, 5)); // events arrive asynchronously, as over IPC
    expect(seen).toEqual([0.25, 0.5, 0.75, 1]);
    const be2 = mock();
    const run = be2.consolidateTrack(0, false);
    await be2.exportCancel();
    expect(await run).toEqual({ cancelled: true });
    expect((await be2.getState()).project.tracks.length).toBe(2);
  });

  it('from song start lines the clip up with bar 1', async () => {
    const be = mock();
    const r = await be.consolidateTrack(1, true);
    if ('cancelled' in r) throw new Error('cancelled');
    const p = (await be.getState()).project as Project;
    expect(p.clips.find(c => c.id === r.clipId)).toMatchObject({ start: 0, len: 12 });
    expect(r.frozen).toEqual([]);
  });

  it('refuses a track where nothing plays and changes nothing', async () => {
    const p = structuredClone(main);
    p.clips = p.clips.map(c => (c.track === 0 && c.kind !== 'auto' ? { ...c, muted: true } : c));
    const be = mock(p);
    await expect(be.consolidateTrack(0, false)).rejects.toThrow("nothing plays on track 'Drums' to consolidate");
    await expect(be.consolidateTrack(7, false)).rejects.toThrow('there is no track 8');
  });

  it('keeps a channel another unmuted clip plays', () => {
    const p = structuredClone(main);
    p.tracks.push({ ...p.tracks[1], id: 9001, name: 'Copy' });
    p.clips.push({ ...p.clips[0], id: 9002, track: 2 });
    p.clips[0] = { ...p.clips[0], muted: true };
    expect(freezableChannels(p, [p.clips[0]])).toEqual([]);
  });

  it('unfreezes in one step: clips, channels, the track and its audio', async () => {
    const be = mock();
    const r = await be.consolidateTrack(0, false);
    if ('cancelled' in r) throw new Error('cancelled');
    let p = (await be.getState()).project as Project;
    // by either track
    expect(consolidatedTrack(p, 0)).toBe(1);
    expect(consolidatedTrack(p, 1)).toBe(1);
    expect(consolidatedTrack(p, 2)).toBeNull();
    expect(() => unfreezeOps(p, 2)).toThrow("track 'Vocal' was not consolidated: nothing to unfreeze");
    await be.unfreezeTrack(0);
    p = (await be.getState()).project as Project;
    expect(p.tracks.map(t => t.name)).toEqual(['Drums', 'Vocal']);
    expect(p.clips.find(c => c.id === 40)!.muted).toBe(false);
    expect(p.channels!.some(c => c.frozen)).toBe(false);
    expect(p.sources.some(s => s.id === r.sourceId)).toBe(false);
    expect(p.clips.find(c => c.id === 41)!.track).toBe(1);
    // undo brings the consolidated state back
    await be.undo();
    p = (await be.getState()).project as Project;
    expect(p.tracks.length).toBe(3);
    expect(p.channels!.filter(c => c.frozen).length).toBe(2);
  });

  it('an unmuted clip that plays a frozen channel wakes it in the same edit (engine ops::thaw_played)', async () => {
    const be = mock();
    await be.consolidateTrack(0, false);
    const p = (await be.getState()).project as Project;
    const c = p.clips.find(x => x.id === 40)!;
    const next = applyAll(p, [{ op: 'putClips', clips: [{ ...c, muted: false }] }]);
    expect(next.channels!.some(x => x.frozen)).toBe(false);
    expect('frozen' in next.channels![0]).toBe(false);
    // and never mutates what it was given
    const q = structuredClone(p), before = q.channels;
    q.clips = q.clips.map(x => (x.id === 40 ? { ...x, muted: false } : x));
    expect(thawPlayed(q)).toBe(true);
    expect(before!.every(x => x.frozen)).toBe(true);
  });
});

describe('a moved track keeps its consolidated link', () => {
  // track 0 was consolidated into the track at index 1; moving lanes keeps ids with slots
  const base = (): Project => {
    const p = structuredClone(main);
    p.tracks = p.tracks.slice(0, 4).map((t, k) => ({ ...t, consolidated: undefined, grouped: false, collapsed: false, name: `T${k}` }));
    p.tracks[1] = { ...p.tracks[1], consolidated: { track: p.tracks[0].id, clips: [], channels: [] } };
    p.clips = [];
    p.automations = [];
    return p;
  };
  const source = (p: Project) => p.tracks.findIndex(t => t.name === 'T0');
  const rec = (p: Project) => p.tracks.findIndex(t => t.name === 'T1');

  it('after Move down of the source, Unfreeze still finds it', async () => {
    const { reorderTrackOps } = await import('./trackGroups');
    const p = base();
    const after = applyAll(p, reorderTrackOps(p, [1, 2, 0, 3], [false, false, false, false]));
    expect(consolidatedTrack(after, source(after))).toBe(rec(after));
    // an unrelated track (T2 sits in the source's old slot id now) gets no Unfreeze
    expect(consolidatedTrack(after, after.tracks.findIndex(t => t.name === 'T2'))).toBeNull();
  });

  it('after a reorder, a swap with the first lane and an insert above', async () => {
    const { insertTrackOps } = await import('./clipOps');
    const { reorderTrackOps } = await import('./trackGroups');
    let p = base();
    p = applyAll(p, reorderTrackOps(p, [2, 3, 0, 1], [false, false, false, false]));
    expect(consolidatedTrack(p, source(p))).toBe(rec(p));
    const order = p.tracks.map((_, k) => (k === 0 ? source(p) : k === source(p) ? 0 : k));
    p = applyAll(p, reorderTrackOps(p, order, order.map(() => false)));
    expect(consolidatedTrack(p, source(p))).toBe(rec(p));
    p = applyAll(p, insertTrackOps(p, 0, 9999));
    expect(consolidatedTrack(p, source(p))).toBe(rec(p));
  });
});
