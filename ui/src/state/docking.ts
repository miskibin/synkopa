// Docking the Channel Rack, the Piano roll, the Mixer and the Playlist (#90): to the left, right or bottom edge,
// beside or sharing a strip with another docked panel, or floating. The where is `lib/dock.ts`; this
// is the doing: the title bar's dock button and right-click menu, the View menu, and dragging a
// title bar to an edge or its dock guide, docked panels included (they float off first).
import { createSignal } from '../lib/reactive';
import { t, type TranslationKey } from '../lib/i18n';
import { clamp } from '../lib/format';
import {
  defaultDock, defaultHomes, defaultSizes, dockGuides, edgeAt, edgeTarget, EDGES, guideAt, homeOf, PANE_MIN, placePane, removePane,
  type DockTarget, type Edge, type Guide, type PaneId, type PaneRect, type Rect,
} from '../lib/dock';
import { sidebarDefaults } from '../lib/layout';
import { track } from '../ui/drag';
import type { MenuItem } from './ui';
import { detached, docked, openMenu, plFloating, plFloats, say, setU, tucked, U } from './ui';
import { topFloating } from './winOrder';
import { enterMixView, hideMixer, leaveMixView, mixFloated, mixFront, showMixer } from './mixView';
import { closeRack, closeRoll, curPat, fullArea, maximizeRoll, toggleRollMax, openRack, openRoll, patWinFloated, rackLeft, RACK_MIN_W, RACK_FRAME_X, rollMoved, stepW } from './pattern';
import { addDetached, bindPanes, removeDetached } from './detach';
import { rackDockFitWidth } from '../lib/rack';
import { prefs, setPref } from './prefs';
import { stepsOf } from '../lib/pattern';
import { isMobile } from './mobile';

const NAME: Record<PaneId, TranslationKey> = { rack: 'a.mn.rack', roll: 'a.mn.roll', mix: 'a.mn.mixer', history: 'a.mn.history', pl: 'a.mn.playlist' };
const WHERE: Record<Edge, TranslationKey> = { left: 'b.dk.atLeft', right: 'b.dk.atRight', bottom: 'b.dk.atBottom' };
export const paneName = (id: PaneId) => t(NAME[id]);

/** The panel is open (shown), docked or floating. */
export const paneOpen = (id: PaneId) => (id === 'rack' ? !!U.rackWin : id === 'roll' ? !!U.rollWin : id === 'history' ? U.historyOpen : id === 'pl' ? U.playlistOpen : !U.mixMin);
function showPane(id: PaneId) {
  if (id === 'rack') openRack(); else if (id === 'roll') openRoll(); else if (id === 'history') openHistory();
  else if (id === 'pl') openPlaylist();
  else showMixer();
}
/** Hide a panel, wherever it is (docked, floating, maximized). */
export function closePane(id: PaneId) {
  if (id === 'rack') closeRack(); else if (id === 'roll') closeRoll(); else if (id === 'history') closeHistory();
  else if (id === 'pl') closePlaylist();
  else hideMixer();
}
bindPanes({ open: paneOpen, close: closePane, name: paneName, dock: id => dockPaneTo(id, U.dockHome[id].edge) });

/** Dock `id` at `target` and show it. */
export function dockPane(id: PaneId, target: DockTarget) {
  leaveMixView();
  removeDetached(id);
  const l = placePane(U.dock, id, target);
  setU({ dock: l, dockHome: { ...U.dockHome, [id]: homeOf(l, id, U.dockHome[id]) } });
  say(t('b.dk.dockedAt', { name: paneName(id), where: t(WHERE[target.edge]) }));
  // after the message: opening can say why it cannot (no pattern, no channel)
  showPane(id);
}
/** Float `id` as a window (its dock place is remembered for the dock button). The history panel
 *  has no floating form: its dock button detaches it into a window of its own instead. */
