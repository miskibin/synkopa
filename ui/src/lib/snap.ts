import { t } from './i18n';

// Grid snapping. `snap` is the select value: -1 = auto, 0 = off, otherwise beats.
// Named as note values, like the Piano roll's grid: a beat is a quarter note, so 1/4 beat = 1/16.
export const SNAPS: [string, number][] = [
  ['Snap: auto', -1], ['Snap: off', 0], ['Snap: 1/64', 1 / 16], ['Snap: 1/32', 0.125], ['Snap: 1/16', 0.25], ['Snap: 1/12', 1 / 3],
  ['Snap: 1/8', 0.5], ['Snap: 1/4', 1], ['Snap: bar', 4],
];

export function snapName(u: number): string {
  if (u === 1 / 16) return '1/64';
  if (u === 0.125) return '1/32';
  if (u === 0.25) return '1/16';
  if (Math.abs(u - 1 / 3) < 1e-6) return '1/12';
  if (u === 0.5) return '1/8';
  if (u === 1) return '1/4';
  if (u === 2) return '1/2';
  if (u === 4) return 'bar';
  return t('a.snap.offName');
}

/** Smallest of [1/16, 1/8, ¼, ½, 1, 2, 4] beats whose on-screen width is at least 10 px. */
export function autoSnap(pxPerBeat: number): number {
  return [1 / 16, 0.125, 0.25, 0.5, 1, 2, 4].find(u => u * pxPerBeat >= 10) ?? 4;
}

export function snapRes(snap: number, pxPerBeat: number): number {
  return snap < 0 ? autoSnap(pxPerBeat) : snap;
}

/**
 * Positions per beat when nothing snaps (Alt held, or Snap: off): the one place the free
 * resolution of the Playlist (clip moves, trims, slips, slices) and the Piano roll (`snapStep`)
 * comes from. A power of two, so every free position is an exact binary fraction and files
 * written with the coarser 64 (Playlist) and 128 (Piano roll) per beat stay on it.
 */
export const FREE_PER_BEAT = 256;
/** `b` beats on the free resolution. */
export const freeRound = (b: number): number => Math.round(b * FREE_PER_BEAT) / FREE_PER_BEAT;

export function snapRound(b: number, unit: number): number {
  return unit ? Math.round(b / unit) * unit : freeRound(b);
}
export function snapFloor(b: number, unit: number): number {
  return unit ? Math.floor(b / unit + 1e-9) * unit : freeRound(b);
}

export function snapLabel(snap: number, pxPerBeat: number): string {
  return snap < 0 ? 'Snap: auto · ' + snapName(autoSnap(pxPerBeat)) : snap === 0 ? t('a.snap.off') : (SNAPS.find(s => s[1] === snap)?.[0] ?? 'Snap');
}

/** How close, in screen pixels, a dragged clip edge must come to a neighbour's edge to stick to it. */
export const EDGE_MAGNET_PX = 8;

/** The clip edges a drag can stick to, per track and sorted: every start and end of the clips that do not move. */
export function edgeIndex(clips: readonly { track: number; start: number; len: number }[]): Map<number, number[]> {
  const m = new Map<number, number[]>();
  for (const c of clips) {
    const a = m.get(c.track) ?? [];
    a.push(c.start, c.start + c.len);
    m.set(c.track, a);
  }
  for (const a of m.values()) a.sort((x, y) => x - y);
  return m;
}

/** Index of the edge of sorted `edges` nearest to `at` (−1 when there are none): a binary search,
 *  so a pointer move stays cheap on busy tracks. */
function nearest(edges: readonly number[], at: number): number {
  let lo = 0, hi = edges.length;
  if (!hi) return -1;
  while (lo < hi) { const mid = (lo + hi) >> 1; if (edges[mid] < at) lo = mid + 1; else hi = mid; }
  if (lo === edges.length) return lo - 1;
  return lo > 0 && at - edges[lo - 1] < edges[lo] - at ? lo - 1 : lo;
}

/**
 * Clip-edge magnet for a move: the distance `raw` (beats) adjusted so that the moving clip
 * edge nearest to a neighbour's edge (on the track it lands on, `dt` tracks away) lands exactly
 * on it, when they are at most `radius` beats apart; `null` when none is that close (the grid
 * snap applies). Works between grid lines: two vocal phrases butt together without zooming in.
 * Each moving edge looks up its neighbour by binary search: O(m log n) for m moving clips.
 */
export function magnetMove(
  moving: readonly { track: number; start: number; len: number }[], edges: Map<number, number[]>, raw: number, dt: number, radius: number,
): number | null {
  let best: number | null = null, bestGap = radius;
  for (const c of moving) {
    const near = edges.get(c.track + dt);
    if (!near) continue;
    for (let k = 0; k < 2; k++) {
      const mine = c.start + raw + (k ? c.len : 0), i = nearest(near, mine);
      if (i < 0) continue;
      const gap = Math.abs(near[i] - mine);
      if (gap <= bestGap) { bestGap = gap; best = raw + (near[i] - mine); }
    }
  }
  return best;
}

/** [`magnetMove`] for one edge at beat `at` on `track` (a trim): the neighbour edge it sticks to, or `null`. */
export function magnetEdge(at: number, track: number, edges: Map<number, number[]>, radius: number): number | null {
  const e = edges.get(track) ?? [], i = nearest(e, at);
  return i >= 0 && Math.abs(e[i] - at) <= radius ? e[i] : null;
}
