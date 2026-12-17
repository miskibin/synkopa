// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { demoProject } from '../lib/factory';
import type { Project } from '../api/types';
import { activeClips, buildSongIndex, newLive, sampleNotes } from './backdropScenes';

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
