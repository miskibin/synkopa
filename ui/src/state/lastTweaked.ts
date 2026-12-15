import type { AutoTarget, Id, PluginParam } from '../api/types';
// Last tweaked (issue #360): the app remembers the control the user changed last — a built-in knob
// or fader, or a hosted plugin parameter — so one click on the toolbar's "Last tweaked" item (or
// Ctrl+Shift+E) makes an automation clip for it, like FL's Tools → Last tweaked.
//
// The record is session-only UI state: never in the project, no undo, cleared when another project
// opens (its ids would point at the wrong things). Only the created clip is project state.
import { createSignal } from '../lib/reactive';
import { targetKey } from '../lib/automation';
import { be } from '../api/backend';
import { S } from './store';
import { openEditors, pluginOf } from './pluginWindows';

/** What it takes to make the automation clip again: the target, plus what a hosted plugin's
 * parameter needs beyond the project (`current` is its live normalized value, `paramLabel`
 * its name — the project does not know plugin parameter names). */
export interface LastTweaked {
  target: AutoTarget;
  color?: string;
  /** A plugin parameter's value at the tweak (built-in controls read theirs from the project). */
  current?: number;
  paramLabel?: string;
}

/** Equal records tell nothing new: the same control at the same value (a drag's hundred moves
 * between two value changes, a re-note through a second entry point) must not re-render the chip. */
const sameNote = (a: LastTweaked | null | undefined, b: LastTweaked | null | undefined) =>
  (!a && !b)
  || (!!a && !!b && targetKey(a.target) === targetKey(b.target) && a.current === b.current && a.paramLabel === b.paramLabel && a.color === b.color);

const [last, setLast] = createSignal<LastTweaked | null>(null, { equals: sameNote });

/** The control tweaked last, or null before the first tweak of this session. */
export const lastTweaked = () => last();

/** The global-only selection targets are bindings, not controls a clip can follow. */
const notAutomatable = (t: AutoTarget | null): t is null | Extract<AutoTarget, { kind: 'selChanVol' | 'selChanPan' }> =>
  t == null || t.kind === 'selChanVol' || t.kind === 'selChanPan';

/** Remember `target` as the control tweaked last. Ungated: it records while stopped, playing and
 * recording alike (capture deciding otherwise is the record filter's business, not this one).
 * A re-note of the same control keeps what the first one knew (a knob's clip colour, a plugin
 * parameter's name and value) unless the call says better. */
export function noteLastTweaked(target: AutoTarget | null, opts?: { current?: number; paramLabel?: string; color?: string }): void {
  if (notAutomatable(target)) return;
  setLast(prev => {
    const keep = prev && targetKey(prev.target) === targetKey(target) ? prev : null;
    return { target, color: opts?.color ?? keep?.color, current: opts?.current ?? keep?.current, paramLabel: opts?.paramLabel ?? keep?.paramLabel };
  });
}

/** The project changed: ids the record holds belong to the previous project now. */
export function clearLastTweaked(): void {
  setLast(null);
}

// ---- knobs turned in a plugin's own window ----
//
// Those tweaks happen in the plugin's own process: nothing reports them one by one. But a
// parameter list read (`pluginParams`) drains what the plugin pushed back, so polling it while
// a plugin window is open sees the value move — the same thing the generic parameter list does
// to follow along (FxWindow's one-second poll). A parameter an envelope drives while the song
// plays is skipped: its movement is the automation, not the user's hand.

/** Values seen per plugin, so a tick only notes what moved since the last one. */
const seen = new Map<Id, Map<number, number>>();
/** Injectable for tests; the real read goes to the engine (which drains the plugin's feedback). */
let readParams: (id: Id) => Promise<PluginParam[]> = id => be().pluginParams(id);
/** Test hook: swap the parameter read the poll uses. Returns the previous reader. */
export function setParamsReaderForTests(fn: ((id: Id) => Promise<PluginParam[]>) | null): (id: Id) => Promise<PluginParam[]> {
  const prev = readParams;
  readParams = fn ?? (id => be().pluginParams(id));
  return prev;
}

/** One poll over `ids` (the plugins whose own window is open): seed on first sight, then note
 * every parameter whose value moved. A failed read (the window may be closing) drops that
 * plugin's snapshot; the next tick re-seeds. */
export async function editorTick(ids: readonly Id[]): Promise<void> {
  const open = new Set(ids);
  for (const id of openEditors()) if (!open.has(id)) seen.delete(id);
  for (const id of ids) {
    const params = await readParams(id).catch(() => null);
    if (!params) {
      seen.delete(id);
      continue;
    }
    const before = seen.get(id);
    if (!before) {
      seen.set(id, new Map(params.map(p => [p.id, p.value])));
      continue;
    }
    const playing = S.transport.playing;
    for (const p of params) {
      const was = before.get(p.id);
      before.set(p.id, p.value);
      if (was === undefined || Math.abs(p.value - was) < 1e-9) continue;
      const target: AutoTarget = pluginTarget(id, p.id);
      // an automated parameter's movement while playing is the envelope's, not the user's
      if (playing && (S.project.automations ?? []).some(a => targetKey(a.target) === targetKey(target))) continue;
      noteLastTweaked(target, { current: p.value, paramLabel: p.name });
    }
  }
}
const pluginTarget = (id: Id, paramId: number): AutoTarget => {
  const pl = pluginOf(id);
  return pl?.instrument ? { kind: 'pluginInst', chanId: id, paramId } : { kind: 'plugin', fxId: id, paramId };
};

if (typeof window !== 'undefined' && typeof window.setInterval === 'function') {
  window.setInterval(() => { const ids = [...openEditors()]; if (ids.length) void editorTick(ids); }, 1000);
}
