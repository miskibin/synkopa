// The picture a VST3 plugin ships of itself (moduleinfo / snapshot), read once per plugin. It is
// shown only where it is big enough to recognize: the FX picker's side panel, never in a list row.
import { be } from '../api/backend';
import type { PluginInfo } from '../api/types';

const MAX = 200;
const cache = new Map<string, Promise<string | null>>();

/** A data URL of the plugin's picture, or null (no picture, not VST3, or reading it failed). */
export function pluginThumb(p: Pick<PluginInfo, 'format' | 'path' | 'cid'>): Promise<string | null> {
  if (p.format !== 'vst3') return Promise.resolve(null);
  const key = p.path + '\n' + p.cid;
  let v = cache.get(key);
  if (!v) {
    v = be().pluginThumbnail(p.path, p.cid).catch(() => null);
    // bounded: the oldest picture goes first (a rescan can list hundreds of plugins)
    if (cache.size >= MAX) cache.delete(cache.keys().next().value!);
    cache.set(key, v);
  }
  return v;
}
