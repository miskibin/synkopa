import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Channel, ChordAnalysis, HarmonyPlan, Pattern, Project, Source } from '../api/types';
import { clearSuggestCache, detectSuggestionContext, generateSuggestions, type SuggestBackend } from './rollSuggest';

function makeProject(overrides: Partial<Project> = {}): Project {
  return {
    version: 2,
    bpm: 120,
    nextId: 100,
    loop: null,
    key: 9, // A
    scale: 2, // Natural minor (SCALES id 2)
    tracks: [
      { id: 1, name: 'Track 1', color: '#4f8ef7', muted: false, solo: false, arm: false, vol: 1, h: 56, insert: 0 },
    ],
    inserts: [
      { id: 0, name: 'Master', color: '#d5dae2', vol: 1, pan: 0, muted: false, solo: false, fx: [] },
    ],
    channels: [],
    patterns: [],
    sources: [],
    clips: [],
    ...overrides,
  };
}

function makeChan(id: number, name: string, kind: Channel['kind'] = 'synth', extra: Record<string, unknown> = {}): Channel {
  return {
    id,
    name,
    color: '#4f8ef7',
    kind,
    vol: 0.8,
    pan: 0,
    mute: false,
    solo: false,
    insert: null,
    root: 60,
    ...extra,
  } as Channel;
}

function makePat(id: number, notes: Pattern['notes'] = [], len = 8): Pattern {
  return { id, name: 'Pattern 1', color: '#4f8ef7', len, minLen: len, swing: 0, notes };
}

function makeSource(id: number, name: string, path = '/tmp/a.wav'): Source {
  return { id, name, color: '#47b8a8', path, dur: 4, sr: 44100, ch: 2, peakDb: -2 };
}

function stubApi(overrides: Partial<SuggestBackend> = {}): SuggestBackend {
  return {
    chordsAnalyze: vi.fn<SuggestBackend['chordsAnalyze']>().mockRejectedValue(new Error('not configured')),
    harmonizePlan: vi.fn<SuggestBackend['harmonizePlan']>().mockRejectedValue(new Error('not configured')),
    harmonizeSong: vi.fn<SuggestBackend['harmonizeSong']>().mockRejectedValue(new Error('not configured')),
    ...overrides,
  };
}

beforeEach(() => clearSuggestCache());

