import { DemoMessage } from '../ui/DownloadSynkopa';
// Help ▸ Get free plugins…: browse curated & local native Community effects ("Community · unofficial")
// and the awesome-free-vst catalog, see how each plugin did in Synkopa's plugin check on this OS,
// install with one click, open the developer's site or source code. The state lives in state/pluginStore.ts.
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { StorePlugin } from '../api/types';
import { fmtBytes } from '../lib/format';
import { t } from '../lib/i18n';
import {
  cancelRemoveCommunityDigest, cancelStoreInstall, closePluginStore, communityEntries,
  confirmRemoveCommunityDigest, installCommunityRelease, installStorePlugin, loadStore, openStoreLink,
  requestRemoveCommunityDigest, selectCommunityEffect, selectStorePlugin, setStoreKind, setStoreQuery,
  STORE, uninstallStorePlugin, visible, visibleCommunity, type CommunityStoreEntry, type StoreKind,
} from '../state/pluginStore';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

const KINDS: StoreKind[] = ['all', 'instrument', 'effect', 'installed'];
const OS: Record<string, string> = { 'windows-x64': 'Windows', 'linux-x64': 'Linux', 'macos-arm64': 'macOS', 'macos-x64': 'macOS' };
const compact = new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 1 });
/** "★ 3.7K" with "3,712 stars on GitHub" as its tooltip; nothing when the catalog has no count. */
function Stars(props: { n: number | null }) {
  return <Show when={props.n != null}><span class="pstore-stars" title={t('d.store.stars', { n: props.n!.toLocaleString() })} data-store-stars={props.n}>★ {compact.format(props.n!)}</span></Show>;
}
const osName = () => OS[STORE.cat?.platform ?? ''] ?? STORE.cat?.platform ?? '';

/** The status dot and its words: what Synkopa's check found on this OS. */
function status(p: StorePlugin): { cls: string; label: string } {
  if (!p.download) return { cls: 'na', label: t('d.store.st.na', { os: osName() }) };
  if (!p.check) return { cls: 'none', label: p.download.kind === 'archive' ? t('d.store.st.unchecked') : t('d.store.st.manual') };
  if (p.check.status === 'works') return { cls: 'works', label: t('d.store.st.works') };
  if (p.check.status === 'issues') return { cls: 'issues', label: t('d.store.st.issues') };
  return { cls: 'fails', label: t('d.store.st.fails') };
}

