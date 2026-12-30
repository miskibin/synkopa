// Remappable shortcuts (#723): the core transport, editing and view keys a user presses every
// session. A binding is a key with its modifiers, written as text: "Ctrl+Shift+KeyZ", "Space",
// "F9". A letter is the letter the layout types (as the app's handler reads Ctrl+Z: on a German
// keyboard that is the key labelled Z), every other key is the physical key (`KeyboardEvent.code`). The app's key handler
// keeps its own rules (which panel has the keyboard, what a key means there); remapping sits in
// front of it: a key the user bound to a command is handed on as that command's default key, and
// a command's default key does nothing once the command has moved to another key. So every rule
// that applied to the old key applies to the new one, and the defaults stay exactly as they were.
import type { TranslationKey } from './i18n';

export type KeyGroup = 'transport' | 'edit' | 'view';
export interface KeyCommand {
  id: string;
  group: KeyGroup;
  /** Name in Settings → Keyboard (often the menu item's own). */
  label: TranslationKey;
  /** The key it has out of the box. */
  def: string;
}

/** The commands that can move, in the order Settings lists them. */
export const KEY_COMMANDS: readonly KeyCommand[] = [
  { id: 'play', group: 'transport', label: 'a.keys.play', def: 'Space' },
  { id: 'pause', group: 'transport', label: 'a.keys.pause', def: 'Ctrl+Space' },
  { id: 'record', group: 'transport', label: 'a.keys.record', def: 'KeyR' },
  { id: 'songMode', group: 'transport', label: 'a.keys.songMode', def: 'KeyL' },
  { id: 'home', group: 'transport', label: 'a.keys.home', def: 'Home' },
  { id: 'metronome', group: 'transport', label: 'a.mn.metro', def: 'Ctrl+KeyM' },
  { id: 'follow', group: 'transport', label: 'a.mn.follow', def: 'KeyF' },
  { id: 'typing', group: 'transport', label: 'a.tb.recTyping', def: 'Ctrl+KeyT' },
  { id: 'panic', group: 'transport', label: 'a.keys.panic', def: 'Ctrl+KeyH' },
  { id: 'undo', group: 'edit', label: 'a.mn.undo', def: 'Ctrl+KeyZ' },
  { id: 'redo', group: 'edit', label: 'a.mn.redo', def: 'Ctrl+KeyY' },
  { id: 'cut', group: 'edit', label: 'a.mn.cut', def: 'Ctrl+KeyX' },
  { id: 'copy', group: 'edit', label: 'a.mn.copy', def: 'Ctrl+KeyC' },
  { id: 'paste', group: 'edit', label: 'a.mn.paste', def: 'Ctrl+KeyV' },
  { id: 'duplicate', group: 'edit', label: 'a.mn.dup', def: 'Ctrl+KeyB' },
  { id: 'selectAll', group: 'edit', label: 'a.mn.selAll', def: 'Ctrl+KeyA' },
  { id: 'deselect', group: 'edit', label: 'a.cmd.deselect', def: 'Ctrl+KeyD' },
  { id: 'delete', group: 'edit', label: 'a.mn.del', def: 'Delete' },
  { id: 'save', group: 'edit', label: 'a.mn.save', def: 'Ctrl+KeyS' },
  { id: 'saveAs', group: 'edit', label: 'a.mn.saveAs', def: 'Ctrl+Shift+KeyS' },
  { id: 'open', group: 'edit', label: 'a.mn.open', def: 'Ctrl+KeyO' },
  { id: 'newProject', group: 'edit', label: 'a.mn.new', def: 'Ctrl+Shift+KeyN' },
  { id: 'export', group: 'edit', label: 'a.mn.xAudio', def: 'Ctrl+Shift+KeyR' },
  { id: 'playlist', group: 'view', label: 'a.keys.playlist', def: 'F5' },
  { id: 'rack', group: 'view', label: 'a.mn.rack', def: 'F6' },
  { id: 'roll', group: 'view', label: 'a.mn.roll', def: 'F7' },
  { id: 'notebook', group: 'view', label: 'a.keys.notebook', def: 'F8' },
  { id: 'mixer', group: 'view', label: 'a.mn.mixer', def: 'F9' },
  { id: 'fxPicker', group: 'view', label: 'a.keys.fxPicker', def: 'Shift+F9' },
  { id: 'instPicker', group: 'view', label: 'c.ipick.title', def: 'Shift+F6' },
  { id: 'palette', group: 'view', label: 'a.cmd.title', def: 'Ctrl+KeyK' },
  { id: 'zoomIn', group: 'view', label: 'a.mn.zoomIn', def: 'Ctrl+Equal' },
  { id: 'zoomOut', group: 'view', label: 'a.mn.zoomOut', def: 'Ctrl+Minus' },
  { id: 'fitSong', group: 'view', label: 'a.keys.fitSong', def: 'Shift+Digit4' },
  { id: 'help', group: 'view', label: 'a.mn.shortcuts', def: 'Shift+Slash' },
];
const BY_ID = new Map(KEY_COMMANDS.map(c => [c.id, c]));

