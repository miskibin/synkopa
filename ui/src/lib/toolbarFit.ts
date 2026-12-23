// The toolbar's fit (two rows on shared columns, like FL Studio's bar): as room runs out, the least needed parts step
// aside one level at a time — measured, not guessed from the window width, so a long pattern name,
// a longer translation, the UI scale, the CPU meter or the native window buttons are all accounted
// for. Each level adds to the ones before it (styles.css, `.toolbar.fN`). Everything hidden stays
// reachable elsewhere: loop and song position on the timeline, TAP in the tempo's right-click
// menu, transport toggles and panels in the View menu (F5–F9), Ask on F1.

/** The levels, least needed first (what each one hides is in styles.css). */
export const FIT_LEVELS = [
  'labels',      // f1: the panel buttons' names (Browser, Piano roll, Channel rack, Mixer)
  'gaps',        // f2: tighter gaps
  'typing',      // f3: the typing keyboard's name and octave
  'keycap',      // f4: Ctrl K's key cap
  'ask',         // f5: Ask to icon-only
  'keyname',     // f6: the song key's name (its tiny keyboard stays)
  'cpu',         // f7: Ask (Help/F1) and the CPU meter (Settings → Audio)
  'tap',         // f8: TAP and the BPM tag (TAP stays in the tempo's right-click menu)
  'pattern',     // f9: the pattern name trimmed, its + button; undo and redo (Ctrl+Z / Ctrl+Y)
  'bug',         // f10: Report a bug down to its icon, MIDI beside the key down to its light
  'roll',        // f11: the Piano roll button (F7)
  'key',         // f12: the song key (the Piano roll keeps it)
  'patname',     // f13: the pattern selector down to its number
  'tight',       // f14: the tightest gaps, the update down to its icon
  'panels',      // f15: no panel buttons (F5–F9 or View)
] as const;
export const FIT_MAX = FIT_LEVELS.length;

/**
 * Tried before level 1: the panel buttons are what a musician reaches for, so quieter names lend
 * them room first. If the panel names still do not fit, they go and these come back.
 */
export const FIT_LOANS = [
  'quiet',       // r1: Ctrl K's key cap, the typing keyboard's name, the panel buttons' spare width
  'ask',         // r2: Ask to icon-only
] as const;

/** Every class list the bar tries, roomiest first: nothing, r1…, then f1… (without the loans). */
export const FIT_STEPS: readonly (readonly string[])[] = [
  [],
  ...FIT_LOANS.map((_, i) => FIT_LOANS.slice(0, i + 1).map((_, j) => 'r' + (j + 1))),
  ...FIT_LEVELS.map((_, i) => FIT_LEVELS.slice(0, i + 1).map((_, j) => 'f' + (j + 1))),
];
const FIT_CLASSES = [...new Set(FIT_STEPS.flat())];

/** Lay the bar out with these classes on, and no other of the fit's. */
export function applyFit(el: { classList: Pick<DOMTokenList, 'toggle'> }, on: readonly string[]) {
  for (const c of FIT_CLASSES) el.classList.toggle(c, on.includes(c));
}

/**
 * The first step at which the bar fits: `apply(n)` lays the bar out at step `n`, `fits()` says
 * whether it now fits. Starts from nothing hidden every time, so the result depends only on the
 * room there is (no flicker between two steps); ends at the last step when nothing fits.
 */
export function fitLevel(apply: (n: number) => void, fits: () => boolean, max = FIT_STEPS.length - 1): number {
  let n = 0;
  apply(0);
  while (n < max && !fits()) apply(++n);
  return n;
}

/** What comes back first when the last level freed more room than was missing. */
const GIVE_BACK: readonly (typeof FIT_LEVELS)[number][] = [
  'panels', 'roll', 'labels', 'bug', 'pattern', 'patname', 'key', 'tap', 'cpu', 'keyname', 'ask', 'typing', 'keycap', 'tight', 'gaps',
];

/**
 * Fit the bar: the first step that fits, then every part that still finds room beside the others
 * comes back, so one level that frees much for a few missing pixels leaves no hole. Returns the
 * classes it left on.
 */
export function fitBar(apply: (on: readonly string[]) => void, fits: () => boolean): readonly string[] {
  let on = FIT_STEPS[fitLevel(n => apply(FIT_STEPS[n]), fits)];
  for (const name of GIVE_BACK) {
    const c = 'f' + (FIT_LEVELS.indexOf(name) + 1);
    if (!on.includes(c)) continue;
    const without = on.filter(x => x !== c);
    apply(without);
    if (fits()) on = without;
  }
  apply(on);
  return on;
}

/** The bar's grid as measured: it fits when its columns need no more than its width. */
export function gridFits(el: Pick<HTMLElement, 'scrollWidth' | 'clientWidth'>): boolean {
  return el.scrollWidth <= el.clientWidth + 1;
}
