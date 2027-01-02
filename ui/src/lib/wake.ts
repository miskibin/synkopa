// Wakes the shared frame loop (`ui/frameLoop.ts`). Apart from it so that the state layer, which also
// runs without a window (tests), can announce a change without loading the loop.
let wake: (() => void) | null = null;

/** Something moves or is about to: run every frame for a while. Cheap enough to call per event. */
export function wakeFrames() { wake?.(); }
/** The frame loop hooks itself in. */
export function onWake(fn: () => void) { wake = fn; }

let hold: ((draw: () => void) => void) | null = null;

/**
 * A note key went down or up; `draw` shows it. The browser hands the page one event at a time, and a
 * frame between two keys of a chord makes the second one late by as long as the frame takes: an
 * arpeggio on a busy window (#912). So the picture waits a moment for the rest of the chord.
 */
export function notesFirst(draw: () => void) { if (hold) hold(draw); else draw(); }
/** The frame loop hooks itself in. */
export function onNotesFirst(fn: (draw: () => void) => void) { hold = fn; }
