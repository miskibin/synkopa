// The browser demo's phone view: the same engine and the same Channel Rack and Playlist as the
// desktop UI, but nothing else on screen (views/MobileShell.tsx). A phone (a touch screen too
// small for the desktop window) gets it straight away; `?mobile` forces it anywhere. The desktop
// UI never reads it beyond hiding its own window layer.
import { createSignal } from '../lib/reactive';

const asked = () => typeof location !== 'undefined' && new URLSearchParams(location.search).has('mobile');
const [mobile, setMobile] = createSignal(false);
export const isMobile = mobile;
/** The page was opened as `…/?mobile`. */
export const mobileLink = asked;

/** A phone or a small tablet: the main pointer is a finger. Desktop browsers with a touch screen
 *  report a fine pointer (their mouse or trackpad) and keep the small-screen note. */
export const touchPhone = () => typeof matchMedia !== 'undefined' && matchMedia('(pointer: coarse)').matches;

/** Full screen and the sideways lock are given only to a gesture: now when this runs inside one,
 *  else at the next touch (iPhone Safari offers neither; the portrait note stays). */
function fullscreenOnGesture() {
  const go = () => {
    removeEventListener('pointerup', go, true);
    if (document.fullscreenElement) return;
    const lock = (screen.orientation as { lock?: (o: string) => Promise<void> } | undefined)?.lock;
    document.documentElement.requestFullscreen?.()
      .then(() => lock?.call(screen.orientation, 'landscape'))
      .catch(() => { /* refused or unsupported: the view still works, sideways by the portrait note */ });
  };
  if ((navigator as { userActivation?: { isActive: boolean } }).userActivation?.isActive) go();
  else addEventListener('pointerup', go, true);
}

/** Turn the phone view on: no page zoom or scroll under the fingers (a pinch or a swipe that
 *  moved the page instead of the rack made it unusable), full screen at the first touch. */
export function enterMobile() {
  setMobile(true);
  if (typeof document === 'undefined') return;
  document.documentElement.dataset.mobile = '';
  const vp = document.querySelector('meta[name="viewport"]');
  vp?.setAttribute('content', 'width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover');
  fullscreenOnGesture();
}

/** At startup: the phone view straight away for `?mobile` and for a phone too small for the
 *  desktop window (no note to get past first). */
export function autoMobile(tooSmall: boolean): boolean {
  if (asked() || (tooSmall && touchPhone())) { enterMobile(); return true; }
  return false;
}
