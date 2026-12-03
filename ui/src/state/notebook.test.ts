import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';

// The lyrics notebook ("Notatnik"): typing is coalesced into one undo step, the page edits, and
// the crash-recovery draft that lives in localStorage.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));
const noop = () => {};
beforeAll(() => {
  const doc = { addEventListener: noop, removeEventListener: noop, querySelector: () => null, activeElement: null };
  vi.stubGlobal('window', { addEventListener: noop, removeEventListener: noop, innerWidth: 1600, innerHeight: 900, setTimeout, document: doc });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
});

let mock: MockBackend;
let store: typeof import('./store');
let ui: typeof import('./ui');
let edit: typeof import('./edit');
let NB: typeof import('./notebook');
const sync = () => syncEngine(mock, store, edit);
const pages = () => store.S.project.notebook?.pages ?? [];
const pageText = (id: number) => pages().find(p => p.id === id)?.text;

let saved: Record<string, string>;
beforeEach(async () => {
  vi.resetModules();
  saved = {};
  vi.stubGlobal('localStorage', { getItem: (k: string) => saved[k] ?? null, setItem: (k: string, v: string) => { saved[k] = v; }, removeItem: (k: string) => { delete saved[k]; } });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  NB = await import('./notebook');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

describe('the window and the pages', () => {
  it('F8 opens and closes the notebook', () => {
    NB.toggleNotebook();
    expect(NB.NB.open).toBe(true);
    NB.toggleNotebook();
    expect(NB.NB.open).toBe(false);
  });

  it('a new page is named after the count, selected, and its text can be typed', async () => {
    const id = NB.addPage();
    await sync();
    expect(NB.NB.page).toBe(id);
    expect(pages().find(p => p.id === id)!.name).toBe('Page 1');

    NB.typeText(id, 'First verse');
    NB.flushNotebook();
    await sync();
    expect(pageText(id)).toBe('First verse');
  });

  it('renaming trims, and an empty or unchanged name is not an edit', async () => {
    const id = NB.addPage();
    await sync();
    const before = store.plain(pages());
    NB.renamePage(id, '  Chorus ideas  ');
    await sync();
    expect(pages().find(p => p.id === id)!.name).toBe('Chorus ideas');

    const after = store.plain(pages());
    NB.renamePage(id, 'Chorus ideas');
    NB.renamePage(id, '   ');
    expect(store.plain(pages())).toEqual(after);
    void before;
  });

  it('the start bar is clamped into 1..9999 and changing it is said', async () => {
    const id = NB.addPage();
    await sync();
    NB.setStartBar(id, 0);
    expect(pages().find(p => p.id === id)!.startBar).toBe(1);
    NB.setStartBar(id, 12);
    await sync();
    expect(pages().find(p => p.id === id)!.startBar).toBe(12);
    expect(ui.U.readout).toContain('12');
    NB.setStartBar(id, 12); // unchanged: nothing
    NB.setStartBar(id, Number.NaN); // not a number: nothing
    expect(pages().find(p => p.id === id)!.startBar).toBe(12);
  });

  it('deleting the selected page moves the selection to a neighbour and says which went', async () => {
    const a = NB.addPage();
    NB.addPage();
    await sync();
    NB.deletePage(a);
    await sync();
    expect(pages().some(p => p.id === a)).toBe(false);
    expect(pages().some(p => p.id === NB.NB.page), 'a neighbour is selected').toBe(true);
    expect(ui.U.readout).toContain('Page 1');
  });

  it('reordering pages moves one to the place of another', async () => {
    const a = NB.addPage(), b = NB.addPage();
    await sync();
    NB.reorderPage(a, 1);
    await sync();
    expect(pages().map(p => p.id)).toEqual([b, a]);
  });

  it('selecting a page flushes the draft of the one left', async () => {
    const a = NB.addPage();
    NB.addPage(); // selects the new page
    NB.typeText(a, 'draft that must land'); // the draft belongs to a page that is no longer shown
    NB.selectPage(a);
    await sync();
    expect(pageText(a), 'the draft became an edit on switch').toBe('draft that must land');
    expect(NB.pendingText(a)).toBeNull();
  });
});

describe('the crash-recovery draft', () => {
  it('typing keeps a copy in localStorage until it is saved, and a fresh open puts it back', async () => {
    const id = NB.addPage();
    await sync();
    NB.markSaved(); // the baseline: the notebook as it is now
    NB.typeText(id, 'only typed, never saved');
    NB.writeBackup();
    expect(Object.keys(saved).some(k => k.startsWith('wave.notebook.backup:')), 'the draft is kept').toBe(true);

    // a fresh app: the same project opens (same path-less baseline), the draft comes back
    expect(NB.restoreBackup()).toBe(true);
    await sync();
    expect(pageText(id)).toBe('only typed, never saved');
    expect(ui.U.readout).toContain('restored');

    // now that the notebook holds the text, there is nothing left to restore
    expect(NB.restoreBackup()).toBe(false);
  });

  it('a backup for a different notebook baseline is not restored', async () => {
    // the backup of THIS project (the one beforeEach opened), so the stale baseline is the only reason for false
    saved[`wave.notebook.backup:${store.S.path}`] = JSON.stringify({ base: 'stale-hash', nb: { pages: [] }, t: Date.now() });
    expect(NB.restoreBackup()).toBe(false);
  });

  it('the window keeps its geometry inside the screen', () => {
    NB.setNB('geom', { w: 99999, h: 10, x: -9999, y: 99999 });
    NB.fitGeom();
    const g = NB.NB.geom;
    expect(g.w).toBeLessThanOrEqual(1600 - 20);
    expect(g.h).toBeGreaterThanOrEqual(240);
    expect(g.x).toBeGreaterThanOrEqual(80 - g.w);
    expect(g.y).toBeLessThanOrEqual(900 - 40);
  });
});
