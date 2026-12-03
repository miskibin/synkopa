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