function CommunityDetail(props: { c: CommunityStoreEntry }) {
  const c = () => props.c;
  const primaryInstalled = () => c().installed[0] ?? null;
  const latestRelease = () => c().releases.find(r => !r.revoked) ?? c().releases[0] ?? null;
  const latestInstalled = () => !!latestRelease() && c().installed.some(d => d.sha256 === latestRelease()!.sha256);
  const busy = () => STORE.communityBusy !== null;
  const pend = () => STORE.pendingRemove && c().installed.some(d => d.sha256 === STORE.pendingRemove!.sha256) ? STORE.pendingRemove : null;
  return (
    <div class="pstore-detail" data-community-detail={c().id}>
      <div class="pstore-dbody">
        <div class="pstore-title">
          <span class="pstore-name sel-text">{c().name}</span>
          <span class="pstore-ver mono">{c().latestVersion}</span>
          <Show when={c().devLocal} fallback={<span class="pstore-badge">{t('d.store.community.badgeNative')}</span>}>
            <span class="pstore-badge dev">{t('d.store.community.badgeDev')}</span>
          </Show>
          <Show when={c().revoked}><span class="pstore-badge rev">{t('d.store.community.revoked')}</span></Show>
        </div>
        <div class="pstore-dev">{c().author} · {t('d.store.community.heading')}<Show when={STORE.communityCat?.verified}> · {t('d.store.community.rev', { n: STORE.communityCat!.revision })}</Show></div>
        <Show when={c().description}><p class="pstore-desc sel-text">{c().description}</p></Show>
        <div class={['pstore-check', c().revoked ? 'fails' : 'works']} data-community-check={c().revoked ? 'revoked' : 'verified'}>
          <div class="pstore-check-hd"><i class={['pstore-dot', c().revoked ? 'fails' : 'works']} />{c().revoked ? t('d.store.community.revokedCheck') : t('d.store.st.works')}</div>
          <Show when={primaryInstalled()}>
            {d => <div class="pstore-check-meta">{t('d.store.community.spec', { params: d().manifest.params.length, presets: d().manifest.presets.length, meters: d().manifest.meters.length })}</div>}
          </Show>
          <div class="pstore-check-meta" data-community-trust>{t('d.store.community.trust')}</div>
        </div>
        <dl class="pstore-meta">
          <Show when={c().license}><dt>{t('d.store.license')}</dt><dd>{c().license}</dd></Show>
          <dt>ID</dt><dd class="mono">{c().id}</dd>
          <dt>{t('d.store.community.digest')}</dt><dd class="mono sel-text" title={c().latestSha256}>{c().latestSha256.slice(0, 16)}…</dd>
          <Show when={c().latestSize}><dt>{t('d.store.download')}</dt><dd>{fmtBytes(c().latestSize!)}</dd></Show>
        </dl>
        <Show when={c().releases.length > 0 || c().installed.length > 0}>
          <div class="pstore-vers" data-community-versions>
            <div class="pstore-sec-hd">{t('d.store.community.versions')}</div>
            <For each={c().releases}>
              {r => {
                const isInst = () => c().installed.some(d => d.sha256 === r.sha256);
                return (
                  <div class="pstore-ver-row" data-community-ver={r.version}>
                    <span class="mono">v{r.version}</span>
                    <span class="mono pstore-ver-sha" title={r.sha256}>{r.sha256.slice(0, 10)}…</span>
                    <span class="pstore-ver-size">{fmtBytes(r.size)}</span>
                    <Show when={r.revoked} fallback={
                      <Show when={isInst()} fallback={
                        <button class="smallbtn" disabled={busy()} onClick={() => void installCommunityRelease(r.id, r.sha256, r.name)} data-community-install={r.version}>
                          {STORE.communityBusy === r.sha256 ? t('d.store.installing') : t('d.store.install', { size: fmtBytes(r.size) })}
                        </button>
                      }>
                        <span class="pstore-badge">{t('d.store.badgeInstalled')}</span>
                        <button class="smallbtn" disabled={busy()} onClick={() => void requestRemoveCommunityDigest(r.sha256, r.name, r.version)} data-community-remove={r.version}>{t('d.store.remove')}</button>
                      </Show>
                    }>
                      <span class="pstore-badge rev">{t('d.store.community.revoked')}</span>
                    </Show>
                  </div>
                );
              }}
            </For>
            <For each={c().installed.filter(d => !c().releases.some(r => r.sha256 === d.sha256))}>
              {d => (
                <div class="pstore-ver-row" data-community-ver={d.manifest.version} title={d.devLocal ? t('d.store.community.localHint') : undefined}>
                  <span class="mono">v{d.manifest.version}</span>
                  <span class="mono pstore-ver-sha" title={d.sha256}>{d.sha256.slice(0, 10)}…</span>
                  <span class="pstore-ver-size" />
                  <Show when={d.devLocal} fallback={<span class="pstore-badge">{t('d.store.badgeInstalled')}</span>}>
                    <span class="pstore-badge dev">{t('d.store.community.badgeDev')}</span>
                  </Show>
                  <button class="smallbtn" disabled={busy()} onClick={() => void requestRemoveCommunityDigest(d.sha256, d.manifest.name, d.manifest.version)} data-community-remove={d.manifest.version}>{t('d.store.remove')}</button>
                </div>
              )}
            </For>
          </div>
        </Show>
        <Show when={pend()}>
          {p => (
            <div class="pstore-note" role="alert" data-community-remove-confirm>
              <div>{t('d.store.community.removeAsk', { name: p().name, version: p().version, sha: p().sha256.slice(0, 10) + '…' })}</div>
              <Show when={p().usage.openProject}><div>{t('d.store.community.usedOpen')}</div></Show>
              <Show when={p().usage.recentProjects.length > 0}><div>{t('d.store.community.usedRecent', { list: p().usage.recentProjects.join(', ') })}</div></Show>
              <Show when={p().usage.unreadableCount > 0}><div>{t('d.store.community.unreadable', { n: p().usage.unreadableCount })}</div></Show>
              <div class="pstore-links">
                <button class="smallbtn primary" onClick={() => void confirmRemoveCommunityDigest()} data-community-remove-yes>{t('d.store.remove')}</button>
                <button class="smallbtn" onClick={cancelRemoveCommunityDigest}>{t('d.store.cancel')}</button>
              </div>
            </div>
          )}
        </Show>
        <Show when={STORE.communityError[c().id]}><div class="pstore-err" role="alert" data-community-error>{STORE.communityError[c().id]}</div></Show>
      </div>
      <div class="pstore-act dlgfoot">
        <span class="pstore-hint">{c().anyInstalled ? t('d.store.community.installedHint') : t('d.store.community.signedHint')}</span>
        <Show when={latestRelease() && !latestRelease()!.revoked && !latestInstalled()}>
          <button class="smallbtn primary" disabled={busy()} onClick={() => void installCommunityRelease(latestRelease()!.id, latestRelease()!.sha256, c().name)} data-community-go>
            {c().hasUpdate ? t('d.store.update', { v: latestRelease()!.version }) : t('d.store.install', { size: fmtBytes(latestRelease()!.size) })}
          </button>
        </Show>
      </div>
    </div>
  );
}