describe('detectSuggestionContext', () => {
  it('returns null when the active channel already has notes', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const bass = makeChan(2, '808 Bass', 'sample');
    const pat = makePat(10, [
      { ch: 1, step: 0, len: 1 },
      { ch: 2, step: 0, len: 4, p: 45 },
    ]);
    const proj = makeProject({ channels: [kick, bass], patterns: [pat] });
    expect(detectSuggestionContext(proj, pat, bass)).toBeNull();
  });

  it('returns null for non-applicable roles (drums, fx, vocal, lead)', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const snare = makeChan(2, 'Snare', 'sample');
    const fx = makeChan(3, 'Riser FX', 'sample');
    const lead = makeChan(4, 'Synth Lead', 'synth');
    const pat = makePat(10, [{ ch: 1, step: 0, len: 1 }]);
    const proj = makeProject({ channels: [kick, snare, fx, lead], patterns: [pat] });
    expect(detectSuggestionContext(proj, pat, snare)).toBeNull();
    expect(detectSuggestionContext(proj, pat, fx)).toBeNull();
    expect(detectSuggestionContext(proj, pat, lead)).toBeNull();
  });

  it('returns null on an empty project with no musical context', () => {
    const bass = makeChan(1, 'Bass', 'synth');
    const piano = makeChan(2, 'Piano', 'keys');
    const pat = makePat(10, []);
    const proj = makeProject({ channels: [bass, piano], patterns: [pat] });
    expect(detectSuggestionContext(proj, pat, bass)).toBeNull();
    expect(detectSuggestionContext(proj, pat, piano)).toBeNull();
  });

  it('detects bass with kick + MIDI chords in the same pattern', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const piano = makeChan(2, 'Grand Piano', 'keys');
    const bass = makeChan(3, '808 Bass', 'sample');
    // Bar 1: Am (A=57, C=60, E=64), Bar 2: F (F=53, A=57, C=60)
    const pat = makePat(10, [
      { ch: 1, step: 0, len: 1 },
      { ch: 1, step: 6, len: 1 },
      { ch: 1, step: 16, len: 1 },
      { ch: 2, step: 0, len: 16, p: 57 },
      { ch: 2, step: 0, len: 16, p: 60 },
      { ch: 2, step: 0, len: 16, p: 64 },
      { ch: 2, step: 16, len: 16, p: 53 },
      { ch: 2, step: 16, len: 16, p: 57 },
      { ch: 2, step: 16, len: 16, p: 60 },
    ], 8);
    const proj = makeProject({ channels: [kick, piano, bass], patterns: [pat] });
    const ctx = detectSuggestionContext(proj, pat, bass);
    expect(ctx).not.toBeNull();
    expect(ctx!.role).toBe('bass');
    expect(ctx!.hintKind).toBe('kickChords');
    expect(ctx!.kickSteps).toEqual([0, 6, 16]);
    expect(ctx!.midiChords.map(c => c.root)).toEqual([9, 5]);
  });

  it('finds kick steps from an overlapping Playlist pattern clip', () => {
    const kick = makeChan(1, 'Stopa', 'sample');
    const bass = makeChan(2, 'Sub Bass', 'synth');
    const drumPat = makePat(10, [{ ch: 1, step: 0, len: 1 }, { ch: 1, step: 8, len: 1 }], 4);
    const bassPat = makePat(11, [], 4);
    const proj = makeProject({
      channels: [kick, bass],
      patterns: [drumPat, bassPat],
      clips: [
        { id: 20, track: 0, start: 0, len: 4, offset: 0, kind: 'pat', ref: 10, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
        { id: 21, track: 0, start: 0, len: 4, offset: 0, kind: 'pat', ref: 11, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
      ],
    });
    const ctx = detectSuggestionContext(proj, bassPat, bass);
    expect(ctx).not.toBeNull();
    expect(ctx!.kickSteps).toEqual([0, 8]);
    expect(ctx!.hintKind).toBe('kickKey');
  });

  it('detects chords from a tonal audio clip and ignores drum audio clips', () => {
    const piano = makeChan(1, 'Piano', 'keys');
    const pat = makePat(10, [], 8);
    const drumSrc = makeSource(30, 'Drum Loop 120');
    const soulSrc = makeSource(31, 'Soul Keys Loop');
    const proj = makeProject({
      channels: [piano],
      patterns: [pat],
      sources: [drumSrc, soulSrc],
      clips: [
        { id: 40, track: 0, start: 0, len: 8, offset: 0, kind: 'audio', ref: 30, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
        { id: 41, track: 0, start: 0, len: 8, offset: 0, kind: 'audio', ref: 31, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
      ],
    });
    const ctx = detectSuggestionContext(proj, pat, piano);
    expect(ctx).not.toBeNull();
    expect(ctx!.role).toBe('chords');
    expect(ctx!.hintKind).toBe('audio');
    expect(ctx!.audioClip?.id).toBe(41);
    expect(ctx!.hintName).toBe('Soul Keys Loop');
  });
});

describe('generateSuggestions', () => {
  it('generates non-overlapping kick-synced bass notes following chord roots', async () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const piano = makeChan(2, 'Piano', 'keys');
    const bass = makeChan(3, '808 Bass', 'sample');
    const pat = makePat(10, [
      { ch: 1, step: 0, len: 1 },
      { ch: 1, step: 6, len: 1 },
      { ch: 1, step: 16, len: 1 },
      { ch: 1, step: 24, len: 1 },
      { ch: 2, step: 0, len: 16, p: 57 },
      { ch: 2, step: 0, len: 16, p: 60 },
      { ch: 2, step: 0, len: 16, p: 64 },
      { ch: 2, step: 16, len: 16, p: 53 },
      { ch: 2, step: 16, len: 16, p: 57 },
      { ch: 2, step: 16, len: 16, p: 60 },
    ], 8);
    const proj = makeProject({ channels: [kick, piano, bass], patterns: [pat] });
    const ctx = detectSuggestionContext(proj, pat, bass)!;
    const plan = await generateSuggestions(ctx, bass, stubApi());

    expect(plan).not.toBeNull();
    expect(plan!.role).toBe('bass');
    expect(plan!.variations.length).toBe(3);

    const sync = plan!.variations[0].notes;
    expect(sync.map(n => n.step)).toEqual([0, 6, 16, 24]);
    // Roots: A (45) in bar 1, F (41) in bar 2
    expect(sync.map(n => n.p)).toEqual([45, 45, 41, 41]);
    // Non-overlapping lengths
    for (let i = 0; i + 1 < sync.length; i++) {
      expect(sync[i].step + sync[i].len).toBeLessThanOrEqual(sync[i + 1].step);
    }
  });

  it('generates voiced chords from an audio clip and caches analysis results', async () => {
    const piano = makeChan(1, 'Piano', 'keys');
    const pat = makePat(10, [], 8);
    const soulSrc = makeSource(31, 'Soul Loop');
    const proj = makeProject({
      channels: [piano],
      patterns: [pat],
      sources: [soulSrc],
      clips: [
        { id: 41, track: 0, start: 0, len: 8, offset: 0, kind: 'audio', ref: 31, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
      ],
    });
    const analysis: ChordAnalysis = {
      clipId: 41,
      start: 0,
      end: 8,
      detail: 'full',
      transpose: 0,
      flats: false,
      model: 'chordmini',
      loops: [],
      segments: [
        { start: 0, end: 4, root: 9, quality: 'min', name: 'Am', confidence: 0.9 },
        { start: 4, end: 8, root: 5, quality: 'maj', name: 'F', confidence: 0.88 },
      ],
    };
    const chordsAnalyze = vi.fn<SuggestBackend['chordsAnalyze']>().mockResolvedValue(analysis);
    const api = stubApi({ chordsAnalyze });

    const ctx = detectSuggestionContext(proj, pat, piano)!;
    const plan1 = await generateSuggestions(ctx, piano, api);
    const plan2 = await generateSuggestions(ctx, piano, api);

    expect(chordsAnalyze).toHaveBeenCalledTimes(1);
    expect(plan1).not.toBeNull();
    expect(plan2).not.toBeNull();
    expect(plan1!.chordsSummary).toBe('Am – F');
    expect(plan1!.variations.length).toBeGreaterThanOrEqual(2);
    expect(plan1!.variations[0].notes.length).toBeGreaterThanOrEqual(6);
    expect(plan1!.variations[0].notes.every(n => n.ch === piano.id && n.step >= 0 && n.len >= 1)).toBe(true);
  });

  it('generates chords via Harmonize when a melody channel is present', async () => {
    const lead = makeChan(1, 'Lead', 'synth');
    const piano = makeChan(2, 'Piano', 'keys');
    const pat = makePat(10, [
      { ch: 1, step: 0, len: 4, p: 69 },
      { ch: 1, step: 4, len: 4, p: 72 },
      { ch: 1, step: 8, len: 4, p: 71 },
      { ch: 1, step: 12, len: 4, p: 69 },
    ], 4);
    const proj = makeProject({ channels: [lead, piano], patterns: [pat] });
    const harmPlan: HarmonyPlan = {
      root: 9,
      minor: true,
      inferred: false,
      alternatives: [
        {
          roman: 'i – VII',
          chords: [{ start: 0, len: 4, name: 'Am', roman: 'i', root: 9, suffix: 'm' }],
          notes: [
            { key: 45, step: 0, len: 16, v: 0.7 },
            { key: 60, step: 0, len: 16, v: 0.7 },
            { key: 64, step: 0, len: 16, v: 0.7 },
          ],
        },
        {
          roman: 'i – VI',
          chords: [{ start: 0, len: 4, name: 'F', roman: 'VI', root: 5, suffix: '' }],
          notes: [
            { key: 41, step: 0, len: 16, v: 0.7 },
            { key: 57, step: 0, len: 16, v: 0.7 },
            { key: 60, step: 0, len: 16, v: 0.7 },
          ],
        },
      ],
    };
    const harmonizePlan = vi.fn<SuggestBackend['harmonizePlan']>().mockResolvedValue(harmPlan);
    const ctx = detectSuggestionContext(proj, pat, piano)!;
    expect(ctx.hintKind).toBe('harmonize');

    const plan = await generateSuggestions(ctx, piano, stubApi({ harmonizePlan }));
    expect(harmonizePlan).toHaveBeenCalledTimes(1);
    expect(plan).not.toBeNull();
    expect(plan!.variations.map(v => v.detail)).toEqual(['i – VII', 'i – VI']);
    expect(plan!.variations[0].notes.map(n => n.p)).toEqual([45, 60, 64]);
  });

  it('falls back cleanly when audio chord analysis fails', async () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const bass = makeChan(2, 'Bass', 'synth');
    const pat = makePat(10, [{ ch: 1, step: 0, len: 1 }, { ch: 1, step: 8, len: 1 }], 4);
    const src = makeSource(31, 'Unknown Loop');
    const proj = makeProject({
      channels: [kick, bass],
      patterns: [pat],
      sources: [src],
      clips: [
        { id: 41, track: 0, start: 0, len: 4, offset: 0, kind: 'audio', ref: 31, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
      ],
    });
    const ctx = detectSuggestionContext(proj, pat, bass)!;
    const plan = await generateSuggestions(ctx, bass, stubApi());
    expect(plan).not.toBeNull();
    expect(plan!.hintKind).toBe('kickKey');
    expect(plan!.variations[0].notes.map(n => n.step)).toEqual([0, 8]);
  });

  it('uses canonical scale IDs (1 = major, 2 = natural minor, 3 = major pent, 5 = harmonic minor)', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const bass = makeChan(2, 'Bass', 'synth');
    const pat = makePat(10, [{ ch: 1, step: 0, len: 1 }], 4);

    const cMaj = detectSuggestionContext(makeProject({ key: 0, scale: 1, channels: [kick, bass], patterns: [pat] }), pat, bass)!;
    expect(cMaj.key).toEqual({ root: 0, minor: false });
    expect(cMaj.hintName).toBe('C');

    const cMajPent = detectSuggestionContext(makeProject({ key: 0, scale: 3, channels: [kick, bass], patterns: [pat] }), pat, bass)!;
    expect(cMajPent.key).toEqual({ root: 0, minor: false });
    expect(cMajPent.hintName).toBe('C');

    const aHarmMin = detectSuggestionContext(makeProject({ key: 9, scale: 5, channels: [kick, bass], patterns: [pat] }), pat, bass)!;
    expect(aHarmMin.key).toEqual({ root: 9, minor: true });
    expect(aHarmMin.hintName).toBe('Am');
  });

  it('spells the key the way it is written (B♭ minor reads Bbm) and names C when no key is set', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const bass = makeChan(2, 'Bass', 'synth');
    const pat = makePat(10, [{ ch: 1, step: 0, len: 1 }], 4);
    const bbMin = detectSuggestionContext(makeProject({ key: 10, scale: 2, channels: [kick, bass], patterns: [pat] }), pat, bass)!;
    expect(bbMin.hintName).toBe('Bbm');
    const none = detectSuggestionContext(makeProject({ key: undefined, channels: [kick, bass], patterns: [pat] }), pat, bass)!;
    expect(none.key ?? null).toBeNull();
    expect(none.hintName).toBe('C');
  });

  it('maps slipped target pattern clips through clip.offset so suggestions align with playback', () => {
    const kick = makeChan(1, 'Kick', 'sample');
    const bass = makeChan(2, 'Bass', 'synth');
    const drumPat = makePat(10, [{ ch: 1, step: 0, len: 1 }, { ch: 1, step: 8, len: 1 }], 4);
    const bassPat = makePat(11, [], 4);
    const proj = makeProject({
      channels: [kick, bass],
      patterns: [drumPat, bassPat],
      clips: [
        { id: 20, track: 0, start: 0, len: 4, offset: 0, kind: 'pat', ref: 10, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
        // Target bass clip starts at song beat 0 with offset = 1 beat (pattern step 4 plays at song beat 0).
        { id: 21, track: 0, start: 0, len: 3, offset: 1, kind: 'pat', ref: 11, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false },
      ],
    });
    const ctx = detectSuggestionContext(proj, bassPat, bass)!;
    expect(ctx.originBeat).toBe(-1);
    // Song beats 0 and 2 correspond to pattern steps 4 and 12 (not 0 and 8).
    expect(ctx.kickSteps).toEqual([4, 12]);
  });

  it('invalidates cached audio chord analysis when BPM, warp, resample, or source path changes', async () => {
    const piano = makeChan(1, 'Piano', 'keys');
    const pat = makePat(10, [], 8);
    const makeAudioProj = (bpm: number, clipExtra: Record<string, unknown> = {}, srcPath = '/tmp/soul.wav') => makeProject({
      bpm,
      channels: [piano],
      patterns: [pat],
      sources: [makeSource(31, 'Soul Loop', srcPath)],
      clips: [
        { id: 41, track: 0, start: 0, len: 8, offset: 0, kind: 'audio', ref: 31, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false, ...clipExtra },
      ],
    });
    const analysis: ChordAnalysis = {
      clipId: 41, start: 0, end: 8, detail: 'full', transpose: 0, flats: false, model: 'chordmini', loops: [],
      segments: [{ start: 0, end: 8, root: 9, quality: 'min', name: 'Am', confidence: 0.9 }],
    };
    const chordsAnalyze = vi.fn<SuggestBackend['chordsAnalyze']>().mockResolvedValue(analysis);
    const api = stubApi({ chordsAnalyze });

    await generateSuggestions(detectSuggestionContext(makeAudioProj(120), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(1);

    // Same inputs hit cache.
    await generateSuggestions(detectSuggestionContext(makeAudioProj(120), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(1);

    // BPM change invalidates cache.
    await generateSuggestions(detectSuggestionContext(makeAudioProj(140), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(2);

    // Resample toggle invalidates cache.
    await generateSuggestions(detectSuggestionContext(makeAudioProj(140, { resample: true }), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(3);

    // Warp marker change invalidates cache.
    await generateSuggestions(detectSuggestionContext(makeAudioProj(140, { resample: true, warp: [{ at: 1, to: 1.5 }] }), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(4);

    // Different source path (e.g. another project with same clip id) invalidates cache.
    await generateSuggestions(detectSuggestionContext(makeAudioProj(140, { resample: true, warp: [{ at: 1, to: 1.5 }] }, '/tmp/other.wav'), pat, piano)!, piano, api);
    expect(chordsAnalyze).toHaveBeenCalledTimes(5);
  });
});
