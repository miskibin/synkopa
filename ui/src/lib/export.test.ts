import { describe, expect, it } from 'vitest';
import { mockCatalog, sketchProject } from '../api/mockData';
import { TOTAL_BEATS } from '../api/types';
import { defaultExportKind, exportBytes, exportRange, patternProject, exportOverall, videoOverall, exportRemaining, fmtMs, overviewRuns, QUALITY_STOPS, qualityIndex, qualityText, safeFileStem, songEnd, stemInserts, uniqueFileStems, wavePath } from './export';

const sketch = () => sketchProject(mockCatalog());
const names = (p = sketch()) => stemInserts(p).map(m => m.name);

describe('stem export: which inserts get a file', () => {
  it('lists the inserts with clips routed to them, not the master and not empty inserts', () => {
    expect(names()).toEqual(['Drums', 'Hats', 'Bass']);
  });
  it('leaves out a muted insert and a muted track, like the engine', () => {
    const p = sketch();
    p.inserts.find(m => m.name === 'Hats')!.muted = true;
    p.tracks.find(t => t.insert === p.inserts.find(m => m.name === 'Bass')!.id)!.muted = true;
    expect(names(p)).toEqual(['Drums']);
    p.tracks.forEach(t => { t.muted = true; });
    expect(names(p)).toEqual([]);
  });
  it('separates direct piano and recorded audio without listing the unused starter kit', () => {
    const p = sketch();
    p.channels!.slice(0, 4).forEach((c, i) => { c.insert = i + 1; p.inserts[i + 1].name = c.name; });
    p.channels![4].name = 'Piano';
    p.tracks[2].insert = p.tracks[5].insert = 0;
    p.clips = [p.clips[3], { ...p.clips[0], kind: 'audio', track: 5 }];
    expect(names(p)).toEqual(['Piano', 'Vocal']);
    expect(names(patternProject(p, 3))).toEqual(['Piano']);
    p.patterns[2].notes.forEach(n => { n.muted = true; });
    expect(names(p)).toEqual(['Vocal']);
    p.clips[1].insert = 7;
    p.inserts[7].sends = [{ to: 8, gain: 1 }];
    expect(names(p)).toEqual(['Insert 7', 'Insert 8']);
  });
  it('counts a channel sent to an insert even without a clip on its track', () => {
    const p = sketch();
    const vocal = p.inserts.find(m => m.name === 'Vocal')!;
    expect(names(p)).not.toContain('Vocal');
    p.channels![0].insert = vocal.id;
    expect(names(p)).toContain('Vocal');
    p.channels![0].mute = true;
    expect(names(p)).not.toContain('Vocal');
  });
});

// the same cases as the Rust tests of `safe_file_stem` / `unique_file_stems` (app/src/actions.rs)
describe('stem export: file names', () => {
  it('makes names safe on every file system', () => {
    expect(safeFileStem('Kick / Snare: 2')).toBe('Kick _ Snare_ 2');
    expect(safeFileStem('  Lead...  ')).toBe('Lead');
    expect(safeFileStem('')).toBe('Insert');
    expect(safeFileStem('???')).toBe('___');
    expect(safeFileStem('con')).toBe('_con');
    expect(safeFileStem('NUL.txt')).toBe('_NUL.txt');
    expect(safeFileStem('COM1')).toBe('_COM1');
    expect(safeFileStem('COM0')).toBe('COM0');
    expect(safeFileStem('Wokal główny')).toBe('Wokal główny');
    expect(safeFileStem('x'.repeat(300))).toHaveLength(100);
  });
  it('makes them unique without regard to case', () => {
    expect(uniqueFileStems(['Bass', 'bass', 'BASS', 'Bass (2)'])).toEqual(['Bass', 'bass (2)', 'BASS (3)', 'Bass (2) (2)']);
    expect(uniqueFileStems(['Master', 'Master'])).toEqual(['Master', 'Master (2)']);
  });
});