function Detail(props: { p: StorePlugin }) {
  const p = () => props.p;
  const [shotFailed, setShotFailed] = createSignal<string | null>(null);
  const job = () => (STORE.job?.id === p().id ? STORE.job : null);
  const busyOther = () => !!STORE.job && !job();
  const st = () => status(p());
  const update = () => !!p().installed && p().installed !== p().version;
  const size = () => (p().download?.size ? fmtBytes(p().download!.size!) : '');
  const action = () => {
    const d = p().download;
    if (!d) return null;
    if (d.kind !== 'archive') return 'manual';
    if (p().installed && !update()) return 'installed';
    return 'install';
  };
  return (
    <div class="pstore-detail" data-store-detail={p().id}>
      <Show when={p().screenshot && shotFailed() !== p().screenshot!.url}>
        <div class="pstore-shot">
          <img src={p().screenshot!.url} alt={t('d.store.shotAlt', { name: p().name })} onError={() => setShotFailed(p().screenshot!.url)} />
        </div>
      </Show>
      <div class="pstore-dbody">
        <div class="pstore-title">
          <span class="pstore-name sel-text">{p().name}</span>
          <span class="pstore-ver mono">{p().version}</span>
        </div>
        <div class="pstore-dev">{p().developer} · {p().category || p().kind}<Show when={p().stars != null}> · <Stars n={p().stars} /></Show></div>
        <div class="pstore-links">
          <Show when={p().hasHomepage}><button class="smallbtn" onClick={() => openStoreLink(p().id, 'homepage')} data-store-link="homepage">{t('d.store.website')} ↗</button></Show>
          <Show when={p().hasSource}><button class="smallbtn" onClick={() => openStoreLink(p().id, 'source')} data-store-link="source">{t('d.store.source')} ↗</button></Show>
          <Show when={p().hasDonate}><button class="smallbtn" onClick={() => openStoreLink(p().id, 'donate')} data-store-link="donate">{t('d.store.donate')} ↗</button></Show>
        </div>
        <p class="pstore-desc sel-text">{p().description}</p>
        <Show when={p().notes}><p class="pstore-note">{p().notes}</p></Show>
        <div class={['pstore-check', st().cls]} data-store-check={st().cls}>
          <div class="pstore-check-hd"><i class={['pstore-dot', st().cls]} />{st().label}</div>
          <Show when={p().check}>
            {c => (
              <>
                <Show when={c().problems.length}>
                  <ul><For each={c().problems}>{x => <li class="sel-text">{x}</li>}</For></ul>
                </Show>
                <div class="pstore-check-meta">{t('d.store.checkedOn', { os: osName(), v: c().synkopa ?? '?', date: c().date ?? '?' })}</div>
              </>
            )}
          </Show>
          <div class="pstore-check-meta" data-store-trust>{t('d.store.trust')}</div>
        </div>
        <dl class="pstore-meta">
          <dt>{t('d.store.license')}</dt><dd>{p().license}{p().openSource ? ` · ${t('d.store.oss')}` : ''}</dd>
          <Show when={p().released}><dt>{t('d.store.released')}</dt><dd>{p().released}</dd></Show>
          <Show when={size()}><dt>{t('d.store.download')}</dt><dd>{size()}</dd></Show>
          <Show when={p().installed}><dt>{t('d.store.installedV')}</dt><dd>{p().installed}</dd></Show>
        </dl>
        <Show when={STORE.failed[p().id]}><div class="pstore-err" role="alert" data-store-error>{STORE.failed[p().id]}</div></Show>
      </div>
      <div class="pstore-act dlgfoot">
        <Show when={action() === 'manual'}>
          <span class="pstore-hint">{t('d.store.manualHint')}</span>
          <button class="smallbtn primary" onClick={() => openStoreLink(p().id, 'download')} data-store-go>{t('d.store.openDownload')} ↗</button>
        </Show>
        <Show when={action() === null}><span class="pstore-hint">{t('d.store.st.na', { os: osName() })}</span></Show>
        <Show when={action() === 'installed'}>
          <span class="pstore-hint">{t('d.store.installedHint')}</span>
          <button class="smallbtn" disabled={STORE.removing === p().id} onClick={() => void uninstallStorePlugin(p().id)} data-store-remove>{t('d.store.remove')}</button>
        </Show>
        <Show when={action() === 'install'}>
          <Show when={job()} fallback={
            <>
              <Show when={p().check?.status === 'fails'}><span class="pstore-hint warn">{t('d.store.failsHint')}</span></Show>
              <Show when={update()}><button class="smallbtn" disabled={STORE.removing === p().id} onClick={() => void uninstallStorePlugin(p().id)} data-store-remove>{t('d.store.remove')}</button></Show>
              <button class="smallbtn primary" disabled={busyOther()} title={busyOther() ? t('d.store.busy') : ''} onClick={() => void installStorePlugin(p().id)} data-store-go>
                {update() ? t('d.store.update', { v: p().version }) : p().check?.status === 'fails' ? t('d.store.installAnyway') : t('d.store.install', { size: size() })}
              </button>
            </>
          }>
            {j => (
              <>
                <div class="pstore-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(j().frac * 100)}>
                  <span>{j().frac >= 1 ? t('d.store.installing') : t('d.store.downloading', { pct: Math.round(j().frac * 100) })}</span>
                  <div class="pstore-bar"><div style={{ width: j().frac * 100 + '%' }} /></div>
                </div>
                <button class="smallbtn" disabled={j().frac >= 1} onClick={cancelStoreInstall} data-store-cancel>{t('d.store.cancel')}</button>
              </>
            )}
          </Show>
        </Show>
      </div>
    </div>
  );
}

