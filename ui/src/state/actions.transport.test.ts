import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// Space and the PAT / SONG switch: what plays hands over without a hiccup, a play failure puts
// the playhead state back, and an empty playlist in SONG mode offers the pattern instead of
// silence.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
let A: typeof import('./actions');
let P: typeof import('./pattern');
let notice: typeof import('./notice');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  P = await import('./pattern');
  A = await import('./actions');
  notice = await import('./notice');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

describe('play and stop', () => {
  it('play asks the engine from the start position and says it plays', async () => {
    ui.setU('start', 8);
    const play = vi.spyOn(mock, 'transportPlay');

    await A.play();

    expect(play).toHaveBeenCalledWith(8);
    expect(ui.U.playing).toBe(true);
    expect(ui.U.readout).toBe('Play');
  });

  it('a failed play puts the playing flag back and reports the error', async () => {
    vi.spyOn(mock, 'transportPlay').mockRejectedValueOnce(new Error('device gone'));

    await A.play();

    expect(ui.U.playing).toBe(false);
    expect(ui.U.readout).toContain('Playback error');
    expect(ui.U.readout).toContain('device gone');
  });

  it('the second Stop while nothing plays cuts the ringing tails instead', async () => {
    expect(ui.U.playing).toBe(false);
    const silence = vi.spyOn(mock, 'transportSilence');

    await A.stop();

    expect(silence).toHaveBeenCalled();
    expect(ui.U.readout).toContain('tail');
  });
});

describe('pause (Ctrl+Space, the lit Play button)', () => {
  const songAt = async (beat: number) => {
    P.setPatMode(false);
    ui.setU('start', 4);
    await A.play();
    const T = await import('./telemetry');
    T.tele.frame.playing = true; T.tele.frame.beat = beat;
    return T;
  };
  const halted = (T: typeof import('./telemetry')) => { T.tele.frame.playing = false; };

  it('the song halts where it is, Play goes on from there, Stop goes back to the start marker', async () => {
    const T = await songAt(9.5);
    const play = vi.spyOn(mock, 'transportPlay'), stop = vi.spyOn(mock, 'transportStop'), silence = vi.spyOn(mock, 'transportSilence');
    await A.togglePause(); halted(T);
    expect(stop).toHaveBeenCalledTimes(1);
    expect(ui.U.playing).toBe(false);
    expect(T.curBeat()).toBe(9.5);
    expect(ui.U.start).toBe(4); // the marker stays

    await A.togglePlay(); // Space resumes too
    expect(play).toHaveBeenLastCalledWith(9.5);
    T.tele.frame.playing = true; T.tele.frame.beat = 11;
    await A.pause(); halted(T);
    expect(T.curBeat()).toBe(11);

    await A.pressStop(); // leaves the pause: neither a rewind to bar 1 nor a cut of the tails
    expect(T.curBeat()).toBe(4);
    expect(silence).not.toHaveBeenCalled();
    await A.togglePlay();
    expect(play).toHaveBeenLastCalledWith(4);
  });

  it('Space while playing still stops: the next Play is from the start marker', async () => {
    const T = await songAt(9.5);
    await A.togglePlay(); halted(T);
    expect(ui.U.paused).toBe(null);
    expect(T.curBeat()).toBe(4);
  });

  it('a new start position replaces the paused one, even the same start again', async () => {
    const T = await songAt(9.5);
    await A.pause(); halted(T);
    A.seekSong(4);
    expect(T.curBeat()).toBe(4);
  });

  it('a pattern loop goes on where it was paused; another pattern starts at its own start', async () => {
    const pt = store.S.project.patterns[0], other = store.S.project.patterns[1];
    P.setPatMode(true);
    ui.setU('pat', pt.id);
    await P.togglePreview(pt.id);
    const T = await import('./telemetry');
    T.tele.frame.patBeat = 1.5;
    const play = vi.spyOn(mock, 'patternPlay');
    await A.togglePause(); T.tele.frame.patBeat = -1;
    expect(ui.U.patPlaying).toBe(false);
    expect(P.patPlayhead(pt)).toBe(1.5);

    await A.togglePause();
    expect(play).toHaveBeenLastCalledWith(pt.id, { from: 1.5, range: null });

    T.tele.frame.patBeat = 2;
    await A.pause(); T.tele.frame.patBeat = -1;
    await P.togglePreview(other.id);
    expect(play).toHaveBeenLastCalledWith(other.id, { from: 0, range: null });
    expect(ui.U.paused).toBe(null);
  });

  it('a pattern shortened past the paused spot starts over instead of playing outside it', async () => {
    const pt = store.S.project.patterns[0];
    ui.setU('paused', { pat: pt.id, at: pt.len });
    expect(P.patResume(pt)).toBe(P.patFrom(pt));
    expect(P.patPlayhead(pt)).toBe(-1);
  });

  it('a recording is stopped, not paused', async () => {
    await songAt(9.5);
    store.setS('transport', { ...store.S.transport, rec: true });
    await A.togglePause();
    expect(ui.U.playing).toBe(false);
    expect(ui.U.paused).toBe(null);
  });
});

