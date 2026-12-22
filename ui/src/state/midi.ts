import { createDetachedRoot, createSignal, effect } from '../lib/reactive';
import { be } from '../api/backend';
import type { Id, MidiDevice, MidiOutputs, MidiStatus, VelocityCurve } from '../api/types';
import { U } from './ui';
import { chordName } from '../lib/transforms';

/**
 * MIDI keyboard state for the UI: status from the backend, a short activity flash on every key,
 * and the target channel. "Follow" (default) sends the keyboard to the channel selected in the
 * Channel Rack / piano roll; a fixed channel can be chosen in Settings instead.
 */
const [status, setStatus] = createSignal<MidiStatus | null>(null);
const [flash, setFlash] = createSignal(false);
/** The keys held on the MIDI keyboard right now, ascending. */
const [held, setHeld] = createSignal<readonly number[]>([], { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
const FOLLOW_KEY = 'wave.midiFollow';
const readFollow = () => { try { return localStorage.getItem(FOLLOW_KEY) !== '0'; } catch { return true; } };
const [follow, setFollowSig] = createSignal(readFollow());

export const midiStatus = status;
export const midiFlash = flash;
/** MIDI out (issue #477): the ports Settings ▸ Outputs lists, and which have transport sync. */
const [outs, setOuts] = createSignal<MidiDevice[]>([]);
const [clockPorts, setClockPorts] = createSignal<string[]>([]);
export const midiOutputs = outs;
export const midiClockPorts = clockPorts;
/** The Mackie surface's claimed output never reaches the pickers that consume `midiOutputs`
 *  (Settings ▸ Outputs, the channel "plays on" menu): the surface speaks that port alone. */
const claimOuts = (o: MidiOutputs) => {
  setOuts(o.devices.filter(d => d.name !== o.surface));
  setClockPorts(o.clock);
};
export const midiHeld = held;
/** Clear any held MIDI keys (e.g. on panic / Stop sound, where note-offs may never arrive). */
export function clearMidiHeld() { setHeld([]); }
export const midiFollow = follow;
/** How hard the last key was struck (1..127, before the velocity curve); null = no key since the app started. */
const [lastHit, setLastHit] = createSignal<number | null>(null);
export const midiLastHit = lastHit;

let started = false;
let flashTimer: ReturnType<typeof setTimeout> | undefined;

/** Call once at app start: loads status and listens for device and note events. */
export function startMidi() {
  if (started) return; started = true;
  be().midiStatus().then(s => { setStatus(s); if (s.lastNote?.on && s.lastNote.inVelocity) setLastHit(s.lastNote.inVelocity); }).catch(() => {});
  void be().midiListOutputs().then(claimOuts).catch(() => {});
  void be().on('midi-status', st => {
    const before = status()?.connected?.id ?? null;
    setStatus(st);
    if (heldClears(before, st)) setHeld([]);
  });
  void be().on('midi-note', ev => {
    setStatus(s => (s ? { ...s, lastNote: ev.note, noteCount: ev.count } : s));
    setHeld(h => heldAfter(h, ev.note.key, ev.note.on));
    if (ev.note.on) setLastHit(ev.note.inVelocity);
    if (ev.note.on) { setFlash(true); clearTimeout(flashTimer); flashTimer = setTimeout(() => setFlash(false), 120); }
  });
  // the hardware's Select button chose a mixer insert: the UI follows it
  void be().on('mcu-select', ev => {
    void import('../state/actions').then(A => A.selectInsert(ev.insertId));
  });
  // a hardware transport action failed where the hardware cannot show it (a take that
  // could not be written, a mic that would not open): the toolbar's Stop report
  void be().on('mcu-transport-error', ev => {
    void import('../state/actions').then(A => A.surfaceTransportError(String(ev.error)));
  });
  // called from App's onMount: a root of its own (Solid 2 creates no primitive in a callback)
  createDetachedRoot(() => effect(() => {
    const ch = U.selCh ?? null;
    if (follow() && ch != null && status()?.target !== ch) void setMidiTarget(ch);
  }));
}

export async function selectMidiDevice(id: string | null) { setStatus(await be().midiSelectDevice(id)); }
/** Output refreshes apply in submission order (like the velocity-curve saves): two quick
 *  claim changes each refresh the shared list, and a stale response never lands after a
 *  newer one. */
let outsQueue: Promise<unknown> = Promise.resolve();
export async function refreshMidiOutputs() {
  const next = outsQueue.catch(() => {}).then(() => be().midiListOutputs()).then(claimOuts);
  outsQueue = next;
  await next;
}
export function setMidiClockPorts(names: string[]) {
  setClockPorts([...names]);
  void be().midiSetClockPorts(names).catch(() => {});
}
export async function setMidiTarget(ch: Id | null) { setStatus(await be().midiSetTarget(ch)); }
/** FL's default note velocity (100 of 127). */
export const DEFAULT_FIXED_VELOCITY = 100;
export async function setMidiVelocity(fixed: number | null) { setStatus(await be().midiSetVelocity(fixed)); }
/** Curve saves run one after another: they reach the engine (and settings.json) in the order they
 *  were made, and the status of an older one never lands after a newer one. */
let curveQueue: Promise<unknown> = Promise.resolve();
export function setMidiVelocityCurve(c: VelocityCurve): Promise<void> {
  const next = curveQueue.catch(() => {}).then(() => be().midiSetVelocityCurve(c)).then(setStatus);
  curveQueue = next;
  return next.then(() => {});
}
export function setMidiFollow(on: boolean) {
  setFollowSig(on);
  try { localStorage.setItem(FOLLOW_KEY, on ? '1' : '0'); } catch { /* private window */ }
}

const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
/** MIDI key → "C4" (60 = C4, as in the piano roll). */
export const keyName = (k: number) => NAMES[k % 12] + (Math.floor(k / 12) - 1);

/** The held keys after a key goes down (`on`) or up, kept ascending. A key pressed twice (overlapping
 * notes of one pitch) stays held until both are released, so it is listed once per press. */
export function heldAfter(held: readonly number[], key: number, on: boolean): readonly number[] {
  if (on) return [...held, key].sort((a, b) => a - b);
  const i = held.indexOf(key);
  return i < 0 ? held : [...held.slice(0, i), ...held.slice(i + 1)];
}

/** Whether a status change ends what was held: the device went away or another one took its place
 * (the old one's note-offs never come). */
export function heldClears(beforeId: string | null, st: MidiStatus | null): boolean {
  const now = st?.connected?.id ?? null;
  return now == null || now !== beforeId;
}

/** What the toolbar shows for the held keys: nothing held → null; one → its name ("C4");
 * a chord it knows → the chord ("Cmaj7"); anything else → the lowest key and how many more ("C4+2"). */
export function heldLabel(keys: readonly number[]): { text: string; chord: boolean } | null {
  const uniq = [...new Set(keys)].sort((a, b) => a - b);
  if (!uniq.length) return null;
  if (uniq.length === 1) return { text: keyName(uniq[0]), chord: false };
  const name = chordName(uniq);
  return name.endsWith('?') ? { text: keyName(uniq[0]) + '+' + (uniq.length - 1), chord: false } : { text: name, chord: true };
}
