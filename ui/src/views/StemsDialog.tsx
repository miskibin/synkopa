import { DemoMessage } from '../ui/DownloadSynkopa';
// "Extract stems…" (Playlist audio clip menu): pick the stems, see what will happen and how long it
// takes, download the model on first use, then follow the background job here or as a chip in the
// corner while working on. The job itself lives in state/stems.ts.
import { createMemo, For, Show } from 'solid-js';
import { INST_ICONS } from '../ui/instIcons';
import { FXMETA, Icon } from '../ui/icons';
import { Glyph } from '../ui/Glyph';
import { CHECK_GLYPH } from '../ui/menuIcons';
import type { StemId } from '../api/types';
import { lang, t } from '../lib/i18n';
import { fmtBytes } from '../lib/format';
import { S } from '../state/store';
import { cancelStems, chooseModel, closeStems, currentModel, selectedOutputs, fmtEta, fmtSpan, openStems, runStems, STEM_COLORS, STEM_IDS, STEMS, stemsEta, toggleStem } from '../state/stems';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

const stemIcon: Record<StemId, string> = {
  drums: INST_ICONS.drums.d, bass: INST_ICONS.bass.d, other: INST_ICONS.other.d, vocals: INST_ICONS.vocal.d, reverb: FXMETA.reverb.icon,
};
const modelBadge = (id: string) => {
  switch (id) {
    case 'htdemucs': return t('d.stems.fast');
    case 'fission-small': return t('d.stems.balanced');
    case 'fission-large': return t('d.stems.detailed');
    case 'dereverb': return t('d.stems.vocalOnly');
  }
};

const pct = (f: number) => Math.round(Math.max(0, Math.min(1, f)) * 100) + ' %';
const STAGE_KEY = { runtime: 'd.stems.runtimeStage', download: 'd.stems.stage.download', prepare: 'd.stems.stage.prepare', load: 'd.stems.stage.load', separate: 'd.stems.stage.separate', place: 'd.stems.stage.place' } as const;