describe('export summary and progress', () => {
  it('estimates the file size from length, rate and encoding', () => {
    // 60 s of 44.1 kHz stereo 16-bit: the CD rate, 10.6 MB, plus the 44-byte header
    expect(exportBytes(60, 44100, { format: 'wav', bits: 16 })).toBe(44 + 60 * 44100 * 4);
    expect(exportBytes(60, 48000, { format: 'wav', bits: 24 })).toBe(44 + 60 * 48000 * 6);
    expect(exportBytes(60, 48000, { format: 'wav', bits: 32 })).toBe(44 + 60 * 48000 * 8);
    expect(exportBytes(60, 48000, { format: 'mp3', kbps: 320 })).toBe(2_400_000);
    expect(exportBytes(-1, 48000, { format: 'mp3', kbps: 128 })).toBe(0);
  });
  it('combines finished files and the current stage into one bar that only moves forward', () => {
    const steps = [
      { done: 0, total: 2, stage: 'prepare', frac: 0 }, { done: 0, total: 2, stage: 'render', frac: 0.5 },
      { done: 0, total: 2, stage: 'render', frac: 1 }, { done: 0, total: 2, stage: 'write', frac: 1 },
      { done: 1, total: 2, stage: 'prepare', frac: 0 }, { done: 1, total: 2, stage: 'render', frac: 0.5 },
      { done: 1, total: 2, stage: 'write', frac: 1 }, { done: 2, total: 2, stage: 'done', frac: 1 },
    ];
    const v = steps.map(p => exportOverall(p));
    expect(v[0]).toBe(0);
    expect(v.at(-1)).toBe(1);
    expect(v.every((x, i) => i === 0 || x >= v[i - 1])).toBe(true);
    expect(v[5]).toBeCloseTo(0.75, 5);
  });
  it('keeps the bar at the start of the file while plugin instruments load', () => {
    const load = exportOverall({ done: 1, total: 2, stage: 'load', frac: 0.5 });
    expect(load).toBe(exportOverall({ done: 1, total: 2, stage: 'prepare', frac: 0.5 }));
    expect(load).toBeLessThan(exportOverall({ done: 1, total: 2, stage: 'render', frac: 0 }) + 1e-9);
    expect(videoOverall({ stage: 'load', frac: 1 })).toBe(videoOverall({ stage: 'prepare', frac: 1 }));
  });
  it('moves the video bar through the encode instead of parking at the end of the mixdown', () => {
    const v = [
      { stage: 'download', frac: 0.5 }, { stage: 'prepare', frac: 0 }, { stage: 'render', frac: 1 },
      { stage: 'write', frac: 0 }, { stage: 'write', frac: 0.5 }, { stage: 'write', frac: 1 }, { stage: 'done', frac: 1 },
    ].map(videoOverall);
    expect(v.every((x, i) => i === 0 || x >= v[i - 1])).toBe(true);
    expect(v[4]).toBeCloseTo(0.6, 5);
    expect(v.at(-1)).toBe(1);
  });
  it('guesses the time left only once there is something to go on', () => {
    expect(exportRemaining(300, 0.5)).toBeNull();
    expect(exportRemaining(4000, 0.01)).toBeNull();
    expect(exportRemaining(4000, 0.25)).toBe(12000);
    expect(exportRemaining(4000, 1)).toBe(0);
    expect(fmtMs(12000)).toBe('0:12');
    expect(fmtMs(61_200)).toBe('1:02');
  });
  it('draws only the slices that have sound', () => {
    expect(wavePath([], 240, 48)).toBe('');
    expect(wavePath([0, 255, 0], 3, 10).match(/M/g)).toHaveLength(1);
    expect(wavePath([0, 255, 0], 3, 10)).toContain('M1.00 0.00');
  });
});

describe('export quality slider', () => {
  it('runs from the smallest file to the most headroom', () => {
    const sizes = QUALITY_STOPS.map(e => exportBytes(60, 48000, e));
    expect(sizes[0]).toBeLessThan(sizes[1]); expect(sizes[1]).toBeLessThan(sizes[2]);
    expect(sizes[2]).toBeLessThan(sizes[3]);
    expect(sizes[5]).toBeLessThan(sizes[6]); expect(sizes[6]).toBeLessThan(sizes[7]);
    expect(QUALITY_STOPS.map(qualityText)).toEqual([
      'MP3 128 kbps', 'MP3 192 kbps', 'MP3 320 kbps', 'FLAC 16-bit', 'FLAC 24-bit', 'WAV 16-bit', 'WAV 24-bit', 'WAV 32-bit float',
    ]);
  });
  it('finds the stop of a saved encoding; an old 256 kbps lands on a neighbouring bitrate', () => {
    QUALITY_STOPS.forEach((e, i) => expect(qualityIndex(e)).toBe(i));
    expect(QUALITY_STOPS[qualityIndex({ format: 'mp3', kbps: 256 })]).toMatchObject({ format: 'mp3' });
    expect(qualityIndex({ format: 'mp3', kbps: 300 })).toBe(2);
    expect(qualityIndex(null)).toBe(6);
  });
});

