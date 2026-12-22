// @vitest-environment jsdom
// The Chords effect's window: empty and model states say what to do; with the song's chords it shows the chord at
// the song position (Now) and the next one with a countdown, piano keys for both hands and a guitar box; Simple folds
// the chords, a capo changes the guitar shape but not the name, and Names can call the chords by the capo shape.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../../test/settle';
import type { MockBackend } from '../../api/mock';
import type { Id } from '../../api/types';

let mock: MockBackend;
let store: typeof import('../../state/store');
let ui: typeof import('../../state/ui');
let view: typeof import('./ChordsCoach');
let fxId: Id;

const root = () => document.querySelector('[data-chords-coach]')!;
const text = (sel: string) => root().querySelector<HTMLElement>(sel)?.textContent ?? '';
const until = async (check: () => void) => await vi.waitFor(async () => { await nextTask(); settle(); check(); }, { timeout: 5000, interval: 20 });

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../../state/store');
  ui = await import('../../state/ui');
  view = await import('./ChordsCoach');
  Object.assign(mock as unknown as Record<string, unknown>, { chordModel: false });
  await mock.projectOpen();
  const master = (await mock.getState()).project.inserts[0].id;
  await mock.applyOps([{ op: 'putFx', insertId: master, fx: { id: 777, type: 'chords', bypass: false, preset: 0, params: { detail: 0, capo: 0 } } }]);
  fxId = 777;
  store.replaceState(await mock.getState());
  ui.setU('start', 0);
  settle();
});

afterEach(async () => { cleanup(); await nextTask(); });

const fx = () => store.findFx(fxId)!.f;
const mount = () => render(() => view.ChordsCoach({ fx: fx(), controls: null }));

describe('Chords effect window', () => {
  it('says why there is nothing to show when no chord plays into the insert', async () => {
    mount();
    await until(() => expect(root().querySelector('.coach-msg')?.textContent).toMatch(/Nothing plays into Master|No chords in what plays into Master/));
    expect(root().querySelector('[data-coach]')).toBeNull();
  });

  it('asks for the chord model for audio, then shows now and next with how to play them', async () => {
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    const c = (await mock.getState()).project.clips.find(x => x.id === r.clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, offset: 0, len: 64 }] }]);
    store.replaceState(await mock.getState());
    const { unmount } = mount();
    await until(() => expect(root().querySelector('[data-chords-download]')).toBeTruthy());
    unmount();
    await mock.chordsModelInstall();
    ui.setU('start', 1);
    mount();
    // the mock song: Cm7 Abmaj7 Eb Bb7, a bar each
    await until(() => expect(text('[data-coach="now"] [data-coach-name]')).toBe('Cm7'));
    expect(text('[data-coach="next"] [data-coach-name]')).toBe('Abmaj7');
    expect(text('[data-coach-left]')).toBe('in 3 beats');
    expect(text('[data-coach="now"] [data-coach-keys]')).toBe('L C · R C Eb G Bb');
    expect(root().querySelector('[data-coach="now"] .coach-guitar')?.getAttribute('aria-label')).toMatch(/^x3/);
  });

  it('Simple folds the chords; a capo changes the shape, not the name', async () => {
    await mock.chordsModelInstall();
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    const c = (await mock.getState()).project.clips.find(x => x.id === r.clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, offset: 0, len: 64 }] }]);
    const f = fx();
    await mock.applyOps([{ op: 'putFx', insertId: (await mock.getState()).project.inserts[0].id, fx: { ...f, params: { detail: 1, capo: 3 } } }]);
    store.replaceState(await mock.getState());
    mount();
    await until(() => expect(text('[data-coach="now"] [data-coach-name]')).toBe('Cm'));
    expect(text('[data-coach="now"] [data-coach-shape]')).toBe('Capo 3 · Am shape');
  });

  it('with a capo, Names can call every chord by the shape fingered above it', async () => {
    await mock.chordsModelInstall();
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    const c = (await mock.getState()).project.clips.find(x => x.id === r.clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, offset: 0, len: 64 }] }]);
    const f = fx();
    await mock.applyOps([{ op: 'putFx', insertId: (await mock.getState()).project.inserts[0].id, fx: { ...f, params: { detail: 0, capo: 3, names: 1 } } }]);
    store.replaceState(await mock.getState());
    ui.setU('start', 1);
    mount();
    // the mock song Cm7 Abmaj7 Eb Bb7 with a capo on 3: Am7 Fmaj7 C G7 shapes
    await until(() => expect(text('[data-coach="now"] [data-coach-name]')).toBe('Am7'));
    expect(text('[data-coach="now"] [data-coach-sounds]')).toBe('Sounds as Cm7');
    expect(text('[data-coach="next"] [data-coach-name]')).toBe('Fmaj7');
    // the shape is the same one the sounding name gets with a capo, so the guitar line shows its frets, not a name again
    expect(text('[data-coach="now"] [data-coach-shape]')).not.toMatch(/shape/);
    expect([...root().querySelectorAll('.coach-seg')].map(e => e.textContent).slice(0, 4)).toEqual(['Am7', 'Fmaj7', 'C', 'G7']);
  });

  it('Names does nothing without a capo', async () => {
    await mock.chordsModelInstall();
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    const c = (await mock.getState()).project.clips.find(x => x.id === r.clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, offset: 0, len: 64 }] }]);
    const f = fx();
    await mock.applyOps([{ op: 'putFx', insertId: (await mock.getState()).project.inserts[0].id, fx: { ...f, params: { detail: 0, capo: 0, names: 1 } } }]);
    store.replaceState(await mock.getState());
    ui.setU('start', 1);
    mount();
    await until(() => expect(text('[data-coach="now"] [data-coach-name]')).toBe('Cm7'));
    expect(root().querySelector('[data-coach-sounds]')).toBeNull();
  });

  it('the bar fills through the last chord too', async () => {
    await mock.chordsModelInstall();
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    const c = (await mock.getState()).project.clips.find(x => x.id === r.clipIds[0])!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, offset: 0, len: 16 }] }]);
    store.replaceState(await mock.getState());
    ui.setU('start', 14);
    mount();
    await until(() => expect(text('[data-coach="now"] [data-coach-name]')).toBe('Bb7'));
    await until(() => expect(root().querySelector<HTMLElement>('.coach-bar > div')!.style.transform).toBe('scaleX(0.5)'));
    expect(text('[data-coach="next"] [data-coach-name]')).toBe('End of the chords');
  });

  it('an unreadable clip is reported without hiding the rest', async () => {
    await mock.chordsModelInstall();
    const r = await mock.importAudio({ paths: ['C:/Music/song.wav'], track: 0, beat: 0 });
    store.replaceState(await mock.getState());
    const m = mock as unknown as { analyzeChords: (...a: unknown[]) => Promise<unknown> };
    const orig = m.analyzeChords;
    m.analyzeChords = async () => { throw new Error('audio not loaded'); };
    try {
      mount();
      await until(() => expect(text('[data-coach-unread]')).toContain('1'));
      expect(r.clipIds.length).toBe(1);
      expect(root().querySelector('[role="alert"]')).toBeNull();
    } finally { m.analyzeChords = orig; }
  });
});
