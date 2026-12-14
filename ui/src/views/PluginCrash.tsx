import { DemoMessage } from '../ui/DownloadSynkopa';
// "Synkopa did not exit cleanly": offered once at start.
// - A project that closed Synkopa while it was opening is not reopened at start: it is offered
//   back here, without its plugins (each slot then offers Load anyway), with its plugins, or later.
// - The plugins that were loaded when the last session died (one of them may be why): keep a
//   plugin out of future scans, or let it be — the crash may have had nothing to do with it.
import { For, Show } from 'solid-js';
import { createSignal, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import type { PluginCrashSuspect } from '../api/types';
import { t } from '../lib/i18n';
import { projectOpen } from '../state/actions';
import { say } from '../state/ui';
import { setPluginIsolation } from '../state/pluginWindows';
import { DialogBoundary } from '../ui/PanelBoundary';
import { modal } from '../ui/modal';

export function PluginCrash() {
  const [suspects, setSuspects] = createSignal<PluginCrashSuspect[]>([]);
  const [opening, setOpening] = createSignal<string | null>(null);
  const [blocked, setBlocked] = createSignal<string[]>([]);
  const [err, setErr] = createSignal('');
  onMount(async () => {
    try {
      const [s, o] = await Promise.all([be().pluginCrashSuspects(), be().openingCrash()]);
      if (s.length) setSuspects(s);
      if (o) setOpening(o);
    } catch (e) {
      console.warn('crash suspects:', e);
    }
  });
  const title = () => t(opening() != null ? 'd.ocrash.title' : 'd.pcrash.title');
  /** Answered or dismissed: the engine does not offer the project again this session. */
  const done = () => {
    if (opening() != null) void be().openingCrashDismiss().catch(() => {});
    setSuspects([]);
    setOpening(null);
  };
  /** The project is answered; the crash suspects, if any, stay on screen to be answered too. */
  const open = (withoutPlugins: boolean) => {
    const path = opening();
    void be().openingCrashDismiss().catch(() => {});
    setOpening(null);
    if (path) void projectOpen(path, undefined, withoutPlugins);
  };
  const block = async (s: PluginCrashSuspect) => {
    try {
      await be().pluginBlock(s.format, s.path);
      setBlocked(b => [...b, s.cid]);
      say(t('d.pcrash.blocked', { name: s.name }));
    } catch (e) {
      setErr(String(e));
    }
  };
  const [isolated, setIsolated] = createSignal<string[]>([]);
  /** The safer answer than Block: the plugin keeps working, and a crash of its own no longer closes Synkopa. */
  const isolate = async (s: PluginCrashSuspect) => {
    try {
      await setPluginIsolation({ format: s.format, cid: s.cid, path: s.path }, true);
      setIsolated(b => [...b, s.cid]);
      say(t('d.pcrash.isolated', { name: s.name }));
    } catch (e) {
      setErr(String(e));
    }
  };
  const fileName = (p: string) => p.split(/[\\/]/).pop()?.replace(/\.(synkopa|wave)$/i, '') ?? p;
  return (
    <Show when={suspects().length > 0 || opening() != null}>
      <DialogBoundary name={title()} close={done}>
      <div class="overlay" onPointerDown={done}>
        <div class="dialog" aria-label={title()} ref={el => modal(el, { close: done })} onPointerDown={e => e.stopPropagation()}>
          <div class="hd">
            <span>{title()}</span>
            <button onClick={done} aria-label={t('d.pcrash.dismiss')}>×</button>
          </div>
          <Show when={opening()}>
            {p => <p class="note" title={p()}>{t('d.ocrash.intro', { name: fileName(p()) })}</p>}
          </Show>
          <Show when={suspects().length}>
            <Show when={suspects()[0].cause} fallback={<p class="note">{t('d.pcrash.intro')}</p>}>
              {c => (
                <p class="note" role="status">
                  {t(c().certain ? 'd.pcrash.culprit' : 'd.pcrash.likely', { name: suspects()[0].name, what: c().what })}
                  {c().thread ? ' ' + t('d.pcrash.thread', { thread: c().thread! }) : ''}
                  {' ' + t('d.pcrash.culpritAdvice')}
                </p>
              )}
            </Show>
            <ul class="misslist">
              <For each={suspects()}>
                {s => (
                  <li>
                    <div class="row misshd">
                      <span class="missname" title={s.name}>{s.name}</span>
                      <span class="tag9">{s.format.toUpperCase()}</span>
                      <Show when={s.cause}>{c => <span class="tag9 err">{t(c().certain ? 'd.pcrash.tagCrashed' : 'd.pcrash.tagLikely')}</span>}</Show>
                      <div style={{ flex: 1 }} />
                      <Show when={!blocked().includes(s.cid)} fallback={<span class="note">{t('d.pcrash.isBlocked')}</span>}>
                        <Show when={!isolated().includes(s.cid)} fallback={<span class="note">{t('d.pcrash.isIsolated')}</span>}>
                          <button class={['smallbtn', { primary: !!s.cause }]} onClick={() => void isolate(s)} title={t('d.pcrash.isolateTip')}>{t('d.pcrash.isolate')}</button>
                        </Show>
                        <button class="smallbtn" onClick={() => void block(s)} title={s.path}>{t('d.pcrash.block')}</button>
                      </Show>
                    </div>
                    <div class="misspath mono" title={s.path}><bdi>{s.path}</bdi></div>
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <Show when={err()}><p class="note warn" role="alert"><DemoMessage text={err()} /></p></Show>
          <div class="dlgfoot">
            <Show when={opening() != null} fallback={
              <button class="smallbtn primary" data-autofocus onClick={done}>{t('d.pcrash.dismiss')}</button>
            }>
              <button class="smallbtn" onClick={done}>{t('d.ocrash.later')}</button>
              <button class="smallbtn" onClick={() => open(false)}>{t('d.ocrash.normal')}</button>
              <button class="smallbtn primary" data-autofocus onClick={() => open(true)}>{t('d.ocrash.safe')}</button>
            </Show>
          </div>
        </div>
      </div>
      </DialogBoundary>
    </Show>
  );
}