describe('togglePlay picks what plays', () => {
  it('while the song plays, Space stops it', async () => {
    ui.setU('playing', true);
    const stop = vi.spyOn(mock, 'transportStop');

    A.togglePlay();
    await sync();

    expect(stop).toHaveBeenCalled();
    expect(ui.U.playing).toBe(false);
  });

  it('while a pattern loop plays, Space stops the preview', async () => {
    ui.setU('patPlaying', true);
    const play = vi.spyOn(mock, 'patternPlay');

    A.togglePlay();
    await sync();

    expect(play).toHaveBeenCalledWith(null);
    expect(ui.U.patPlaying).toBe(false);
    expect(ui.U.readout).toBe('Stop');
  });

  it('SONG mode with an empty playlist switches to PAT and offers to put the pattern in the song', async () => {
    await mock.projectNew();
    await sync();
    P.setPatMode(false);
    ui.setU('pat', 1);
    // the empty project's pattern has no notes: give it one, or the guard would not fire
    const pt = store.S.project.patterns[0];
    await mock.applyOps([{ op: 'putPattern', pattern: { ...store.plain(pt), notes: [{ ch: store.S.project.channels![0].id, step: 0, len: 1, trig: false }] } }]);
    await sync();
    const play = vi.spyOn(mock, 'patternPlay');

    A.togglePlay();
    await sync();

    expect(P.patMode()).toBe(true); // the lit mode is what plays
    expect(play.mock.calls[0]?.[0]).toBe(1);
    expect(notice.notice()?.msg).toContain('playlist is empty');
    expect(notice.notice()?.actions.map(a => a.label)).toContain('Add to playlist');
  });

  it("the notice's button puts the pattern at bar 1 on the first free track", async () => {
    await mock.projectNew();
    await sync();
    const before = store.S.project.clips.length;
    A.addPatternToSong(1);
    await sync();

    const clip = store.S.project.clips.at(-1)!;
    expect(store.S.project.clips.length).toBe(before + 1);
    expect(clip).toMatchObject({ track: 0, start: 0, kind: 'pat', ref: 1 });
    expect(clip.len).toBe(store.S.project.patterns[0].len);
    expect(ui.U.readout).toContain('at bar 1');
  });

  it('with no track free at bar 1, nothing is committed and the readout says so', async () => {
    await mock.projectNew();
    await sync();
    const p = store.plain(store.S.project);
    const clipOps = await import('../lib/clipOps');
    const block = p.tracks.map((_, i) => clipOps.newClip(1000 + i, i, 0, 8, 'pat', 1));
    await mock.applyOps([{ op: 'putClips', clips: block }]);
    await sync();
    const before = store.S.project.clips.length;

    A.addPatternToSong(1);
    await sync();

    expect(store.S.project.clips.length).toBe(before);
    expect(ui.U.readout).toBe('No track has room at bar 1');
  });

  it('a pattern longer than the song is clamped to the song end', async () => {
    await mock.projectNew();
    await sync();
    const TOTAL = (await import('../lib/clipOps')).TOTAL;
    // the engine never keeps a pattern past the song end (putPattern fits it), so the clamp is
    // only reachable for a stale pattern length read locally: force one to see it hold anyway
    store.setS('project', 'patterns', 0, 'len', TOTAL + 8);

    A.addPatternToSong(1);
    await sync();

    expect(store.S.project.clips.at(-1)!.len).toBe(TOTAL);
  });
});

