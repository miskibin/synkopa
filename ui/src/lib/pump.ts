// Pump's curve maths, the same as dsp::pump (the window draws it, the mock plays it).
import type { Id, Project, PumpCurve } from '../api/types';
import { clamp } from './format';
import { valueAt } from './automation';

/** dsp::pump::LENGTH_BEATS */
export const PUMP_LEN_BEATS = [0.5, 1, 2, 4];

/** Where the knee moves for `slope` −1..1 (dsp::pump::knee_at). */
export function kneeAt(knee: number, slope: number): number {
  return clamp(knee * Math.pow(2, clamp(slope, -1, 1) * 1.5), 0.02, 0.95);
}

/** The curve's phase for `phase` with the knee moved from `knee` to `to` (dsp::pump::remap). */
export function remap(phase: number, knee: number, to: number): number {
  return phase < to ? phase * knee / to : knee + (phase - to) * (1 - knee) / Math.max(1e-9, 1 - to);
}

/** Curve gain 0..1 at `phase` 0..1 with `slope` −1..1 (dsp::pump::curve_gain). */
export function curveGain(c: PumpCurve, phase: number, slope: number): number {
  const x = remap(clamp(phase, 0, 1), c.knee, kneeAt(c.knee, slope));
  return clamp(valueAt(c.points, x) ?? 1, 0, 1);
}

/** The gain the effect applies: the curve scaled by Mix 0..1. */
export const pumpGain = (c: PumpCurve, phase: number, slope: number, mix: number) => 1 + (curveGain(c, phase, slope) - 1) * clamp(mix, 0, 1);

/** The slope (−1..1) that puts curve `c`'s knee at `phase` (dragging the display). */
export function slopeFor(c: PumpCurve, phase: number): number {
  return clamp(Math.log2(clamp(phase, 0.02, 0.95) / c.knee) / 1.5, -1, 1);
}

/** Button order: Kickstart-style columns (4 sidechain columns, then one per small group), two rows. */
export function buttonOrder(curves: PumpCurve[]): number[][] {
  const top: number[] = [], bottom: number[] = [];
  const groups: string[] = [];
  curves.forEach(c => { if (!groups.includes(c.group)) groups.push(c.group); });
  for (const g of groups) {
    const ids = curves.map((c, i) => (c.group === g ? i : -1)).filter(i => i >= 0);
    const half = Math.ceil(ids.length / 2);
    top.push(...ids.slice(0, half)); bottom.push(...ids.slice(half));
  }
  return [top, bottom];
}

/** Whether notes reach insert `id` (Pump's Follow then listens to them, MIDI), routed the way the
 *  engine plays them: a channel with its own insert plays there; a channel without one plays into
 *  the insert of the track its pattern clip sits on. Muted clips and notes play nothing. */
export function notesReach(p: Project, id: Id): boolean {
  const chans = new Map((p.channels ?? []).map(c => [c.id, c]));
  if ((p.channels ?? []).some(c => c.insert === id)) return true;
  for (const c of p.clips) {
    if (c.kind !== 'pat' || c.muted || p.tracks[c.track]?.insert !== id) continue;
    const pat = p.patterns.find(x => x.id === c.ref);
    if (pat?.notes.some(n => !n.muted && (chans.get(n.ch)?.insert ?? null) == null)) return true;
  }
  return false;
}
