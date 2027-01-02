// Regression tests for #692 (Channel Rack Rename channel & Cut notes),
// #693 (Playlist toggle & compact floating Channel Rack), and
// #695 (Toolbar live chord readout & Pattern/Song Key order).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render } from '@solidjs/testing-library';
import type { MockBackend } from '../api/mock';
import type { MenuItem } from '../state/ui';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let acts: typeof import('../state/actions');
let pat: typeof import('../state/pattern');
let dock: typeof import('../state/docking');
let tk: typeof import('../state/typingKeys');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  acts = await import('../state/actions');
  pat = await import('../state/pattern');
  dock = await import('../state/docking');
  tk = await import('../state/typingKeys');
  await syncEngine(mock, store, edit);
  ui.setU({ menu: null, playlistOpen: true, mixView: false, rackWin: null, rackFloat: null });
  tk.releaseAll();
  tk.setTypingOn(false);
}, 30000);

afterEach(() => {
  tk.releaseAll();
  tk.setTypingOn(false);
  vi.restoreAllMocks();
});

describe('#692 Channel Rack context menu', () => {
  it('exposes Rename channel (without hijacking F2) alongside the title pencil, and Cut notes next to Copy/Paste', async () => {
    const { ChannelRack } = await import('./ChannelRack');
    pat.openRack();
    const { unmount } = render(() => <ChannelRack z={1} />);
    await settle();

    const pt = pat.curPat()!;
    const chWithNotes = store.S.project.channels!.find(c => pt.notes.some(n => n.ch === c.id))!;
    const otherCh = store.S.project.channels!.find(c => c.id !== chWithNotes.id)!;
    const origNotes = pt.notes.filter(n => n.ch === chWithNotes.id);
    const otherOrigCount = pt.notes.filter(n => n.ch === otherCh.id).length;
    expect(origNotes.length).toBeGreaterThan(0);

    // Open channel context menu on a channel that has notes
    const row = document.querySelector<HTMLElement>(`.rackwin [data-ch="${chWithNotes.id}"]`)!;
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
    await settle();

    const items = ui.U.menu!.items;
    const title = items.find(i => i.t === 'title') as Extract<MenuItem, { t: 'title' }>;
    expect(title?.rename?.label).toBe('Rename channel…');

    const renameItem = items.find(i => i.t === 'item' && i.label === 'Rename channel…') as Extract<MenuItem, { t: 'item' }>;
    expect(renameItem).toBeTruthy();
    expect(renameItem.kbd).toBeUndefined();

    const cutIdx = items.findIndex(i => i.t === 'item' && i.label === 'Cut notes');
    const copyIdx = items.findIndex(i => i.t === 'item' && i.label === 'Copy notes');
    const pasteIdx = items.findIndex(i => i.t === 'item' && i.label === 'Paste notes');
    const clearIdx = items.findIndex(i => i.t === 'item' && i.label === 'Clear');
    expect(cutIdx).toBeGreaterThan(-1);
    expect(copyIdx).toBe(cutIdx + 1);
    expect(pasteIdx).toBe(copyIdx + 1);
    expect(clearIdx).toBeGreaterThan(pasteIdx);

    const cutItem = items[cutIdx] as Extract<MenuItem, { t: 'item' }>;
    expect(cutItem.kbd).toBe('Ctrl+X');
    expect(cutItem.disabled).toBe(false);

    // Cut notes removes only clicked channel's notes in one undoable edit
    cutItem.act();
    await edit.enqueue(async () => {});
    await syncEngine(mock, store, edit);
    await settle();
    expect(pat.curPat()!.notes.filter(n => n.ch === chWithNotes.id).length).toBe(0);
    expect(pat.curPat()!.notes.filter(n => n.ch === otherCh.id).length).toBe(otherOrigCount);

    // On a now-empty channel, Cut notes is disabled while Paste notes is enabled
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
    await settle();
    const emptyCut = ui.U.menu!.items.find(i => i.t === 'item' && i.label === 'Cut notes') as Extract<MenuItem, { t: 'item' }>;
    const pasteAfterCut = ui.U.menu!.items.find(i => i.t === 'item' && i.label === 'Paste notes') as Extract<MenuItem, { t: 'item' }>;
    expect(emptyCut.disabled).toBe(true);
    expect(pasteAfterCut.disabled).toBe(false);

    // One Undo restores the cut notes
    await acts.undo();
    await syncEngine(mock, store, edit);
    await settle();
    expect(pat.curPat()!.notes.filter(n => n.ch === chWithNotes.id).length).toBe(origNotes.length);

    // Paste onto another channel works
    const otherRow = document.querySelector<HTMLElement>(`.rackwin [data-ch="${otherCh.id}"]`)!;
    otherRow.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 80 }));
    await settle();
    const pasteOther = ui.U.menu!.items.find(i => i.t === 'item' && i.label === 'Paste notes') as Extract<MenuItem, { t: 'item' }>;
    pasteOther.act();
    await edit.enqueue(async () => {});
    await syncEngine(mock, store, edit);
    await settle();
    expect(pat.curPat()!.notes.filter(n => n.ch === otherCh.id).length).toBe(origNotes.length);

    // Explicit Rename channel item routes to the existing rename menu and updates the channel name
    renameItem.act();
    await settle();
    const renameBox = ui.U.menu!.items.find(i => i.t === 'rename') as Extract<MenuItem, { t: 'rename' }>;
    expect(renameBox?.value).toBe(chWithNotes.name);
    renameBox.done('Sub Kick');
    await edit.enqueue(async () => {});
    await syncEngine(mock, store, edit);
    expect(store.S.project.channels!.find(c => c.id === chWithNotes.id)?.name).toBe('Sub Kick');

    unmount();
  });
});