describe('switchMode hands over while something plays', () => {
  it("song → pattern while playing: the current pattern's loop takes over", async () => {
    P.setPatMode(false);
    ui.setU('playing', true);
    const play = vi.spyOn(mock, 'patternPlay');

    A.switchMode(true);
    await sync();

    expect(play.mock.calls[0]?.[0]).toBe(store.S.project.patterns[0].id);
    expect(ui.U.patPlaying).toBe(true);
  });

  it('pattern → song while the loop plays: the song plays from the start marker', async () => {
    ui.setU('patPlaying', true);
    ui.setU('start', 4);
    const song = vi.spyOn(mock, 'transportPlay');

    A.switchMode(false);
    await sync();

    expect(song).toHaveBeenCalledWith(4);
    expect(ui.U.playing).toBe(true);
  });

  it('switching while a recording plays restarts nothing', async () => {
    store.setS('transport', { ...store.S.transport, rec: true });
    ui.setU('playing', true);
    P.setPatMode(false);
    const song = vi.spyOn(mock, 'transportPlay');
    const pat = vi.spyOn(mock, 'patternPlay');

    A.switchMode(true);
    await sync();

    expect(song).not.toHaveBeenCalled();
    expect(pat).not.toHaveBeenCalled();
  });
});

it('a ruler click while a pattern loop plays hands over to the song at that position', async () => {
  ui.setU('patPlaying', true);
  const song = vi.spyOn(mock, 'transportPlay');

  A.seekSong(12);
  await sync();

  expect(song).toHaveBeenCalledWith(12);
  expect(ui.U.start).toBe(12);
  expect(ui.U.playing).toBe(true);
});

