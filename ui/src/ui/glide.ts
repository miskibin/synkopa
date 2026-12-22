// Moves an element every frame without the cost of a style change. Chromium (WebView2) works out
// the layers of the whole page again after any write to `style.transform`, even on an element with
// a layer of its own: about 1.5 ms per frame in a large project. The same movement as a paused
// animation whose time is set by hand skips that. One element still moved the old way brings the
// whole cost back, so everything that moves with the sound (meters, playheads) goes through here.

/** Setting a paused animation's time is only known to be cheap in Chromium: elsewhere the style is written. */
const chromium = typeof navigator !== 'undefined' && /Chrome\//.test(navigator.userAgent);

/** The range of a movement in px along a view's content, past the end of the longest song at the closest zoom
 * (16,384 beats at 1,024 px each). Not wider: Chromium clamps lengths above 2^25 px,
 * which would put every position off. */
export const GLIDE_PX: [number, number] = [-2e7, 2e7];

/**
 * A setter that moves `el` to `css(v)`, a transform linear in `v` (`v => \`translateX(${v}px)\``),
 * for `v` within `range`. The element needs `will-change: transform`.
 */
export function glider(el: HTMLElement, css: (v: number) => string, [from, to]: [number, number] = [0, 1]): (v: number) => void {
  let anim: Animation | null = null, doc: Document | null = null, last = NaN;
  // a span of time long enough that no movement rounds away (an animation's time is kept to the microsecond)
  const ms = Math.max(1e6, to - from);
  return v => {
    v = Math.min(to, Math.max(from, v));
    if (v === last && doc === el.ownerDocument) return;
    last = v;
    if (doc !== el.ownerDocument) {
      // first use, or the panel moved to a window of its own: an animation runs on one document's clock
      doc = el.ownerDocument;
      anim?.cancel();
      anim = null;
      if (chromium && typeof el.animate === 'function') {
        anim = el.animate([{ transform: css(from) }, { transform: css(to) }], { duration: ms, fill: 'both' });
        anim.pause();
      }
    }
    if (anim) anim.currentTime = ((v - from) / (to - from)) * ms;
    else el.style.transform = css(v);
  };
}
