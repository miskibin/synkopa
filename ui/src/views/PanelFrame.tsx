// The one window frame (FL Studio's window model): every panel that can float has the same title
// bar — its icon and name, its own controls, then dock / maximize / close always in that order on
// the right — the same move (drag the title bar), the same resize grip and the same "click brings it
// to the front". Docked, the same frame is laid out in the main window (no move, no grip).
import type { JSX } from '@solidjs/web';
import { Show } from 'solid-js';
import { captureOn } from '../lib/reactive';
import { clamp } from '../lib/format';
import { t } from '../lib/i18n';
import { track } from '../ui/drag';
import { Icon } from '../ui/icons';
import { PanelBoundary } from '../ui/PanelBoundary';
import { moveWindow } from './FxWindow';
import { guardKeys, useSize } from './patternShared';
import type { PaneId } from '../lib/dock';
import { openDockMenu, paneHeadDown } from '../state/docking';
import { detached } from '../state/ui';

export interface Geom { x: number; y: number; w: number; h: number }

// the operating system's own glyphs (one square / two stacked squares), so they read as maximize and
// restore at a glance; the dock button beside them uses arrows (docking.ts), never a window shape
const MAX_ICON = 'M5 5h14v14H5z';
const RESTORE_ICON = 'M5 9h10v10H5z M9 9V5h10v10h-4';

/** The controls every window ends its title bar with: dock / float, maximize / restore, close. */
export function WinControls(props: {
  dock?: { docked: boolean; toggle: () => void; tip: string; icon: string };
  max?: { on: boolean; toggle: () => void };
  /** Optional only for the maximized Playlist: the main view, hidden from the toolbar and the View menu. */
  close?: { tip: string; act: () => void };
}) {
  return (
    <>
      <Show when={props.dock}>{d => (
        <button class="iconbtn dockbtn" title={d().tip} aria-label={d().tip} aria-pressed={d().docked ? 'true' : 'false'} onClick={() => d().toggle()}>
          <Icon d={d().icon} size={13} />
        </button>
      )}</Show>
      <Show when={props.max}>{m => {
        const tip = () => t(m().on ? 'b.dk.restore' : 'b.dk.max');
        return (
          <button class="iconbtn dockbtn maxbtn" title={tip()} aria-label={tip()} aria-pressed={m().on ? 'true' : 'false'} onClick={() => m().toggle()}>
            <Icon d={m().on ? RESTORE_ICON : MAX_ICON} size={13} />
          </button>
        );
      }}</Show>
      <Show when={props.close}>{c => (
        <button class="closebtn" title={c().tip} aria-label={c().tip} onClick={() => c().act()}>×</button>
      )}</Show>
    </>
  );
}

export function PanelFrame(props: {
  /** The panel as the user knows it ("Piano roll"): what a failure of its content names. */
  name: string;
  geom: () => Geom;
  /** A move or resize by the user (only the fields that changed are passed). */
  setGeom: (g: Partial<Geom>) => void;
  z: number; class: string; minW: number; minH: number; docked?: boolean;
  /** A dockable panel: its title bar drags it onto the dock guides (docked too) and right-clicks to its dock menu. */
  dockId?: PaneId;
  front: () => void; onKey?: (e: KeyboardEvent) => void;
  /** No title bar: the content draws its own (the Playlist's tools row, which also moves it). */
  bare?: boolean;
  /** Left part of the title bar: the window's icon, name and its own controls. */
  head?: JSX.Element;
  /** Right end of the title bar: a `WinControls`. */
  controls?: JSX.Element;
  /** The keys pressed in it go on to the app's shortcuts untouched (the Playlist: its clip keys and tool letters are the app's). */
  freeKeys?: boolean;
  /** True while the panel's keys come before the typing keyboard's (letters it writes notes with). */
  keysFirst?: () => boolean;
  /** Snaps a width dragged with the grip (the Channel Rack: whole beats, FL). */
  snapW?: (w: number) => number;
  /** The height follows the content (the Channel Rack's Auto height): the grip only resizes sideways. */
  fixedH?: () => boolean;
  /** Below this height (px) the window hides its status / hint footer (`.pstatus`). */
  compactH?: number;
  /** Wheel over the title bar. */
  onHeadWheel?: (e: WheelEvent) => void;
  /** Double-click on the empty part of the title bar (maximize / restore where the window has it). */
  onHeadDbl?: () => void;
  children: JSX.Element;
}) {
  let root!: HTMLDivElement;
  const size = useSize(() => root);
  const compact = () => props.compactH != null && size().h > 0 && size().h < props.compactH;
  const put = (g: Partial<Geom>) => {
    const o = props.geom();
    if (Object.entries(g).every(([k, v]) => o[k as keyof Geom] === v)) return;
    props.setGeom(g);
  };
  const resize = (e: PointerEvent) => {
    if (e.button !== 0) return; e.preventDefault(); e.stopPropagation();
    const sx = e.clientX, sy = e.clientY, o = { ...props.geom() };
    const fixedH = !!props.fixedH?.();
    track(ev => {
      const w = clamp(o.w + ev.clientX - sx, props.minW, window.innerWidth - 20);
      put({ w: props.snapW ? props.snapW(w) : w, ...(fixedH ? {} : { h: clamp(o.h + ev.clientY - sy, props.minH, window.innerHeight - 20) }) });
    }, null, fixedH ? 'ew-resize' : 'nwse-resize');
  };
  return (
    // to the front in the capture phase (`captureOn`), before the contents act on the press: a channel
    // name or a mini roll opens its window on pointerdown, and raising this one afterwards covered it
    <div ref={[e => (root = e), captureOn('pointerdown', () => { if (!props.docked) props.front(); })]} tabindex={0} class={['win patwin ' + props.class, { docked: !!props.docked, detached: !!props.dockId && detached(props.dockId), compact: compact() }]}
      style={props.docked ? undefined : { left: props.geom().x + 'px', top: props.geom().y + 'px', width: props.geom().w + 'px', height: props.geom().h + 'px', 'z-index': props.z }}
      onPointerDown={e => { const tg = (e.target as HTMLElement).tagName; if (tg !== 'SELECT' && tg !== 'INPUT') root.focus({ preventScroll: true }); }}
      onKeyDown={e => { if (!props.freeKeys) guardKeys(e, props.onKey, props.keysFirst?.()); }}>
      <Show when={!props.bare}>
      <div class="winhd" onPointerDown={e => { if (props.dockId) paneHeadDown(e, props.dockId); else if (!props.docked) moveWindow(e, () => props.geom(), (x, y) => put({ x, y })); }} onWheel={e => props.onHeadWheel?.(e)}
        onContextMenu={e => { if (props.dockId) openDockMenu(e, props.dockId); }}
        onDblClick={e => { if (!props.docked && !(e.target as HTMLElement).closest('button, select, input, .numf, .seg')) props.onHeadDbl?.(); }}>
        {props.head}
        <div style={{ flex: 1 }} />
        {props.controls}
      </div>
      </Show>
      {/* the content behind an error boundary: a failure shows in the window, whose title bar still moves, docks and closes it */}
      <PanelBoundary name={props.name}>{props.children}</PanelBoundary>
      {!props.docked && <div class={['resizer', { ew: !!props.fixedH?.() }]} onPointerDown={resize} title={t(props.fixedH?.() ? 'b.pe.resizeW' : 'b.pe.resize')} />}
    </div>
  );
}
