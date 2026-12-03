// @vitest-environment jsdom
// "Missing audio": a moved file shows its row with the old path, Locate relinks one picked file,
// a folder search relinks every unambiguous match at once, an ambiguous search offers candidates,
// a cancelled search touches nothing, and "Later" closes without touching the project. Each case
// plants its own file, because the fake disk's moved map and the project live on for the file.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTask, settle } from '../test/settle';
import { resetDblCheck } from '../ui/drag';
import { t } from '../lib/i18n';
import type { Id } from '../api/types';
import type { MockBackend } from '../api/mock';

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let view: typeof import('./MissingAudio');
let n = 0;

/** Mirrors the engine's state into the store (what a `state` event carries), bounded. */
const sync = async (probe?: () => void) =>
  await vi.waitFor(async () => {
    await nextTask(); await edit.settled();
    store.replaceState(await mock.getState());
    settle();
    if (probe) probe();
  }, { timeout: 5000, interval: 25 });

/** Imports a fresh audio file and moves it on the fake disk, so its source goes missing. */
const seedMissing = async (targets: string[]): Promise<{ id: Id; oldPath: string }> => {
  const oldPath = `C:/Music/Take ${++n}.wav`;
  await mock.importAudio({ paths: [oldPath], track: 0, beat: 0 });
  mock.simulateMovedFiles({ [oldPath]: targets });
  store.replaceState(await mock.getState());
  settle();
  return { id: store.S.project.sources.find(s => s.path === oldPath)!.id, oldPath };
};

const open = async () => {
  ui.setU('missingOpen', true);
  const r = render(() => view.MissingAudio());
  await settle();
  return r;
};
const row = () => document.querySelector('.misslist li');
const btnOf = (text: string) => [...document.querySelectorAll('button')].find(b => b.textContent === text)!;
const engineSource = async (id: Id) => (await mock.getState()).project.sources.find(s => s.id === id)!;

beforeEach(async () => {
  localStorage.clear();
  resetDblCheck();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  view = await import('./MissingAudio');
  await mock.projectOpen();
  mock.nextPick = 'D:/Backup';
  await sync();
});

afterEach(async () => {
  ui.setU('missingOpen', false);
  cleanup();
  await sync();
});

describe('Missing audio dialog', () => {
  it('a moved file shows a row with its name, its old path and what still uses it', async () => {
    const { oldPath } = await seedMissing(['D:/Backup/Take 1.wav']);
    await open();
    expect(row()!.textContent).toContain('Take 1');
    expect(row()!.textContent).toContain(oldPath);
    expect(row()!.textContent).toContain(t('d.miss.clips', { n: 1 })); // a Playlist clip still uses it
    expect(row()!.querySelector('.misspath')!.getAttribute('title')).toContain('file not found');
  });

  it('with nothing missing, the dialog says everything was found', async () => {
    await open();
    expect(document.querySelector('.misslist')).toBeNull();
    expect(document.body.textContent).toContain(t('d.miss.allFound'));
    expect(btnOf(t('d.miss.done'))).toBeTruthy();
  });

  it('Locate relinks the picked file; the engine\u2019s source follows the new path', async () => {
    const { id } = await seedMissing(['D:/Backup/Take 2.wav']);
    mock.nextPick = 'D:/Backup/Take 2.wav';
    await open();
    fireEvent.click(btnOf(t('d.miss.locate')));
    // the engine relinked; the store is left alone so the dialog keeps its status line
    await vi.waitFor(async () => { await nextTask(); expect((await engineSource(id)).path).toBe('D:/Backup/Take 2.wav'); },
      { timeout: 5000, interval: 25 });
    expect(document.querySelector('.missstatus')!.textContent).toContain(t('d.miss.one', { name: 'Take 2' }));
    await sync(() => { expect(row()).toBeNull(); }); // the store's missing map follows the state event
  });

  it('a folder search relinks every unambiguous match at once', async () => {
    const { id } = await seedMissing(['D:/Backup/Take 3.wav']);
    await open();
    fireEvent.click(btnOf(t('d.miss.search')));
    await vi.waitFor(async () => { await nextTask(); expect((await engineSource(id)).path).toBe('D:/Backup/Take 3.wav'); },
      { timeout: 5000, interval: 25 });
    expect(document.querySelector('.missstatus')!.textContent).toContain(t('d.miss.sum.relinked', { n: 1 }));
    await sync(() => { expect(row()).toBeNull(); });
  });

  it('a search with several matches offers them; picking one relinks it', async () => {
    const { id } = await seedMissing(['D:/Alt/Take 4.wav', 'D:/Backup/Take 4.wav']);
    mock.nextPick = 'D:/'; // a folder wide enough to hold both matches
    await open();
    fireEvent.click(btnOf(t('d.miss.search')));
    await sync(() => { expect(row()!.textContent).toContain(t('d.miss.pick', { n: 2 })); });
    expect(row()!.textContent).toContain('D:/Backup/Take 4.wav');
    const use = [...row()!.querySelectorAll('button')].find(b => b.textContent === t('d.miss.use') &&
      b.closest('li')!.textContent!.includes('Backup'))!;
    fireEvent.click(use);
    await vi.waitFor(async () => { await nextTask(); expect((await engineSource(id)).path).toBe('D:/Backup/Take 4.wav'); },
      { timeout: 5000, interval: 25 });
    expect(document.querySelector('.missstatus')!.textContent).toContain(t('d.miss.one', { name: 'Take 4' }));
    await sync(() => { expect(row()).toBeNull(); });
  });

  it('a search with no match marks the row as not found', async () => {
    await seedMissing([]); // the file was deleted: nothing anywhere to relink to
    await open();
    fireEvent.click(btnOf(t('d.miss.search')));
    await sync(() => { expect(row()!.textContent).toContain(t('d.miss.notFound')); });
  });

  it('a cancelled folder search changes nothing', async () => {
    const { id, oldPath } = await seedMissing(['D:/Backup/Take 5.wav']);
    const rev = (await mock.getState()).revision;
    mock.dismissNextDialog = true; // the folder dialog comes back cancelled
    await open();
    fireEvent.click(btnOf(t('d.miss.search')));
    await sync();
    expect(row()).toBeTruthy();
    expect((await engineSource(id)).path).toBe(oldPath);
    expect((await mock.getState()).revision).toBe(rev);
    expect(document.querySelector('.missstatus')).toBeNull();
  });

  it('Later closes the dialog without touching the project', async () => {
    await seedMissing(['D:/Backup/Take 6.wav']);
    const rev = (await mock.getState()).revision;
    await open();
    fireEvent.click(btnOf(t('d.miss.later')));
    await settle();
    expect(ui.U.missingOpen).toBe(false);
    expect(document.querySelector('[data-missing-dialog]')).toBeNull();
    expect((await mock.getState()).revision).toBe(rev);
  });
});
