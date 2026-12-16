// Plugin Store (Help ▸ Get free plugins…, and the effect picker's plugin list): the
// awesome-free-vst catalog for this computer, one install at a time (it runs on while the
// dialog is closed), and what each plugin did in Synkopa's plugin check here.
import { createStore } from '../lib/reactive';
import { be } from '../api/backend';
import type { CommunityDescriptor, CommunityReleaseView, CommunityStoreCatalogView, CommunityUsageReport, StoreCatalog, StoreLink, StorePlugin } from '../api/types';
import { t } from '../lib/i18n';
import { requestPluginScan } from './pluginScan';
import { say } from './ui';

export type StoreKind = 'all' | 'instrument' | 'effect' | 'installed';

/** Grouped view of a Community effect (combining signed index releases and locally installed digests). */
export interface CommunityStoreEntry {
  id: string;
  name: string;
  author: string;
  description?: string;
  license?: string;
  latestVersion: string;
  latestSha256: string;
  latestSize?: number;
  sourceRepo?: string;
  theme?: CommunityDescriptor['theme'];
  releases: CommunityReleaseView[];
  installed: CommunityDescriptor[];
  hasUpdate: boolean;
  anyInstalled: boolean;
  devLocal: boolean;
  revoked: boolean;
}

interface StoreState {
  open: boolean;
  cat: StoreCatalog | null;
  /** Signed Community Store catalog + installed digests (kept separate from the VST3 catalog). */
  communityCat: CommunityStoreCatalogView | null;
  communityBusy: string | null;
  communityError: Record<string, string>;
  /** Pending per-digest removal confirmation with open/recent project usage report. */
  pendingRemove: { sha256: string; name: string; version: string; usage: CommunityUsageReport } | null;
  loading: boolean;
  /** The catalog could not be loaded at all (no saved copy either). */
  error: string | null;
  /** The VST3 plugin shown on the right. */
  sel: string | null;
  /** The Community effect (by effect `id`) shown on the right, mutually exclusive with `sel`. */
  selCommunity: string | null;
  q: string;
  kind: StoreKind;
  /** The install in progress: its id and download fraction. */
  job: { id: string; frac: number } | null;
  /** Why the last install, removal or link of a plugin failed, by id. */
  failed: Record<string, string>;
  /** A removal in progress. */
  removing: string | null;
}

const [st, setSt] = createStore<StoreState>({
  open: false, cat: null, communityCat: null, communityBusy: null, communityError: {}, pendingRemove: null,
  loading: false, error: null, sel: null, selCommunity: null, q: '', kind: 'all', job: null, failed: {}, removing: null,
});
export const STORE = st;

const msg = (e: unknown) => String((e as Error)?.message ?? e);

export async function loadStore(refresh = false) {
  if (st.loading) return;
  setSt({ loading: true, ...(refresh ? {} : { error: null }) });
  const commReq = be().communityStoreCatalog(refresh).catch(async () => {
    const installed = await be().communityList().catch(() => [] as CommunityDescriptor[]);
    return { revision: 0, verified: false, offline: true, revoked: [], releases: [], installed } as CommunityStoreCatalogView;
  });
  try {
    const [cat, communityCat] = await Promise.all([be().storeCatalog(refresh), commReq]);
    setSt({ cat, communityCat, error: null });
    keepSelectionVisible();
  } catch (e) {
    const communityCat = await commReq;
    setSt({ communityCat, error: msg(e) });
  } finally {
    setSt('loading', false);
  }
}

export function communityEntries(): CommunityStoreEntry[] {
  const cc = st.communityCat;
  if (!cc) return [];
  const byId = new Map<string, CommunityStoreEntry>();
  for (const r of cc.releases) {
    let e = byId.get(r.id);
    if (!e) {
      e = {
        id: r.id, name: r.name, author: r.author, description: r.description, license: r.license,
        latestVersion: r.version, latestSha256: r.sha256, latestSize: r.size, sourceRepo: r.sourceRepo,
        releases: [], installed: [], hasUpdate: false, anyInstalled: false, devLocal: false, revoked: r.revoked,
      };
      byId.set(r.id, e);
    }
    e.releases.push(r);
  }
  for (const d of cc.installed) {
    let e = byId.get(d.manifest.id);
    if (!e) {
      e = {
        id: d.manifest.id, name: d.manifest.name, author: d.manifest.author,
        description: d.manifest.description, license: d.manifest.license,
        latestVersion: d.manifest.version, latestSha256: d.sha256,
        theme: d.theme, releases: [], installed: [], hasUpdate: false, anyInstalled: true, devLocal: !!d.devLocal, revoked: false,
      };
      byId.set(d.manifest.id, e);
    }
    e.installed.push(d);
    if (!e.theme) e.theme = d.theme;
    if (d.devLocal) e.devLocal = true;
    e.anyInstalled = true;
  }
  for (const e of byId.values()) {
    const newest = e.releases.find(r => !r.revoked);
    if (newest) {
      e.latestVersion = newest.version;
      e.latestSha256 = newest.sha256;
      e.latestSize = newest.size;
      e.revoked = false;
      e.hasUpdate = e.anyInstalled && !e.installed.some(d => d.sha256 === newest.sha256);
    } else if (e.releases.length > 0 && e.releases.every(r => r.revoked)) {
      e.revoked = true;
    }
  }
  return [...byId.values()].sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
}

/** The detail panel only shows a plugin the list shows: the first one when the filter hides it. */
function keepSelectionVisible() {
  const shownComm = visibleCommunity();
  if (st.selCommunity && shownComm.some(c => c.id === st.selCommunity)) return;
  const shown = visible();
  if (st.sel && shown.some(p => p.id === st.sel)) {
    if (st.selCommunity) setSt('selCommunity', null);
    return;
  }
  if (shown.length > 0) {
    setSt({ sel: shown[0].id, selCommunity: null });
  } else if (shownComm.length > 0) {
    setSt({ sel: null, selCommunity: shownComm[0].id });
  } else {
    setSt({ sel: null, selCommunity: null });
  }
}