describe('#693 Playlist toggle & compact floating Channel Rack', () => {
  it('toggles Playlist visibility with a quiet backdrop without altering arrangement clips, and resetLayout restores it', async () => {
    const clipsBefore = store.S.project.clips.length;
    expect(ui.U.playlistOpen).toBe(true);

    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(false);
    expect(store.S.project.clips.length).toBe(clipsBefore);

    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(true);

    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(false);
    dock.resetLayout();
    expect(ui.U.playlistOpen).toBe(true);
  });

  it('preserves a compact floating Channel Rack geometry across mount/close/reopen while keeping docked RACK_MIN_W at 480', async () => {
    const { ChannelRack } = await import('./ChannelRack');
    expect(pat.RACK_MIN_W).toBe(480);
    expect(pat.RACK_FLOAT_MIN_W).toBe(320);
    expect(pat.RACK_FLOAT_MIN_H).toBe(148);

    ui.setU('rackFloat', { x: 40, y: 80, w: 320, h: 148 });
    pat.openRack();
    const { unmount } = render(() => <ChannelRack z={1} />);
    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
    await settle();
    expect(ui.U.rackWin?.w).toBe(320);
    expect(ui.U.rackWin?.h).toBe(148);

    unmount();
    pat.closeRack();
    expect(ui.U.rackFloat?.w).toBe(320);
    expect(ui.U.rackFloat?.h).toBe(148);
  });

  it('switches workspace backdrop presets, custom photo, and music-reactive toggle via right-click menu', async () => {
    const { PlaylistBackdrop } = await import('./PlaylistBackdrop');
    const { prefs, setPref } = await import('../state/prefs');
    const { backdropImage, setBackdropImage } = await import('../state/backdropImage');

    setBackdropImage(null);
    setPref('backdrop', 'dots');
    setPref('backdropReact', true);

    const { unmount } = render(() => <PlaylistBackdrop />);
    await settle();

    const bd = document.querySelector<HTMLElement>('[data-playlist-backdrop]')!;
    expect(bd.dataset.backdropStyle).toBe('dots');

    // Right-click menu lists presets, React to music, and Show Playlist
    bd.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }));
    await settle();
    const items = ui.U.menu!.items;
    const aurora = items.find(i => i.t === 'item' && i.label === 'Soft glow') as Extract<MenuItem, { t: 'item' }>;
    const mesh = items.find(i => i.t === 'item' && i.label === 'Harmonic mesh') as Extract<MenuItem, { t: 'item' }>;
    const songmap = items.find(i => i.t === 'item' && i.label === 'Song map') as Extract<MenuItem, { t: 'item' }>;
    const halo = items.find(i => i.t === 'item' && i.label === 'Note halo') as Extract<MenuItem, { t: 'item' }>;
    const stage = items.find(i => i.t === 'item' && i.label === 'Mix stage') as Extract<MenuItem, { t: 'item' }>;
    const customize = items.find(i => i.t === 'item' && i.label === 'Customize background…') as Extract<MenuItem, { t: 'item' }>;
    const react = items.find(i => i.t === 'item' && i.label === 'React to music') as Extract<MenuItem, { t: 'item' }>;
    expect(aurora && mesh && songmap && halo && stage && customize && react).toBeTruthy();

    aurora.act();
    await settle();
    expect(prefs().backdrop).toBe('aurora');
    expect(bd.dataset.backdropStyle).toBe('aurora');
    expect(bd.querySelector('.pl-backdrop-aurora')).toBeTruthy();

    mesh.act();
    await settle();
    expect(prefs().backdrop).toBe('constellation');
    expect(bd.querySelector('.pl-backdrop-cv')).toBeTruthy();

    songmap.act();
    await settle();
    expect(prefs().backdrop).toBe('songmap');
    expect(bd.querySelector('.pl-backdrop-cv')).toBeTruthy();

    halo.act();
    await settle();
    expect(prefs().backdrop).toBe('harmony');
    expect(bd.querySelector('.pl-backdrop-cv')).toBeTruthy();

    stage.act();
    await settle();
    expect(prefs().backdrop).toBe('stage');
    expect(bd.querySelector('.pl-backdrop-cv')).toBeTruthy();

    // Customize background… opens the panel; Escape closes it
    customize.act();
    await settle();
    const panel = document.querySelector<HTMLElement>('.bdpanel')!;
    expect(panel).toBeTruthy();
    const tile = panel.querySelector<HTMLElement>('[data-backdrop-tile="keys"]')!;
    tile.click();
    await settle();
    expect(prefs().backdrop).toBe('keys');
    expect(tile.getAttribute('aria-checked')).toBe('true');
    panel.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await settle();
    expect(document.querySelector('.bdpanel')).toBeNull();

    react.act();
    await settle();
    expect(prefs().backdropReact).toBe(false);

    // Custom photo: invalid URL rejected, valid data URL accepted and rendered
    expect(setBackdropImage('https://example.com/nope.png')).toBe(false);
    const tinyPng = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
    expect(setBackdropImage(tinyPng)).toBe(true);
    expect(backdropImage()).toBe(tinyPng);
    setPref('backdrop', 'image');
    await settle();
    expect(bd.dataset.backdropStyle).toBe('image');
    expect(bd.querySelector('.pl-backdrop-img')).toBeTruthy();

    // Clearing custom photo falls back cleanly
    setBackdropImage(null);
    setPref('backdrop', 'dots');
    setPref('backdropReact', true);
    unmount();
  });
});

