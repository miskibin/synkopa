import { For, Show } from 'solid-js';
import { t } from '../lib/i18n';
import { prefs, setPref } from '../state/prefs';
import { fmtBytes, fmtPos } from '../lib/format';
import { compiledSig } from '../lib/signatures';
import { S } from '../state/store';
import { variation, editDirection, hideVariation, dismissVariation, generateVariation, revisitVariation, variationSetup, selectedModel, renderAvailable, downloadSelectedModel } from '../state/variation';
import { modal } from '../ui/modal';

export function VariationDialog() {
  const range = () => {
    const j = variation(); if (!j) return '';
    const sig = compiledSig(S.project.sigPoints);
    return j.name + ' · ' + fmtPos(j.from, sig) + ' – ' + fmtPos(j.to, sig);
  };
  const status = () => t(variation()?.phase === 'ready' ? 'a.var.ready' : variation()?.phase === 'error' ? 'a.var.failed' : 'a.var.running');
  return <Show when={variation()}>{j => <Show when={j().open} fallback={
    <div class="notice-toast variation-toast"><span class="audio-toast-message" role="status">{status()} · {range()}</span>
      <button class="smallbtn" onClick={revisitVariation}>{t(j().phase === 'ready' ? 'a.var.show' : 'a.var.details')}</button>
      <Show when={j().phase !== 'running'}><button class="ibtn" aria-label={t('d.stems.close')} onClick={dismissVariation}>×</button></Show>
    </div>
  }>
    <div class="overlay" onPointerDown={hideVariation}><div class="dialog stemsdlg" role="dialog" aria-labelledby="variation-title"
      ref={el => modal(el, { close: hideVariation })} onPointerDown={e => e.stopPropagation()}>
      <div class="stems-hd"><div class="stems-hd-txt"><span class="stems-title" id="variation-title">{t('a.var.title')}</span>
        <span class="stems-sub">{range()}</span></div><button class="stems-x" aria-label={t('d.stems.close')} onClick={hideVariation}>×</button></div>
      <Show when={j().phase === 'edit' || j().phase === 'error'} fallback={<p role="status">{status()}</p>}>
        <label>{t('a.var.direction')}<input class="txt" style={{ width:'100%' }} data-autofocus value={j().direction} maxlength={500}
          onInput={e => editDirection(e.currentTarget.value)} onKeyDown={e => { if (e.key === 'Enter' && !e.isComposing) void generateVariation(); }} /></label>
        <details class="variation-options"><summary>{t('a.var.settings')} · {selectedModel()?.name ?? '…'} · {prefs().variationDevice || 'Auto'}</summary>
          <div class="stems-box">
            <label>{t('a.var.model')} <select class="sel" disabled={!!variationSetup.downloading}
              onChange={e => setPref('variationModel', e.currentTarget.value)}>
              <For each={variationSetup.choices?.models}>{m => <option value={m.id} selected={prefs().variationModel === m.id}>{m.name}</option>}</For>
            </select></label>
            <label>{t('a.var.device')} <select class="sel" onChange={e => setPref('variationDevice', e.currentTarget.value)}>
              <option value="" selected={!prefs().variationDevice}>Auto</option>
              <For each={variationSetup.choices?.devices}>{d => <option value={d} selected={prefs().variationDevice === d}>{d}</option>}</For>
              <Show when={prefs().variationDevice && !variationSetup.choices?.devices.includes(prefs().variationDevice)}>
                <option selected disabled>{prefs().variationDevice} · {t('a.var.unavailable')}</option>
              </Show>
            </select></label>
          </div>
        </details>
        <Show when={variationSetup.choices && !variationSetup.choices.ready}><p role="status">{t('a.var.setup')}</p></Show>
        <Show when={variationSetup.choices?.ready && selectedModel() && !selectedModel()!.installed}>
          <button class="smallbtn" disabled={!!variationSetup.downloading} onClick={() => void downloadSelectedModel()}>
            {t(variationSetup.downloading ? 'a.var.downloading' : 'a.var.download')} · {selectedModel()?.name} · {fmtBytes(selectedModel()?.bytes ?? 0)}
          </button>
        </Show>
        <Show when={variationSetup.error}><p class="stems-box err" role="alert">{variationSetup.error}</p></Show>
        <Show when={j().error}><p class="stems-box err" role="alert">{j().error}</p></Show>
      </Show>
      <div class="stems-foot dlgfoot"><button class="smallbtn" onClick={hideVariation}>{t('d.stems.close')}</button>
        <Show when={j().phase === 'ready'}><button class="smallbtn primary" onClick={revisitVariation}>{t('a.var.show')}</button></Show>
        <Show when={j().phase === 'edit' || j().phase === 'error'}><button class="smallbtn primary" disabled={!renderAvailable()} onClick={() => void generateVariation()}>{t('a.var.generate')}</button></Show>
      </div>
    </div></div>
  </Show>}</Show>;
}
