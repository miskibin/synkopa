import { Show } from 'solid-js';
import { t } from '../lib/i18n';
import { fmtPos } from '../lib/format';
import { compiledSig } from '../lib/signatures';
import { S } from '../state/store';
import { variation, editDirection, hideVariation, dismissVariation, generateVariation, revisitVariation } from '../state/variation';
import { modal } from '../ui/modal';

export function VariationDialog() {
  const range = () => {
    const j = variation(); if (!j) return '';
    const sig = compiledSig(S.project.sigPoints);
    return j.name + ' · ' + fmtPos(j.from, sig) + ' – ' + fmtPos(j.to, sig);
  };
  const status = () => t(variation()?.phase === 'ready' ? 'a.var.ready' : variation()?.phase === 'error' ? 'a.var.failed' : 'a.var.running');
  return <Show when={variation()}>{j => <Show when={j().open} fallback={
    <div class="notice-toast"><span class="audio-toast-message" role="status">{status()} · {range()}</span>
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
        <Show when={j().error}><p class="stems-box err" role="alert">{j().error}</p></Show>
      </Show>
      <div class="stems-foot dlgfoot"><button class="smallbtn" onClick={hideVariation}>{t('d.stems.close')}</button>
        <Show when={j().phase === 'ready'}><button class="smallbtn primary" onClick={revisitVariation}>{t('a.var.show')}</button></Show>
        <Show when={j().phase === 'edit' || j().phase === 'error'}><button class="smallbtn primary" onClick={() => void generateVariation()}>{t('a.var.generate')}</button></Show>
      </div>
    </div></div>
  </Show>}</Show>;
}
