// What a picker remembers on this computer: how often each entry was added (per kind of sound) and
// what is pinned to Suggested. A convenience in localStorage, best effort, never required.
import { t } from './i18n';
import { createSignal } from './reactive';
import { parseUsage, recordUse, type Sound, type Usage } from './fxSuggest';
import { say } from '../state/ui';

const loadJson = (k: string): unknown => { try { return JSON.parse(localStorage.getItem(k) ?? 'null'); } catch { return null; } };
const loadKeys = (k: string): string[] | null => { const v = loadJson(k); return Array.isArray(v) ? v.filter(x => typeof x === 'string') : null; };
const save = (k: string, v: unknown) => { try { localStorage.setItem(k, JSON.stringify(v)); } catch { /* storage unavailable */ } };

/** `store`: the localStorage prefix. The effect picker's older lists seed it: "Recent" the usage, Favourites the pins. */
export function pickMemory(store: string) {
  const first = (): Usage => {
    const stored = loadJson(store + '.usage');
    if (stored) return parseUsage(stored);
    const now = Date.now();
    return (loadKeys(store + '.recent') ?? []).reduceRight<Usage>((u, key) => recordUse(u, 'other', key, now), {});
  };
  const [usage, setUsage] = createSignal<Usage>(first());
  const [pins, setPins] = createSignal<string[]>(loadKeys(store + '.pins') ?? loadKeys(store + '.fav') ?? []);
  return {
    usage, pins,
    /** Times `key` was added, on any sound. */
    uses: (key: string) => usage()['*']?.[key]?.n ?? 0,
    remember(sound: Sound, key: string) { const u = recordUse(usage(), sound, key, Date.now()); setUsage(u); save(store + '.usage', u); },
    /** `keys`: every key the entry goes by; the first is the one a new pin is kept under. */
    togglePin(keys: string | readonly string[], name: string) {
      const all = typeof keys === 'string' ? [keys] : keys;
      const on = pins().some(k => all.includes(k));
      const next = on ? pins().filter(k => !all.includes(k)) : [...pins(), all[0]];
      setPins(next); save(store + '.pins', next);
      say(t(on ? 'c.picker.unpinned' : 'c.picker.pinned', { name }));
    },
  };
}
