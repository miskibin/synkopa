// Moves an element every frame without the cost of a style change. Chromium (WebView2) works out
// the layers of the whole page again after any write to `style.transform`, even on an element with
// a layer of its own: about 1.5 ms per frame in a large project. The same movement as a paused
// animation whose time is set by hand skips that. One element still moved the old way brings the
// whole cost back, so everything that moves with the sound (meters, playheads) goes through here.
import { onCleanup } from '../lib/reactive';

/** Setting a paused animation's time is only known to be cheap in Chromium: elsewhere the style is written. */
const chromium = typeof navigator !== 'undefined' && /Chrome\//.test(navigator.userAgent);

/** The range of a movement in px along a view's content, past the end of the longest song at the closest zoom
 * (16,384 beats at 1,024 px each). */
export const GLIDE_PX: [number, number] = [-2e7, 2e7];

/** The longest stretch one animation covers. Chromium clamps lengths above 2^25 *device* px, and a clamped
 * end puts every position in between off: with both ends of `GLIDE_PX` in one animation, a playhead fell
 * 4% behind on a display scaled to 175%, 16% at 200%. So a wide range is animated a piece at a time, around
 * where the element is: the ends are never much farther out than the element itself. */
export const GLIDE_SPAN = 2 ** 17;

/**
 * A setter that moves the element `target()` returns to `css(v)`, a transform linear in `v`
 * (`v => \`translateX(${v}px)\``), for `v` within `range`. The element needs `will-change: transform`.
 *
 * Call it in a component body or in `onMount`: the animation ends with that owner. A paused animation
 * is never finished, and a document's timeline keeps every unfinished one, with its element and the
 * whole view around it, long after they left the page (#933).
 */
export function glider(target: () => HTMLElement | null | undefined, css: (v: number) => string, [from, to]: [number, number] = [0, 1]): (v: number) => void {
  let anim: Animation | null = null, el: HTMLElement | null = null, doc: Document | null = null, last = NaN, over = false;
  // what the animation covers: the whole range, or the piece of a wide one around the element
  let a = from, b = to;
  const wide = to - from > GLIDE_SPAN;
  // a span of time long enough that no movement rounds away (an animation's time is kept to the microsecond)
  const ms = 1e6;
  const drop = () => { anim?.cancel(); anim = null; };
  onCleanup(() => { over = true; drop(); el = null; });
  return v => {
    const now = target();
    if (over || !now) return;
    v = Math.min(to, Math.max(from, v));
    const fresh = now !== el || now.ownerDocument !== doc;
    if (v === last && !fresh) return;
    last = v;
    if (fresh || (anim && (v < a || v > b))) {
      // first use, the view drew the element anew, the panel moved to a window of its own (an animation
      // runs on one document's clock), or the element left the piece the animation covers
      el = now;
      doc = now.ownerDocument;
      drop();
      if (chromium && typeof now.animate === 'function') {
        if (wide) { a = v - GLIDE_SPAN / 2; b = v + GLIDE_SPAN / 2; }
        anim = now.animate([{ transform: css(a) }, { transform: css(b) }], { duration: ms, fill: 'both' });
        anim.pause();
      }
    }
    if (anim) anim.currentTime = ((v - a) / (b - a)) * ms;
    else now.style.transform = css(v);
  };
}
