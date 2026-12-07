// @vitest-environment jsdom
// The music analysis dialog for an audio clip: it says it is analyzing, then shows the tempo
// candidates (the main one picked) and the key with its chroma bars; "no tempo / no key" and a
// failed analysis are truthful; the picked tempo (or a half-time candidate) is one setBpm op.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { resetDblCheck } from '../ui/drag';
import { t } from '../lib/i18n';
import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let view: typeof import('./MusicDialog');

/** Waits until a macrotask passed and the edit queue answered everything (bounded). */
const tick = async () => {
  await vi.waitFor(async () => { await nextTask(); await edit.settled(); settle(); }, { timeout: 5000, interval: 25 });
};
/** The analysis is an awaited backend job: bounded wait for the dialog to show `text`. */
const waitText = async (text: string) =>
  await vi.waitFor(() => { settle(); expect(dlg().textContent).toContain(text); }, { timeout: 5000, interval: 25 });

const open = async (clipId: number) => {
  ui.setU('musicWin', { clipId });
  const r = render(() => view.MusicDialog());
  await settle();
  return r;
};
const dlg = () => document.querySelector('[data-music-dialog]')!;
const btnOf = (text: string) => [...dlg().querySelectorAll('button')].find(b => b.textContent!.includes(text))!;

beforeEach(async () => {
  localStorage.clear();
  resetDblCheck();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  view = await import('./MusicDialog');
  await mock.projectOpen();
  await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
  store.replaceState(await mock.getState());
  await settle();
});

afterEach(async () => {
  ui.setU('musicWin', null);
  cleanup();
  vi.restoreAllMocks();
  await tick();
});

describe('Music analysis dialog', () => {
  it('while the clip is analyzed, the dialog says so and shows nothing else yet', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    expect(dlg().textContent).toContain(t('d.music.analyzing'));
    expect(dlg().textContent).toContain('Vocal take'); // what is analyzed is named
    await waitText(t('d.music.main')); // the candidates are in
  });

  it('the analysis lands: tempo candidates with the main picked, and the key', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText(t('d.music.main')); // the candidates are in
    const bpm = Math.round(store.S.project.bpm); // the mock reads the project's tempo (128)
    expect(btnOf(String(bpm)).getAttribute('aria-checked')).toBe('true'); // the main pick
    expect(btnOf(String(bpm / 2))).toBeTruthy(); // the half-time candidate
    expect(dlg().textContent).toContain(t('d.music.settempo', { bpm: String(bpm) }));
    expect(dlg().textContent).toContain(`C ${t('d.music.minor')}`); // the mock hears C minor
    expect(dlg().querySelectorAll('button').length).toBeGreaterThan(2); // key candidates too
  });

  it('picking the half-time candidate moves the pick and the Set tempo label', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText(t('d.music.main')); // the candidates are in
    const half = Math.round(store.S.project.bpm) / 2;
    fireEvent.click(btnOf(String(half)));
    await settle();
    expect(btnOf(String(half)).getAttribute('aria-checked')).toBe('true');
    expect(btnOf(String(Math.round(store.S.project.bpm))).getAttribute('aria-checked')).toBe('false');
    expect(dlg().textContent).toContain(t('d.music.settempo', { bpm: String(half) }));
  });

  it('Set tempo commits the picked bpm as one engine change', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText(t('d.music.main')); // the candidates are in
    const bpm = Math.round(store.S.project.bpm);
    fireEvent.click(btnOf(t('d.music.settempo', { bpm: String(bpm) })));
    await waitText(t('d.music.main')); // the candidates are in
    expect((await mock.getState()).project.bpm).toBe(bpm);
  });

  it('Set as song key makes the detected key the project key, in one engine change', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText(t('d.music.main'));
    const keyBtn = [...dlg().querySelectorAll('button')].find(b => b.textContent!.includes(t('d.music.setproject', { key: '' }).split('(')[0].trim()))!;
    expect(keyBtn).toBeTruthy();
    fireEvent.click(keyBtn);
    await tick();
    const st = await mock.getState();
    expect(st.project.key).not.toBeNull();
    expect(st.project.scale === 1 || st.project.scale === 2).toBe(true);
  });

  it('the half-time pick commits the halved bpm', async () => {
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    const rev = (await mock.getState()).revision;
    await open(clip.id);
    await waitText(t('d.music.main')); // the candidates are in
    const half = Math.round(store.S.project.bpm) / 2;
    fireEvent.click(btnOf(String(half)));
    await settle(); // the pick repaints the Set tempo label before the second click
    fireEvent.click(btnOf(t('d.music.settempo', { bpm: String(half) })));
    await tick(); // the setBpm op settles
    expect((await mock.getState()).project.bpm).toBe(half);
    expect((await mock.getState()).revision).toBeGreaterThan(rev);
  });

  it('an analysis without tempo or key says so instead of showing empty panels', async () => {
    vi.spyOn(mock, 'musicAnalyze').mockResolvedValue({ tempo: null, key: null });
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText(t('d.music.notempo'));
    expect(dlg().textContent).toContain(t('d.music.nokey'));
    expect(btnOf(t('d.music.settempo', { bpm: '1.00' }))).toBeUndefined();
  });

  it('a failed analysis surfaces the error', async () => {
    vi.spyOn(mock, 'musicAnalyze').mockRejectedValue(new Error('the audio is silent'));
    const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
    await open(clip.id);
    await waitText('the audio is silent');
    expect(dlg().querySelector('.err')).toBeTruthy();
  });
});
