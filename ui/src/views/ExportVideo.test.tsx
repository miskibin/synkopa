// The video export's own dialog: its settings (scene, colours, accent, layout, resolution, frame
// rate, quality, container, cover art) reach `exportVideo`, the scene previews are drawn in the
// video's look, the audio export dialog stays untouched, and the footer names the container.
import { fireEvent, render } from '@solidjs/testing-library';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { ExportVideoResult } from '../api/types';
import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('../state/store');
let ui: typeof import('../state/ui');
const { settle } = await import('../test/settle');

beforeEach(async () => {
  localStorage.removeItem('wave.exportVideo');
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  ui = await import('../state/ui');
  if (!store.S.catalog) {
    store.setS('catalog', await mock.fxCatalog());
    await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
  }
  const { syncEngine } = await import('../test/engine');
  const edit = await import('../state/edit');
  await syncEngine(mock, store, edit);
  ui.setU({ videoExportOpen: false });
  const { ExportVideo } = await import('./ExportVideo');
  render(() => <ExportVideo />);
  settle();
});

const open = async () => {
  ui.setU('videoExportOpen', true);
  await vi.waitFor(() => expect(document.querySelector('.exdlg')).toBeTruthy());
};
/** A button by its text, its own label, or its bold value (the file settings show `1080` over `1920×1080`). */
const button = (label: string) => [...document.querySelectorAll('button')].find(b =>
  b.textContent?.trim() === label || b.getAttribute('aria-label') === label || b.querySelector(':scope > b')?.textContent === label) as HTMLButtonElement;
const scene = (id: string) => document.querySelector(`[data-video-style="${id}"]`) as HTMLButtonElement;