describe('a Browser preview', () => {
  let PW: typeof import('./previewWave');
  beforeEach(async () => { PW = await import('./previewWave'); });
  const sounding = async () => {
    await PW.playPreview('C:/x/Song.wav', 'Song.wav', () => mock.previewFile('C:/x/Song.wav'));
    ui.setU('previewing', true);
    return vi.spyOn(mock, 'previewStop');
  };

  it('Stop ends it without rewinding the song', async () => {
    ui.setU('start', 8);
    const stop = await sounding();
    await A.pressStop();
    expect(stop).toHaveBeenCalled();
    expect(ui.U.previewPath).toBeNull();
    expect(ui.U.start).toBe(8);
  });
  it('Play ends it: the sample does not sound over the song', async () => {
    const stop = await sounding();
    await A.play();
    expect(stop).toHaveBeenCalled();
    expect(ui.U.playing).toBe(true);
  });
  it('adding the sample to the project ends it', async () => {
    const stop = await sounding();
    await P.addSamplerFiles([{ path: 'C:/x/Song.wav' }]);
    expect(stop).toHaveBeenCalled();
  });
  it('one still loading when it is stopped never starts', async () => {
    let loaded!: (w: Awaited<ReturnType<typeof mock.previewFile>>) => void;
    const stop = vi.spyOn(mock, 'previewStop');
    const playing = PW.playPreview('C:/x/Long.wav', 'Long.wav', () => new Promise(r => { loaded = r; }));
    PW.stopPreviewSound();
    expect(stop).toHaveBeenCalledTimes(1);
    loaded(await mock.previewFile('C:/x/Long.wav')); // the engine starts it when the file is decoded
    await playing;
    expect(stop).toHaveBeenCalledTimes(2);
  });
  it('one stopped while loading cannot replace the one picked after it', async () => {
    const order: string[] = [];
    let loaded!: (w: Awaited<ReturnType<typeof mock.previewFile>>) => void;
    const wave = await mock.previewFile('C:/x/A.wav');
    vi.spyOn(mock, 'previewStop').mockImplementation(async () => { order.push('stop'); });
    const a = PW.playPreview('C:/x/A.wav', 'A.wav', () => new Promise(r => { loaded = r; }));
    PW.stopPreviewSound();
    const skipped = PW.playPreview('C:/x/B.wav', 'B.wav', async () => { order.push('B'); return wave; });
    const c = PW.playPreview('C:/x/C.wav', 'C.wav', async () => { order.push('C'); return wave; });
    loaded(wave);
    await Promise.all([a, skipped, c]);
    expect(order).toEqual(['stop', 'stop', 'C']); // A is silenced before C starts; B was never asked for
    expect(ui.U.previewPath).toBe('C:/x/C.wav');
  });
  it('a file that fails to load does not hold up the next', async () => {
    await expect(PW.playPreview('C:/x/Bad.wav', 'Bad.wav', () => Promise.reject(new Error('bad')))).rejects.toThrow('bad');
    expect(PW.previewLoading()).toBe(false);
    const start = vi.fn(() => mock.previewFile('C:/x/A.wav'));
    await PW.playPreview('C:/x/A.wav', 'A.wav', start);
    expect(start).toHaveBeenCalledTimes(1);
  });
  it('Stop while one is loading does not rewind the song', async () => {
    ui.setU({ start: 8, previewing: false });
    let loaded!: (w: Awaited<ReturnType<typeof mock.previewFile>>) => void;
    const playing = PW.playPreview('C:/x/Long.wav', 'Long.wav', () => new Promise(r => { loaded = r; }));
    await A.pressStop();
    expect(ui.U.start).toBe(8);
    loaded(await mock.previewFile('C:/x/Long.wav'));
    await playing;
    await A.pressStop(); // nothing sounds or loads now
    expect(ui.U.start).toBe(0);
  });
});

describe('renaming what is one sound', () => {
  it('is one undo step for the track, the channel and the insert', async () => {
    const c = store.S.project.channels![0], lane = store.S.project.tracks[0];
    const m = { id: 9001, name: 'Insert X', color: '#888888', vol: 0.8, pan: 0, muted: false, solo: false, fx: [] };
    const { fx: _fx, ...strip } = m; void _fx;
    await mock.applyOps([{ op: 'putInsert', insert: { ...strip, fx: [] } }, { op: 'putChannel', channel: { ...store.plain(c), insert: m.id } },
      { op: 'putTrack', track: { ...store.plain(lane), insert: m.id, instrumentChannel: c.id } }]);
    await sync();
    const names = () => [store.S.project.tracks[0].name, store.S.project.channels!.find(x => x.id === c.id)!.name, store.S.project.inserts.find(x => x.id === m.id)!.name];
    const before = names();
    for (const [k, what] of ([{ kind: 'track', id: lane.id }, { kind: 'channel', id: c.id }, { kind: 'insert', id: m.id }] as const).entries()) {
      A.renameLinked(what, 'Lead ' + k, 'Name');
      await sync();
      expect(names()).toEqual(['Lead ' + k, 'Lead ' + k, 'Lead ' + k]);
      expect(ui.U.readout).toBe(`Renamed to “Lead ${k}”: Playlist, Channel rack, Mixer`);
      await mock.undo(); await sync();
      expect(names()).toEqual(before);
    }
  });
});
