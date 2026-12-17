// Pure, zero-allocation-friendly helpers that feed the workspace backdrop with real DAW signals:
// - Low / Mid / High band energy inferred from live Mixer insert peaks + insert/channel roles
// - Active pitch classes (0..11) from held MIDI/typing notes and currently playing pattern notes
import type { Channel, Insert, Pattern } from '../api/types';

export type FreqBand = 'low' | 'mid' | 'high';

const LOW_RE = /\b(kick|bd|bass|sub|808|low|drum|drums|tom)\b/i;
const HIGH_RE = /\b(hat|hats|hihat|hh|cym|cymbal|ride|crash|shaker|perc|clap|snare|top|air|fx|arp)\b/i;

/** Classify a mixer insert into low / mid / high from its name and routed channels. */
export function classifyInsertBand(ins: Insert | undefined, index: number, channels?: readonly Channel[]): FreqBand {
  const name = ins?.name ?? '';
  if (LOW_RE.test(name)) return 'low';
  if (HIGH_RE.test(name)) return 'high';
  if (channels) {
    for (let i = 0; i < channels.length; i++) {
      const c = channels[i];
      if ((c.insert ?? 0) !== index) continue;
      if (LOW_RE.test(c.name)) return 'low';
      if (HIGH_RE.test(c.name)) return 'high';
    }
  }
  return 'mid';
}

export interface BandLevels {
  low: number;
  mid: number;
  high: number;
  master: number;
  pan: number; // -1 (left) .. +1 (right)
}

/**
 * Sample live Low / Mid / High band peaks from Mixer insert telemetry without allocating.
 * Falls back cleanly to Master L/R when only Master has signal (e.g. previews or unrouted sounds).
 */
export function sampleMixBands(
  insPeaks: ReadonlyMap<number, { l: number; r: number }>,
  mixer: readonly Insert[],
  channels: readonly Channel[] | undefined,
  out: BandLevels,
): BandLevels {
  const m = insPeaks.get(0);
  const ml = m?.l ?? 0;
  const mr = m?.r ?? 0;
  const master = Math.min(1, Math.max(ml, mr));
  const pan = ml + mr > 1e-4 ? (mr - ml) / (ml + mr) : 0;

  let low = 0, mid = 0, high = 0;
  let anyInsert = false;
  for (let i = 1; i < mixer.length; i++) {
    const p = insPeaks.get(i);
    if (!p) continue;
    const lv = Math.min(1, Math.max(p.l, p.r));
    if (lv < 1e-4) continue;
    anyInsert = true;
    const band = classifyInsertBand(mixer[i], i, channels);
    if (band === 'low') { if (lv > low) low = lv; }
    else if (band === 'high') { if (lv > high) high = lv; }
    else { if (lv > mid) mid = lv; }
  }

  if (!anyInsert && master > 1e-4) {
    // Graceful fallback when audio only reports on Master
    low = master * 0.85;
    mid = master * 0.72;
    high = master * 0.55;
  }

  out.low = low;
  out.mid = mid;
  out.high = high;
  out.master = master;
  out.pan = pan;
  return out;
}

/**
 * Fill a 12-element Float32Array (pitch classes C..B) with 0..1 intensity from:
 * - currently held MIDI and typing-piano notes
 * - notes sounding at `patStep` in the active pattern (when looping a pattern)
 */
export function samplePitchClasses(
  midiKeys: readonly number[],
  typingKeys: readonly number[],
  pat: Pattern | undefined,
  patStep: number,
  out: Float32Array,
): number {
  out.fill(0);
  let count = 0;
  for (let i = 0; i < midiKeys.length; i++) {
    const pc = ((midiKeys[i] % 12) + 12) % 12;
    if (out[pc] === 0) count++;
    out[pc] = 1;
  }
  for (let i = 0; i < typingKeys.length; i++) {
    const pc = ((typingKeys[i] % 12) + 12) % 12;
    if (out[pc] === 0) count++;
    out[pc] = 1;
  }
  if (pat && patStep >= 0 && pat.notes.length) {
    const len = Math.max(1, pat.len * 4);
    const pos = ((patStep % len) + len) % len;
    const notes = pat.notes;
    for (let i = 0; i < notes.length; i++) {
      const n = notes[i];
      if (n.muted || n.v === 0) continue;
      const dur = n.trig ? 0.5 : Math.max(0.25, n.len);
      if (pos >= n.step && pos < n.step + dur) {
        const key = n.p ?? 60;
        const pc = ((key % 12) + 12) % 12;
        if (out[pc] === 0) count++;
        const v = Math.min(1, Math.max(0.45, n.v ?? 0.8));
        if (v > out[pc]) out[pc] = v;
      }
    }
  }
  return count;
}
