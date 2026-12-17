// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { demoProject } from '../lib/factory';
import type { Project } from '../api/types';
import { activeClips, buildSongIndex, drawStatic, FALL, fallNotes, horizonFeed, HZ_N, newLive, sampleNotes, SceneState, secOf, songClock, songIndexSig } from './backdropScenes';

// The live backdrop scenes read the arrangement through a sorted index so each frame is a binary
// search, not a scan of every clip: it must agree with the plain definition of "sounding now".
const sounding = (p: Project, beat: number) =>
  p.clips.filter(c => c.kind !== 'auto' && !c.muted && c.len > 0 && c.start <= beat && c.start + c.len > beat).length;

describe('backdrop song index', () => {
  const p = demoProject();
  const idx = buildSongIndex(p);

  it('keeps every playable clip, sorted by start, and skips automation and muted clips', () => {
    const playable = p.clips.filter(c => c.kind !== 'auto' && !c.muted && c.len > 0);
    expect(idx.n).toBe(playable.length);
    for (let i = 1; i < idx.n; i++) expect(idx.start[i]).toBeGreaterThanOrEqual(idx.start[i - 1]);
    expect(idx.len % 4).toBe(0);
    expect(idx.len).toBeGreaterThanOrEqual(Math.max(...playable.map(c => c.start + c.len)));
  });

  it('finds exactly the clips under the playhead', () => {
    const out = new Int32Array(256);
    for (const beat of [0, 0.5, 3.99, 4, 17.25, idx.len / 2, idx.len - 0.01, idx.len + 4]) {
      const k = activeClips(idx, beat, out);
      expect(k).toBe(sounding(p, beat));
      for (let j = 0; j < k; j++) {
        expect(idx.start[out[j]]).toBeLessThanOrEqual(beat);
        expect(idx.end[out[j]]).toBeGreaterThan(beat);
      }
    }
  });

  it('is rebuilt from the project, so a muted clip leaves it', () => {
    const q = demoProject();
    const target = q.clips.find(c => c.kind === 'pat')!;
    target.muted = true;
    expect(buildSongIndex(q).n).toBe(idx.n - 1);
  });
});

describe('backdrop note sampling', () => {
  const p = demoProject();
  const idx = buildSongIndex(p);
  const kind = new Map((p.channels ?? []).map(c => [c.id, c.kind]));
  const synth = p.patterns.find(x => x.notes.length && x.notes.every(n => kind.get(n.ch) !== 'sample'))!;
  const drums = p.patterns.find(x => x.notes.length && x.notes.every(n => kind.get(n.ch) === 'sample'))!;
  const scratch = new Int32Array(256);

  it('lights the notes of the looping pattern at the current step', () => {
    const n = synth.notes[0];
    const L = newLive();
    L.patStep = n.step;
    sampleNotes(L, idx, [], [], synth, scratch);
    expect(L.notes[n.p ?? 60]).toBeGreaterThan(0);
    expect(L.pc[(n.p ?? 60) % 12]).toBeGreaterThan(0);
    expect(L.noteCh[n.p ?? 60]).toBe(idx.chIndex.get(n.ch));
  });

  it('leaves one-shot drum hits out when only pitches are wanted (Key & notes, Note halo)', () => {
    const n = drums.notes[0];
    const L = newLive();
    L.patStep = n.step;
    sampleNotes(L, idx, [], [], drums, scratch);
    expect(L.notes.some(v => v > 0)).toBe(true);
    sampleNotes(L, idx, [], [], drums, scratch, true);
    expect(L.notes.every(v => v === 0)).toBe(true);
  });

  it('shows held and typed keys, and clears what stopped sounding', () => {
    const L = newLive();
    sampleNotes(L, idx, [60], [64], undefined, scratch);
    expect(L.notes[60]).toBe(1);
    expect(L.notes[64]).toBe(1);
    sampleNotes(L, idx, [], [], undefined, scratch);
    expect(L.notes[60]).toBe(0);
    expect(L.pc.every(v => v === 0)).toBe(true);
  });

  it('reads the pattern clips under the song playhead while playing', () => {
    const clip = p.clips.find(c => c.kind === 'pat' && !c.muted && c.ref === synth.id)!;
    const n = synth.notes[0];
    const L = newLive();
    L.playing = true;
    L.beat = clip.start + n.step / 4 - (clip.offset ?? 0) + 0.01;
    sampleNotes(L, idx, [], [], undefined, scratch, true);
    expect(L.notes[n.p ?? 60]).toBeGreaterThan(0);
  });
});

