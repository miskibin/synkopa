// The windows the UI draws into: the main window and the detached panel windows (`state/detach.ts`).
// A detached window is a same-origin popup whose document the main window's script fills, so one
// store and one reactive graph serve them all. What differs is the browser window: its own event
// target, viewport, device pixel ratio and animation frames. Code that listened on `window` or
// measured `window.innerWidth` goes through here so it also works in a detached window.
import { createSignal } from '../lib/reactive';

type SurfaceEventMap = WindowEventMap & Pick<DocumentEventMap, 'visibilitychange'>;

type Listener = { type: string; fn: (e: Event) => void; capture: boolean };

const extra = new Set<Window>();
const persistent = new Set<Listener>();
const removed = new Set<(w: Window) => void>();

/** Every window the UI draws into, the main one first. */
export function surfaces(): Window[] { return [window, ...extra]; }

/** The window a node is drawn in (the main window for a detached node or none). */
export function winOf(node: Node | null | undefined): Window {
  return node?.ownerDocument?.defaultView ?? window;
}

/** The device pixel ratio of the window `el` is drawn in: a detached window can sit on a screen with another scale. */
export function dprOf(el: Element | null | undefined): number {
  return winOf(el).devicePixelRatio || 1;
}

/**
 * Listen on every window, the detached ones opened later included (keyboard shortcuts, the
 * double-click press watcher). Returns the remover.
 */
export function listenAll<K extends keyof SurfaceEventMap>(type: K, fn: (e: SurfaceEventMap[K]) => void, capture = false): () => void {
  const l: Listener = { type, fn: fn as (e: Event) => void, capture };
  persistent.add(l);
  for (const w of surfaces()) w.addEventListener(type, l.fn, capture);
  return () => {
    persistent.delete(l);
    for (const w of surfaces()) w.removeEventListener(type, l.fn, capture);
  };
}

/**
 * The window the user worked in last (a press, a key, a right-click): menus and popups open there.
 * Set in the capture phase, before the handler that opens the menu runs.
 */
const [active, setActive] = createSignal<Window>(typeof window === 'undefined' ? (undefined as unknown as Window) : window);
export const activeSurface = active;
const mark = (e: Event) => {
  const w = (e.currentTarget as Window | null) ?? window;
  if (active() !== w) setActive(() => w);
};
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
  for (const t of ['pointerdown', 'contextmenu', 'keydown'] as const) listenAll(t, mark, true);
}

/** A detached window joins: the shared listeners attach to it. */
export function addSurface(w: Window) {
  if (w === window || extra.has(w)) return;
  extra.add(w);
  for (const l of persistent) w.addEventListener(l.type, l.fn, l.capture);
}
export function onSurfaceRemoved(fn: (w: Window) => void): () => void {
  removed.add(fn);
  return () => { removed.delete(fn); };
}

/** A detached window leaves (closed or attached back). */
export function removeSurface(w: Window) {
  if (!extra.delete(w)) return;
  try { for (const l of persistent) w.removeEventListener(l.type, l.fn, l.capture); } catch { /* already gone */ }
  for (const fn of removed) fn(w);
  if (active() === w) setActive(() => window);
}

/**
 * Listen on every window for the length of one gesture (a drag): the pointer events of a drag
 * that started in a detached window arrive at that window. Returns the remover.
 */
export function listenGesture<K extends keyof WindowEventMap>(type: K, fn: (e: WindowEventMap[K]) => void, capture = false): () => void {
  const ws = surfaces();
  for (const w of ws) w.addEventListener(type, fn as (e: Event) => void, capture);
  return () => { for (const w of ws) { try { w.removeEventListener(type, fn as (e: Event) => void, capture); } catch { /* closed */ } } };
}

/**
 * A window to take animation frames from (null: the main one) — the main one unless it is hidden (minimized) while a
 * detached window is still on screen, which then keeps the playhead and the meters moving.
 */
export function frameHost(): Window | null {
  if (!extra.size || !document.hidden) return null;
  for (const w of extra) { try { if (!w.closed && !w.document.hidden) return w; } catch { /* closing */ } }
  return null;
}

/** The focused element of the window the user works in (`document.activeElement` of that window). */
export function focusedEl(): HTMLElement | null {
  try { return active().document.activeElement as HTMLElement | null; } catch { return document.activeElement as HTMLElement | null; }
}

/** The first element matching `sel` in the window the user works in, else in any other one. */
export function query<E extends Element = Element>(sel: string): E | null {
  for (const w of [active(), ...surfaces()]) {
    try { const el = w.document.querySelector<E>(sel); if (el) return el; } catch { /* closing */ }
  }
  return null;
}

/** Where a menu or list for window `w` mounts: null = its usual place in the main window. */
export function overlayRoot(w: Window): HTMLElement | null {
  if (w === window) return null;
  try { return w.document.querySelector<HTMLElement>('.detached-app'); } catch { return null; }
}

/** The element at a point of the window the user works in (a drag's window: its press set it). */
export function elementAt(x: number, y: number): Element | null {
  try { return active().document.elementFromPoint(x, y); } catch { return document.elementFromPoint(x, y); }
}
