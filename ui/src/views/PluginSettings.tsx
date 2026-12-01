import { For, Show } from 'solid-js';
import { be } from '../api/backend';
import { PLUGIN_FORMAT_LABEL, type PluginFolders, type PluginInfo } from '../api/types';
import { t } from '../lib/i18n';
import { createSignal, onMount } from '../lib/reactive';
import { pluginScan, requestPluginScan } from '../state/pluginScan';
import { SettingsHeading } from './SettingsHeading';

function PluginGroup(p: { title: string; icon: 'midi' | 'perf'; items: PluginInfo[] }) {
  return <Show when={p.items.length}>
    <SettingsHeading icon={p.icon} label={p.title} />
    <ul class="plugin-inventory"><For each={p.items}>{item => <li>
      <div><span>{item.name}</span><small>{item.vendor}</small>
        <Show when={item.unsupported}><small class="warn">{item.unsupported}</small></Show>
      </div><span class="note">{PLUGIN_FORMAT_LABEL[item.format]}</span>
    </li>}</For></ul>
  </Show>;
}

export function PluginSettings() {
  const [folders, setFolders] = createSignal<PluginFolders | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal('');
  const run = async (action: () => Promise<void>) => {
    if (busy()) return;
    setBusy(true); setError('');
    try { await action(); } catch (e) { setError(String(e)); } finally { setBusy(false); }
  };
  const load = () => run(async () => {
    const f = await be().pluginSearchFolders();
    setFolders(f);
    if (f.supported) await requestPluginScan(false);
  });
  const edit = (remove?: string) => run(async () => {
    const path = remove ?? await be().pickFolder();
    if (!path) return;
    setFolders(await be().pluginSearchFolders(path, remove != null));
    await requestPluginScan(true, true);
  });
  onMount(() => { void load(); });
  return <>
    <Show when={error()}><p class="note err" role="alert">{error()}</p></Show>
    <Show when={folders()} fallback={
      <Show when={error()} fallback={<span class="note">{t('d.set.loading')}</span>}>
        <button class="smallbtn" onClick={load}>{t('d.ps.retry')}</button>
      </Show>
    }>{f => <Show when={f().supported} fallback={<p class="note">{t('d.ps.unsupported')}</p>}>
      <div class="plugin-scan-actions">
        <button class="smallbtn primary" disabled={busy()} onClick={() => run(async () => { await requestPluginScan(true); })}>{t('d.ps.find')}</button>
        <span class="note" role="status">{busy() ? t('d.set.scanning') : pluginScan() ? t('d.ps.counts', { i: pluginScan()?.instruments?.length ?? 0, e: pluginScan()?.plugins.length ?? 0 }) : ''}</span>
      </div>
      <details class="plugin-folders"><summary>{t('d.ps.folders')}</summary>
        <ul class="plugin-inventory"><For each={f().standard}>{path => <li>{path}</li>}</For>
          <For each={f().custom}>{path => <li><span>{path}</span><button class="smallbtn" disabled={busy()} aria-label={t('d.ps.remove') + ': ' + path} onClick={() => edit(path)}>{t('d.ps.remove')}</button></li>}</For>
        </ul>
        <button class="smallbtn" disabled={busy()} onClick={() => edit()}>{t('d.ps.add')}</button>
      </details>
      <Show when={pluginScan()}>{s => <>
        <For each={Object.entries(s().unavailable)}>{entry => <p class="note warn">{entry[0].toUpperCase()} · {entry[1]}</p>}</For>
        <Show when={!error() && !busy() && !s().plugins.length && !s().instruments?.length}><p class="note">{t('d.ps.empty')}</p></Show>
        <PluginGroup icon="midi" title={t('d.ps.instruments')} items={s().instruments ?? []} />
        <PluginGroup icon="perf" title={t('d.ps.effects')} items={s().plugins} />
      </>}</Show>
    </Show>}</Show>
  </>;
}