export function floatPane(id: PaneId) {
  if (detached(id)) return attachPane(id);
  if (id === 'history') return detachPane(id);
  if (id === 'pl') return floatPlaylist();
  if (!docked(id)) return;
  leaveMixView();
  setU({ dockHome: { ...U.dockHome, [id]: homeOf(U.dock, id, U.dockHome[id]) }, dock: removePane(U.dock, id) });
  say(t('b.dk.floats', { name: paneName(id) }));
  if (id === 'mix') { if (U.mixMin) setU('mixMin', false); mixFloated(); }
  else if (paneOpen(id)) patWinFloated(id); else showPane(id);
}
/** Dock `id` to an edge (menus): where it was on that edge before, else beside the Playlist. A panel already on that edge stays where it is. */
export function dockPaneTo(id: PaneId, edge: Edge) {
  const f = U.dock[edge].some(s => s.some(p => p.id === id));
  if (f) { if (!paneOpen(id)) showPane(id); return; }
  const h = U.dockHome[id];
  dockPane(id, edgeTarget(U.dock, id, edge, h.edge === edge && h.outer));
}
/** The title bar's dock button: a docked panel floats, a floating one goes back to where it was docked, a detached one comes back into the main window. */
export function toggleDock(id: PaneId) {
  if (detached(id)) attachPane(id);
  else if (docked(id)) floatPane(id); else dockPaneTo(id, U.dockHome[id].edge);
}

/**
 * Detach `id` into a window of its own (FL Studio's Detached), shown: a docked panel leaves the
 * dock first (its place there is remembered for the dock button). The window opens where it was
 * last, on another monitor too (`state/detach.ts`).
 */
export function detachPane(id: PaneId) {
  if (detached(id)) { if (!paneOpen(id)) showPane(id); return; }
  leaveMixView();
  if (docked(id)) setU({ dockHome: { ...U.dockHome, [id]: homeOf(U.dock, id, U.dockHome[id]) }, dock: removePane(U.dock, id) });
  // said first: a window that cannot open says so in its place
  say(t('b.dk.detached', { name: paneName(id) }));
  addDetached(id);
  if (!paneOpen(id)) showPane(id);
}
/** Back into the main window as a floating window, kept on screen and in front (its detached window
 *  closes). The history panel has no floating form: it comes back docked where it was. */
export function attachPane(id: PaneId) {
  if (!detached(id)) return;
  removeDetached(id);
  say(t('b.dk.attached', { name: paneName(id) }));
  if (id === 'mix') { if (!U.mixMin) mixFloated(); }
  else if (id === 'history') dockPaneTo(id, U.dockHome[id].edge);
  else if (id !== 'pl' && paneOpen(id)) patWinFloated(id); // the Playlist never detaches
}
/** The title bar menu's and the View menu's Detached switch. */
export function toggleDetach(id: PaneId) { if (detached(id)) attachPane(id); else detachPane(id); }

/** The undo history panel (Edit → Undo history, the toolbar's clock): shown docked where it was
 *  last — first launch: the right edge, beside the Playlist, like Photoshop's History panel. */
export function openHistory() {
  // Mix view hides the docked panels: leave it before the placement check, or a history with a
  // dock place would stay hidden behind the toolbar button's `on` state (dockPaneTo's own leave
  // is skipped by that check)
  leaveMixView();
  if (!detached('history') && !docked('history')) dockPaneTo('history', U.dockHome.history.edge);
  setU('historyOpen', true);
}
export function closeHistory() { setU('historyOpen', false); }
export function toggleHistory() { if (paneOpen('history')) closeHistory(); else openHistory(); }
// ---------------------------------------------------------------- the Playlist as a window
// FL Studio's Playlist is a window like the others: maximized by default (here: the work area
// between the docked panels, where it always was), restored to a floating window, or docked to an
// edge. Its place among those is the dock layout's (`docked('pl')`) and `U.plMax`; the floating
// place is `U.plWin`. It has no detached form.

