import { upd } from '../state/updates';
import { isTauri } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onMount } from '../lib/reactive';
import { launchBody, markUsageOffered, setUsage, shouldOfferUsage, usageChoice } from '../state/usage';

export function Usage(props: { settings?: boolean; hotfix?: boolean }) {
  if (!isTauri() || (!props.settings && !shouldOfferUsage(props.hotfix))) return null;
  const [enabled, change] = createSignal(usageChoice() === 'on');
  const [error, fail] = createSignal(false);
  // Closing an offer is not consent or withdrawal. Keep the existing choice and don't ask again.
  onMount(() => { if (!props.settings) markUsageOffered(props.hotfix); });
  const save = (input: HTMLInputElement) => {
    const ok = setUsage(input.checked, upd().current);
    fail(!ok);
    if (ok) change(input.checked);
    else input.checked = enabled();
  };
  return <div class="usage">
    <div class="usageLine">
      <label><input type="checkbox" checked={enabled()} onChange={e => save(e.currentTarget)} />{t('d.usage.ask')}</label>
      <span role="status">{error() ? t('d.usage.error') : enabled() ? t('d.usage.on') : t('d.usage.off')}</span>
    </div>
    <div>{t('d.usage.private')}</div>
    <details><summary>{t('d.usage.details')}</summary>
      <div>{t('d.usage.body')}</div>
      <code>{launchBody(upd().current)}</code>
    </details>
  </div>;
}