describe('backdrop scenes follow what playback hears', () => {
  const scratch = new Int32Array(256);
  const synthPat = (p: Project) => {
    const kind = new Map((p.channels ?? []).map(c => [c.id, c.kind]));
    return p.patterns.find(x => x.notes.length && x.notes.every(n => kind.get(n.ch) !== 'sample'))!;
  };

  it('leaves out muted tracks, tracks silenced by a Solo and muted inserts', () => {
    const p = demoProject();
    const all = buildSongIndex(p).n;
    const row = p.clips.find(c => c.kind === 'pat')!.track;
    const onRow = p.clips.filter(c => c.track === row && c.kind !== 'auto' && !c.muted && c.len > 0).length;
    const q = demoProject(); q.tracks[row].muted = true;
    expect(buildSongIndex(q).n).toBe(all - onRow);
    const r = demoProject(); r.tracks[row].solo = true;
    expect(buildSongIndex(r).n).toBe(onRow);
    const m = demoProject();
    const ins = m.inserts.findIndex(x => x.id === m.tracks[row].insert);
    if (ins > 0) { m.inserts[ins].muted = true; expect(buildSongIndex(m).n).toBeLessThanOrEqual(all - onRow); }
  });

  it('keeps a muted channel and one silenced by another channel\'s Solo dark', () => {
    const p = demoProject();
    const pat = synthPat(p), n = pat.notes[0];
    const ch = p.channels!.find(c => c.id === n.ch)!;
    ch.mute = true;
    const L = newLive(); L.patStep = n.step;
    sampleNotes(L, buildSongIndex(p), [], [], pat, scratch);
    expect(L.notes[n.p ?? 60]).toBe(0);
    ch.mute = false;
    p.channels!.find(c => c.id !== n.ch)!.solo = true;
    sampleNotes(L, buildSongIndex(p), [], [], pat, scratch);
    expect(L.notes[n.p ?? 60]).toBe(0);
  });

  it('repeats a looped channel across the pattern and drops its notes past the loop', () => {
    const p = demoProject();
    const pat = synthPat(p), n = pat.notes[0];
    const looped = { ...pat, len: 4, notes: [{ ...n, step: 0, len: 1 }, { ...n, p: (n.p ?? 60) + 2, step: 6, len: 1 }], channelLoops: { [String(n.ch)]: 4 } };
    const idx = buildSongIndex(p);
    const L = newLive();
    for (const step of [0, 4, 8, 12]) {
      L.patStep = step;
      sampleNotes(L, idx, [], [], looped, scratch);
      expect(L.notes[n.p ?? 60], `step ${step}`).toBeGreaterThan(0);
    }
    L.patStep = 6;
    sampleNotes(L, idx, [], [], looped, scratch);
    expect(L.notes[(n.p ?? 60) + 2]).toBe(0);
  });

  it('keeps two drums on one key as two hits, by channel', () => {
    const p = demoProject();
    const drums = p.channels!.filter(c => c.kind === 'sample');
    expect(drums.length).toBeGreaterThanOrEqual(2);
    const idx = buildSongIndex(p);
    const pat = { ...p.patterns[0], len: 4, notes: drums.slice(0, 2).map(c => ({ ch: c.id, step: 0, len: 1, p: 60, v: 0.9 })), channelLoops: undefined };
    const L = newLive(); L.patStep = 0;
    sampleNotes(L, idx, [], [], pat, scratch);
    for (const c of drums.slice(0, 2)) expect(L.hits[idx.chIndex.get(c.id)!]).toBeGreaterThan(0);
  });

  it('counts bars on the signature map and seconds on the tempo map', () => {
    const p = demoProject();
    p.bpm = 120;
    p.sigPoints = [{ beat: 0, num: 3, den: 4 }];
    p.tempoPoints = [{ beat: 6, bpm: 60 }];
    const idx = buildSongIndex(p);
    const L = newLive();
    songClock(idx, 7.5, L);
    expect(L.bar).toBe(2); // bars of 3 beats: 0–3, 3–6, 6–9
    expect(L.barFrac).toBeCloseTo(0.5);
    expect(L.barBeat).toBe(1);
    expect(L.sec).toBeCloseTo(3 + 1.5); // 6 beats at 120, then 1.5 at 60
    expect(secOf(idx, 6)).toBeCloseTo(3);
  });

  it('rebuilds when inserts are reordered or a channel is muted, not on a fader move', () => {
    const p = demoProject();
    const sig = songIndexSig(p);
    const q = demoProject(); q.inserts[0].vol = 0.3;
    expect(songIndexSig(q)).toBe(sig);
    const r = demoProject(); [r.inserts[1], r.inserts[2]] = [r.inserts[2], r.inserts[1]];
    expect(songIndexSig(r)).not.toBe(sig);
    const m = demoProject(); m.channels![0].mute = true;
    expect(songIndexSig(m)).not.toBe(sig);
  });
});

