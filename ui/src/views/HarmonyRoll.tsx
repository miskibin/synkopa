import { createMemo } from 'solid-js';
import { effect, onCleanup } from '../lib/reactive';
import { tempoClock } from '../lib/tempoLane';
import { S } from '../state/store';
import { tele } from '../state/telemetry';
import { addFrameTask } from '../ui/frameLoop';
import type { HarmonyAlternative, Pattern } from '../api/types';

type RollNote = { step: number; len: number; key: number };

/** Time in sixteenth steps. Clip sustained notes at the edges of the planned passage.
 * Use two paths instead of mounting a DOM node for every MIDI event. */
export function HarmonyRoll(props: {
  alt: HarmonyAlternative;
  playing: boolean;
  from: number;
  pattern?: Pattern;
  channel?: number;
  root?: number;
  selected?: number[] | null;
}) {
  const paths = createMemo(() => {
    const chords = props.alt.chords;
    const start = (chords[0]?.start ?? 0) * 4;
    const last = chords.at(-1);
    const span = last ? (last.start + last.len) * 4 - start : 0;
    if (span <= 0) return { tones: '', melody: '' };
    const sel = props.selected ? new Set(props.selected) : null;
    const melody: RollNote[] = [];
    props.pattern?.notes.forEach((n, i) => {
      const len = n.len > 0 ? n.len : 1;
      if (n.ch === props.channel && !n.muted && !n.slide && (n.v ?? 1) > 0 &&
          (!sel || sel.has(i)) && n.step < start + span && n.step + len > start)
        melody.push({ step: n.step, len, key: n.p ?? props.root ?? 60 });
    });
    let lo = 127, hi = 0;
    for (const notes of [melody, props.alt.notes]) {
      for (const n of notes) { lo = Math.min(lo, n.key); hi = Math.max(hi, n.key); }
    }
    const dy = Math.min(7, 112 / Math.max(1, hi - lo));
    const gap = span / Math.max(300, chords.length * 48);
    const path = (notes: RollNote[]) => notes.map(n => {
      const x = Math.max(0, n.step - start);
      const width = Math.min(span, n.step + n.len - start) - x;
      if (width <= 0) return '';
      const y = 68 + ((lo + hi) / 2 - n.key) * dy;
      const inset = Math.min(gap, width * 0.1);
      return `M${x + inset} ${y}h${width - 2 * inset}`;
    }).join('');
    return { tones: path(props.alt.notes), melody: path(melody), start, span, height: Math.min(5, dy * 1.15) };
  });
  let cursor!: SVGLineElement;
  effect(() => {
    cursor.style.visibility = 'hidden';
    if (!props.playing) return;
    const clock = tempoClock(S.project.tempoPoints, S.project.bpm);
    const origin = clock.secondsAt(props.from);
    const { start = 0, span = 0 } = paths();
    const from = props.from;
    onCleanup(addFrameTask(() => {
      const pos = tele.frame.previewPos;
      const x = (clock.beatAt(origin + pos) - from) * 4 - start;
      const visible = pos >= 0 && x >= 0 && x < span;
      cursor.style.visibility = visible ? 'visible' : 'hidden';
      if (visible) cursor.setAttribute('transform', `translate(${x} 0)`);
    }));
  });
  return (
    <svg class="harm-roll" viewBox={`0 0 ${paths().span || 1} 136`} preserveAspectRatio="none" aria-hidden="true">
      <path d={paths().tones} stroke="var(--blue)" stroke-width={paths().height} />
      <path d={paths().melody} stroke="var(--fg-hi)" stroke-width={paths().height} />
      <line ref={cursor} y2="136" stroke="var(--fg-hi)" stroke-width="1.5" vector-effect="non-scaling-stroke" />
    </svg>
  );
}