/** The smallest floating Playlist: its tools row, a few lanes and a few bars. */
export const PL_FLOAT_MIN = { w: 480, h: 220 };
/** A floating Playlist's place, whole on screen (a smaller app window, a layout from a bigger monitor). */
function plOnScreen(g: { x: number; y: number; w: number; h: number }) {
  const W = window.innerWidth, H = window.innerHeight;
  const w = Math.round(clamp(g.w, PL_FLOAT_MIN.w, Math.max(PL_FLOAT_MIN.w, W - 20))), h = Math.round(clamp(g.h, PL_FLOAT_MIN.h, Math.max(PL_FLOAT_MIN.h, H - 60)));
  return { x: Math.round(clamp(g.x, 0, Math.max(0, W - w))), y: Math.round(clamp(g.y, 0, Math.max(0, H - h))), w, h };
}
/** Where the Playlist floats the first time: most of the work area, centred on it (a restore that visibly shrinks it). */
function plFirstPlace() {
  const r = document.querySelector('.workrow > .plslot')?.getBoundingClientRect();
  const a = r && r.width > 0 && r.height > 0 ? { x: r.left, y: r.top, w: r.width, h: r.height } : { x: 0, y: 60, w: window.innerWidth, h: window.innerHeight - 60 };
  const w = Math.max(PL_FLOAT_MIN.w, Math.round(a.w * 0.78)), h = Math.max(PL_FLOAT_MIN.h, Math.round(a.h * 0.72));
  return plOnScreen({ x: a.x + (a.w - w) / 2, y: a.y + (a.h - h) / 2, w, h });
}
/** The floating Playlist to the front of the window layer (shown again if it was tucked away). */
export function plFront() {
  if (!plFloating()) return;
  if (U.plWin.z === U.zTop && !tucked(U.plWin.z)) return;
  const z = U.zTop + 1;
  setU('zTop', z); setU('plWin', 'z', z);
}
/** Show the Playlist where it is (maximized, floating or docked); a floating one comes to the front. */
export function openPlaylist() {
  leaveMixView();
  // a hidden floating Playlist comes back whole on screen (the app window may have shrunk meanwhile)
  if (!U.playlistOpen && plFloats() && U.plWin.w) setU('plWin', w => ({ ...w, ...plOnScreen(w) }));
  if (!U.playlistOpen) setU('playlistOpen', true);
  plFront();
}
export function closePlaylist() { setU('playlistOpen', false); }
/**
 * Show or hide the Playlist (the toolbar button, View → Playlist); in Mix view, return to arrange
 * with the Playlist shown. A floating Playlist behind another window comes to the front first.
 */
export function togglePlaylist() {
  if (leaveMixView()) { openPlaylist(); return; }
  if (plFloating() && (tucked(U.plWin.z) || topFloating()?.kind !== 'pl')) return plFront();
  if (U.playlistOpen) closePlaylist(); else openPlaylist();
}
/** The Playlist as a floating window, shown and in front: from maximized, or off the dock (its dock place is remembered). */
export function floatPlaylist() {
  leaveMixView();
  if (docked('pl')) setU({ dockHome: { ...U.dockHome, pl: homeOf(U.dock, 'pl', U.dockHome.pl) }, dock: removePane(U.dock, 'pl') });
  else if (!U.plMax) return openPlaylist();
  const z = U.zTop + 1;
  setU({ zTop: z, plMax: false, plWin: { ...(U.plWin.w ? plOnScreen(U.plWin) : plFirstPlace()), z }, playlistOpen: true });
  say(t('b.dk.floats', { name: paneName('pl') }));
}
/** The Playlist fills the work area between the docked panels again (off the dock too), shown. */
export function maximizePlaylist() {
  leaveMixView();
  if (docked('pl')) setU({ dockHome: { ...U.dockHome, pl: homeOf(U.dock, 'pl', U.dockHome.pl) }, dock: removePane(U.dock, 'pl') });
  setU({ plMax: true, playlistOpen: true });
  say(t('b.dk.maxed', { name: paneName('pl') }));
}
/** The Playlist's maximize button and title double-click: maximized ↔ floating; docked, it maximizes. */
export function togglePlMax() {
  if (!docked('pl') && U.plMax) floatPlaylist(); else maximizePlaylist();
}
/** The Playlist fills the work area (not docked, not floating). */
export const plCentered = () => !docked('pl') && U.plMax;
// a smaller app window keeps the floating Playlist reachable
if (typeof window !== 'undefined') window.addEventListener('resize', () => {
  if (!U.plWin.w || !plFloats()) return;
  const g = plOnScreen(U.plWin);
  if (g.x !== U.plWin.x || g.y !== U.plWin.y || g.w !== U.plWin.w || g.h !== U.plWin.h) setU('plWin', w => ({ ...w, ...g }));
});

