import { beforeAll, describe, expect, it, vi } from 'vitest';
import { MockBackend } from './mock';
import type { Id } from './types';

beforeAll(() => { vi.stubGlobal('window', {}); });

/** A lyric pattern ("sun shine") with a Playlist clip, on the mock. */
async function lyricProject(be: MockBackend): Promise<{ clip: Id; pattern: Id; channel: Id }> {
  await be.projectNew();
  const p = (await be.getState()).project;
  const channel = p.channels![0].id;
  const pattern = 501;
  await be.applyOps([
    { op: 'putPattern', pattern: { id: pattern, name: 'Verse', color: '#c0c0c0', len: 8.0, minLen: 4.0, swing: 0, channelLoops: {}, notes: [
      { ch: channel, step: 0, len: 2, p: 67, v: 1, lyric: 'sun' },
      { ch: channel, step: 2, len: 3, p: 60, v: 1, lyric: 'shine' },
    ] } },
    { op: 'putClips', clips: [{ id: 900, track: 0, start: 4, len: 8, offset: 0, kind: 'pat', ref: pattern, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false }] },
  ]);
  // the engine (and the mock, for parity) refuses to sing without a bank:
  // the demo state starts with none installed
  await be.voiceBankInstall('Demo voice');
  return { clip: 900, pattern, channel };
}

describe('the mock answers renderVoice as the engine does', () => {
  it('bakes the lyrics to an audio clip on the grid and leaves the pattern singing', async () => {
    const be = new MockBackend();
    const { clip, pattern } = await lyricProject(be);
    const rev = (await be.getState()).revision;
    const r = await be.renderVoice({ clipId: clip });
    expect(r.clipId).toBe(clip);
    expect(r.revision).toBe(rev + 1);
    expect(r.warnings).toEqual([]);

    const p = (await be.getState()).project;
    const c = p.clips.find(x => x.id === clip)!;
    expect(c.kind).toBe('audio');
    expect(c.ref).toBe(r.sourceId);
    // the two notes sing 0.25 + 0.375 s; with the head/tail lead the clip is
    // ~0.95 s ≈ 1.9 beats at 128 BPM, starting before the first note
    expect(c.start).toBeLessThan(4);
    expect(c.start).toBeGreaterThan(3.5);
    expect(c.len).toBeGreaterThan(1.2);
    expect(c.len).toBeLessThan(2.6);
    expect(c.offset).toBe(0);
    // the pattern (notes + lyrics) is untouched
    const pt = p.patterns.find(x => x.id === pattern)!;
    expect(pt.notes.map(n => n.lyric)).toEqual(['sun', 'shine']);
    // the baked source is filed
    expect(p.sources.find(s => s.id === r.sourceId)?.name).toBe('Verse (voice)');
  });

  it('refuses a baked clip, a lyricless one, and reports the sung-line warnings', async () => {
    const be = new MockBackend();
    const { clip, channel } = await lyricProject(be);
    await be.renderVoice({ clipId: clip });
    await expect(be.renderVoice({ clipId: clip })).rejects.toThrow('only pattern clips');

    // a chord sings its top note and says so; a lyricless clip refuses
    await be.applyOps([
      { op: 'putPattern', pattern: { id: 502, name: 'Chords', color: '#c0c0c0', len: 4.0, minLen: 4.0, swing: 0, channelLoops: {}, notes: [
        { ch: channel, step: 0, len: 2, p: 60, v: 1, lyric: 'are' },
        { ch: channel, step: 0, len: 2, p: 67, v: 1, lyric: 'are' },
      ] } },
      { op: 'putClips', clips: [{ id: 901, track: 0, start: 12, len: 4, offset: 0, kind: 'pat', ref: 502, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false }] },
    ]);
    const r = await be.renderVoice({ clipId: 901 });
    expect(r.warnings).toHaveLength(1);
    expect(r.warnings[0]).toContain('chord');

    await be.applyOps([
      { op: 'putPattern', pattern: { id: 503, name: 'Wordless', color: '#c0c0c0', len: 4.0, minLen: 4.0, swing: 0, channelLoops: {}, notes: [
        { ch: channel, step: 0, len: 2, p: 60, v: 1 },
      ] } },
      { op: 'putClips', clips: [{ id: 902, track: 0, start: 16, len: 4, offset: 0, kind: 'pat', ref: 503, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false }] },
    ]);
    await expect(be.renderVoice({ clipId: 902 })).rejects.toThrow('no lyrics');
  });

  it('lists the downloadable demo bank with its licence, and the g2p pack state', async () => {
    const be = new MockBackend();
    const banks = await be.voiceBanks();
    expect(banks.banks).toEqual([]);
    expect(banks.downloads[0].licenceNote).toBeTruthy();
    expect(banks.downloads[0].licenceUrl).toBeTruthy();
    expect(banks.downloads[0].installed).toBe(false);
    expect(banks.g2p.installed).toBe(false);
  });

  it('installs a curated bank by name and refuses unknown ones', async () => {
    const be = new MockBackend();
    const r = await be.voiceBankInstall('Demo voice');
    expect(r.name).toBe('Demo voice');
    expect(r.attribution).toBeTruthy();
    // the install flips the library's state, like the engine's
    const after = await be.voiceBanks();
    expect(after.banks).toEqual([{ name: 'Demo voice' }]);
    expect(after.downloads[0].installed).toBe(true);
    expect(after.g2p.installed).toBe(true);
    await expect(be.voiceBankInstall('No such bank')).rejects.toThrow('no downloadable voicebank');
  });
});
