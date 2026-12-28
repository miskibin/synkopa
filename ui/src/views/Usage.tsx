import { upd } from '../state/updates';
import { Show } from 'solid-js';
import { isTauri } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onMount } from '../lib/reactive';
import { launchBody, setUsage, usageChoice } from '../state/usage';

export function Usage(props: { settings?: boolean }) {
  if (!isTauri() || (!props.settings && usageChoice() !== null)) return null;
  const [enabled, change] = createSignal(usageChoice() === 'on');
  const [selected, select] = createSignal(true);
  const [error, fail] = createSignal(false);
  // Remember having offered it even when the user simply leaves the welcome screen.
  onMount(() => { if (!props.settings && usageChoice() === null) setUsage(false, upd().current); });
  const save = (on: boolean) => {
    const ok = setUsage(on, upd().current);
    fail(!ok);
    if (ok) change(on);
  };
  return <div class="usage">
    <div class="usageLine">
      <Show when={props.settings || enabled()} fallback={<>
        <label><input type="checkbox" checked={selected()} onChange={e => select(e.currentTarget.checked)} />{t('d.usage.ask')}</label>
        <button class="smallbtn" disabled={!selected()} onClick={() => save(true)}>{t('d.usage.enable')}</button>
      </>}>
        <label><input type="checkbox" checked={enabled()} onChange={e => save(e.currentTarget.checked)} />{t('d.usage.ask')}</label>
      </Show>
      <span role="status">{error() ? t('d.usage.error') : enabled() ? t('d.usage.on') : t('d.usage.off')}</span>
    </div>
    <details><summary>{t('d.usage.details')}</summary>
      <div>{t('d.usage.body')}</div>
      <code>{launchBody(upd().current)}</code>
      <strong>{t('d.usage.private')}</strong>
    </details>
  </div>;
}
