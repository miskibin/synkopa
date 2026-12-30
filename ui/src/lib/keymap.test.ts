// Remappable shortcuts (#723): how a press becomes a binding, how a saved table is read back,
// how a key moves between commands without two sharing one, and what the app's key handler sees.
import { describe, expect, it } from 'vitest';
import { ALIASES, bind, bindingOf, canBind, comboOf, commandAt, eventAs, heldMods, isReserved, KEY_COMMANDS, normalizeCombo, parseOverrides, pluginWindowKeys, remap, reset, showCombo } from './keymap';

const press = (code: string, mods: Partial<Record<'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey', boolean>> = {}, key = '') =>
  ({ code, key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods });

describe('a press as a binding', () => {
  it('names the physical key with its modifiers, Cmd as Ctrl, and nothing for a modifier alone', () => {
    expect(comboOf(press('KeyZ', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl+Shift+KeyZ');
    expect(comboOf(press('KeyZ', { metaKey: true }))).toBe('Ctrl+KeyZ');
    expect(comboOf(press('F9', { altKey: true, shiftKey: true }))).toBe('Shift+Alt+F9');
    expect(comboOf(press('ShiftLeft', { shiftKey: true }))).toBeNull();
    expect(comboOf(press('ControlRight', { ctrlKey: true }))).toBeNull();
  });
  it('shows bindings the way people read them', () => {
    expect(showCombo('Ctrl+Shift+KeyZ')).toBe('Ctrl+Shift+Z');
    expect(showCombo('Shift+Digit4')).toBe('Shift+4');
    expect(showCombo('Shift+Slash')).toBe('?');
    expect(showCombo('Ctrl+Minus')).toBe('Ctrl+−');
    expect(showCombo('Numpad5')).toBe('Num 5');
    expect(showCombo('Delete')).toBe('Del');
    expect(showCombo(null)).toBe('');
  });
  it('every default is a valid, unreserved binding, and no two commands share one', () => {
    const defs = KEY_COMMANDS.map(c => c.def);
    for (const d of defs) { expect(normalizeCombo(d)).toBe(d); expect(isReserved(d)).toBe(false); }
    expect(new Set(defs).size).toBe(defs.length);
    expect(new Set(KEY_COMMANDS.map(c => c.id)).size).toBe(KEY_COMMANDS.length);
  });
});

describe('the saved table', () => {
  it('keeps what is valid, in canonical order, and drops the rest', () => {
    const o = parseOverrides({
      play: 'KeyK', undo: 'Shift+Ctrl+KeyU', redo: null, copy: 'Ctrl+KeyC', // a default: not an override
      nope: 'KeyQ', save: 'Ctrl+Bogus+KeyS', paste: 'Escape', cut: 42,
    });
    expect(o).toEqual({ play: 'KeyK', undo: 'Ctrl+Shift+KeyU', redo: null });
    expect(parseOverrides(null)).toEqual({});
    expect(parseOverrides('x')).toEqual({});
  });
});

describe('moving a key', () => {
  it('a free key just moves; back to the default is no override', () => {
    const { next, taken } = bind({}, 'play', 'KeyK');
    expect(taken).toBeUndefined();
    expect(next).toEqual({ play: 'KeyK' });
    expect(bindingOf('play', next)).toBe('KeyK');
    expect(bind(next, 'play', 'Space').next).toEqual({});
  });
  it('a key another command has moves over, and that command is left without a key', () => {
    const { next, taken } = bind({}, 'metronome', 'Ctrl+KeyZ');
    expect(taken?.id).toBe('undo');
    expect(bindingOf('undo', next)).toBeNull();
    expect(bindingOf('metronome', next)).toBe('Ctrl+KeyZ');
    expect(commandAt('Ctrl+KeyZ', next)?.id).toBe('metronome');
    // never two commands on one key
    const keys = KEY_COMMANDS.map(c => bindingOf(c.id, next)).filter(Boolean);
    expect(new Set(keys).size).toBe(keys.length);
  });
  it('reset gives the default back and takes it from whoever had it', () => {
    let o = bind({}, 'record', 'KeyK').next; // record → K
    o = bind(o, 'follow', 'KeyR').next; // follow → R (record's default)
    const r = reset(o, 'record');
    expect(r.taken?.id).toBe('follow');
    expect(bindingOf('record', r.next)).toBe('KeyR');
    expect(bindingOf('follow', r.next)).toBeNull();
  });
  it('a command can have no key', () => {
    const o = bind({}, 'help', null).next;
    expect(o).toEqual({ help: null });
    expect(bindingOf('help', o)).toBeNull();
  });
});

describe('what the key handler sees', () => {
  it('with no overrides every press passes unchanged', () => {
    expect(remap(press('Space'), {})).toBe('pass');
    expect(remap(press('KeyK'), {})).toBe('pass');
  });
  it('the new key reads as the default, the old key does nothing, the rest pass', () => {
    const o = bind({}, 'play', 'KeyK').next;
    expect(remap(press('KeyK'), o)).toEqual({ combo: 'Space' });
    expect(remap(press('Space'), o)).toBe('swallow');
    expect(remap(press('KeyZ', { ctrlKey: true }), o)).toBe('pass');
    expect(remap(press('KeyQ'), o)).toBe('pass'); // a key nothing here names
  });
  it('a default key taken by another command reads as that command', () => {
    const o = bind({}, 'metronome', 'Ctrl+KeyZ').next;
    expect(remap(press('KeyZ', { ctrlKey: true }), o)).toEqual({ combo: 'Ctrl+KeyM' });
    expect(remap(press('KeyM', { ctrlKey: true }), o)).toBe('swallow');
  });
  it('the event handed on reads as the default key and still acts on the real event', () => {
    let prevented = false;
    const real = { code: 'KeyK', key: 'k', ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, repeat: true, target: 'T',
      preventDefault() { prevented = this === real; }, getModifierState: () => false } as unknown as KeyboardEvent;
    const e = eventAs(real, 'Space');
    expect([e.code, e.key, e.ctrlKey, e.repeat, e.target]).toEqual(['Space', ' ', false, true, 'T']);
    e.preventDefault();
    expect(prevented).toBe(true);
    const z = eventAs(real, 'Ctrl+Shift+KeyZ');
    expect([z.code, z.key, z.ctrlKey, z.shiftKey, z.getModifierState('Control')]).toEqual(['KeyZ', 'Z', true, true, true]);
    expect(eventAs(real, 'Shift+Slash').key).toBe('?');
    expect(eventAs(real, 'Shift+Digit4').code).toBe('Digit4');
    expect(eventAs(real, 'Ctrl+Equal').key).toBe('=');
  });
});

describe('review fixes', () => {
  it('a letter is the letter typed, as the handler reads it (QWERTZ: the key at Y types Z)', () => {
    expect(comboOf(press('KeyY', { ctrlKey: true }, 'z'))).toBe('Ctrl+KeyZ');
    expect(comboOf(press('KeyZ', { ctrlKey: true, shiftKey: true }, 'Y'))).toBe('Ctrl+Shift+KeyY');
    // a non-Latin letter or a non-letter key: the physical key
    expect(comboOf(press('KeyZ', {}, 'я'))).toBe('KeyZ');
    expect(comboOf(press('Digit4', { shiftKey: true }, '$'))).toBe('Shift+Digit4');
    // moving Redo does not take Undo's key from a QWERTZ keyboard
    const o = bind({}, 'redo', 'Ctrl+KeyU').next;
    expect(remap(press('KeyY', { ctrlKey: true }, 'z'), o)).toBe('pass');
    expect(remap(press('KeyZ', { ctrlKey: true }, 'y'), o)).toBe('swallow');
  });
  it("a command's second key works while it keeps its default and goes with it when it moves", () => {
    for (const keys of Object.values(ALIASES)) for (const k of keys) expect(isReserved(k)).toBe(true);
    const redoShift = press('KeyZ', { ctrlKey: true, shiftKey: true });
    expect(remap(redoShift, bind({}, 'play', 'KeyK').next)).toBe('pass');
    expect(remap(redoShift, bind({}, 'redo', null).next)).toBe('swallow');
    expect(remap(press('Backspace'), bind({}, 'play', 'KeyK').next)).toBe('pass');
    expect(remap(press('Backspace'), bind({}, 'delete', 'KeyX').next)).toBe('swallow');
  });
  it('tells the plugin windows which keys moved', () => {
    expect(pluginWindowKeys({})).toEqual({ take: [], drop: [] });
    expect(pluginWindowKeys(bind({}, 'play', 'KeyK').next)).toEqual({
      take: [{ code: 'KeyK', ctrl: false, shift: false, alt: false }],
      drop: [{ code: 'Space', ctrl: false, shift: false, alt: false }],
    });
    // a cleared command only gives its key back; a command plugin windows do not hand over is left out
    expect(pluginWindowKeys(bind({}, 'save', null).next)).toEqual({ take: [], drop: [{ code: 'KeyS', ctrl: true, shift: false, alt: false }] });
    expect(pluginWindowKeys(bind({}, 'undo', 'Ctrl+KeyU').next)).toEqual({ take: [], drop: [] });
  });
});

it("a key the user gave a command before it became another command's default stays the user's", () => {
  const o = parseOverrides({ record: 'Ctrl+Space' });
  expect(o).toEqual({ record: 'Ctrl+Space', pause: null });
  expect(commandAt('Ctrl+Space', o)?.id).toBe('record');
  expect(parseOverrides({ play: 'KeyR', record: 'Space' })).toEqual({ play: 'KeyR', record: 'Space' });
});

describe('combinations of three keys', () => {
  const redoShift = press('KeyZ', { ctrlKey: true, shiftKey: true });
  it('Redo can be Ctrl+Shift+Z alone; no other command can take its second key', () => {
    expect(canBind('redo', 'Ctrl+Shift+KeyZ')).toBe(true);
    expect(canBind('metronome', 'Ctrl+Shift+KeyZ')).toBe(false);
    expect(canBind('metronome', 'Ctrl+Shift+KeyK')).toBe(true);
    const o = bind({}, 'redo', 'Ctrl+Shift+KeyZ').next;
    expect(remap(redoShift, o)).toEqual({ combo: 'Ctrl+KeyY' });
    expect(remap(press('KeyY', { ctrlKey: true }), o)).toBe('swallow');
    expect(parseOverrides(JSON.parse(JSON.stringify(o)))).toEqual(o); // kept after a restart
    expect(parseOverrides({ metronome: 'Ctrl+Shift+KeyZ' })).toEqual({});
  });
  it('shows the modifiers held so far', () => {
    expect(heldMods(press('ShiftLeft', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl+Shift+');
    expect(heldMods(press('KeyA'))).toBe('');
  });
});