/** The editor screenshot as a small picture in the list; the plugin's initials when there is none. */
function Thumb(props: { p: StorePlugin }) {
  const [failed, setFailed] = createSignal(false);
  return (
    <Show when={props.p.screenshot && !failed()} fallback={<span class="pstore-thumb none" aria-hidden="true">{props.p.name.slice(0, 2)}</span>}>
      <img class="pstore-thumb" src={props.p.screenshot!.url} alt="" loading="lazy" onError={() => setFailed(true)} />
    </Show>
  );
}

export function PluginStore() {
  const communityStoreOff = () => !!STORE.communityCat?.disabledReason;
  const list = createMemo(visible);
  const commList = createMemo(visibleCommunity);
  const allComm = createMemo(communityEntries);
  const sel = () => STORE.cat?.plugins.find(p => p.id === STORE.sel) ?? null;
  const selComm = () => allComm().find(c => c.id === STORE.selCommunity) ?? null;
  const counts = createMemo(() => {
    const all = STORE.cat?.plugins ?? [];
    const comm = allComm();
    return {
      all: all.length + comm.length,
      instrument: all.filter(p => p.kind === 'instrument').length,
      effect: all.filter(p => p.kind !== 'instrument').length + comm.length,
      installed: all.filter(p => p.installed).length + comm.filter(c => c.anyInstalled).length,
    };
  });
  const move = (d: number) => {
    const entries: Array<{ kind: 'comm' | 'vst'; id: string }> = [
      ...commList().map(c => ({ kind: 'comm' as const, id: c.id })),
      ...list().map(p => ({ kind: 'vst' as const, id: p.id })),
    ];
    if (!entries.length) return;
    const cur = STORE.selCommunity
      ? entries.findIndex(e => e.kind === 'comm' && e.id === STORE.selCommunity)
      : entries.findIndex(e => e.kind === 'vst' && e.id === STORE.sel);
    const next = entries[Math.max(0, Math.min(entries.length - 1, (cur < 0 ? 0 : cur + d)))];
    if (next.kind === 'comm') {
      selectCommunityEffect(next.id);
      document.querySelector(`[data-community-row="${next.id}"]`)?.scrollIntoView({ block: 'nearest' });
    } else {
      selectStorePlugin(next.id);
      document.querySelector(`[data-store-row="${next.id}"]`)?.scrollIntoView({ block: 'nearest' });
    }
  };
  return (
    <Show when={STORE.open}>
      <DialogBoundary name={t('d.store.title')} close={closePluginStore}>
        <div class="overlay" onPointerDown={closePluginStore}>
          <div class="dialog pstore" aria-labelledby="pstore-title" ref={el => modal(el, { close: closePluginStore })} onPointerDown={e => e.stopPropagation()} data-plugin-store>
            <div class="stems-hd">
              <div class="stems-hd-txt">
                <span id="pstore-title" class="stems-title">{t('d.store.title')}</span>
                <span class="stems-sub">{t('d.store.sub')}</span>
              </div>
              <button class="smallbtn" disabled={STORE.loading} title={t('d.store.refreshTip')} onClick={() => void loadStore(true)} data-store-refresh>{t('d.store.refresh')}</button>
              <button class="stems-x" onClick={closePluginStore} title={t('d.stems.close')} aria-label={t('d.stems.close')}>×</button>
            </div>
            <div class="pstore-bar-top">
              <input class="pstore-q" type="search" placeholder={t('d.store.search')} aria-label={t('d.store.search')} value={STORE.q} data-autofocus
                onInput={e => setStoreQuery(e.currentTarget.value)}
                onKeyDown={e => { if (e.key === 'ArrowDown') { e.preventDefault(); move(1); } else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1); } }} />
              <div class="pstore-kinds" role="tablist">
                <For each={KINDS}>
                  {k => (
                    <button role="tab" aria-selected={STORE.kind === k ? 'true' : 'false'} class={['pstore-kind', { on: STORE.kind === k }]} onClick={() => setStoreKind(k)} data-store-kind={k}>
                      {t(`d.store.kind.${k}` as 'd.store.kind.all')}<span class="mono">{counts()[k]}</span>
                    </button>
                  )}
                </For>
              </div>
            </div>
            <Show when={STORE.cat && STORE.error} fallback={<Show when={STORE.cat?.offline}><div class="pstore-offline" role="status">{t('d.store.offline')}</div></Show>}>
              <div class="pstore-offline" role="status"><DemoMessage text={STORE.error} /></div>
            </Show>
            <Show when={STORE.cat || commList().length > 0} fallback={
              <div class="pstore-empty" data-store-empty>
                <Show when={STORE.error} fallback={<span>{t('d.store.loading')}</span>}>
                  <span class="pstore-err"><DemoMessage text={STORE.error} /></span>
                  <button class="smallbtn" onClick={() => void loadStore(true)}>{t('d.store.retry')}</button>
                </Show>
              </div>
            }>
              <div class="pstore-main">
                <div class="pstore-list" role="listbox" aria-label={t('d.store.title')}>
                  <Show when={commList().length > 0 || (communityStoreOff() && STORE.kind !== 'instrument' && !STORE.q)}>
                    <div class="pstore-sec-hd" data-community-section>{t('d.store.community.heading')}</div>
                    <Show when={communityStoreOff()}>
                      <div class="pstore-none pstore-comm-off" role="status" data-community-store-off-list title={STORE.communityCat!.disabledReason}>
                        {commList().length ? '' : t('d.store.community.none') + ' '}{t('d.store.community.storeOff')}
                      </div>
                    </Show>
                    <For each={commList()}>
                      {c => (
                        <div role="option" aria-selected={STORE.selCommunity === c.id ? 'true' : 'false'}
                          class={['pstore-row', { on: STORE.selCommunity === c.id }]}
                          onClick={() => selectCommunityEffect(c.id)} data-community-row={c.id}>
                          <span class="pstore-thumb comm" aria-hidden="true"
                            style={c.theme ? { background: c.theme.plate, color: c.theme.ink, 'border-color': c.theme.accent } : undefined}>
                            {c.name.slice(0, 2)}
                          </span>
                          <div class="pstore-row-txt">
                            <span class="pstore-row-name ell">{c.name}</span>
                            <span class="pstore-row-sub"><span class="ell">{c.author} · v{c.latestVersion}</span></span>
                          </div>
                          <Show when={c.devLocal} fallback={
                            <Show when={c.hasUpdate} fallback={
                              <Show when={c.anyInstalled} fallback={<i class={['pstore-dot', c.revoked ? 'fails' : 'works']} />}>
                                <span class="pstore-badge">{t('d.store.badgeInstalled')}</span>
                              </Show>
                            }>
                              <span class="pstore-badge">{t('d.store.badgeUpdate')}</span>
                            </Show>
                          }>
                            <span class="pstore-badge dev">{t('d.store.community.badgeDev')}</span>
                          </Show>
                        </div>
                      )}
                    </For>
                    <Show when={list().length > 0}>
                      <div class="pstore-sec-hd">{t('d.store.community.vstHeading')}</div>
                    </Show>
                  </Show>
                  <For each={list()} fallback={<div class="pstore-none">{STORE.kind === 'installed' && !STORE.q ? t('d.store.noneInstalled') : t('d.store.noMatch')}</div>}>
                    {p => {
                      const s = () => status(p);
                      return (
                        <div role="option" aria-selected={STORE.sel === p.id ? 'true' : 'false'} class={['pstore-row', { on: STORE.sel === p.id, off: !p.download }]} onClick={() => selectStorePlugin(p.id)} data-store-row={p.id}>
                          <Thumb p={p} />
                          <div class="pstore-row-txt">
                            <span class="pstore-row-name ell">{p.name}</span>
                            <span class="pstore-row-sub"><span class="ell">{p.developer} · {p.category || p.kind}</span><Show when={p.stars != null}><span aria-hidden="true">·</span><Stars n={p.stars} /></Show></span>
                          </div>
                          <Show when={STORE.job?.id === p.id} fallback={
                            <Show when={p.installed} fallback={<i class={['pstore-dot', s().cls]} title={s().label} />}>
                              <span class="pstore-badge" title={t('d.store.installedV') + ' ' + p.installed}>{p.installed !== p.version ? t('d.store.badgeUpdate') : t('d.store.badgeInstalled')}</span>
                            </Show>
                          }>
                            <span class="pstore-badge mono">{Math.round((STORE.job?.frac ?? 0) * 100)}%</span>
                          </Show>
                        </div>
                      );
                    }}
                  </For>
                </div>
                <Show when={selComm()} fallback={
                  <Show when={sel()} fallback={<div class="pstore-detail pstore-none">{t('d.store.pick')}</div>}>{p => <Detail p={p()} />}</Show>
                }>{c => <CommunityDetail c={c()} />}</Show>
              </div>
            </Show>
            <div class="pstore-foot">
              <span class="ell mono sel-text" title={STORE.cat?.folder}>{STORE.cat?.folder ? t('d.store.folder', { dir: STORE.cat.folder }) : ''}</span>
              <button class="fxp-link" onClick={() => openStoreLink('', 'list')}>{t('d.store.about')} ↗</button>
            </div>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
