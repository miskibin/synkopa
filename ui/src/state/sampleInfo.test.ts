import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { SampleAnalysisBatch, SampleAnalyzed } from '../api/types';

// a backend whose analysis answers what the test says, and remembers what it was asked
let answers: Record<string, SampleAnalyzed> = {};
let asked: string[][] = [];
let emit: ((b: SampleAnalysisBatch) => void) | null = null;
vi.mock('../api/backend', () => ({
  be: () => ({
    on: async (_: string, f: (b: SampleAnalysisBatch) => void) => { emit = f; return () => {}; },
    libraryAnalyze: async (paths: string[]) => { asked.push(paths); return paths.filter(p => answers[p]).map(p => answers[p]); },
  }),
}));

const loop = (bpm: number) => ({ dur: 8, kind: 'loop' as const, tempo: { bpm, beats: 16, from: 'name' as const }, feat: [] });

describe('sample info cache', () => {
  beforeEach(async () => { (await import('./sampleInfo')).resetSampleInfo(); answers = {}; asked = []; });

  it('a file asked again gets the fresh answer (a replaced file is not stuck on its old tempo)', async () => {
    const S = await import('./sampleInfo');
    answers['a.wav'] = { path: 'a.wav', info: loop(120) };
    await S.requestInfo(['a.wav']);
    expect(S.sampleInfo('a.wav')?.tempo?.bpm).toBe(120);
    answers['a.wav'] = { path: 'a.wav', info: loop(90) };
    await S.requestInfo(['a.wav']);
    expect(S.sampleInfo('a.wav')?.tempo?.bpm).toBe(90);
    // an answer arriving later in a batch replaces it too
    emit!({ items: [{ path: 'a.wav', info: loop(100) }], pending: 0 });
    expect(S.sampleInfo('a.wav')?.tempo?.bpm).toBe(100);
  });

  it('keeps at most INFO_CAP answers, dropping the least recently answered', async () => {
    const S = await import('./sampleInfo');
    const n = S.INFO_CAP + 3;
    await S.requestInfo(['warm.wav']); // opens the event channel
    emit!({ items: Array.from({ length: n }, (_, i) => ({ path: `f${i}.wav`, info: loop(120) })), pending: 0 });
    expect(S.infoCount()).toBe(S.INFO_CAP);
    expect(S.sampleInfo('f0.wav')).toBeUndefined();
    expect(S.sampleInfo(`f${n - 1}.wav`)).toBeDefined();
  });

  it('never evicts the files of a loaded list (a filter on would hide them for good)', async () => {
    const S = await import('./sampleInfo');
    const listed = new Set(['f0.wav', 'f1.wav']);
    S.keepInfoFor(() => listed);
    await S.requestInfo(['warm.wav']);
    const n = S.INFO_CAP + 3;
    emit!({ items: Array.from({ length: n }, (_, i) => ({ path: `f${i}.wav`, info: loop(120) })), pending: 0 });
    // the oldest answers are the listed ones: they stay, the next oldest go instead
    expect(S.infoCount()).toBe(S.INFO_CAP);
    expect(S.sampleInfo('f0.wav')?.kind).toBe('loop');
    expect(S.sampleInfo('f1.wav')?.kind).toBe('loop');
    expect(S.sampleInfo('f2.wav')).toBeUndefined();
    expect(S.sampleInfo(`f${n - 1}.wav`)).toBeDefined();
  });
});
