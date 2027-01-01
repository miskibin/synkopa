import { upd } from '../state/updates';
import { isTauri } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal, onMount } from '../lib/reactive';
import { launchBody, markUsageAsked, setUsage, shouldAskUsage, usageChoice } from '../state/usage';

function Details() {
  return <details><summary>{t('d.usage.details')}</summary>
    <div>{t('d.usage.body')}</div>
    <code>{launchBody(upd().current)}</code>
  </details>;
}

/** The question: two equal answers, neither chosen for the user. `from`: asked in What's new after
 *  an update from that version, otherwise on the start screen. */
export function UsageQuestion(props: { from?: string }) {
  if (!isTauri() || !shouldAskUsage(props.from)) return null;
  const [answer, setAnswer] = createSignal<boolean | null>(null);
  const [error, fail] = createSignal(false);
  onMount(() => markUsageAsked(props.from));
  const choose = (on: boolean) => {
    const ok = setUsage(on, upd().current);
    fail(!ok);
    if (ok) setAnswer(on);
  };
  const btn = (on: boolean) => <button class={['smallbtn', { on: answer() === on }]} aria-pressed={answer() === on ? 'true' : 'false'} onClick={() => choose(on)}>{t(on ? 'd.usage.yes' : 'd.usage.no')}</button>;
  return <section class="usage ask" aria-label={t('d.usage.title')}>
    <div class="usageAsk">
      <div>
        <b>{t('d.usage.title')}</b>
        <div>{t('d.usage.why')}</div>
      </div>
      <div class="usageBtns">{btn(true)}{btn(false)}</div>
    </div>
    <div class="usageEnd">
      <Details />
      <span role="status">{error() ? t('d.usage.error') : answer() === null ? '' : t(answer() ? 'd.usage.thanks' : 'd.usage.declined')}</span>
    </div>
  </section>;
}

/** Settings → Updates: the switch itself. */
export function UsageSettings() {
  if (!isTauri()) return null;
  const [enabled, change] = createSignal(usageChoice() === 'on');
  const [error, fail] = createSignal(false);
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
    <Details />
  </div>;
}