/** View → Reset window layout: the first-launch layout (the Mixer docked at the bottom, the pattern windows floating, the Playlist maximized). */
export function resetLayout() {
  leaveMixView();
  setU({ dock: defaultDock(), paneSize: defaultSizes(), dockHome: defaultHomes(), detached: [], mixMin: false, historyOpen: false, ...sidebarDefaults, pickOpen: true, playlistOpen: true, plMax: true });
  say(t('b.dk.reset'));
}

/** The dock / float choices for a panel (its title bar's right-click menu and the View menu). */
export function dockMenu(id: PaneId): MenuItem[] {
  const name = paneName(id);
  const on = (e: Edge) => U.dock[e].some(s => s.some(p => p.id === id));
  const item = (e: Edge, label: TranslationKey, paletteLabel: TranslationKey): MenuItem => ({
    t: 'item', label: t(label), paletteLabel: t(paletteLabel, { name }), checked: on(e), act: () => dockPaneTo(id, e),
  });
  // the history panel has no floating form: its Float row is the one explanation instead of an
  // action (selecting Float there detaches — the Detached row below says that in its own words)
  const float: MenuItem = id === 'history'
    ? { t: 'item', label: t('b.dk.toFloat'), disabled: true, title: t('b.dk.noFloatHist'), act: () => {} }
    : id === 'pl'
      ? { t: 'item', label: t('b.dk.toFloat'), paletteLabel: t('b.dk.panelFloat', { name }), checked: plFloats(), act: floatPlaylist }
      : { t: 'item', label: t('b.dk.toFloat'), paletteLabel: t('b.dk.panelFloat', { name }), checked: !docked(id) && !detached(id), act: () => (docked(id) || detached(id) ? floatPane(id) : showPane(id)) };
  return [
    item('left', 'b.dk.toLeft', 'b.dk.panelLeft'),
    item('right', 'b.dk.toRight', 'b.dk.panelRight'),
    item('bottom', 'b.dk.toBottom', 'b.dk.panelBottom'),
    float,
    // the Playlist's own place: the work area between the docked panels (it has no detached form)
    id === 'pl'
      ? { t: 'item', label: t('b.dk.toMax'), title: t('b.dk.toMaxTip'), paletteLabel: t('b.dk.panelMax', { name }), checked: plCentered(), act: maximizePlaylist }
      : { t: 'item', label: t('b.dk.toDetach'), title: t('b.dk.detachTip'), paletteLabel: t('b.dk.panelDetach', { name }), checked: detached(id), act: () => toggleDetach(id) },
    ...(id === 'rack' ? [{ t: 'sep' } as MenuItem, {
      t: 'item', label: t('b.dk.autoH'), title: t('b.dk.autoHTip'), checked: prefs().rackAutoH,
      act: () => { const on = !prefs().rackAutoH; setPref('rackAutoH', on); say(t(on ? 'b.dk.autoHOn' : 'b.dk.autoHOff')); },
    } as MenuItem, {
      t: 'item', label: t('b.dk.icons'), title: t('b.dk.iconsTip'), checked: prefs().rackIcons,
      act: () => { const on = !prefs().rackIcons; setPref('rackIcons', on); say(t(on ? 'b.dk.iconsOn' : 'b.dk.iconsOff')); },
    } as MenuItem] : []),
  ];
}
/** The title bar's dock button: what it does, as a tooltip. */
export function dockTip(id: PaneId) {
  if (detached(id)) return t('b.dk.attachTip');
  return docked(id) ? t('b.dk.floatTip') : t('b.dk.dockTip', { where: t(WHERE[U.dockHome[id].edge]) });
}

