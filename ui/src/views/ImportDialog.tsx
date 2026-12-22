// The window both imports share (MIDI, MusicXML): what the file holds, a row per part — its
// instrument, what will play it here and the shape of its notes — and what the import does to the
// project. Imports as one new pattern on the Playlist, or — opened from a channel — one part's
// notes into that channel. One undo step.
import { For, Show } from 'solid-js';
import type { Id } from '../api/types';
import { t } from '../lib/i18n';
import { notesText } from '../lib/pattern';
import { createSignal, watch } from '../lib/reactive';
import { enqueue, resync } from '../state/edit';
import { prefs, setPref } from '../state/prefs';
import { S } from '../state/store';
import { say } from '../state/ui';
import { DemoMessage } from '../ui/DownloadSynkopa';
import { InstIcon } from '../ui/instIcons';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';
import { radioKeys } from '../ui/radioKeys';

export interface ImportWin { path: string; beat?: number; track?: number; into?: { pattern: Id; ch: Id } | null }
export interface ImportPart {
  index: number; name: string; notes: number;
  /** What the file calls for and what plays it here. */
  about: string; tip?: string;
  /** Icon id and colour, as its channel gets them. */
  icon: string; color: string; drums?: boolean;
  /** Runs of notes as `[from, to, key]`, in 200ths of the file's length. */
  preview?: number[][];
}
export interface ImportFile {
  facts: string[]; warnings: string[]; parts: ImportPart[];
  /** The musical time the file can bring, when that would change anything. */
  time: { label: string; more?: string; project: string; file: string } | null;
  starter: readonly string[];
  /** How many channels these parts make. */
  channels: (picked: ReadonlySet<number>) => number;
}
export interface ImportChoices { parts: number[]; setTempo: boolean; routeFree: boolean; replaceStarter: boolean; replace: boolean }
export interface ImportResult { revision: number; notes?: number }

/** One file format: how it is read, imported and what happens once the project shows the result. */
export interface ImportSource<R extends ImportResult> {
  kind: 'midi' | 'xml'; panel: string; win: () => ImportWin | null; clear: () => void;
  read: (path: string) => Promise<ImportFile>;
  run: (w: ImportWin, c: ImportChoices) => Promise<R>;
  landed: (r: R, w: ImportWin) => void;
}

const COLS = 200;
/** The notes of a part as one path: a bar per run, on a pitch range never tighter than an octave. */
function shape(runs: readonly number[][]): { d: string; h: number } {
  const keys = runs.map(r => r[2]), lo = Math.min(...keys), hi = Math.max(...keys);
  const h = Math.max(12, hi - lo + 1), top = hi + (h - (hi - lo + 1)) / 2, th = Math.max(1, h / 14);
  return { d: runs.map(([a, b, k]) => `M${a} ${top - k}H${b}v${th}H${a}z`).join(''), h: h + th };
}
function Preview(props: { runs: readonly number[][] }) {
  const s = () => shape(props.runs);
  return <svg class="impnotes" viewBox={`0 -0.5 ${COLS} ${s().h}`} preserveAspectRatio="none" aria-hidden="true"><path d={s().d} /></svg>;
}

/** A setting as its label and the choices side by side. */
function Choice(props: { label: string; more?: string; tip?: string; off: string; on: string; value: boolean; busy: boolean; onChange: (v: boolean) => void; id: string }) {
  const Opt = (o: { v: boolean; text: string }) => (
    <button type="button" role="radio" aria-checked={props.value === o.v ? 'true' : 'false'} tabindex={props.value === o.v ? 0 : -1}
      class={{ on: props.value === o.v }} disabled={props.busy} data-choice={o.v ? 'on' : 'off'} onClick={() => props.onChange(o.v)}>{o.text}</button>
  );
  return (
    <div class="impset" title={props.tip} data-import-set={props.id}>
      <span class="implabel"><b>{props.label}</b><Show when={props.more}><small title={props.more}>{props.more}</small></Show></span>
      <div class="seg" role="radiogroup" aria-label={props.label} onKeyDown={radioKeys}><Opt v={false} text={props.off} /><Opt v={true} text={props.on} /></div>
    </div>
  );
}

