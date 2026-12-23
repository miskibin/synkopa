// One plugin is often installed several times: as VST3 and as CLAP, or as two copies in two folders.
// Lists show it once; the other builds stay reachable as its variants.
import { PLUGIN_FORMAT_LABEL, type PluginInfo } from '../api/types';

const plain = (s: string) => s.normalize('NFKD').toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
/** Formats fill the vendor in differently ("Vital" / "Vital Audio") or leave it out. */
const sameVendor = (a: string, b: string) => { const x = plain(a), y = plain(b); return x.startsWith(y) || y.startsWith(x); };
const ORDER = ['vst3', 'clap', 'lv2'];
const byName = new Intl.Collator(undefined, { numeric: true });

/** The scan's plugins by name, each as its builds: what a click uses first (one that runs here, VST3 before CLAP). */
export function pluginVariants(list: readonly PluginInfo[]): PluginInfo[][] {
  const named = new Map<string, PluginInfo[][]>();
  for (const p of list) {
    const key = plain(p.name) || p.name;
    const same = named.get(key) ?? [];
    if (!named.has(key)) named.set(key, same);
    const group = same.find(g => g.some(x => sameVendor(x.vendor, p.vendor)));
    if (!group) same.push([p]);
    // the same build found twice (a link, a second copy) adds nothing to choose from
    else if (!group.some(x => x.format === p.format && x.cid === p.cid)) group.push(p);
  }
  const rank = (p: PluginInfo) => (p.unsupported ? 10 : 0) + ORDER.indexOf(p.format);
  return [...named.values()].flat()
    .map(g => g.sort((a, b) => rank(a) - rank(b)))
    .sort((a, b) => byName.compare(a[0].name, b[0].name));
}

/** What tells a build from its siblings: the format, and the file when two share it. */
export function variantName(p: PluginInfo, of: readonly PluginInfo[]): string {
  const label = PLUGIN_FORMAT_LABEL[p.format];
  return of.filter(x => x.format === p.format).length > 1 ? `${label} · ${p.path.split(/[\\/]/).slice(-2).join('/')}` : label;
}