// ---------------------------------------------------------------- dragging a title bar

/**
 * The dock guides on screen while a panel's title bar is dragged, and the one under the pointer;
 * `max` is the area the panel would fill when the pointer is at the top edge (snap to maximize).
 */
export const [guides, setGuides] = createSignal<{ list: Guide[]; hot: Guide | null; max?: Rect | null } | null>(null);

/** How close to the top of the app window the pointer must come to snap a dragged window to maximized (Windows' Aero Snap). */
export const SNAP_TOP = 8;
/** A panel that can be maximized: the Piano roll, the Playlist, the Mixer (its Mix view). */
export const canMaximize = (id: PaneId) => id === 'roll' || id === 'pl' || id === 'mix';
/** The area a dragged panel fills when let go at the top edge (the preview drawn while it is there). */
function maxArea(id: PaneId): Rect | null {
  if (id === 'roll') return fullArea();
  if (id === 'pl') {
    // the work area between the docked panels: where the Playlist sits now (it is floating while dragged)
    return rectOf(document.querySelector('.workrow > .plslot, .workrow > .plwrap')) ?? rectOf(document.querySelector('.stage'));
  }
  return rectOf(document.querySelector('.stage'));
}
/** Let go at the top edge: the panel is maximized; restoring brings it back where the drag began. */
function snapMaximize(id: PaneId, home: { x: number; y: number }) {
  if (id === 'roll') { const w = U.rollWin; if (w) maximizeRoll({ x: home.x, y: home.y, w: w.w, h: w.h }); return; }
  floatGeo(id).set(home.x, home.y);
  if (id === 'pl') maximizePlaylist(); else enterMixView();
}

const rectOf = (el: Element | null): Rect | null => {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 ? { x: r.left, y: r.top, w: r.width, h: r.height } : null;
};
/** The height a rack docked at the bottom grows to on its own (fitHeight in views/ChannelRack.tsx): all its rows. Null with that off. */
function rackAutoHeight(): number | null {
  const frame = document.querySelector<HTMLElement>('.rackwin'), grid = frame?.querySelector('.rackgrid'), rows = frame?.querySelector<HTMLElement>('.rackleft > div');
  if (!prefs().rackAutoH || !frame || !grid || !rows) return null;
  return Math.max(PANE_MIN.rack.h, frame.offsetHeight - grid.clientHeight + rows.offsetHeight);
}
/** The guides for the layout on screen now (the dragged panel already floats, so it is not among them). */
function readGuides(id: PaneId): Guide[] {
  const stage = rectOf(document.querySelector('.stage')), center = rectOf(document.querySelector('.workrow > .plslot, .workrow > .plwrap'));
  const row = rectOf(document.querySelector('.workrow')), col = rectOf(document.querySelector('.workcol'));
  if (!stage || !center || !row || !col) return [];
  const panes: PaneRect[] = [];
  for (const el of document.querySelectorAll<HTMLElement>('[data-dockpane]')) {
    const r = rectOf(el), [edge, strip, at] = (el.dataset.dockpane ?? '').split(':');
    if (r && EDGES.includes(edge as Edge)) panes.push({ edge: edge as Edge, strip: +strip, at: +at, rect: r, id: U.dock[edge as Edge][+strip]?.[+at]?.id });
  }
  // a rack docked at its automatic width (0) is as wide as the pattern's steps (PatDock)
  const want = { ...U.paneSize[id] };
  if (id === 'rack' && !want.w) { const pt = curPat(); want.w = rackDockFitWidth(pt ? stepsOf(pt) : 16, { left: rackLeft(), cw: stepW(), pad: RACK_FRAME_X, min: RACK_MIN_W }); }
  if (id === 'rack') want.h = rackAutoHeight() ?? want.h;
  return dockGuides(stage, center, panes, { row, col, drag: id, want });
}

