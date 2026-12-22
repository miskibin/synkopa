// Wakes the shared frame loop (`ui/frameLoop.ts`). Apart from it so that the state layer, which also
// runs without a window (tests), can announce a change without loading the loop.
let wake: (() => void) | null = null;

/** Something moves or is about to: run every frame for a while. Cheap enough to call per event. */
export function wakeFrames() { wake?.(); }
/** The frame loop hooks itself in. */
export function onWake(fn: () => void) { wake = fn; }