describe('ExportVideo dialog', () => {
  it('shows every setting group and names a WebM by default', async () => {
    await open();
    for (const label of ['16:9', '9:16', '1080', '720', '30', '60', 'Project', 'Accent', 'Blue', 'Emerald', 'Amber', 'Mono', 'WebM', 'MP4', 'Cover art…']) {
      expect(button(label), label).toBeTruthy();
    }
    // the scenes, named like the workspace backgrounds, Horizon picked
    expect([...document.querySelectorAll('[data-video-style]')].map(b => b.textContent)).toEqual(['Horizon', 'Song map', 'Key & notes', 'Mix stage', 'Signal grid', 'Schematic', 'Night train', 'Lighthouse']);
    expect(scene('horizon').getAttribute('aria-checked')).toBe('true');
    expect(scene('songmap').querySelector('canvas')).toBeTruthy();
    expect(button('Smaller file')).toBeTruthy();
    expect(document.querySelector('.exfile')?.textContent).toMatch(/\.webm$/);
    // the audio dialog's range/tail labels are reused; its quality slider is not here
    expect(document.querySelector('.exq')).toBeNull();
  });

  it('sends the chosen layout, resolution, frame rate, style, quality and container', async () => {
    await open();
    fireEvent.click(button('9:16'));
    fireEvent.click(button('720'));
    fireEvent.click(button('60'));
    fireEvent.click(button('Emerald'));
    fireEvent.click(button('MP4'));
    fireEvent.click(button('Best quality'));
    fireEvent.click(scene('schematic'));
    fireEvent.click(button('Accent'));
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0]).toMatchObject({
      portrait: true, resolution: 720, fps: 60, accent: 'emerald', quality: 'high', container: 'mp4', coverArt: undefined,
      style: 'schematic', colors: 'accent',
    });
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });

  it('defaults to a balanced 1080p 30 fps WebM', async () => {
    await open();
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0]).toMatchObject({ portrait: false, resolution: 1080, fps: 30, accent: 'blue', quality: 'balanced', container: 'webm', style: 'horizon', colors: 'project' });
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });

  it('names the cover art the picker returned', async () => {
    await open();
    fireEvent.click(button('Cover art…'));
    await vi.waitFor(() => expect(document.body.textContent).toMatch(/cover\.jpg/));
    // clearing it removes the name again
    fireEvent.click(document.querySelector('button[aria-label="Remove cover art"]')!);
    expect(document.body.textContent).not.toMatch(/cover\.jpg/);
  });

  it('keeps its settings for the next export', async () => {
    await open();
    fireEvent.click(button('MP4'));
    fireEvent.click(scene('keys'));
    fireEvent.click(button('Accent'));
    ui.setU('videoExportOpen', false);
    settle();
    ui.setU('videoExportOpen', true);
    await vi.waitFor(() => expect(button('MP4')).toBeTruthy());
    expect(document.querySelector('.exfile')?.textContent).toMatch(/\.mp4$/);
    expect(scene('keys').getAttribute('aria-checked')).toBe('true');
    expect(button('Accent').getAttribute('aria-checked')).toBe('true');
  });

  it('arrow keys move through the scenes', async () => {
    await open();
    scene('horizon').focus();
    fireEvent.keyDown(scene('horizon'), { key: 'ArrowRight' });
    expect(scene('songmap').getAttribute('aria-checked')).toBe('true');
    fireEvent.keyDown(scene('songmap'), { key: 'End' });
    expect(scene('lighthouse').getAttribute('aria-checked')).toBe('true');
  });

  it('a scene that fills the frame turns cover art off, and another scene gets it back', async () => {
    await open();
    fireEvent.click(button('Cover art…'));
    await vi.waitFor(() => expect(document.body.textContent).toMatch(/cover\.jpg/));
    const pick = () => document.querySelector<HTMLButtonElement>('.excov-pick')!;
    fireEvent.click(scene('lighthouse'));
    await settle();
    expect(pick().disabled).toBe(true);
    expect(pick().title).toMatch(/fills the whole picture/);
    fireEvent.click(scene('horizon'));
    await settle();
    expect(pick().disabled).toBe(false);
    expect(pick().textContent).toMatch(/cover\.jpg/);
    fireEvent.click(scene('lighthouse'));
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0]).toMatchObject({ style: 'lighthouse', coverArt: undefined });
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });

  it('an unreadable cover shows why and is left out of the export', async () => {
    await open();
    vi.spyOn(mock, 'pickCoverArt').mockResolvedValueOnce('C:/Pictures/cover.gif');
    fireEvent.click(button('Cover art…'));
    await vi.waitFor(() => expect(document.querySelector('.excov.bad')).toBeTruthy());
    expect(document.querySelector('.excov-pick')?.getAttribute('title')).toMatch(/not a JPEG or PNG/);
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0].coverArt).toBeUndefined();
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore();
  });

  it('an export started while the cover is still being read waits to know if it is readable', async () => {
    await open();
    let fail: (e: Error) => void = () => {};
    vi.spyOn(mock, 'pickCoverArt').mockResolvedValueOnce('C:/Pictures/gone.png');
    const thumb = vi.spyOn(mock, 'coverThumb').mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    fireEvent.click(button('Cover art…'));
    await vi.waitFor(() => expect(thumb).toHaveBeenCalled());
    const spy = vi.spyOn(mock, 'exportVideo');
    fireEvent.click(button('Export…'));
    await new Promise(r => setTimeout(r, 20));
    expect(spy).not.toHaveBeenCalled();
    fail(new Error('cover art: file not found'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalled());
    expect(spy.mock.calls[0][0].coverArt).toBeUndefined();
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    spy.mockRestore(); thumb.mockRestore();
  });
});

describe('ExportVideo dialog: overlapping exports', () => {
  it("an earlier export's late completion cannot clobber a newer one", async () => {
    const { cancelVideoExportOrClose } = await import('../state/actions');
    await open();
    // export #1 parks in flight
    let finishFirst: (v: ExportVideoResult) => void = () => {};
    const spy = vi.spyOn(mock, 'exportVideo');
    spy.mockImplementationOnce(() => new Promise(resolve => { finishFirst = resolve; }));
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(spy).toHaveBeenCalledTimes(1));
    expect(ui.U.videoExportBusy).toBe(true);

    // Escape closes the dialog (aborting), the user reopens and starts export #2
    cancelVideoExportOrClose();
    expect(ui.U.videoExportOpen).toBe(false);
    ui.setU('videoExportOpen', true);
    await vi.waitFor(() => expect(button('Export…')).toBeTruthy());
    spy.mockRestore(); // export #2 runs the normal mock flow
    fireEvent.click(button('Export…'));
    await vi.waitFor(() => expect(ui.U.videoExportBusy).toBe(true));
    expect(ui.U.videoExportOpen).toBe(true);

    // export #1 finishes late: the new dialog must stay open and busy
    finishFirst({ cancelled: true });
    await new Promise(r => setTimeout(r, 20));
    expect(ui.U.videoExportBusy).toBe(true);
    expect(ui.U.videoExportOpen).toBe(true);

    // export #2 finishes normally: everything winds down
    await vi.waitFor(() => expect(ui.U.videoExportOpen).toBe(false), { timeout: 5_000 });
    expect(ui.U.videoExportBusy).toBe(false);
  });
});
