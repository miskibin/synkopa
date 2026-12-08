// What an export covers, drawn small: the Playlist's clips (for a pattern, its notes per
// channel) with the rendered range framed, and the tail fading out after it (Auto) or folded
// back onto its start (Wrap, with an arrow from the end to the start). Shared by the audio
// and video export dialogs.
import { For, Show } from 'solid-js';
import { exportRange, overviewRuns, songEnd } from '../lib/export';
import type { Id, Project } from '../api/types';

const MAP_ROWS = 5, MAP_COLS = 160;
/** Share of the strip kept free on the right for the tail. */
const MAP_TAIL = 0.06;

export function RangeMap(p: { project: Project; pattern: Id | null; loop: boolean; tail: 'cut' | 'auto' | 'wrap' }) {
  const view = () => {
    const pr = p.project;
    if (p.pattern != null) {
      const pt = pr.patterns.find(x => x.id === p.pattern);
      const r = exportRange(pr, false, p.pattern);
      const notes = pt?.notes ?? [];
      const chans = [...new Set(notes.map(n => n.ch))];
      const spans = notes.map(n => ({ lane: chans.indexOf(n.ch), from: n.step / 4, to: (n.step + Math.max(n.len, 0.5)) / 4 }));
      return { span: r.to, from: r.from, to: r.to, notes: true, runs: overviewRuns(spans, Math.max(1, chans.length), r.to, MAP_ROWS, MAP_COLS) };
    }
    const r = exportRange(pr, p.loop, null);
    const span = Math.max(songEnd(pr), r.to);
    const spans = pr.clips.filter(c => !c.muted).map(c => ({ lane: c.track, from: c.start, to: c.start + c.len }));
    return { span, from: r.from, to: r.to, notes: false, runs: overviewRuns(spans, Math.max(1, pr.tracks.length), span, MAP_ROWS, MAP_COLS) };
  };
  const k = 100 * (1 - MAP_TAIL);
  const pct = (beat: number) => beat / Math.max(1e-9, view().span) * k;
  const col = (c: number) => c / MAP_COLS * k;
  const sel = () => ({ left: pct(view().from) + '%', width: Math.max(0.4, pct(view().to) - pct(view().from)) + '%' });
  return (
    <div class={['exrange', p.tail]} aria-hidden="true">
      <For each={view().runs}>{r => (
        <i class={{ n: view().notes }} style={{ top: 3 + r.row * 4.5 + 'px', left: col(r.a) + '%', width: `max(1px, calc(${col(r.b - r.a)}% - 1px))` }} />
      )}</For>
      <Show when={p.tail !== 'cut'}>
        <div class="tl" style={{ left: (p.tail === 'wrap' ? pct(view().from) : pct(view().to)) + '%', width: 100 * MAP_TAIL + '%' }} />
      </Show>
      <div class="sel" style={sel()} />
      <Show when={p.tail === 'wrap'}><div class="wrapa" style={sel()} /></Show>
    </div>
  );
}