export function ImportDialog<R extends ImportResult>(props: { of: ImportSource<R> }) {
  const src = props.of, k = src.kind;
  const [info, setInfo] = createSignal<ImportFile | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [picked, setPicked] = createSignal<ReadonlySet<number>>(new Set());
  const [tempo, setTempo] = createSignal(false);
  const [replace, setReplace] = createSignal(true);
  const [drop, setDrop] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  // the backend has the import (its reply arrived): submitting again would import the file
  // twice, so the Import button gives way to a state-refresh retry
  const [done, setDone] = createSignal(false);
  let req = 0, importBtn: HTMLButtonElement | undefined;
  /** What an import needs before it counts as done: the state the dialog waits for. */
  let pending: { r: R; w: ImportWin } | null = null;

  const into = () => src.win()?.into ?? null;
  const intoName = () => S.project.channels?.find(c => c.id === into()?.ch)?.name ?? '?';
  const fileName = () => src.win()?.path.split(/[\\/]/).pop() ?? '';
  const title = () => t(into() ? `d.${k}.titleInto` : `d.${k}.title`, { name: fileName() });
  const full = () => (info()?.parts ?? []).filter(p => p.notes > 0);
  const all = () => full().length > 0 && full().every(p => picked().has(p.index));
  // the import keeps running once it is on its way: dismissing mid-flight (Cancel, ×, Esc, the
  // overlay) is blocked while busy, so no channel add can plan against the pre-import state and
  // steal the insert the import is claiming
  const close = () => { if (!busy()) src.clear(); };

  watch(() => src.win()?.path, path => {
    setInfo(null); setErr(null); setPicked(new Set<number>());
    setDone(false); pending = null;
    const id = ++req;
    if (!path) return;
    src.read(path).then(f => {
      if (id !== req) return;
      setInfo(f);
      const some = f.parts.filter(p => p.notes > 0);
      // into a channel: the first melodic part (drum notes rarely belong in a pitched channel)
      setPicked(new Set(into() ? [(some.find(p => !p.drums) ?? some[0])?.index].filter((x): x is number => x != null) : some.map(p => p.index)));
      // a fresh project takes the file's musical time; one with an arrangement keeps its own
      setTempo(!!f.time && !S.project.clips.length);
      // the starter kit goes by itself only while nothing was made in the project yet
      setDrop(f.starter.length > 0 && !S.project.clips.length && !S.project.patterns.some(p => p.notes.length));
      queueMicrotask(() => importBtn?.focus());
    }).catch(e => { if (id === req) setErr(String(e)); });
  });

  const toggle = (i: number) => setPicked(s => {
    if (into()) return new Set([i]);
    const n = new Set(s); if (!n.delete(i)) n.add(i); return n;
  });

  const run = async () => {
    const w = src.win();
    if (!w || !info() || busy() || done() || !picked().size) return;
    setBusy(true); setErr(null);
    try {
      await enqueue(() => Promise.resolve());
      const r = await src.run(w, { parts: [...picked()].sort((a, b) => a - b), setTempo: tempo(), routeFree: prefs().importRoute, replaceStarter: drop(), replace: replace() });
      setDone(true);
      pending = { r, w };
      await finish(r, w);
    } catch (e) { setErr(String(e)); }
    finally { setBusy(false); }
  };

  /**
   * The import's fresh state must be on screen before the dialog goes: dismissing on stale
   * state is what would let a channel add plan against the pre-import project (and steal the
   * insert the import claimed). The state event may already be here; a read that fails retries
   * below. When the reads keep failing, the dialog stays open with a pending-state line and the
   * Retry button — leaving is an informed choice, importing again is not possible.
   */
  const finish = async (r: R, w: ImportWin) => {
    let fresh = S.revision >= r.revision;
    for (let n = 0; !fresh && n < 5; n++) {
      await resync();
      fresh = S.revision >= r.revision;
      if (!fresh && n < 4) await new Promise(res => setTimeout(res, 250));
    }
    if (!fresh) { setErr(t(`d.${k}.stale`)); return; }
    setErr(null);
    src.clear();
    if (w.into) say(t(`d.${k}.saidInto`, { n: r.notes ?? 0 }));
    else src.landed(r, w);
  };
  /** The pending-state line's button: another read of the landed import, never a re-import. */
  const retry = async () => {
    if (!pending || busy()) return;
    setBusy(true);
    try { await finish(pending.r, pending.w); }
    catch (e) { setErr(String(e)); }
    finally { setBusy(false); }
  };

  return (
    <Show when={src.win()}>
      <DialogBoundary name={src.panel} close={close}>
      <div class="overlay" onPointerDown={close}>
        <div class="dialog impdlg" aria-label={title()} ref={el => modal(el, { close })} onPointerDown={e => e.stopPropagation()}
          onKeyDown={e => { if (e.key === 'Enter' && !e.repeat && (e.target as HTMLElement).tagName !== 'BUTTON') { e.preventDefault(); void run(); } }}
          data-midi-dialog={k === 'midi' ? '' : undefined} data-musicxml-dialog={k === 'xml' ? '' : undefined}>
          <div class="hd">
            <div class="imptitle">
              <span class="ell" title={src.win()?.path}>{title()}</span>
              <Show when={info()}>{f => <small>{f().facts.join(' · ')}</small>}</Show>
            </div>
            <button disabled={busy()} onClick={close} aria-label={t(`d.${k}.cancel`)}>×</button>
          </div>
          <Show when={!info() && !err()}><div class="impwait"><span class="spin" />{t(`d.${k}.reading`)}</div></Show>
          <Show when={info()}>
            {f => (
              <>
                <For each={f().warnings}>{w => <div class="note warn">{w}</div>}</For>
                <div class="implist">
                  <Show when={!into() && full().length > 1}>
                    <label class="impall">
                      <input type="checkbox" class={{ some: !all() && picked().size > 0 }} checked={all()} aria-checked={all() ? 'true' : picked().size ? 'mixed' : 'false'} disabled={busy()}
                        onChange={() => setPicked(new Set(all() ? [] : full().map(p => p.index)))} />
                      {t('d.imp.picked', { n: picked().size, all: full().length })}
                    </label>
                  </Show>
                  <ul role={into() ? 'radiogroup' : 'group'} aria-label={title()}>
                    <For each={f().parts}>
                      {p => (
                        <li>
                          <label class={['imppart', { on: picked().has(p.index), empty: !p.notes }]} style={{ '--part': p.color }} title={p.tip}>
                            <input type={into() ? 'radio' : 'checkbox'} name={k + 'part'} checked={picked().has(p.index)} disabled={!p.notes || busy()} onChange={() => toggle(p.index)} />
                            <span class="impicon"><InstIcon id={p.icon} size={16} /></span>
                            <span class="impname"><b class="ell">{p.name}</b><small class="ell">{p.about}</small></span>
                            <span class="impview"><Show when={p.preview?.length}><Preview runs={p.preview!} /></Show></span>
                            <span class="impcount">{notesText(p.notes)}</span>
                          </label>
                        </li>
                      )}
                    </For>
                  </ul>
                </div>
                <div class="impsets">
                  <Show when={into()} fallback={<>
                    <Show when={f().time}>
                      {m => <Choice id="time" label={m().label} more={m().more} busy={busy()} value={tempo()} onChange={setTempo}
                        off={t('d.imp.fromProject', { v: m().project })} on={t('d.imp.fromFile', { v: m().file })} />}
                    </Show>
                    <Choice id="mixer" label={t('d.imp.mixer')} tip={t('d.imp.routeTip')} busy={busy()} value={prefs().importRoute} onChange={v => setPref('importRoute', v)}
                      off={t('d.imp.mixNone')} on={t('d.imp.mixOwn')} />
                    <Show when={f().starter.length}>
                      <Choice id="starter" label={t('d.imp.starter')} more={f().starter.join(', ')} tip={t('d.imp.starterTip')} busy={busy()} value={drop()} onChange={setDrop}
                        off={t('d.imp.keep')} on={t('d.imp.remove')} />
                    </Show>
                  </>}>
                    <Choice id="notes" label={t('d.imp.notesIn', { name: intoName() })} busy={busy()} value={replace()} onChange={setReplace} off={t('d.imp.add')} on={t('d.imp.replace')} />
                  </Show>
                </div>
              </>
            )}
          </Show>
          <Show when={err()}><div class="note err impnote"><DemoMessage text={err()} /></div></Show>
          <div class="dlgfoot">
            <Show when={!into() && picked().size ? info() : null}>{f => <span class="impmakes">{t('d.imp.makes', { n: f().channels(picked()) })}</span>}</Show>
            <button class="smallbtn" disabled={busy()} onClick={close}>{t(`d.${k}.cancel`)}</button>
            {/* once the import has gone through, Import gives way to the state-refresh retry:
                another submit would import the file twice */}
            <Show when={!done()} fallback={
              <button ref={importBtn} class="smallbtn primary" onClick={() => void retry()}>{t(`d.${k}.retry`)}</button>
            }>
              <button ref={importBtn} class="smallbtn primary" disabled={!info() || !picked().size || busy()} onClick={() => void run()}>
                {busy() ? t(`d.${k}.importing`) : t(`d.${k}.import`)}
              </button>
            </Show>
          </div>
        </div>
      </div>
      </DialogBoundary>
    </Show>
  );
}