export function openPluginStore(kind: StoreKind = 'all') {
  setSt({ open: true, kind, q: '', pendingRemove: null });
  keepSelectionVisible();
  void loadStore();
}
export const closePluginStore = () => setSt({ open: false, pendingRemove: null });
export const setStoreQuery = (q: string) => { setSt('q', q); keepSelectionVisible(); };
export const setStoreKind = (kind: StoreKind) => { setSt('kind', kind); keepSelectionVisible(); };
export const selectStorePlugin = (id: string) => setSt({ sel: id, selCommunity: null, pendingRemove: null });
export const selectCommunityEffect = (id: string) => setSt({ sel: null, selCommunity: id, pendingRemove: null });

const rank = (p: StorePlugin) => (p.download?.kind === 'archive' ? 0 : p.download ? 1 : 2) * 3 + (p.check?.status === 'works' ? 0 : p.check?.status === 'issues' ? 1 : 2);

/** Community effects matching the active filter (effects only; hidden under Instruments). */
export function visibleCommunity(): CommunityStoreEntry[] {
  if (st.kind === 'instrument') return [];
  const q = st.q.trim().toLowerCase();
  return communityEntries()
    .filter(c => st.kind !== 'installed' || c.anyInstalled)
    .filter(c => !q || [c.name, c.author, c.id, c.description ?? '', 'community', 'native'].some(s => s.toLowerCase().includes(q)));
}

export async function installCommunityRelease(id: string, sha256: string, name: string) {
  if (st.communityBusy) return;
  setSt('communityError', err => { const { [id]: _, ...rest } = err; return rest; });
  setSt('communityBusy', sha256);
  try {
    const communityCat = await be().communityStoreInstall(id, sha256);
    setSt({ communityCat });
    say(t('d.store.say.installed', { name }));
  } catch (e) {
    const m = msg(e);
    setSt('communityError', id, m);
    say(t('d.store.say.failed', { name, err: m }));
  } finally {
    setSt('communityBusy', null);
  }
}

export async function requestRemoveCommunityDigest(sha256: string, name: string, version: string) {
  if (st.communityBusy) return;
  const usage = await be().communityStoreUsage(sha256).catch(() => ({ sha256, openProject: false, recentProjects: [], unreadableCount: 0 }));
  setSt('pendingRemove', { sha256, name, version, usage });
}

export const cancelRemoveCommunityDigest = () => setSt('pendingRemove', null);

export async function confirmRemoveCommunityDigest() {
  const pend = st.pendingRemove;
  if (!pend || st.communityBusy) return;
  setSt({ communityBusy: pend.sha256, pendingRemove: null });
  try {
    const communityCat = await be().communityStoreRemove(pend.sha256);
    setSt({ communityCat });
    keepSelectionVisible();
    say(t('d.store.say.removed', { name: `${pend.name} ${pend.version}` }));
  } catch (e) {
    setSt('communityError', pend.sha256, msg(e));
  } finally {
    setSt('communityBusy', null);
  }
}

/** The plugins the filter shows: one-click installs first, then what installs from the developer, then the rest. */
export function visible(): StorePlugin[] {
  const q = st.q.trim().toLowerCase();
  return (st.cat?.plugins ?? [])
    .filter(p => st.kind === 'all' || (st.kind === 'installed' ? !!p.installed : st.kind === 'instrument' ? p.kind === 'instrument' : p.kind !== 'instrument'))
    .filter(p => !q || [p.name, p.developer, p.category, p.description, ...p.tags].some(s => s.toLowerCase().includes(q)))
    .sort((a, b) => rank(a) - rank(b) || a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
}

const clearFailed = (id: string) => setSt('failed', f => { const { [id]: _, ...rest } = f; return rest; });

/** Downloads and installs `id`; the plugin lists pick it up when it is done. */
export async function installStorePlugin(id: string) {
  if (st.job) return;
  const name = st.cat?.plugins.find(p => p.id === id)?.name ?? id;
  clearFailed(id);
  setSt('job', { id, frac: 0 });
  const off = be().on('store-progress', p => { if (p.id === id && p.total > 0 && st.job) setSt('job', 'frac', p.done / p.total); });
  try {
    setSt('cat', await be().storeInstall(id));
    void requestPluginScan(false).catch(() => {});
    say(t('d.store.say.installed', { name }));
  } catch (e) {
    const m = msg(e);
    if (m === 'install cancelled') say(t('d.store.say.cancelled', { name }));
    else { setSt('failed', id, m); say(t('d.store.say.failed', { name, err: m })); }
  } finally {
    setSt('job', null);
    void off.then(f => f());
  }
}

export const cancelStoreInstall = () => { void be().storeCancel(); };

export async function uninstallStorePlugin(id: string) {
  if (st.removing || st.job?.id === id) return;
  const name = st.cat?.plugins.find(p => p.id === id)?.name ?? id;
  clearFailed(id);
  setSt('removing', id);
  try {
    setSt('cat', await be().storeUninstall(id));
    keepSelectionVisible();
    void requestPluginScan(false).catch(() => {});
    say(t('d.store.say.removed', { name }));
  } catch (e) {
    setSt('failed', id, msg(e));
  } finally {
    setSt('removing', null);
  }
}

export function openStoreLink(id: string, which: StoreLink) {
  be().storeOpen(id, which).catch(e => say(t('d.store.say.linkFailed', { err: msg(e) })));
}