export function StemsDialog() {
  const clip = createMemo(() => (STEMS.win != null ? S.project.clips.find(c => c.id === STEMS.win) : undefined));
  const src = () => S.project.sources.find(s => s.id === clip()?.ref);
  /** Seconds of the source the clip plays (what is separated, plus a little context). */
  const audioS = () => {
    const c = clip(), s = src(); if (!c || !s) return 0;
    const spb = 60 / S.project.bpm, st = c.stretch ?? 1;
    return Math.max(0, Math.min(s.dur, (c.offset + c.len) * spb / st) - c.offset * spb / st);
  };
  const job = () => STEMS.job;
  const mine = () => job()?.clipId === STEMS.win;
  const n = () => selectedOutputs().length;
  const blocked = (): string | null => {
    const c = clip(); if (!c) return null;
    if (job() && !mine()) return t('d.stems.busyOther');
    if (c.ref in S.missing) return t('d.stems.missing');
    if (audioS() > 1800) return t('d.stems.tooLong');
    if (!n()) return t('d.stems.none');
    return null;
  };
  const splitModels = () => STEMS.models.filter(m => m.id !== 'dereverb');
  const fission = () => currentModel()?.id !== 'htdemucs';
  const nameOf = (s: StemId) => STEMS.dereverb && s === 'vocals' ? 'dry' : s;
  const modelSize = (bytes: number) => (lang() === 'en' || lang() === 'zh') ? fmtBytes(bytes) : fmtBytes(bytes).replace('.', ',');
  const size = () => modelSize(currentModel()?.bytes ?? 0);
  const needModel = () => currentModel() != null && !currentModel()?.installed;
  const label = () => (needModel() ? t('d.stems.downloadExtract', { size: size() }) : n() === 1 ? t('d.stems.extract1') : t('d.stems.extract', { n: n() }));
  const stretched = () => { const c = clip(); return !!c && ((c.stretch ?? 1) !== 1 || !!c.pitch || !!c.gain || !!c.fadeIn || !!c.fadeOut); };
  const go = () => { const c = clip(); if (c && !blocked() && !job()) void runStems(c.id); };
  const stageText = () => { const j = job(); return j ? t(STAGE_KEY[j.stage], { pct: pct(j.frac) }) : ''; };
  // the download and the separation fill one bar each; the other stages are short, shown as an indeterminate sliver
  const barFrac = () => { const j = job(); return !j ? 0 : j.stage === 'download' || j.stage === 'separate' ? j.frac : j.stage === 'place' ? 1 : 0.02; };
  const failed = () => !!STEMS.error && STEMS.errorClip === clip()?.id && !mine();

  return (
    <>
      <Show when={clip()}>
        {c => (
          <DialogBoundary name={t('d.stems.title')} close={closeStems}>
          <div class="overlay" onPointerDown={closeStems}>
            <div class="dialog stemsdlg" aria-label={t(STEMS.dereverb ? 'd.stems.dereverb' : 'd.stems.title')} aria-describedby="stems-title" ref={el => modal(el, { close: closeStems })} onPointerDown={e => e.stopPropagation()} data-stems-dialog
              onKeyDown={e => {
                if (e.key === 'Enter' && !mine() && e.target === e.currentTarget) { e.preventDefault(); go(); }
              }}>
              <div class="stem-head">
                <div class="stem-modes" role="group" aria-label={t('d.stems.title')}>
                  <button data-mode="split" aria-pressed={!STEMS.dereverb ? 'true' : 'false'} disabled={!!job()} onClick={() => chooseModel(STEMS.splitModel)}>{t('d.stems.title')}</button>
                  <Show when={STEMS.models.some(m => m.id === 'dereverb')}>
                    <button data-mode="dereverb" aria-pressed={STEMS.dereverb ? 'true' : 'false'} disabled={!!job()} onClick={() => chooseModel('dereverb')}>{t('d.stems.dereverb')}</button>
                  </Show>
                </div>
                <button class="stems-x" onClick={closeStems} title={t('d.stems.close')} aria-label={t('d.stems.close')}>×</button>
              </div>
              <div class="stem-source" id="stems-title">
                <Icon d={INST_ICONS.synth.d} size={16} sw={2.2} />
                <span class="ell" title={src()?.name}>{src()?.name}</span>
                <span class="mono">{fmtSpan(audioS())}</span>
              </div>
              <Show when={STEMS.dereverb}><div class="stem-advice">{t('d.stems.isolated')}</div></Show>
              <div class="stems-picks" role="group" aria-label={t('d.stems.title')}>
                <For each={currentModel()?.stems ?? STEM_IDS}>
                  {(s: StemId) => {
                    const on = () => (mine() ? !!job()?.stems.includes(s) : selectedOutputs().includes(s));
                    return (
                      <button type="button" class={['stem-pick', { on: on() }]} style={{ '--stem': STEM_COLORS[s] }}
                        aria-pressed={on() ? 'true' : 'false'} disabled={!!job()} title={t(`d.stems.${nameOf(s)}.hint` as 'd.stems.drums.hint')} onClick={() => toggleStem(s)} data-stem={s}>
                        <span class="stem-symbol" aria-hidden="true"><Icon d={stemIcon[s]} size={20} sw={2.2} /></span>
                        <span class="stem-name">{t(`d.stems.${nameOf(s)}` as 'd.stems.drums')}</span>
                        <span class="stem-hint">{t(`d.stems.${nameOf(s)}.hint` as 'd.stems.drums.hint')}</span>
                        <span class="stem-tick" aria-hidden="true"><Show when={on()}><Glyph g={CHECK_GLYPH} size={11} /></Show></span>
                      </button>
                    );
                  }}
                </For>
              </div>
              <Show when={mine()} fallback={
                <>
                  <Show when={currentModel()}>
                    {m => (
                      <div class="stem-engine">
                        <div class="stem-model" title={m().licenseNote + ' · ' + m().licenseUrl}>
                          <span class="stem-model-label">
                            {t('d.stems.model')}
                            <Show when={modelBadge(m().id)}>{badge => <span class="choice-badge" id="stem-badge">{badge()}</span>}</Show>
                          </span>
                          <Show when={!STEMS.dereverb && splitModels().length > 1} fallback={<strong>{m().name}</strong>}>
                            <select class="sel" aria-label={t('d.stems.model')} aria-describedby="stem-badge" value={STEMS.splitModel} disabled={!!job()} onChange={e => chooseModel(e.currentTarget.value)}>
                              <For each={splitModels()}>{model => (
                                <option value={model.id} data-badge={modelBadge(model.id)} selected={model.id === STEMS.splitModel}>
                                  {model.id === 'htdemucs' ? 'HTDemucs' : model.name} · {model.installed ? t('d.stems.ready') : modelSize(model.bytes)}
                                </option>
                              )}</For>
                            </select>
                          </Show>
                        </div>
                        <Show when={fission()}>
                          <span>{t('d.stems.gpu', { gb: m().id === 'fission-small' ? 4 : 7 })}</span>
                          <Show when={m().runtimeNeeded}><span>{t('d.stems.runtime')}</span></Show>
                        </Show>
                      </div>
                    )}
                  </Show>
                  <details class="stem-notes">
                    <summary>{t('d.stems.what')}</summary>
                    <div>{t('d.stems.undo')}</div>
                    <Show when={stretched()}><div>{t('d.stems.stretchNote')}</div></Show>
                    <Show when={!S.path}><div>{t('d.stems.unsavedNote')}</div></Show>
                    <div>{t('d.stems.license')} · {currentModel()?.licenseNote}</div>
                  </details>
                  <Show when={c().tune?.notes?.length}><div class="stem-advice">{t('d.stems.tuneNote')}</div></Show>
                </>
              }>
                <div class="stems-progress" data-stems-progress>
                  <span>{stageText()}</span>
                  <div class="stems-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(barFrac() * 100)}>
                    <div style={{ width: barFrac() * 100 + '%' }} />
                  </div>
                </div>
              </Show>
              <Show when={failed()}>
                <div class="stems-box err" role="alert" data-stems-error><DemoMessage text={STEMS.error} /></div>
              </Show>
              <div class="stems-foot dlgfoot">
                <Show when={mine()} fallback={
                  <>
                    <Show when={blocked()} fallback={<Show when={currentModel()?.id === 'htdemucs'}><span class="stem-eta">CPU · ~{fmtEta(stemsEta(audioS()))}</span></Show>}>
                      <span class="stem-eta">{blocked()}</span>
                    </Show>
                    <button class="smallbtn" onClick={closeStems}>{t('d.stems.close')}</button>
                    <button class="smallbtn primary" data-autofocus disabled={!!blocked() || currentModel() == null} title={blocked() ?? ''} onClick={go} data-stems-go>
                      {failed() ? t('d.stems.retry') : label()}
                    </button>
                  </>
                }>
                  <button class="smallbtn" title={t('d.stems.backgroundTip')} onClick={closeStems}>{t('d.stems.background')}</button>
                  <button class="smallbtn" onClick={cancelStems} disabled={job()?.stage === 'place'} data-stems-cancel>{t('d.stems.cancel')}</button>
                </Show>
              </div>
            </div>
          </div>
          </DialogBoundary>
        )}
      </Show>
      {/* a job whose dialog is hidden: its progress in the corner, a click brings the dialog back */}
      <Show when={job() && STEMS.win == null ? job() : null}>
        {j => (
          <div class="stems-chip" role="status" title={t('d.stems.chipTip')} data-stems-chip onClick={() => openStems(j().clipId)}
            style={{ position: 'fixed', right: '14px', bottom: '14px', 'z-index': 900, display: 'flex', 'align-items': 'center', gap: '10px', padding: '8px 10px', background: 'var(--bg2)', border: '1px solid var(--line2)', 'border-radius': '8px', 'box-shadow': '0 6px 20px rgba(0,0,0,.35)', cursor: 'pointer', 'max-width': 'min(360px, calc(100vw - 28px))' }}>
            <div style={{ display: 'flex', 'flex-direction': 'column', gap: '5px', 'min-width': 0, flex: 1 }}>
              <span class="ell" style={{ 'font-weight': 600 }}>{t('d.stems.chip', { name: j().name })}</span>
              <span class="ell" style={{ 'font-size': '11px', color: 'var(--fg3)' }}>{stageText()}</span>
              <div style={{ height: '4px', width: '200px', 'max-width': '100%', background: 'var(--bg1)', 'border-radius': '2px', overflow: 'hidden' }}>
                <div style={{ height: '100%', width: barFrac() * 100 + '%', background: 'var(--blue)', transition: 'width 0.3s' }} />
              </div>
            </div>
            <button class="smallbtn" style={{ height: '24px', padding: '0 8px' }} disabled={j().stage === 'place'} onClick={e => { e.stopPropagation(); cancelStems(); }}>{t('d.stems.cancel')}</button>
          </div>
        )}
      </Show>
    </>
  );
}
