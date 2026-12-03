import { createDetachedRoot, createSignal, effect } from '../lib/reactive';
import { be } from '../api/backend';
import type { Id, MidiStatus } from '../api/types';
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
export const midiHeld = held;
export const midiFollow = follow;

let started = false;
let flashTimer: ReturnType<typeof setTimeout> | undefined;

/** Call once at app start: loads status and listens for device and note events. */
export function startMidi() {
  if (started) return; started = true;
  be().midiStatus().then(setStatus).catch(() => {});
  void be().on('midi-status', st => {
    setStatus(st);
    if (!st?.connected) setHeld([]); // unplugged mid-chord: its note-offs never come
  });
  void be().on('midi-note', ev => {
    setStatus(s => (s ? { ...s, lastNote: ev.note, noteCount: ev.count } : s));
    setHeld(h => heldAfter(h, ev.note.key, ev.note.on));
    if (ev.note.on) { setFlash(true); clearTimeout(flashTimer); flashTimer = setTimeout(() => setFlash(false), 120); }
  });
  // called from App's onMount: a root of its own (Solid 2 creates no primitive in a callback)
  createDetachedRoot(() => effect(() => {
    const ch = U.selCh ?? null;
    if (follow() && ch != null && status()?.target !== ch) void setMidiTarget(ch);
  }));
}

export async function selectMidiDevice(id: string | null) { setStatus(await be().midiSelectDevice(id)); }
export async function setMidiTarget(ch: Id | null) { setStatus(await be().midiSetTarget(ch)); }
/** FL's default note velocity (100 of 127). */
export const DEFAULT_FIXED_VELOCITY = 100;
export async function setMidiVelocity(fixed: number | null) { setStatus(await be().midiSetVelocity(fixed)); }
export function setMidiFollow(on: boolean) {
  setFollowSig(on);
  try { localStorage.setItem(FOLLOW_KEY, on ? '1' : '0'); } catch { /* private window */ }
}

const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
/** MIDI key → "C4" (60 = C4, as in the piano roll). */
export const keyName = (k: number) => NAMES[k % 12] + (Math.floor(k / 12) - 1);

/** The held keys after a key goes down (`on`) or up, kept ascending. */
export function heldAfter(held: readonly number[], key: number, on: boolean): readonly number[] {
  const rest = held.filter(k => k !== key);
  return on ? [...rest, key].sort((a, b) => a - b) : rest;
}

/** What the toolbar shows for the held keys: nothing held → null; one → its name ("C4");
 * a chord it knows → the chord ("Cmaj7"); anything else → the lowest key and how many more ("C4+2"). */
export function heldLabel(keys: readonly number[]): { text: string; chord: boolean } | null {
  if (!keys.length) return null;
  if (keys.length === 1) return { text: keyName(keys[0]), chord: false };
  const name = chordName([...keys]);
  return name.endsWith('?') ? { text: keyName(keys[0]) + '+' + (keys.length - 1), chord: false } : { text: name, chord: true };
}