describe('Horizon', () => {
  it('samples the mix at a fixed rate, whatever the frame rate', () => {
    const a = new SceneState(), b = new SceneState(), L = newLive();
    L.master = 0.5; L.low = 0.3;
    for (let i = 0; i < 60; i++) horizonFeed(a, L, 1 / 60);
    for (let i = 0; i < 144; i++) horizonFeed(b, L, 1 / 144);
    expect(a.hzHead).toBe(b.hzHead);
  });

  it('settles to the still line once the silence has run through', () => {
    const s = new SceneState(), L = newLive();
    expect(s.busy()).toBe(false);
    L.playing = true; L.master = 0.6;
    horizonFeed(s, L, 0.1);
    expect(s.busy()).toBe(true);
    // a quiet passage while playing runs out of the shape
    L.master = 0;
    horizonFeed(s, L, (HZ_N - 1) / 30);
    expect(s.busy()).toBe(true);
    horizonFeed(s, L, 3 / 30);
    expect(s.busy()).toBe(false);
  });

  it('fades out within a second of Stop instead of draining the whole history', () => {
    const s = new SceneState(), L = newLive();
    L.playing = true; L.master = 0.6;
    horizonFeed(s, L, 2);
    L.playing = false; L.master = 0;
    horizonFeed(s, L, 0.3);
    expect(s.busy()).toBe(true);
    expect(s.hzFade).toBeGreaterThan(0);
    horizonFeed(s, L, 0.4);
    expect(s.busy()).toBe(false);
    expect(s.hzMaster.every(v => v === 0)).toBe(true);
  });
});

describe('Key & notes: the song falls onto the keys', () => {
  /** The demo with one clip of a two-note pattern: beats 8..16, reading the pattern from beat 2. */
  const setup = () => {
    const p = demoProject();
    const kind = new Map((p.channels ?? []).map(c => [c.id, c.kind]));
    const synth = p.channels!.find(c => c.kind !== 'sample')!;
    const drum = p.channels!.find(c => c.kind === 'sample')!;
    expect(kind.get(drum.id)).toBe('sample');
    const clip = p.clips.find(c => c.kind === 'pat')!;
    const pat = { ...p.patterns[0], id: 9999, len: 4, channelLoops: undefined, notes: [
      { ch: synth.id, step: 0, len: 4, p: 60, v: 0.8 }, { ch: synth.id, step: 8, len: 2, p: 64, v: 0.8 }, { ch: drum.id, step: 4, len: 1, p: 60, v: 0.9 },
    ] };
    p.patterns.push(pat);
    p.clips = [{ ...clip, ref: 9999, start: 8, len: 8, offset: 2, muted: false }];
    return { p, pat, synth, drum };
  };
  const got = (k: number) => Array.from({ length: k }, (_, i) => `${FALL.at[i]}-${FALL.end[i]}:${FALL.drum[i] ? 'd' : ''}${FALL.key[i]}`).sort();

  it('places every note at its real start and length, from the clip offset, cut at the clip end', () => {
    const { p } = setup();
    const idx = buildSongIndex(p);
    // the pass holding the clip start begins at beat 6: its note at 6 is before the clip
    expect(got(fallNotes(idx, 8, 4, undefined, -1))).toEqual(['10-11:60', '11-11.25:d0', '8-8.5:64']);
    // late in the clip: the last pass's note is cut where the clip ends; finished notes are gone
    expect(got(fallNotes(idx, 14, 4, undefined, -1))).toEqual(['14-15:60', '15-15.25:d0']);
    // a note that started earlier and still sounds keeps falling past the keys
    expect(got(fallNotes(idx, 10.5, 0.25, undefined, -1))).toEqual(['10-11:60']);
  });

  it('lets a looping pattern fall on its own, and leaves muted channels out', () => {
    const { p, pat, synth } = setup();
    const idx = buildSongIndex(p);
    // three beats into the pattern at song beat 100: its next pass starts at 101
    expect(got(fallNotes(idx, 100, 4, pat, 3))).toEqual(['101-102:60', '102-102.25:d0', '103-103.5:64']);
    p.channels!.find(c => c.id === synth.id)!.mute = true;
    expect(got(fallNotes(buildSongIndex(p), 100, 4, pat, 3))).toEqual(['102-102.25:d0']);
  });

  it('lays out the pitch range and a drum lane per playing drum channel', () => {
    const { p, drum } = setup();
    const idx = buildSongIndex(p);
    expect(idx.pLo).toBeLessThanOrEqual(60);
    expect(idx.pHi).toBeGreaterThanOrEqual(64);
    const lane = idx.drumLane[idx.chIndex.get(drum.id)!];
    expect(lane).toBeGreaterThanOrEqual(0);
    expect(idx.drums[lane]).toBe(idx.chIndex.get(drum.id));
    expect(idx.chName[idx.drums[lane]]).toBe(drum.name);
  });

  it('stops the keyboard at the top of MIDI when the song plays its highest notes', () => {
    const { p, pat, synth } = setup();
    pat.notes = [{ ch: synth.id, step: 0, len: 4, p: 127, v: 0.8 }, { ch: synth.id, step: 4, len: 4, p: 121, v: 0.8 }];
    const idx = buildSongIndex(p);
    const s = new SceneState();
    // a 2D context that draws nothing: only the layout is under test
    const noop: unknown = new Proxy(() => noop, { get: (_t, k) => (k === 'width' ? 0 : noop), apply: () => noop, set: () => true });
    const g = noop as CanvasRenderingContext2D;
    drawStatic('keys', g, 1600, 900, { p, idx, s, key: { root: 0, scale: 0, none: true }, o: {} } as never);
    expect(s.hi).toBe(127);
    expect(s.keyX[127]).toBeGreaterThan(0);
    expect(s.keyX[121]).toBeGreaterThan(0);
  });
});