/** A panel's floating place, read and moved through the same paths as its frame. */
function floatGeo(id: PaneId) {
  if (id === 'pl') return { get: () => U.plWin, set: (x: number, y: number) => setU('plWin', w => ({ ...w, x, y })) };
  if (id === 'mix') return { get: () => U.mixWin, set: (x: number, y: number) => setU('mixWin', w => ({ ...w, x, y })) };
  const k = id === 'rack' ? 'rackWin' : 'rollWin';
  return { get: () => U[k], set: (x: number, y: number) => { if (k === 'rollWin') rollMoved(); setU(k, w => w && { ...w, x, y }); } };
}

/**
 * A press on a dockable panel's title bar (floating or docked). A drag moves the window — a docked
 * panel floats off under the pointer first — and, on a dock guide or anywhere along an edge, shows
 * the area the panel would take; let go there docks it, anywhere else it stays a window where it
 * was dropped. An edge the drag began at counts only once the pointer has left it, so moving a
 * window whose title bar is already there does not dock it. Without a drag nothing happens.
 */
export function paneHeadDown(e: PointerEvent, id: PaneId) {
  // a detached window moves with the system's title bar (to another monitor too)
  if (detached(id) || isMobile()) return; // the phone view has no dock to drag a panel to
  // the history panel has no floating form: a docked one's title bar cannot hand a drag anywhere
  // (floatGeo would fall through to the Piano roll's window), so it does not drag — its dock
  // places come from the dock menu, the dock button and the View menu
  if (id === 'history' && docked(id)) return;
  if (e.button !== 0 || (e.target as HTMLElement).closest('button,select,input,.miniknob,.numf,.seg')) return;
  e.preventDefault();
  const sx = e.clientX, sy = e.clientY, head = (e.currentTarget as HTMLElement).getBoundingClientRect();
  let off: { dx: number; dy: number } | null = null;
  /** Where the window was when the drag began: a drop on a dock guide leaves its floating place there, not at the guide. */
  let home: { x: number; y: number } | null = null;
  const g = floatGeo(id);
  let stage: Rect | null = null, startEdge: Edge | null = null;
  /** The guide the panel docks at if let go here: the arrow under the pointer, else the edge it is at. */
  const targetAt = (gs: Guide[], x: number, y: number) => {
    const edge = stage && edgeAt(stage, x, y);
    // before the arrows: one reaches further in than its edge, so the pointer can leave the edge over it
    if (edge !== startEdge) startEdge = null;
    const at = guideAt(gs, x, y);
    if (at) return at;
    return edge && edge !== startEdge ? gs.find(v => v.target.edge === edge) ?? null : null;
  };
  track(ev => {
    if (!off) {
      if (Math.hypot(ev.clientX - sx, ev.clientY - sy) < 6) return;
      // a maximized Playlist comes out of the work area the same way (FL's restore on drag)
      if (docked(id) || (id === 'pl' && U.plMax)) {
        // off the dock under the pointer, at its floating size, held where the title bar was grabbed
        // (a full-screen Piano roll comes off at a window's size: full screen it could not be dropped anywhere)
        const wasMax = id === 'roll' && U.rollMax;
        if (wasMax) rollMoved();
        floatPane(id);
        const o = g.get(); if (!o) return;
        if (wasMax) setU('rollWin', v => v && { ...v, w: Math.round(window.innerWidth * 0.62), h: Math.round(window.innerHeight * 0.58) });
        const w = g.get()!.w;
        off = { dx: Math.round(clamp(((sx - head.left) / Math.max(1, head.width)) * w, 40, Math.max(40, w - 40))), dy: clamp(sy - head.top, 4, 24) };
      } else if (id === 'roll' && U.rollMax) {
        // a maximized floating Piano roll comes off at its window size (as on the desktop), held where
        // the title bar was grabbed; its restored place is where the drag began, for a snap back to the top
        toggleRollMax();
        const w = g.get()?.w; if (!w) return;
        off = { dx: Math.round(clamp(((sx - head.left) / Math.max(1, head.width)) * w, 40, Math.max(40, w - 40))), dy: clamp(sy - head.top, 4, 24) };
      } else {
        const o = g.get(); if (!o) return;
        off = { dx: sx - o.x, dy: sy - o.y };
      }
      const h = g.get(); if (h) home = { x: h.x, y: h.y };
      if (id === 'mix') mixFront();
      stage = rectOf(document.querySelector('.stage'));
      startEdge = stage && edgeAt(stage, sx, sy);
      setGuides({ list: readGuides(id), hot: null });
    }
    const o = g.get(); if (!o) return;
    g.set(clamp(ev.clientX - off.dx, 80 - o.w, window.innerWidth - 80), clamp(ev.clientY - off.dy, 0, window.innerHeight - 40));
    const gs = guides();
    if (gs) {
      // at the top edge the window snaps to maximized (as on the desktop); a dock guide does not light up there
      const snap = canMaximize(id) && ev.clientY <= SNAP_TOP;
      const hot = snap ? null : targetAt(gs.list, ev.clientX, ev.clientY);
      if (hot !== gs.hot || snap !== !!gs.max) setGuides({ ...gs, hot, max: snap ? maxArea(id) : null });
    }
  }, ev => {
    const gs = guides();
    setGuides(null);
    if (!off || !gs) return;
    if (canMaximize(id) && ev.clientY <= SNAP_TOP && home) return snapMaximize(id, home);
    const hot = targetAt(gs.list, ev.clientX, ev.clientY);
    if (hot) { if (home) g.set(home.x, home.y); dockPane(id, hot.target); }
  }, 'grabbing');
}

