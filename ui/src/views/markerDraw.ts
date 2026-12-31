// The Playlist's marker strip: a thin row above the ruler that shows the song's time markers
// (FL Studio's time markers) as flags with their names. Only drawn while the song has markers.
import { onFont, SANS } from '../ui/font';
import type { Id, Marker } from '../api/types';
import { LABEL_PAD, layoutMarkers, type MarkerBox } from '../lib/markers';
import { rgba, T } from '../ui/theme';

/** Strip height (px). */
export const MARKER_H = 18;
export let MARKER_FONT = '';
onFont(() => { MARKER_FONT = '500 11px ' + SANS; });

let measureCtx: CanvasRenderingContext2D | null = null;
/** Text width in the strip's font (a shared offscreen context: hit tests need it before a paint). */
export function markerTextWidth(s: string): number {
  if (!measureCtx) {
    measureCtx = typeof document !== 'undefined' ? document.createElement('canvas').getContext('2d') : null;
    if (!measureCtx) return s.length * 6.5;
  }
  measureCtx.font = MARKER_FONT;
  return measureCtx.measureText(s).width;
}

// Only retain the last layout. Compare primitive snapshots because Solid can update
// a marker in place. Pointer moves and paints should not serialize the entire list.
let lastZoom = NaN;
let lastFont = '';
let lastMarkers: Marker[] = [];
let lastBoxes: MarkerBox[] = [];

export function markerBoxes(markers: readonly Marker[] | undefined, bw: number): MarkerBox[] {
  const list = markers ?? [];
  if (bw === lastZoom && MARKER_FONT === lastFont && list.length === lastMarkers.length && list.every((m, i) => {
    const prev = lastMarkers[i];
    return m.id === prev.id && m.at === prev.at && m.name === prev.name && m.color === prev.color;
  })) return lastBoxes;
  lastBoxes = layoutMarkers(list, bw, markerTextWidth);
  lastMarkers = list.map(m => ({ ...m }));
  lastZoom = bw;
  lastFont = MARKER_FONT;
  return lastBoxes;
}

/**
 * Draws the strip `W` px wide from content x `offX`. `focus` = the marker under the pointer or
 * being dragged (drawn brighter). A marker's own colour tints its flag and label; the rest
 * keep the usual amber.
 */
export function drawMarkers(g: CanvasRenderingContext2D, offX: number, W: number, boxes: readonly MarkerBox[], focus: Id | null, H = MARKER_H) {
  g.fillStyle = T.rulerBg; g.fillRect(0, 0, W, H);
  g.save(); g.translate(-offX, 0);
  g.font = MARKER_FONT; g.textBaseline = 'middle';
  for (const b of boxes) {
    if (b.x1 < offX - 4 || b.x - 4 > offX + W) continue;
    const on = b.id === focus, x = Math.round(b.x), col = b.color ?? T.amber;
    if (b.text) {
      g.fillStyle = rgba(col, on ? 0.32 : 0.16);
      g.fillRect(x, 2, Math.max(0, b.x1 - x), H - 5);
    }
    g.fillStyle = col; g.fillRect(x, 0, on ? 2 : 1.5, H - 1);
    if (b.text) { g.fillStyle = on ? T.fgHi : T.fg2; g.fillText(b.text, x + LABEL_PAD, (H - 1) / 2 + 0.5); }
  }
  g.restore();
  g.fillStyle = T.bg0; g.fillRect(0, H - 1, W, 1);
}

/** Thin lines on the ruler under each marker, so a section's start reads against the bar numbers. */
export function drawMarkerTicks(g: CanvasRenderingContext2D, offX: number, W: number, markers: readonly Marker[] | undefined, bw: number, H: number) {
  if (!markers?.length) return;
  for (const m of markers) {
    const x = Math.round(m.at * bw - offX);
    if (x >= -1 && x <= W + 1) {
      g.fillStyle = rgba(m.color ?? T.amber, 0.7);
      g.fillRect(x, 0, 1, H - 1);
    }
  }
}
