// The browser demo's phone view: the same engine and the same Channel Rack as the desktop UI,
// but nothing else on screen (views/MobileShell.tsx). Off everywhere unless the visitor picks it
// on the small-screen note or opens the page with `?mobile`; the desktop UI never reads it
// beyond hiding its own window layer.
import { createSignal } from '../lib/reactive';

const asked = () => typeof location !== 'undefined' && new URLSearchParams(location.search).has('mobile');
const [mobile, setMobile] = createSignal(asked());
/** The panel the phone view shows: it has room for one. */
export type MobileTab = 'rack' | 'list' | 'mix';
export const [mobileTab, setMobileTab] = createSignal<MobileTab>('rack');
export const isMobile = mobile;
/** The page was opened as `…/?mobile`: no small-screen note first. */
export const mobileLink = asked;

/** Turn the phone view on. Call it from the tap that chose it: browsers give full screen and the
 *  orientation lock only to a gesture (iPhone Safari offers neither; the portrait note stays). */
export function enterMobile() {
  setMobile(true);
  document.documentElement.dataset.mobile = '';
  const vp = document.querySelector('meta[name="viewport"]');
  vp?.setAttribute('content', 'width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover');
  const lock = (screen.orientation as { lock?: (o: string) => Promise<void> } | undefined)?.lock;
  document.documentElement.requestFullscreen?.()
    .then(() => lock?.call(screen.orientation, 'landscape'))
    .catch(() => { /* refused or unsupported: the view still works, sideways by the portrait note */ });
}
