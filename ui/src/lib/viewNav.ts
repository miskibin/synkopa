// View navigation maths shared by the editors (playlist, piano roll, channel rack).

/**
 * Auto-scroll speed (px per frame) for a pointer at `p` while something is dragged inside the
 * span [lo, hi]: 0 in the middle, ramping up over the last `zone` px before an edge and beyond
 * it, negative towards `lo`. Capped at `max`.
 */
export function edgeSpeed(p: number, lo: number, hi: number, zone = 28, max = 22): number {
  if (hi - lo < zone * 2) zone = Math.max(1, (hi - lo) / 4);
  const d = p < lo + zone ? p - (lo + zone) : p > hi - zone ? p - (hi - zone) : 0;
  if (!d) return 0;
  return Math.sign(d) * Math.min(max, Math.ceil((Math.abs(d) / zone) * (max / 2)));
}

/**
 * Scroll (px) that keeps the content under `anchor` (px from the view's left edge) in place when
 * the scale changes from `k0` to `k1` px per unit (zoom around the pointer). Never negative.
 */
export function zoomScroll(scroll: number, anchor: number, k0: number, k1: number): number {
  return Math.max(0, ((scroll + anchor) / k0) * k1 - anchor);
}

/**
 * Scale (px per unit, within [min, max]) and scroll (px) that show the range [a, b] across a view
 * `w` px wide. A range the limits do not let fill the view exactly is centred in it.
 */
export function zoomToRange(a: number, b: number, w: number, min: number, max: number): { k: number; scroll: number } {
  const lo = Math.min(a, b), hi = Math.max(a, b);
  const k = Math.min(max, Math.max(min, w / Math.max(1e-9, hi - lo)));
  return { k, scroll: Math.max(0, ((lo + hi) / 2) * k - w / 2) };
}

/**
 * The rows a vertical span covers. `tops` holds each row's top and, last, the bottom of the
 * last row. Returns the first and last row the span [y0, y1] touches (either order), held to
 * the rows there are; null when there are none. A zoom box marks whole rows with it.
 */
export function rowsInSpan(tops: readonly number[], y0: number, y1: number): [number, number] | null {
  const n = tops.length - 1;
  if (n < 1) return null;
  const at = (y: number) => {
    let i = 0;
    while (i < n - 1 && y >= tops[i + 1]) i++;
    return i;
  };
  const lo = Math.min(y0, y1), hi = Math.max(y0, y1), first = at(lo);
  let last = at(hi);
  // a span that ends exactly on a boundary does not take the row below it
  if (last > first && hi <= tops[last]) last--;
  return [first, last];
}

/**
 * Row heights that make rows `i0..i1` fill a view `viewH` px tall, and the scroll that puts
 * row `i0` at its top. Every row is scaled by the same factor (they keep their proportions)
 * and held within [min, max]; `extra[i]` is height under row `i` that does not scale (open
 * take lanes). Heights are whole pixels, placed so the marked rows add up to `viewH` exactly
 * whenever the limits allow it.
 */
export function fitRows(heights: readonly number[], extra: readonly number[], i0: number, i1: number, viewH: number, min: number, max: number): { heights: number[]; scroll: number } {
  let sum = 0, fixed = 0;
  for (let i = i0; i <= i1; i++) { sum += heights[i]; fixed += extra[i] ?? 0; }
  const f = sum > 0 ? Math.max(0, viewH - fixed) / sum : 1;
  const out = heights.slice();
  // rounded on the running total, outward from the first marked row: no error adds up
  const lay = (from: number, to: number, step: 1 | -1) => {
    let acc = 0;
    for (let i = from; i !== to; i += step) {
      const a = Math.round(acc);
      acc += heights[i] * f;
      out[i] = Math.min(max, Math.max(min, Math.round(acc) - a));
    }
  };
  lay(i0, heights.length, 1);
  lay(i0 - 1, -1, -1);
  let scroll = 0;
  for (let i = 0; i < i0; i++) scroll += out[i] + (extra[i] ?? 0);
  return { heights: out, scroll };
}

/** Units a "fit everything" zoom shows: the content's end rounded up to a whole `unit`, at least `minSpan`. */
export function fitSpan(end: number, unit: number, minSpan: number): number {
  return Math.max(minSpan, Math.ceil(Math.max(0, end) / unit - 1e-9) * unit);
}