describe('export overview', () => {
  it('merges overlapping spans per row, keeps back-to-back clips apart, and squeezes many lanes into few rows', () => {
    const runs = overviewRuns([
      { lane: 0, from: 0, to: 16 }, { lane: 0, from: 4, to: 12 }, // inside the first: one block
      { lane: 0, from: 16, to: 32 }, // starts where the first ends: its own block
      { lane: 9, from: 48, to: 64 },
    ], 10, 64, 5, 8);
    expect(runs).toEqual([{ row: 0, a: 0, b: 2 }, { row: 0, a: 2, b: 4 }, { row: 4, a: 6, b: 8 }]);
  });
  it('keeps a span shorter than a column visible and clips spans outside the range', () => {
    expect(overviewRuns([{ lane: 0, from: 10, to: 10.01 }], 1, 64, 4, 8)).toEqual([{ row: 0, a: 1, b: 2 }]);
    expect(overviewRuns([{ lane: 0, from: 70, to: 80 }, { lane: 0, from: -8, to: 0 }], 1, 64, 4, 8)).toEqual([]);
    expect(overviewRuns([{ lane: 0, from: 60, to: 90 }], 1, 64, 4, 8)).toEqual([{ row: 0, a: 7, b: 8 }]);
  });
  it('stays bounded by rows × columns with thousands of clips', () => {
    const spans = Array.from({ length: 20000 }, (_, i) => ({ lane: i % 300, from: (i * 7) % 4000, to: ((i * 7) % 4000) + 3 }));
    const runs = overviewRuns(spans, 300, 4000, 6, 120);
    expect(runs.length).toBeLessThanOrEqual(6 * 120);
    expect(runs.every(r => r.row < 6 && r.a < r.b && r.b <= 120)).toBe(true);
  });
  it('draws nothing for an empty range', () => {
    expect(overviewRuns([{ lane: 0, from: 0, to: 4 }], 1, 0, 4, 8)).toEqual([]);
  });
});

describe('pattern export project', () => {
  it('copies without structuredClone (the store hands over a proxy) and leaves the song alone', () => {
    const song = sketch();
    const pat = song.patterns[0];
    // a function makes structuredClone throw, like a store proxy does
    const p = { ...song, onlyInTheStore: () => 0 } as typeof song;
    const q = patternProject(p, pat.id);
    expect(q.clips).toHaveLength(1);
    expect(q.clips[0]).toMatchObject({ kind: 'pat', ref: pat.id, start: 0 });
    expect(q.loop).toBeNull();
    expect(p.clips).toBe(song.clips);
    expect(song.tracks[0].insert).toBe(sketch().tracks[0].insert);
  });
});

// the engine's pins in crates/engine/tests/song_cap.rs, mirrored: the song ends on the bar the
// last clip ends in, never at the 16384-beat cap, so a song bounce trims to the content
describe('song end at the raised cap', () => {
  it('trims a single far clip to its bar, not to the cap', () => {
    const p = sketch();
    p.clips = [{ ...p.clips[0], start: TOTAL_BEATS - 8, len: 2 }];
    expect(songEnd(p)).toBe(TOTAL_BEATS - 4);
    expect(exportRange(p, false).to).toBe(TOTAL_BEATS - 4);
  });
  it('a clip ending exactly on the cap keeps the song at the cap', () => {
    const p = sketch();
    p.clips = [{ ...p.clips[0], start: TOTAL_BEATS - 4, len: 4 }];
    expect(songEnd(p)).toBe(TOTAL_BEATS);
  });
});

describe('what an export dialog renders when it opens', () => {
  it('is the song whenever the Playlist has clips, PAT mode or not', () => {
    expect(defaultExportKind(sketch(), true)).toBe('song');
    expect(defaultExportKind(sketch(), false)).toBe('song');
  });
  it('is the current pattern only while the Playlist is empty', () => {
    const empty = { ...sketch(), clips: [] };
    expect(defaultExportKind(empty, true)).toBe('pattern');
    expect(defaultExportKind(empty, false)).toBe('song');
  });
});

it('reserves the end of the bar for packaging only when exporting a ZIP', () => {
  const p = { stage: 'zip', done: 2, total: 2, frac: 0.5 };
  expect(exportOverall(p, true)).toBeCloseTo(0.975);
  expect(exportOverall({ ...p, stage: 'done' }, true)).toBe(1);
  expect(exportOverall({ ...p, stage: 'write' })).toBe(1);
});
