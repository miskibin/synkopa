// The Export dialog's video output: its own controls (layout, container, cover art) replace the
// audio quality slider, the wrap tail stays a WAV feature, and an export calls `exportVideo`
// with exactly what the dialog shows.
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('../state/store');
let ui: typeof import('../state/ui');
const { settle } = await import('../test/settle');

beforeEach(async () => {
  localStorage.removeItem('wave.export.fmt');
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  ui = await import('../state/ui');
  if (!store.S.catalog) {
    store.setS('catalog', await mock.fxCatalog());
    await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
  }
  await mock.getState().then(() => undefined);
  const { syncEngine } = await import('../test/engine');
  const edit = await import('../state/edit');
  await syncEngine(mock, store, edit);
  ui.setU({ exportOpen: false });
  const { Export } = await import('./Export');
  render(() => <Export />);
  settle();
});

const open = async () => {
  ui.setU('exportOpen', true);
  await vi.waitFor(() => expect(document.querySelector('.exdlg')).toBeTruthy());
};
const button = (label: string) => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === label) as HTMLButtonElement;
const videoMode = async () => {
  await open();
  fireEvent.click(button('Video'));
  await vi.waitFor(() => expect(button('MP4')).toBeTruthy());
};

describe('Export dialog: the video output', () => {
  it('shows the layout, container and cover art instead of the quality slider', async () => {
    await videoMode();
    expect(button('WebM')).toBeTruthy();
    expect(button('MP4')).toBeTruthy();
    expect(document.querySelector('.exq'), 'the audio quality slider stays hidden').toBeNull();
    expect(button('Cover art…')).toBeTruthy();
    // the file the footer names is a video now
    expect(document.querySelector('.exfile')?.textContent).toMatch(/\.webm$/);
  });

  it('keeps the audio quality slider when a mix is picked again', async () => {
    await videoMode();
    fireEvent.click(button('Mix'));
    await vi.waitFor(() => expect(document.querySelector('.exq')).toBeTruthy());
  });

  it('drops the wrap tail, which writes WAV only', async () => {
    await videoMode();
    const wrap = button('Wrap');
    expect(wrap.disabled).toBe(true);
    expect(wrap.title).toMatch(/WAV/);
  });

  it('names the cover art the picker returned', async () => {
    await videoMode();
    fireEvent.click(button('Cover art…'));
    await vi.waitFor(() => expect(document.body.textContent).toMatch(/cover\.jpg/));
  });

  it('exports with the chosen container and layout, and closes when done', async () => {
    await videoMode();
    fireEvent.click(button('MP4'));
    fireEvent.click(button('9:16'));
    const spy = vi.spyOn(mock, 'exportVideo');
    const go = button('Export…');
    expect(go.disabled, 'the song has a clip, so the export is ready').toBe(false);
    fireEvent.click(go);
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0]).toMatchObject({ container: 'mp4', portrait: true, coverArt: undefined });
    await vi.waitFor(() => expect(ui.U.exportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });

  it('renders a WebM by default', async () => {
    await videoMode();
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0]).toMatchObject({ container: 'webm', portrait: false });
    await vi.waitFor(() => expect(ui.U.exportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });
});