/** Keys that keep their meaning and cannot be given to a command: the ones the app handles
 *  before anything else (find, the mapping browser), window and text keys, the keys a panel reads
 *  for itself (Esc, Tab, Enter, the arrows) and every other key the app's handler gives a meaning
 *  that is not listed above (the tool letters, markers, grouping, the number pad, zoom presets). */
const RESERVED = new Set([
  'Escape', 'Tab', 'Enter', 'Backspace', 'Ctrl+KeyF', 'Ctrl+Alt+KeyM', 'Alt+F4', 'F11', 'F1', 'F2', 'F4', 'Alt+F8',
  ...['P', 'B', 'D', 'T', 'S', 'C', 'E'].map(k => 'Key' + k), // the Playlist's tools
  'Alt+KeyT', 'Alt+KeyM', 'Alt+KeyG', 'Shift+KeyG', 'Shift+KeyM', 'Ctrl+KeyL', 'Ctrl+Shift+KeyL', 'Ctrl+KeyN', 'Ctrl+KeyG',
  'Ctrl+Alt+KeyE', 'Ctrl+Shift+KeyE', 'Ctrl+Shift+KeyC', 'Ctrl+Shift+KeyZ', 'PageUp', 'PageDown',
  'Shift+Digit1', 'Shift+Digit2', 'Shift+Digit3', 'NumpadAdd', 'NumpadSubtract', 'Alt+NumpadDivide', 'Alt+NumpadMultiply',
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map(n => 'Numpad' + n),
  ...['Left', 'Right', 'Up', 'Down'].flatMap(d => ['', 'Shift+', 'Alt+', 'Ctrl+'].map(m => m + 'Arrow' + d)),
]);

/** Overrides as saved: command id → binding, or null for a command with no key. */
export type KeyOverrides = Record<string, string | null>;

const MODS = ['Ctrl', 'Shift', 'Alt'] as const;
/** Codes that are only a modifier: pressing one alone starts no binding. */
const MOD_CODES = /^(Control|Shift|Alt|Meta|OS)(Left|Right)?$/;

type KeyLike = Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>;

/** The modifiers held right now, as a binding starts ("Ctrl+Shift+"); '' for none. */
export const heldMods = (e: Pick<KeyboardEvent, 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>): string =>
  [(e.ctrlKey || e.metaKey) && 'Ctrl+', e.shiftKey && 'Shift+', e.altKey && 'Alt+'].filter(Boolean).join('');

/** The binding a key press makes ("Ctrl+Shift+KeyZ"); null for a lone modifier. Cmd counts as Ctrl.
 *  A Latin letter is named by the letter typed, not the key's position, the same way the app's
 *  handler tells Ctrl+Z from Ctrl+Y: on QWERTZ the key at Y's place is Z, and is Undo, in both. */
export function comboOf(e: KeyLike): string | null {
  if (!e.code || MOD_CODES.test(e.code)) return null;
  const mods = [(e.ctrlKey || e.metaKey) && 'Ctrl', e.shiftKey && 'Shift', e.altKey && 'Alt'].filter(Boolean);
  const code = typeof e.key === 'string' && /^[a-zA-Z]$/.test(e.key) ? 'Key' + e.key.toUpperCase() : e.code;
  return [...mods, code].join('+');
}

