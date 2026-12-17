// The Playlist as a window (views/PlaylistWindow, state/docking): maximized by default, floating,
// docked — one Playlist moved between the places, with the clip keys still its own.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render } from '@solidjs/testing-library';
import { Show } from 'solid-js';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';
import { defaultDock, defaultHomes } from '../lib/dock';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');
let dock: typeof import('../state/docking');
let wo: typeof import('../state/winOrder');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  dock = await import('../state/docking');
  wo = await import('../state/winOrder');
  await syncEngine(mock, store, edit);
  ui.setU({
    menu: null, playlistOpen: true, mixView: false, mixMin: true, dock: defaultDock(), dockHome: defaultHomes(), detached: [],
    plMax: true, plWin: { x: 0, y: 0, w: 0, h: 0, z: 0 }, plugs: [], plugsHidden: false, rackWin: null, rollWin: null,
  });
}, 30000);
afterEach(() => vi.restoreAllMocks());

const where = () => {
  const h = document.querySelector('.plhost');
  return h?.closest('.dockpane') ? 'dock' : h?.closest('.plwin') ? 'float' : h?.closest('.plinner') ? 'center' : 'none';
};

describe('the Playlist as a window', () => {
  it('is maximized by default and goes floating, docked and back like the other windows', () => {
    expect(dock.plCentered()).toBe(true);
    expect(ui.plFloats()).toBe(false);

    // restore: a window fitted to the work area, in front of every other window
    dock.togglePlMax();
    expect(ui.U.plMax).toBe(false);
    expect(ui.plFloating()).toBe(true);
    expect(ui.U.plWin.w).toBeGreaterThanOrEqual(dock.PL_FLOAT_MIN.w);
    expect(ui.U.plWin.z).toBe(ui.U.zTop);
    expect(wo.topFloating()?.kind).toBe('pl');

    // the dock button docks it where it goes home (the bottom edge, beside the work area)
    dock.toggleDock('pl');
    expect(ui.docked('pl')).toBe(true);
    expect(ui.U.dock.bottom[0][0].id).toBe('pl');
    expect(ui.plFloating()).toBe(false);

    // maximize from the dock: out of the strip, filling the work area again; its dock place is remembered
    dock.togglePlMax();
    expect(ui.docked('pl')).toBe(false);
    expect(dock.plCentered()).toBe(true);
    expect(ui.U.dockHome.pl.edge).toBe('bottom');

    // the dock menu has no Detached row for it, but a Maximized one (checked) instead
    const rows = dock.dockMenu('pl').map(m => ('label' in m ? m.label : ''));
    expect(rows).toContain('Maximized (fills the work area)');
    expect(rows).not.toContain('Detached (own window)');

    // View → Reset window layout maximizes it
    dock.floatPlaylist();
    dock.resetLayout();
    expect(dock.plCentered()).toBe(true);
  });

  it('the toolbar button brings a floating Playlist behind another window to the front before it hides it', () => {
    dock.floatPlaylist();
    const z = ui.U.zTop + 1;
    // the floating Mixer in front
    ui.setU({ zTop: z, mixMin: false, dock: { left: [], right: [], bottom: [] }, mixWin: { ...ui.U.mixWin, z } });
    expect(wo.topFloating()?.kind).toBe('mix');
    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(true);
    expect(wo.topFloating()?.kind).toBe('pl');
    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(false);
    dock.togglePlaylist();
    expect(ui.U.playlistOpen).toBe(true);
    expect(ui.plFloating()).toBe(true);
  });

  it('keeps one Playlist that moves between the work area, the window and the dock, with its keys reaching the app', async () => {
    const { Workspace } = await import('./PatDock');
    const { PlaylistFrame } = await import('./PlaylistWindow');
    const { unmount } = render(() => (
      <div class="stage">
        <Workspace />
        <Show when={ui.plFloating()}><PlaylistFrame z={5} /></Show>
      </div>
    ));
    await settle();
    const first = document.querySelector('.plhost');
    expect(where()).toBe('center');
    expect(document.querySelector('.pl-backdrop')).toBeNull();

    dock.floatPlaylist();
    await settle();
    expect(where()).toBe('float');
    expect(document.querySelector('.plhost')).toBe(first); // moved, not built again
    expect(document.querySelector('.pl-backdrop')).not.toBeNull(); // the work area shows the backdrop behind it
    expect(document.querySelector('.plgrip')!.getAttribute('aria-label')).toBe('Playlist'); // the handle names the window

    // the tools row's own gaps grab the window like the handle: a double-click there maximizes it and
    // back; one on a tool inside the row does not
    const bar = () => document.querySelector<HTMLElement>('.plwin .ovrow.tools.plbar')!;
    bar().querySelector('.pltools')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(ui.U.plMax).toBe(false);
    bar().dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(ui.U.plMax).toBe(true);
    dock.togglePlMax();
    await settle();
    expect(where()).toBe('float');

    // Delete pressed in the floating Playlist goes on to the app's clip keys (no window guard stops it)
    const seen: string[] = [];
    const onKey = (e: KeyboardEvent) => seen.push(e.key);
    document.addEventListener('keydown', onKey);
    document.querySelector('.plwin')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true }));
    document.removeEventListener('keydown', onKey);
    expect(seen).toEqual(['Delete']);

    dock.dockPaneTo('pl', 'right');
    await settle();
    expect(where()).toBe('dock');
    expect(document.querySelector('.plhost')).toBe(first);

    // hidden while docked: it waits in the work area, laid out but not drawn
    dock.closePlaylist();
    await settle();
    expect(where()).toBe('center');
    expect(document.querySelector('.plinner')!.classList.contains('away')).toBe(true);

    dock.maximizePlaylist();
    await settle();
    expect(where()).toBe('center');
    expect(document.querySelector('.plinner')!.classList.contains('away')).toBe(false);
    expect(document.querySelector('.plhost')).toBe(first);
    unmount();
  }, 30000);

  it('remembers its place and floating size across a restart', async () => {
    const { parseLayout } = await import('../lib/layout');
    const p = parseLayout(JSON.stringify({ plMax: false, plFloat: { x: 50, y: 80, w: 900, h: 500 }, detached: ['pl', 'mix'], dock: { right: [[{ id: 'pl', share: 1 }]] } }));
    expect(p.plMax).toBe(false);
    expect(p.plWin).toEqual({ x: 50, y: 80, w: 900, h: 500, z: 0 });
    expect(p.detached).toEqual(['mix']); // the Playlist has no detached form
    expect(p.dock?.right[0][0].id).toBe('pl');
  });
});
