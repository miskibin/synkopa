import { Show } from 'solid-js';
import { upd } from '../state/updates';
import { isTauri } from '../api/backend';
import { t } from '../lib/i18n';
import { createSignal } from '../lib/reactive';
import { closeUsageQuestion, launchBody, setUsage, usageAsking, usageChoice } from '../state/usage';
import { notify } from '../state/notice';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

function Details() {
  return <details><summary>{t('d.usage.details')}</summary>
    <div>{t('d.usage.body')}</div>
    <code>{launchBody(upd().current)}</code>
  </details>;
}

/** The question, once in a profile's life: the app waits for a Yes or a No, so there is no × and Esc
 *  or a press outside do nothing. The two answers look the same and neither has the focus. */
export function UsageQuestion() {
  const choose = (on: boolean) => {
    // a choice that cannot be saved never keeps the user out of the app (and sends nothing)
    if (!setUsage(on, upd().current)) notify(t('d.usage.error'));
    closeUsageQuestion();
  };
  return <Show when={usageAsking()}>
    <DialogBoundary name={t('d.usage.title')} close={closeUsageQuestion} z={350}>
      <div class="overlay" style={{ 'z-index': 350 }}>
        <div class="dialog upddlg usagedlg" aria-label={t('d.usage.title')} ref={el => modal(el)}>
          <div class="hd"><span>{t('d.usage.title')}</span></div>
          <p class="dlgtext">{t('d.usage.why')}</p>
          <div class="usage"><Details /></div>
          <div class="usageBtns">
            <button class="smallbtn" onClick={() => choose(true)}>{t('d.usage.yes')}</button>
            <button class="smallbtn" onClick={() => choose(false)}>{t('d.usage.no')}</button>
          </div>
          <p class="dlgtext muted">{t('d.usage.later')}</p>
        </div>
      </div>
    </DialogBoundary>
  </Show>;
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