describe('#695 Toolbar live chord readout & Pattern/Song Key order', () => {
  it('places Pattern selector before Song Key, shows live Cmadd9 on typing piano, and clears on release and panic', async () => {
    const { Toolbar } = await import('./Toolbar');
    const { unmount } = render(() => <Toolbar />);
    await settle();

    // Pattern selector appears before Song Key in DOM order
    const patBtn = document.querySelector('.patselbtn')!;
    const keyBadge = document.querySelector('.keybadge')!;
    expect(patBtn).toBeTruthy();
    expect(keyBadge).toBeTruthy();
    expect(patBtn.compareDocumentPosition(keyBadge) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // Playlist toggle button is in the toolbar panelstrip
    const plBtn = document.querySelector<HTMLButtonElement>('.panelstrip .plbtn')!;
    expect(plBtn).toBeTruthy();
    expect(plBtn.getAttribute('aria-pressed')).toBe('true');
    plBtn.click();
    await settle();
    expect(ui.U.playlistOpen).toBe(false);
    expect(plBtn.getAttribute('aria-pressed')).toBe('false');
    plBtn.click();
    await settle();
    expect(ui.U.playlistOpen).toBe(true);

    // Live chord readout on typing piano: C4 (KeyZ=60), D#4 (KeyD=63), G4 (KeyB=67), D5 (KeyW=74) -> Cmadd9
    const ch = store.S.project.channels![0].id;
    tk.setTypingOn(true);
    const down = (code: string) => tk.typingDown(new KeyboardEvent('keydown', { code }), () => ch);
    const up = (code: string) => tk.typingUp(new KeyboardEvent('keyup', { code }));

    // the keys are drawn once the whole chord is in (notesFirst)
    const drawn = async () => { await new Promise(r => setTimeout(r, 40)); await settle(); };

    expect(document.querySelector('[data-chord-chip]')).toBeNull();
    down('KeyZ'); down('KeyD'); down('KeyB'); down('KeyW');
    await drawn();
    const chip = document.querySelector<HTMLElement>('[data-chord-chip]');
    expect(chip).toBeTruthy();
    expect(chip!.textContent).toContain('Cmadd9');

    // Panic (silence) clears held notes and the chip immediately
    await acts.silence();
    await settle();
    expect(tk.typingHeld()).toEqual([]);
    expect(document.querySelector('[data-chord-chip]')).toBeNull();

    // Unnamed cluster pressed highest-first (D5, C4, C#4) still displays lowest note (C4+2)
    down('KeyW'); down('KeyZ'); down('KeyS');
    await drawn();
    expect(document.querySelector('[data-chord-chip]')?.textContent).toContain('C4+2');
    up('KeyW'); up('KeyZ'); up('KeyS');
    await drawn();
    expect(document.querySelector('[data-chord-chip]')).toBeNull();

    // Releasing keys clears the chip as well
    down('KeyZ'); down('KeyC'); down('KeyB'); // C4, E4, G4 -> C
    await drawn();
    expect(document.querySelector('[data-chord-chip]')?.textContent).toContain('C');
    up('KeyZ'); up('KeyC'); up('KeyB');
    await drawn();
    expect(document.querySelector('[data-chord-chip]')).toBeNull();

    unmount();
  });
});