/** A saved binding, put in the canonical order (Ctrl, Shift, Alt, key); null when it is not one. */
export function normalizeCombo(s: unknown): string | null {
  if (typeof s !== 'string' || !s) return null;
  const parts = s.split('+');
  const code = parts.pop()!;
  if (!/^[A-Za-z][A-Za-z0-9]*$/.test(code) || MOD_CODES.test(code)) return null;
  if (parts.some(p => !(MODS as readonly string[]).includes(p))) return null;
  return [...MODS.filter(m => parts.includes(m)), code].join('+');
}

/** Saved overrides, cleaned: unknown commands and broken bindings dropped, defaults left out. */
export function parseOverrides(v: unknown): KeyOverrides {
  const out: KeyOverrides = {};
  if (!v || typeof v !== 'object') return out;
  for (const [id, b] of Object.entries(v as Record<string, unknown>)) {
    const c = BY_ID.get(id); if (!c) continue;
    if (b === null) { out[id] = null; continue; }
    const n = normalizeCombo(b);
    if (n && n !== c.def && canBind(id, n)) out[id] = n;
  }
  // a command added since the keys were saved leaves its default key to the command the user gave it to
  const used = new Set(Object.values(out));
  for (const c of KEY_COMMANDS) if (!(c.id in out) && used.has(c.def)) out[c.id] = null;
  return out;
}

/** The key a command has now (null: none). */
export function bindingOf(id: string, o: KeyOverrides): string | null {
  return id in o ? o[id] : BY_ID.get(id)?.def ?? null;
}

/** The command a binding belongs to now, if any. */
export function commandAt(combo: string, o: KeyOverrides): KeyCommand | undefined {
  return KEY_COMMANDS.find(c => bindingOf(c.id, o) === combo);
}

export const isReserved = (combo: string) => RESERVED.has(combo);
/** Whether `id` can have `combo`: any key that is not reserved, or the command's own second key
 *  (Redo on Ctrl+Shift+Z alone, for those who want Ctrl+Y out of the way). */
export const canBind = (id: string, combo: string) => !RESERVED.has(combo) || !!ALIASES[id]?.includes(combo);

/** Gives `combo` to `id`. A command that had that key loses it (it has no key until it gets one),
 *  so two commands never share a key; `taken` names it, for the message that says so. */
export function bind(o: KeyOverrides, id: string, combo: string | null): { next: KeyOverrides; taken?: KeyCommand } {
  const c = BY_ID.get(id); if (!c) return { next: o };
  const next: KeyOverrides = { ...o };
  const taken = combo ? KEY_COMMANDS.find(x => x.id !== id && bindingOf(x.id, o) === combo) : undefined;
  if (taken) next[taken.id] = null;
  if (combo === c.def) delete next[id]; else next[id] = combo;
  return { next, taken };
}

/** Back to the default key; a command that has that key now loses it. */
export function reset(o: KeyOverrides, id: string): { next: KeyOverrides; taken?: KeyCommand } {
  const c = BY_ID.get(id); if (!c) return { next: o };
  return bind(o, id, c.def);
}

/** What the app's key handler should see for a press: `pass` (unchanged), `swallow` (a default key
 *  whose command moved away, and no command has it now), or the default key of the command the
 *  press is bound to. */
export function remap(e: KeyLike, o: KeyOverrides): 'pass' | 'swallow' | { combo: string } {
  if (!Object.keys(o).length) return 'pass';
  const combo = comboOf(e); if (!combo) return 'pass';
  const mine = commandAt(combo, o);
  if (mine) return mine.def === combo ? 'pass' : { combo: mine.def };
  // a default key nobody has now: its command moved (or has no key)
  if (KEY_COMMANDS.some(c => c.def === combo)) return 'swallow';
  // a second key of a command that moved goes with it (Ctrl+Shift+Z is Redo too, Backspace Delete)
  const alias = Object.entries(ALIASES).find(([, keys]) => keys.includes(combo));
  return alias && bindingOf(alias[0], o) !== BY_ID.get(alias[0])?.def ? 'swallow' : 'pass';
}

/** Second keys the app's handler gives a command besides its default: reserved (only that command
 *  can be given one), working while the command keeps its default key, gone with it. */
