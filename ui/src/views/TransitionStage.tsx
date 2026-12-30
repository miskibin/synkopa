// The end of the selection as the Playlist shows it: the same ruler, grid and clips, with the
// ending's window over it. Its left edge drags to another length.
import { For, untrack } from 'solid-js';
import type { Clip, Project, Track } from '../api/types';
import { effect, onCleanup, onMount } from '../lib/reactive';
import { snapPx } from './playlistTile';
import { drawGrid, gridLookups } from './playlistDraw';
import { peaksVersion } from '../state/peaks';
import { rawOf, S, srcOf } from '../state/store';
import { track as trackDrag } from '../ui/drag';
import { addFrameTask, fitCanvas, Layer, releaseCanvases } from '../ui/frameLoop';
import { InstIcon, trackIcon } from '../ui/instIcons';
import { rgba, T, themeVersion } from '../ui/theme';
import { drawRuler, RULER_H } from '../ui/timeRuler';
import { ENDINGS, outline, type Ending } from '../ui/transitionArt';

/** Lanes drawn at most; a larger selection says how many more there are. */
const MAX_LANES = 4;
const LANE_H = [0, 62, 48, 40, 34];
/** Beats of the next section in view: what the preview plays. */
const AFTER = 4;

export function TransitionStage(p: {
  clips: Clip[]; end: number; kind: Ending; beats: number; lengths: number[]; busy: boolean;
  /** Beat of the running audition, or null. */
  playhead: () => number | null;
  onBeats: (beats: number) => void;
}) {
  const { end, lanes, more, from, view } = untrack(() => {
    const { clips, end } = p;
    const used = [...new Set(clips.map(c => c.track))].sort((a, b) => a - b);
    const lanes = used.slice(0, MAX_LANES), raw = rawOf(S.project), h = LANE_H[lanes.length];
    const from = Math.max(0, end - Math.max(...p.lengths) - 2);
    const tracks: Track[] = lanes.map(i => ({ ...raw.tracks[i], h }));
    const view: Project = {
      ...raw, tracks,
      clips: raw.clips.filter(c => lanes.includes(c.track) && c.start < end + AFTER && c.start + c.len > from).map(c => ({ ...c, track: lanes.indexOf(c.track) })),
    };
    return { end, lanes: tracks, more: used.length - lanes.length, from, view };
  });
  const laneH = lanes[0]?.h ?? 0, H = RULER_H + laneH * lanes.length;
  const span = end + AFTER - from;
  const lookups = gridLookups(view), base = new Layer();
  let cv!: HTMLCanvasElement, box!: HTMLDivElement;
  let W = 0, dirty = true;
  const x = (beat: number) => (beat - from) * W / span;

  const paint = () => {
    const g = cv.getContext('2d');
    if (!g || W <= 0) return;
    fitCanvas(cv, W, H);
    const dpr = cv.width / W, bw = W / span, { kind, beats } = p;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.drawImage(base.get(W, H, 'stage' + peaksVersion(), c => {
      c.fillStyle = T.grid; c.fillRect(0, 0, W, H);
      drawRuler(c, from * bw, W, bw, null, null, RULER_H, view.sigPoints);
      c.save();
      c.beginPath(); c.rect(0, RULER_H, W, H - RULER_H); c.clip();
      c.translate(0, RULER_H);
      drawGrid(c, {
        offX: from * bw, offY: 0, W, H: H - RULER_H, bw, snap: 1, spb: 60 / view.bpm, dpr,
        tops: lanes.map((_, i) => i * laneH).concat(lanes.length * laneH), sel: new Set(), editable: false, recArmedBg: false,
      }, view, null, lookups);
      c.restore();
    }, dpr), 0, 0);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const color = ENDINGS[kind].color, a = x(end - beats), b = x(end), top = RULER_H + 5, foot = H - 3;
    // before the window: untouched, so it steps back
    g.fillStyle = rgba(T.bg0, 0.35); g.fillRect(0, RULER_H, a, H - RULER_H);
    g.fillStyle = rgba(color, 0.32); g.fillRect(a, 0, b - a, RULER_H - 1);
    g.fillStyle = rgba(T.bg0, 0.5); g.fillRect(a, RULER_H, b - a, H - RULER_H);
    g.fillStyle = rgba(color, 0.14); g.fillRect(a, RULER_H, b - a, H - RULER_H);
    const y = (beat: number) => foot - outline(kind, beat, beats) * (foot - top);
    // an ending that stops at the boundary has no line after it
    const last = outline(kind, beats + 0.01, beats) > 0 ? W : b;
    g.beginPath(); g.moveTo(a, foot);
    for (let px = a; px <= last; px += 0.5) g.lineTo(px, y((px - a) / bw));
    g.strokeStyle = color; g.lineWidth = 1.75; g.lineJoin = 'round'; g.stroke();
    g.lineTo(last, foot); g.closePath();
    g.fillStyle = rgba(color, 0.3); g.fill();
    g.fillStyle = color;
    g.fillRect(Math.round(a), 0, 2, H);
    g.fillRect(Math.round(b) - 1, 0, 2, H);
    const head = p.playhead();
    if (head != null) { g.fillStyle = T.playhead; g.fillRect(Math.round(x(head)), 0, 1.5, H); }
  };

  effect(() => { void p.kind; void p.beats; peaksVersion(); themeVersion(); dirty = true; });
  onMount(() => {
    const fit = () => { W = snapPx(box.clientWidth, window.devicePixelRatio || 1); dirty = true; };
    const ro = new ResizeObserver(fit);
    ro.observe(box); fit();
    let running = false;
    const off = addFrameTask(() => {
      const now = p.playhead() != null;
      if (dirty || now || running) { dirty = false; paint(); }
      running = now;
    });
    onCleanup(() => { ro.disconnect(); off(); releaseCanvases(cv, base); });
  });

  const pick = (clientX: number) => {
    const r = box.getBoundingClientRect();
    const want = Math.max(0.01, end - from - (clientX - r.left) / r.width * span);
    const near = p.lengths.reduce((best, n) => (Math.abs(Math.log(n / want)) < Math.abs(Math.log(best / want)) ? n : best));
    if (near !== p.beats) p.onBeats(near);
  };
  const down = (e: PointerEvent) => {
    if (e.button !== 0 || p.busy) return;
    e.preventDefault();
    pick(e.clientX);
    trackDrag(ev => pick(ev.clientX), null, 'ew-resize', e.pointerId);
  };
  return <div class="tr-stage" style={{ height: H + 'px' }}>
    <div class="tr-lanes" style={{ 'padding-top': RULER_H + 'px' }}>
      <For each={lanes}>{l => <div style={{ height: laneH + 'px', '--lane-c': l.color }}>
        <InstIcon id={trackIcon(l)} name={l.name} size={14} /><span class="ell">{l.name}</span></div>}
      </For>
      {more > 0 && <em title={untrack(() => p.clips).map(c => srcOf(c)?.name).join(', ')}>+{more}</em>}
    </div>
    <div class="tr-view" ref={box} onPointerDown={down}><canvas ref={cv} aria-hidden="true" /></div>
  </div>;
}
