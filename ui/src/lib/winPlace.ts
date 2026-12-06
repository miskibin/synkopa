// Where a floating window goes so it stops covering a docked panel (the Mixer it just asked to show).

export interface Rect { x: number; y: number; w: number; h: number }

const overlap = (a: Rect, b: Rect) =>
  Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)) * Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(v, Math.max(lo, hi)));

/**
 * The window's new top-left so it covers `avoid` as little as it can, kept inside `bounds`: moved
 * straight above, below, left or right of it, whichever hides least of it (then whichever moves
 * the window least). Null when it does not cover it, or no move would uncover any more of it.
 */
export function clearOf(win: Rect, avoid: Rect, bounds: Rect): { x: number; y: number } | null {
  const now = overlap(win, avoid);
  if (now <= 0) return null;
  const fitX = (x: number) => clamp(x, bounds.x, bounds.x + bounds.w - win.w);
  const fitY = (y: number) => clamp(y, bounds.y, bounds.y + bounds.h - win.h);
  const tries = [
    { x: win.x, y: fitY(avoid.y - win.h) },
    { x: win.x, y: fitY(avoid.y + avoid.h) },
    { x: fitX(avoid.x - win.w), y: win.y },
    { x: fitX(avoid.x + avoid.w), y: win.y },
  ];
  let best: { x: number; y: number; o: number; d: number } | null = null;
  for (const p of tries) {
    const o = overlap({ ...win, ...p }, avoid), d = Math.abs(p.x - win.x) + Math.abs(p.y - win.y);
    if (!best || o < best.o || (o === best.o && d < best.d)) best = { ...p, o, d };
  }
  return best && best.o < now ? { x: best.x, y: best.y } : null;
}