export const ALIASES: Readonly<Record<string, readonly string[]>> = {
  redo: ['Ctrl+Shift+KeyZ'],
  delete: ['Backspace'],
};

/** The commands a focused plugin window hands to Synkopa instead of the plugin (the native
 *  router's own list, crates/plugin-windows keys.rs `takes`): moved, their new key has to be
 *  handed over too, and the old one left to the plugin. */
export const PLUGIN_WINDOW_COMMANDS: readonly string[] = ['play', 'typing', 'panic', 'save', 'saveAs', 'playlist', 'rack', 'roll', 'mixer'];
export interface HostKey { code: string; ctrl: boolean; shift: boolean; alt: boolean }
const hostKey = (combo: string): HostKey => {
  const parts = combo.split('+');
  return { code: parts[parts.length - 1], ctrl: parts.includes('Ctrl'), shift: parts.includes('Shift'), alt: parts.includes('Alt') };
};
/** What the plugin windows' key router must take besides its defaults (`take`: the new keys of
 *  moved commands) and stop taking (`drop`: the defaults those commands left). */
export function pluginWindowKeys(o: KeyOverrides): { take: HostKey[]; drop: HostKey[] } {
  const take: HostKey[] = [], drop: HostKey[] = [];
  for (const id of PLUGIN_WINDOW_COMMANDS) {
    const c = BY_ID.get(id), b = bindingOf(id, o);
    if (!c || b === c.def) continue;
    drop.push(hostKey(c.def));
    if (b) take.push(hostKey(b));
  }
  return { take, drop };
}

/** The `key` a layout-free code stands for in the handler's checks (US layout). */
const KEY_OF: Record<string, [string, string]> = {
  Space: [' ', ' '], Equal: ['=', '+'], Minus: ['-', '_'], Slash: ['/', '?'], Digit4: ['4', '$'],
};
/** A key event that reads as `combo` (the handler checks `key` for some keys, `code` for others):
 *  the real event underneath, for preventDefault, the target and repeat. */
export function eventAs<E extends KeyboardEvent>(e: E, combo: string): E {
  const parts = combo.split('+'), code = parts.pop()!;
  const ctrl = parts.includes('Ctrl'), shift = parts.includes('Shift'), alt = parts.includes('Alt');
  const key = KEY_OF[code]?.[shift ? 1 : 0]
    ?? (/^Key[A-Z]$/.test(code) ? (shift ? code[3] : code[3].toLowerCase()) : /^Digit\d$/.test(code) ? code[5] : code);
  const over: Record<string, unknown> = { code, key, ctrlKey: ctrl, metaKey: false, shiftKey: shift, altKey: alt };
  return new Proxy(e, {
    get(t, p) {
      if (typeof p === 'string' && p in over) return over[p];
      if (p === 'getModifierState') return (m: string) => m === 'Control' ? ctrl : m === 'Shift' ? shift : m === 'Alt' ? alt : m === 'Meta' ? false : t.getModifierState(m);
      const v = Reflect.get(t, p, t);
      return typeof v === 'function' ? v.bind(t) : v;
    },
  });
}

const SHOWN: Record<string, string> = {
  Space: 'Space', Equal: '=', Minus: '−', Slash: '/', Backquote: '`', Comma: ',', Period: '.',
  Semicolon: ';', Quote: "'", BracketLeft: '[', BracketRight: ']', Backslash: '\\', Delete: 'Del',
  Insert: 'Ins', PageUp: 'PgUp', PageDown: 'PgDn', ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓',
};
/** A binding as people read it: "Ctrl+Shift+Z", "Shift+4", "Num 5". `?` for Shift+/ (the help key). */
export function showCombo(combo: string | null): string {
  if (!combo) return '';
  if (combo === 'Shift+Slash') return '?';
  const parts = combo.split('+'), code = parts.pop()!;
  const k = SHOWN[code] ?? (/^Key[A-Z]$/.test(code) ? code[3] : /^Digit\d$/.test(code) ? code[5]
    : /^Numpad\d$/.test(code) ? 'Num ' + code[6] : code.replace(/^Numpad/, 'Num '));
  return [...parts, k].join('+');
}
