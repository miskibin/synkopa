// The Playlist as a window (FL Studio's window model, like the Piano roll): maximized by default —
// it fills the work area between the docked panels —, restored to a floating window, or docked to
// an edge (`state/docking.ts`). There is one Playlist: `usePlaylistHost` builds it once and moves
// it into the place it is shown in (a slot), so its scroll, zoom and hover state survive a move,
// and switching places costs no rebuild of the arrangement view.
import type { JSX } from '@solidjs/web';
import { createSignal, effect, onCleanup, onMount } from '../lib/reactive';
import { t } from '../lib/i18n';
import { closePlaylist, openDockMenu, paneHeadDown, PL_FLOAT_MIN, plCentered, plFront, togglePlMax } from '../state/docking';
import { docked, setU, U } from '../state/ui';
import { PanelIcon } from '../ui/PanelIcon';
import { PanelFrame, WinControls } from './PanelFrame';

type Slot = 'center' | 'float' | 'dock';
const [slots, setSlots] = createSignal<Partial<Record<Slot, HTMLElement>>>({});
/** The one Playlist's view (its scroll offsets), remembered so a move can put it back. */
let view = { x: 0, y: 0 };
/** Remember the view of the Playlist in `el`, if it is there and on the page. */
function remember(el: HTMLElement) {
  const sc = el.querySelector<HTMLElement>('.plhost .plscroll');
  if (sc && sc.isConnected && sc.clientWidth) view = { x: sc.scrollLeft, y: sc.scrollTop };
}

/** Where the Playlist goes; the work area's slot is mounted while the stage is, so it can always take it back. */
function PlSlot(props: { which: Slot; class?: string }): JSX.Element {
  let el!: HTMLDivElement;
  onMount(() => {
    setSlots(s => ({ ...s, [props.which]: el }));
    // a window closing (or the Playlist docking from it) takes it off the page: its view first
    onCleanup(() => { remember(el); setSlots(s => (s[props.which] === el ? { ...s, [props.which]: undefined } : s)); });
  });
  return <div ref={el} class={'plslotin ' + (props.class ?? '')} />;
}
/** The work area's place for the Playlist (maximized; a hidden one waits there, laid out but not drawn). */
export const PlCenterSlot = () => <PlSlot which="center" />;

/**
 * Builds the one Playlist (`body`) and keeps it in the slot it is shown in: docked → the dock
 * strip's frame, floating → the window, otherwise (maximized, or a hidden window whose frame is
 * gone) the work area.
 */
export function usePlaylistHost(body: () => JSX.Element) {
  const host = (<div class="plhost">{body()}</div>) as HTMLDivElement;
  // A moved element loses its scroll offsets (its layout box is rebuilt): the view is remembered
  // (from its own scrolling, and as the slot it was in goes) and put back after a move. The reset's
  // own scroll event comes a frame later, so the view is not taken from scrolling until then.
  let settling = 0;
  const onScroll = (e: Event) => {
    const sc = e.target as HTMLElement;
    if (!settling && sc.classList?.contains('plscroll')) remember(host);
  };
  host.addEventListener('scroll', onScroll, { capture: true, passive: true });
  const putBack = () => {
    const sc = host.querySelector<HTMLElement>('.plscroll');
    if (sc && (sc.scrollLeft !== view.x || sc.scrollTop !== view.y)) { sc.scrollLeft = view.x; sc.scrollTop = view.y; }
  };
  effect(() => {
    const s = slots();
    const to = (docked('pl') ? s.dock : U.plMax ? s.center : s.float) ?? s.center;
    if (!to || host.parentNode === to) return;
    remember(host); // still on the page when the place it goes to opened first
    to.appendChild(host);
    putBack();
    const n = ++settling;
    requestAnimationFrame(() => requestAnimationFrame(() => { putBack(); if (n === settling) settling = 0; }));
  });
  onCleanup(() => { host.removeEventListener('scroll', onScroll, { capture: true }); host.remove(); });
}

/** The floating or docked Playlist's frame: the same frame as the other windows, its title bar the Playlist's own tools row. */
export function PlaylistFrame(props: { docked?: boolean; z?: number }): JSX.Element {
  return (
    <PanelFrame name={t('d.ui.pn.playlist')} class="plwin" bare freeKeys docked={props.docked} dockId="pl" z={props.z ?? 0}
      minW={PL_FLOAT_MIN.w} minH={PL_FLOAT_MIN.h} geom={() => U.plWin} setGeom={g => setU('plWin', w => ({ ...w, ...g }))} front={plFront}>
      <PlSlot which={props.docked ? 'dock' : 'float'} />
    </PanelFrame>
  );
}

/**
 * The start of the Playlist's tools row: its handle as a window. Drag it to float the Playlist (out
 * of the work area or off the dock) and onto a dock guide; double-click to maximize / restore;
 * right-click for where it goes. Just the icon, in every place: the tools beside it say which
 * window it is, and the row's width belongs to the overview.
 */
export function PlWinGrip(): JSX.Element {
  return (
    <div class="plgrip" title={t('b.dk.plGrip')} aria-label={t('a.mn.playlist')}
      onPointerDown={e => { e.stopPropagation(); paneHeadDown(e, 'pl'); }}
      onDblClick={e => { e.stopPropagation(); togglePlMax(); }}
      onContextMenu={e => openDockMenu(e, 'pl')}>
      <PanelIcon name="playlist" size={13} />
    </div>
  );
}
/**
 * The tools row's grip strips (`PlGap`, either side of the overview, wider on its right) and its bare
 * top and bottom edges grab the window the same as the handle, so there is always room to take hold
 * of it. Only a press on the row itself or a strip: the tools and the overview keep their own gestures.
 */
const isGrab = (e: Event) => e.target === e.currentTarget || (e.target as HTMLElement).classList?.contains('plgap');
export const plBarGrab = {
  onPointerDown: (e: PointerEvent) => { if (isGrab(e)) { e.stopPropagation(); paneHeadDown(e, 'pl'); } },
  onDblClick: (e: MouseEvent) => { if (isGrab(e)) togglePlMax(); },
  onContextMenu: (e: MouseEvent) => { if (isGrab(e)) openDockMenu(e, 'pl'); },
};
/** A grip strip of the tools row (the window's handle, beside the overview). */
export const PlGap = () => <div class="plgap" title={t('b.dk.plGrip')} />;
/**
 * The end of the Playlist's tools row, kept small (it shares the row with the overview): maximize /
 * restore, and hide when it is a window. No dock button — the handle drags onto the dock guides, and
 * its right-click menu (and View → Window layout) names the edges; maximized it has no × either (the
 * toolbar's Playlist button and View → Playlist hide the main view, a stray click on it should not).
 */
export function PlWinControls(): JSX.Element {
  return (
    <div class="plwinctl">
      <WinControls max={{ on: plCentered(), toggle: togglePlMax }} close={plCentered() ? undefined : { tip: t('b.dk.closePl'), act: closePlaylist }} />
    </div>
  );
}
