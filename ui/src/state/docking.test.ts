import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { edgeTarget } from '../lib/dock';
import { syncEngine } from '../test/engine';
import { t } from '../lib/i18n';

// Docking the Channel Rack, the Piano roll and the Mixer: the dock button and its menu, the
// no-ops (already floating, already on that edge), and the reset to the first-launch layout.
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
let D: typeof import('./docking');
const sync = () => syncEngine(mock, store, edit);

beforeEach(async () => {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  edit = await import('./edit');
  store = await import('./store');
  ui = await import('./ui');
  D = await import('./docking');
  await mock.on('state', edit.onStateEvent);
  await mock.projectOpen();
  await sync();
});
afterEach(() => {
  mock.dispose(); // the backend's interval outlives resetModules otherwise
});

const dockedAt = (id: 'rack' | 'roll' | 'mix') => (['left', 'right', 'bottom'] as const).some(e => ui.U.dock[e].some(s => s.some(p => p.id === id)));

describe('dockPane', () => {
  it('docks the Channel Rack to the left edge, shows it and says where it went', () => {
    D.dockPane('rack', edgeTarget(ui.U.dock, 'rack', 'left', false));
    expect(dockedAt('rack')).toBe(true);
    expect(ui.U.rackWin, 'docking shows the pane').toBeTruthy();
    expect(ui.U.readout).toContain('left');
  });
});

describe('floatPane', () => {
  it('an already floating pane is a no-op: nothing is said, nothing moves', () => {
    expect(dockedAt('rack')).toBe(false); // first launch: the rack floats
    const before = ui.U.dock;
    D.floatPane('rack');
    expect(ui.U.dock).toBe(before);
  });

  it('a docked Mixer floats off, remembering where it was docked', () => {
    expect(dockedAt('mix')).toBe(true); // first launch: the Mixer is docked at the bottom
    D.floatPane('mix');
    expect(dockedAt('mix')).toBe(false);
    expect(ui.U.mixMin, 'floating shows the window').toBe(false);
    expect(ui.U.dockHome.mix).toMatchObject({ edge: 'bottom', outer: true });
    expect(ui.U.readout).toContain('Mixer');
  });
});

describe('dockPaneTo', () => {
  it('a pane already on that edge is not moved again, only shown if it was hidden', () => {
    ui.setU('mixMin', true); // docked, hidden
    D.dockPaneTo('mix', 'bottom');
    expect(ui.U.mixMin, 'shown instead of re-docked').toBe(false);
    const layout = ui.U.dock;
    expect(layout.bottom.some(s => s.some(p => p.id === 'mix'))).toBe(true);
  });

  it('a pane not on that edge docks there', () => {
    D.dockPaneTo('rack', 'right');
    expect(ui.U.dock.right.some(s => s.some(p => p.id === 'rack'))).toBe(true);
  });
});

describe('toggleDock (the title bar\u2019s dock button)', () => {
  it('a docked pane floats; clicking again docks it back where it was', () => {
    D.toggleDock('mix');
    expect(dockedAt('mix')).toBe(false);
    D.toggleDock('mix');
    expect(dockedAt('mix')).toBe(true);
    expect(ui.U.readout).toContain('bottom');
  });
});

describe('resetLayout', () => {
  it('puts back the first-launch layout and says so', () => {
    D.dockPane('rack', edgeTarget(ui.U.dock, 'rack', 'left', false));
    D.resetLayout();
    expect(dockedAt('rack')).toBe(false);
    expect(dockedAt('mix')).toBe(true);
    expect(ui.U.mixMin).toBe(false);
    expect(ui.U.readout).toContain('layout');
  });
});

describe('dockMenu', () => {
  it('marks the edge the pane is on, and offers float for a docked pane', () => {
    const items = D.dockMenu('mix'); // docked at the bottom
    const labels = items.map(i => (i.t === 'item' ? i.label : ''));
    const checked = (label: string) => (items.find(i => i.t === 'item' && i.label === label) as { checked?: boolean } | undefined)?.checked;
    expect(checked(labels[2]), 'its own edge is checked').toBe(true);
    expect(items.find(i => i.t === 'item' && /float/i.test(i.label) && !(i as { checked?: boolean }).checked), 'the float item is unchecked').toBeTruthy();
  });

  it('the Channel Rack\u2019s menu has the automatic height toggle, and flipping it is said', () => {
    const items = D.dockMenu('rack');
    const autoH = items.find(i => i.t === 'item' && i.label === t('b.dk.autoH'));
    expect(autoH).toBeTruthy();
    (autoH as { act: () => void }).act();
    expect(ui.U.readout).toMatch(/height|wysoko/);
  });
});

describe('dockTip and paneDock (the button\u2019s glyph and tooltip)', () => {
  it('a docked pane offers to float; a floating one offers to dock where it was', () => {
    expect(D.paneDock('mix').docked, 'the Mixer starts docked').toBe(true);
    expect(D.dockTip('mix')).not.toBe(D.dockTip('rack')); // the rack floats: it gets the dock-to tip
    D.floatPane('mix');
    expect(D.paneDock('mix').docked).toBe(false);
    expect(D.paneDock('mix').tip, 'the tip names the edge it docks back to (its home)').toContain('bottom');
  });
});

describe('openDockMenu (right-click on a title bar)', () => {
  const click = (target: unknown) => ({ clientX: 10, clientY: 10, preventDefault: noop, stopPropagation: noop, target }) as unknown as MouseEvent;

  it('opens the pane\u2019s menu with the dock places and any registered extras', () => {
    D.setPaneMenuExtra('mix', () => [{ t: 'item', label: 'Strip sizes', act: () => {} }]);
    D.openDockMenu(click({ closest: () => null }), 'mix');
    expect(ui.U.menu).toBeTruthy();
    const labels = ui.U.menu!.items.map(i => i.t === 'item' ? i.label : i.t === 'title' ? i.label : i.t);
    expect(labels[0], 'the pane\u2019s name titles the menu').toBe('Mixer');
    expect(labels).toContain('Strip sizes');
    expect(labels).toContain('Float as a window');
  });

  it('a click on a control of the title bar does not open the menu', () => {
    ui.setU('menu', null); // the menu from the previous test must not mask an early return
    D.openDockMenu(click({ closest: (sel: string) => (sel.includes('button') ? {} : null) }), 'mix');
    expect(ui.U.menu).toBeNull();
  });
});

describe('paneHeadDown guards', () => {
  it('a non-left button never starts a drag (no dock guides appear)', async () => {
    D.paneHeadDown({ button: 2, clientX: 0, clientY: 0, target: { closest: () => null }, preventDefault: noop } as unknown as PointerEvent, 'rack');
    expect((await import('./docking')).guides()).toBeNull();
  });

  it('a press on a control of the title bar never starts a drag', async () => {
    D.paneHeadDown({ button: 0, clientX: 0, clientY: 0, target: { closest: () => ({}) }, preventDefault: noop } as unknown as PointerEvent, 'rack');
    expect((await import('./docking')).guides()).toBeNull();
  });
});