// the dock button's glyphs are arrows, so they never look like the maximize / restore squares next to them:
// docking is an arrow onto the edge it docks to, floating is the "pop out" arrow leaving a box
const DOCK_ICON: Record<Edge, string> = {
  left: 'M20 12H9 M13 8l-4 4 4 4 M5 4v16', right: 'M4 12h11 M11 8l4 4-4 4 M19 4v16', bottom: 'M12 4v11 M8 11l4 4 4-4 M4 19h16',
};
const FLOAT_ICON = 'M14 4h6v6 M20 4l-8 8 M18 14v6H4V6h6';
/** Back into the main window: a window with an arrow into it. */
const ATTACH_ICON = 'M4 5h16v14H4z M4 9h16 M15 12l-4 4 M11 12.5V16h3.5';
/** The dock / float switch of a panel's title bar (`WinControls`): its glyph shows the edge it docks to. */
export function paneDock(id: PaneId) {
  const d = docked(id), det = detached(id);
  return { docked: d, toggle: () => toggleDock(id), tip: dockTip(id), icon: det ? ATTACH_ICON : d ? FLOAT_ICON : DOCK_ICON[U.dockHome[id].edge] };
}
/** Right-click on a dockable panel's title bar: where it can go. */
/** A pane's own items at the top of its title bar's menu (the Mixer's strip sizes), registered by the pane. */
const menuExtras: Partial<Record<PaneId, () => MenuItem[]>> = {};
export function setPaneMenuExtra(id: PaneId, items: () => MenuItem[]) { menuExtras[id] = items; }

export function openDockMenu(e: MouseEvent, id: PaneId) {
  if ((e.target as HTMLElement).closest('button,select,input')) return;
  e.preventDefault(); e.stopPropagation();
  openMenu(e.clientX, e.clientY, [{ t: 'title', label: paneName(id) }, ...(menuExtras[id]?.() ?? []), ...dockMenu(id)], 170);
}
