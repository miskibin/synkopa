/**
 * The keys the read-only Score view lets through. The roll keys it consumes itself (select,
 * invert, zoom, navigate) and every app global of ui/src/App.tsx that no roll edit key claims
 * pass; everything else is a roll note edit (paste, duplicate, transpose, quantize, legato,
 * chop, glue, …) or a Playlist clip edit, and stays swallowed — unable to fall through and
 * touch either. Bare letters beyond the app's r / l / f stay swallowed too, so the roll's tool
 * and slide keys cannot fire while their menu is hidden.
 */
export function scoreKeyAllowed(e: { key: string; code: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): boolean {
  const k = e.key.toLowerCase(), m = e.ctrlKey || e.metaKey;
  const primaryOnly = m && !e.shiftKey && !e.altKey;
  const scoreNav = (primaryOnly && k === 'a') || (e.shiftKey && !m && !e.altKey && (e.code === 'KeyI' || e.code === 'Digit0' || /^Digit[1-4]$/.test(e.code))) ||
    (!m && !e.altKey && !e.shiftKey && (e.key === 'PageUp' || e.key === 'PageDown')) || e.key === 'Escape' || e.key === 'Tab';
  // transport (Space) and a focused control's Enter, the function-key toggles, save / save-as /
  // new version / new project / open / export dialog / export in place, undo / redo, panic,
  // metronome, sample search (Ctrl+F), the typing keyboard (Ctrl+T), the palette (Ctrl+K),
  // playlist zoom (Ctrl+= / Ctrl+-), clone pattern (Ctrl+Shift+C), route channels (Ctrl+Shift+L;
  // plain Ctrl+L is the roll's legato and stays swallowed), the last-tweaked automation clip
  // (Ctrl+Shift+E), the MIDI mapping browser (Ctrl+Alt+M), record / song-mode / follow and the
  // seek-home, help and pattern-pick keys.
  const scoreGlobal = e.key === ' ' || e.key === 'Enter' || /^F\d+$/.test(e.key)
    || (m && !e.altKey && ['s', 'z', 'y', 'h', 'm', 'n', 'o'].includes(k))
    || (m && e.shiftKey && !e.altKey && (['r', 'n', 'z', 'l', 'e'].includes(k) || e.code === 'KeyE'))
    || (m && !e.shiftKey && !e.altKey && ['f', 't', 'k', '=', '+', '-'].includes(k))
    || (m && e.shiftKey && !e.altKey && k === '+')
    || (!m && !e.altKey && e.key === '?')
    || (m && !e.shiftKey && e.altKey && ['m', 'e'].includes(k))
    || (m && e.shiftKey && !e.altKey && k === 'c')
    || (e.altKey && !m && !e.shiftKey && (e.code === 'KeyT' || e.code === 'NumpadDivide' || e.code === 'NumpadMultiply'))
    || (!m && !e.altKey && !e.shiftKey && (e.key === 'Home' || e.key === '?' || k === 'r' || k === 'l' || k === 'f'
      || e.code === 'NumpadAdd' || e.code === 'NumpadSubtract' || /^Numpad[1-9]$/.test(e.code)));
  return scoreNav || scoreGlobal;
}
