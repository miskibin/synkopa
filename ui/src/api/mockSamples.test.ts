import { beforeAll, describe, expect, it, vi } from 'vitest';
import { mockSampleInfo, mockSimilar, nameTags } from './mockSamples';
import { MockBackend } from './mock';
import { TOTAL_BEATS } from './types';

// The same cases as crates/engine/src/sample_info_tests.rs `names_give_tempo_key_and_kind`:
// the mock reads names exactly as the engine does.
describe('mock sample analysis', () => {
  it('takes only words written as keys for keys, like the engine', () => {
    // the same table as sample_info_tests.rs `only_words_written_as_keys_are_keys`
    const keyed: [string, [number, boolean]][] = [
      ['Drums_124_Am', [9, true]], ['Pad_F#m_120', [6, true]], ['Bass Ebm 140', [3, true]], ['Lead_Cmaj_128', [0, false]],
      ['Chords_Gm', [7, true]], ['Strings Bb 100', [10, false]], ['Keys Db 90', [1, false]], ['Keys F# 90', [6, false]],
      ['Chords A minor 120', [9, true]], ['Chords E Major', [4, false]], ['loop-guitar-acoustic-129-fsharpmin', [6, true]],
      ['loop-piano-ambient-104-dsharp', [3, false]], ['loop-piano-arp-165-ebmin', [3, true]], ['PAD_AMIN_120', [9, true]], ['Rhodes key E 95', [4, false]],
    ];
    for (const [name, key] of keyed) expect([name, nameTags(name).key]).toEqual([name, key]);
    for (const name of ['Drums_-6dB_Loop', 'Drums -12db 124', 'FM_Bass_120', 'fm bass 120', '3AM_Vibes_Loop', 'Vibes am 120', 'AB_Test_Loop',
      'DB_Loop_120', 'BB_Kick', 'Kick A', 'Snare e 02', 'Top 120bpm', 'Bass ebm 128', 'Chords a minor 120', 'Abc Loop 120', 'Bbpm 120']) {
      expect([name, nameTags(name).key]).toEqual([name, null]);
    }
  });

  it('reads tempo, key and kind from names like the engine', () => {
    expect(nameTags('SO_Drums_124_Am')).toMatchObject({ bpm: [124, false], key: [9, true] });
    expect(nameTags('pad 128bpm C#m')).toMatchObject({ bpm: [128, true], key: [1, true] });
    expect(nameTags('bpm90_guitar').bpm).toEqual([90, true]);
    expect(nameTags('loop-keys-sinister-148-cmin').key).toEqual([0, true]);
    expect(nameTags('loop-rhodes-suspense-70-csharpmin').key).toEqual([1, true]);
    expect(nameTags('loop-piano-ambient-104-dsharp').key).toEqual([3, false]);
    expect(nameTags('loop-piano-arp-165-ebmin').key).toEqual([3, true]);
    expect(nameTags('Strings Bb 100').key).toEqual([10, false]);
    expect(nameTags('Chords A minor 120').key).toEqual([9, true]);
    expect(nameTags('Chords Fmaj').key).toEqual([5, false]);
    expect(nameTags('Rhodes key E 95').key).toEqual([4, false]);
    expect(nameTags('Kick A').key).toBeNull();
    expect(nameTags('Snare e 02').key).toBeNull();
    expect(nameTags('Top 120bpm').key).toBeNull();
    expect(nameTags('808 Kick 01').bpm).toBeNull();
    expect(nameTags('drum_loop_01').kind).toBe('loop');
    expect(nameTags('Clap One Shot').kind).toBe('oneShot');
    expect(nameTags('Brass_Stab_C').kind).toBe('oneShot');
    expect(nameTags('Kick Hard', 'Drum One Shots').kind).toBe('oneShot');
    expect(nameTags('Groove 3', 'Top Loops').kind).toBe('loop');
    expect(nameTags('Fill Loop', 'One Shots').kind).toBe('loop');
  });
  it('a loop gets its tempo and key, a one-shot neither', () => {
    const l = mockSampleInfo('D:\\Packs\\Loops\\Keys 124 Am.wav', 'Loops');
    expect(l).toMatchObject({ kind: 'loop', tempo: { bpm: 124, from: 'name' }, key: { root: 9, minor: true, from: 'name' } });
    expect(mockSampleInfo('D:\\Packs\\Kicks\\Kick Punch.wav', 'Kicks')).toMatchObject({ kind: 'oneShot' });
    expect(mockSampleInfo('D:\\Packs\\Kicks\\Kick Punch.wav', 'Kicks').tempo).toBeUndefined();
  });
  it('similar keeps to the same kind and ranks the same group first', () => {
    const pool = [
      mockSampleInfo('a\\Kicks\\Kick 1.wav', 'Kicks'), mockSampleInfo('a\\Hats\\Hat 1.wav', 'Hats'),
      mockSampleInfo('a\\Kicks\\Kick 2.wav', 'Kicks'), mockSampleInfo('a\\Loops\\Loop 120.wav', 'Loops'),
    ];
    const near = mockSimilar(0, pool, 5);
    expect(near.map(([i]) => i)).toEqual([2, 1]);
    expect(mockSimilar(9, pool, 5)).toEqual([]);
  });
});

describe('mock import with fit', () => {
  beforeAll(() => { vi.stubGlobal('window', {}); });
  it('stretches a loop to the song tempo and leaves one-shots alone, like the engine', async () => {
    const m = new MockBackend();
    await m.projectNew(false);
    await m.applyOps([{ op: 'setBpm', bpm: 128 }]);
    const r = await m.importAudio({ paths: ['D:\\Packs\\Loops\\Drum Loop 124.wav', 'D:\\Packs\\Kicks\\Kick.wav'], track: 0, beat: 0, fit: true });
    expect(r.fitted).toEqual([{ clipId: r.clipIds[0], from: 124, to: 128 }]);
    const s = await m.getState();
    const [loop, kick] = r.clipIds.map(id => s.project.clips.find(c => c.id === id)!);
    expect(loop.stretch).toBeCloseTo(124 / 128, 9);
    expect(loop.followTempo).toBe(true);
    expect(loop.len).toBe(16); // the loop's 16 beats, at the song tempo, exactly (to 1/64 beat, as the engine)
    expect(kick.stretch ?? 1).toBe(1);
    // without `fit` (a drop on the rack, the CLI's default) nothing is stretched
    const plain = await m.importAudio({ paths: ['D:\\Packs\\Loops\\Drum Loop 124.wav'], track: 1, beat: 0 });
    expect(plain.fitted).toEqual([]);
    // a fitted loop near the song's end is cut at the end, as the engine cuts it
    const late = await m.importAudio({ paths: ['D:\Packs\Loops\Drum Loop 124.wav'], track: 2, beat: TOTAL_BEATS - 4, fit: true });
    const lateClip = (await m.getState()).project.clips.find(c => c.id === late.clipIds[0])!;
    expect(lateClip.len).toBe(4);
  });
});
