// The read-only Score view's keyboard contract: every chord the app handles globally in
// ui/src/App.tsx that no roll edit key claims still reaches the app, and everything else —
// the roll's note edits and the Playlist's clip edits — stays swallowed. Read alongside
// App.tsx's onKey: each passing key below has a handler line there.
import { describe, expect, it } from 'vitest';
import { scoreKeyAllowed } from './scoreKeys';

const K = (key: string, code: string, mod?: { c?: boolean; a?: boolean; s?: boolean }) =>
  ({ key, code, ctrlKey: !!mod?.c, metaKey: false, altKey: !!mod?.a, shiftKey: !!mod?.s });

describe('scoreKeyAllowed', () => {
  it('lets the app globals through: every non-conflicting chord App.tsx handles', () => {
    // transport, activation, function-key toggles, and the score's own navigation keys
    const plain = [' ', 'Enter', 'F1', 'F2', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F12', 'Escape', 'Tab',
      'PageUp', 'PageDown', 'Home', '?', 'r', 'l', 'f'];
    for (const key of plain) expect(scoreKeyAllowed(K(key, key)), key).toBe(true);
    expect(scoreKeyAllowed(K('?', 'Slash', { s: true }))).toBe(true);
    expect(scoreKeyAllowed(K('+', 'Equal', { c: true, s: true }))).toBe(true);
    // the score's own: select all, invert, zoom (Page / Shift+digits)
    expect(scoreKeyAllowed(K('a', 'KeyA', { c: true }))).toBe(true);
    expect(scoreKeyAllowed(K('i', 'KeyI', { s: true }))).toBe(true);
    expect(scoreKeyAllowed(K('0', 'Digit0', { s: true }))).toBe(true);
    expect(scoreKeyAllowed(K('!', 'Digit1', { s: true }))).toBe(true);
    // Ctrl: save, save-as, new version, open, undo, redo, panic, metronome, sample search,
    // typing keyboard, palette, playlist zoom (Ctrl = App.tsx:253,251,248,252,256,157,174,280,276)
    for (const key of ['s', 'z', 'y', 'h', 'm', 'n', 'o', 'f', 't', 'k', '=', '-', '+'])
      expect(scoreKeyAllowed(K(key, 'Key' + key.toUpperCase(), { c: true })), 'Ctrl+' + key).toBe(true);
    // Ctrl+Shift: export dialog, new project, redo, clone pattern, route to consecutive
    // inserts, automation clip from last tweaked (App.tsx:254,251,248,241,245,269)
    for (const key of ['r', 'n', 'z', 'c', 's', 'l', 'e'])
      expect(scoreKeyAllowed(K(key, 'Key' + key.toUpperCase(), { c: true, s: true })), 'Ctrl+Shift+' + key).toBe(true);
    // Ctrl+Alt: MIDI mapping browser, export in place (App.tsx:150,247)
    for (const key of ['m', 'e'])
      expect(scoreKeyAllowed(K(key, 'Key' + key.toUpperCase(), { c: true, a: true })), 'Ctrl+Alt+' + key).toBe(true);
    // Alt: the time marker and its numpad jumps (App.tsx:209,210 — no patwin guard on the numpad)
    expect(scoreKeyAllowed(K('t', 'KeyT', { a: true }))).toBe(true);
    expect(scoreKeyAllowed(K('/', 'NumpadDivide', { a: true }))).toBe(true);
    expect(scoreKeyAllowed(K('*', 'NumpadMultiply', { a: true }))).toBe(true);
    // pattern picking (App.tsx:238-240) and the Mac command key (App.tsx: m = ctrl || meta)
    expect(scoreKeyAllowed(K('+', 'NumpadAdd'))).toBe(true);
    expect(scoreKeyAllowed(K('-', 'NumpadSubtract'))).toBe(true);
    expect(scoreKeyAllowed(K('3', 'Numpad3'))).toBe(true);
    expect(scoreKeyAllowed({ key: 's', code: 'KeyS', ctrlKey: false, metaKey: true, altKey: false, shiftKey: false }), 'Cmd+S').toBe(true);
  });

  it('swallows the roll note edits and the Playlist clip edits', () => {
    // roll edit chords: copy/cut/paste, duplicate, deselect, quantize, legato, chop, glue,
    // cut-to-pattern, transpose — several of them are App.tsx clip keys (Ctrl+A/B/D/C/X/V)
    for (const key of ['b', 'c', 'v', 'x', 'd', 'q', 'l', 'u', 'g'])
      expect(scoreKeyAllowed(K(key, 'Key' + key.toUpperCase(), { c: true })), 'Ctrl+' + key).toBe(false);
    expect(scoreKeyAllowed(K('x', 'KeyX', { c: true, s: true }))).toBe(false);
    expect(scoreKeyAllowed(K('ArrowUp', 'ArrowUp', { c: true }))).toBe(false);
    expect(scoreKeyAllowed(K('ArrowDown', 'ArrowDown', { c: true }))).toBe(false);
    expect(scoreKeyAllowed(K('ArrowLeft', 'ArrowLeft', { c: true, s: true }))).toBe(false);
    // shifted and plain edits: transpose, nudge, delete (a bare arrow moves nothing)
    for (const key of ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'])
      expect(scoreKeyAllowed(K(key, key, { s: true })), 'Shift+' + key).toBe(false);
    for (const key of ['Delete', 'Backspace']) {
      expect(scoreKeyAllowed(K(key, key))).toBe(false);
      expect(scoreKeyAllowed(K(key, key, { c: true }))).toBe(false);
    }
    // Alt+M mutes notes here and clips there: swallowed; so are the roll's tool openers
    for (const [key, code] of [['m', 'KeyM'], ['u', 'KeyU'], ['a', 'KeyA'], ['o', 'KeyO']] as const)
      expect(scoreKeyAllowed(K(key, code, { a: true })), 'Alt+' + key).toBe(false);
    // bare letters beyond the app's r / l / f: the roll's tools and slide, inert while hidden
    for (const key of ['p', 'b', 'd', 'e', 'c', 's']) expect(scoreKeyAllowed(K(key, 'Key' + key.toUpperCase())), key).toBe(false);
    expect(scoreKeyAllowed(K('7', 'Digit7'))).toBe(false);
  });
});
