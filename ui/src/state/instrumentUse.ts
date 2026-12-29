// Which instruments get used most, wherever they are added: + Channel, Replace, the Patcher, Nebula
// and the Plugin picker, whose Suggested row shows them.
import type { Channel } from '../api/types';
import { isChoir } from '../lib/synth';
import { pickMemory } from '../lib/pickMemory';
import type { InstrumentPick } from './pattern';

export const instrumentMemory = pickMemory('wave.instpicker');

export const instrumentPluginKey = (p: { format: string; cid: string }) => p.format + ':' + p.cid;

/** Counts one use. A sample is not an instrument to suggest. */
export function rememberInstrument(p: InstrumentPick | 'patcher') {
  if (p === 'patcher') instrumentMemory.remember('other', p);
  else if (p.kind !== 'sample') instrumentMemory.remember('other', p.kind === 'plugin' ? instrumentPluginKey(p.plugin) : p.kind === 'synth' && p.preset?.startsWith('Choir • ') ? 'choir' : p.kind);
}

/** The instruments the project's channels play, most channels first. */
export function projectInstruments(channels: readonly Channel[]): string[] {
  const n = new Map<string, number>();
  for (const c of channels) {
    if (c.kind === 'sample') continue;
    const key = c.kind === 'plugin' ? instrumentPluginKey(c.plugin) : isChoir(c) ? 'choir' : c.kind;
    n.set(key, (n.get(key) ?? 0) + 1);
  }
  return [...n].sort((a, b) => b[1] - a[1]).map(([key]) => key);
}
