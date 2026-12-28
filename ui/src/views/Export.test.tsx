// Export ▸ More ▸ Cover image: an MP3 mix can carry a JPEG/PNG as its front cover. The control
// shows only where a cover can ride (an MP3 mix, not stems, WAV or FLAC), previews the image,
// remembers it per project, reaches `exportAudio`, and an unreadable image never rides along.
import { fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('../state/store');
let ui: typeof import('../state/ui');
const { settle } = await import('../test/settle');
const FKEY = 'wave.export.fmt';

beforeEach(async () => {
  localStorage.removeItem('wave.export.cover');
  localStorage.setItem(FKEY, JSON.stringify({ enc: { format: 'mp3', kbps: 320 }, more: true }));
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  ui = await import('../state/ui');
  if (!store.S.project.clips.length) await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
  const { syncEngine } = await import('../test/engine');
  const edit = await import('../state/edit');
  await syncEngine(mock, store, edit);
  (await import('../lib/exportCover')).resetUnsavedCover();
  mock.lastExportCover = undefined;
  ui.setU({ exportOpen: false, exportBusy: false });
  const { Export } = await import('./Export');
  render(() => <Export />);
  settle();
});
afterEach(() => { vi.restoreAllMocks(); ui.setU({ exportOpen: false, exportBusy: false }); settle(); });

const open = async () => {
  ui.setU('exportOpen', true);
  await vi.waitFor(() => expect(document.querySelector('.exdlg')).toBeTruthy());
};
const close = async () => {
  ui.setU('exportOpen', false);
  await vi.waitFor(() => expect(document.querySelector('.exdlg')).toBeNull());
};
const coverBtn = () => document.querySelector<HTMLButtonElement>('[data-ex-cover]');
const button = (label: string) => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === label) as HTMLButtonElement;
const exported = async () => { await vi.waitFor(() => expect(ui.U.exportOpen).toBe(false)); };

describe('Export cover image', () => {
  it('picks, previews and embeds a cover in an MP3 mix', async () => {
    await open();
    expect(coverBtn()?.textContent).toBe('Cover image…');
    expect(coverBtn()!.querySelector('img')).toBeNull();
    fireEvent.click(coverBtn()!);
    await vi.waitFor(() => expect(coverBtn()!.querySelector('img')?.getAttribute('src')).toMatch(/^data:image\//));
    expect(coverBtn()!.textContent).toBe('cover.jpg');
    fireEvent.click(button('Export…'));
    await exported();
    expect(mock.lastExportCover).toBe('C:\\Users\\michal\\Pictures\\cover.jpg');
  });

  it('remembers the cover for the same project and × removes it', async () => {
    await open();
    fireEvent.click(coverBtn()!);
    await vi.waitFor(() => expect(coverBtn()!.textContent).toBe('cover.jpg'));
    await close();
    await open();
    await vi.waitFor(() => expect(coverBtn()!.querySelector('img')).toBeTruthy());
    fireEvent.click(document.querySelector<HTMLButtonElement>('.excov-x')!);
    expect(coverBtn()!.textContent).toBe('Cover image…');
    fireEvent.click(button('Export…'));
    await exported();
    expect(mock.lastExportCover).toBeUndefined();
  });

  it('shows only for an MP3 mix: not for stems, WAV or FLAC', async () => {
    localStorage.setItem(FKEY, JSON.stringify({ enc: { format: 'wav', bits: 24 }, more: true }));
    await open();
    expect(coverBtn()).toBeNull();
    await close();
    localStorage.setItem(FKEY, JSON.stringify({ enc: { format: 'mp3', kbps: 320 }, stemsEnc: { format: 'mp3', kbps: 320 }, stems: true, more: true }));
    await open();
    expect(coverBtn()).toBeNull();
  });

  it('an unreadable image says why and stays out of the export', async () => {
    vi.spyOn(mock, 'pickCoverArt').mockResolvedValueOnce('C:\\Pictures\\scan.tiff');
    await open();
    fireEvent.click(coverBtn()!);
    await vi.waitFor(() => expect(document.querySelector('.excov.bad')).toBeTruthy());
    expect(coverBtn()!.title).toMatch(/Cannot use this image: .*not a JPEG or PNG/);
    fireEvent.click(button('Export…'));
    await exported();
    expect(mock.lastExportCover).toBeUndefined();
  });

  it('a new unsaved song starts without the last song\'s cover, and a save carries the cover to the file', async () => {
    const A = await import('../state/actions');
    const { syncEngine } = await import('../test/engine');
    const edit = await import('../state/edit');
    await open();
    fireEvent.click(coverBtn()!);
    await vi.waitFor(() => expect(coverBtn()!.textContent).toBe('cover.jpg'));
    await close();
    // Save As: the song keeps its cover under its new file
    await A.projectSave(true);
    await syncEngine(mock, store, edit);
    expect(store.S.path).toBeTruthy();
    await open();
    expect(coverBtn()!.textContent).toBe('cover.jpg');
    await close();
    // a new unsaved song is a different song
    await mock.projectNew(false);
    await syncEngine(mock, store, edit);
    A.afterProjectLoad();
    await open();
    expect(coverBtn()!.textContent).toBe('Cover image…');
  });
});

it('counts only a completed audio export', async () => {
  const count = vi.spyOn(await import('../state/usage'), 'countUsage');
  const run = vi.spyOn(mock, 'exportAudio').mockResolvedValueOnce({ cancelled: true });
  await open();
  fireEvent.click(button('Export…'));
  await vi.waitFor(() => { expect(run).toHaveBeenCalled(); expect(ui.U.exportBusy).toBe(false); });
  expect(count).not.toHaveBeenCalledWith('audio');
  fireEvent.click(button('Export…'));
  await exported();
  expect(count).toHaveBeenCalledWith('audio');
});
