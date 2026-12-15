// The Harmonize dialog (issue #570): chord progression alternatives under the melody the roll
// is showing. The plan comes from the engine (`harmonize_plan`, the browser mock's port agrees
// with it chord for chord); each alternative is auditioned through `harmonize_preview` (the
// pattern loops with its chords on a temporary piano) and applied as an ordinary op batch — a
// piano channel plus the melody pattern's notes, one undo step, the melody untouched.
import { For, Show } from 'solid-js';
import { createSignal, effect, onCleanup } from '../lib/reactive';

import type { HarmonyAlternative, HarmonyKeyChoice, HarmonyPlan, HarmonyStyle } from '../api/types';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { NOTE_NAMES } from '../lib/pitch';
import { commit, settled } from '../state/edit';
import { addChannelOps, keysChannel, putNotes } from '../state/pattern';
import { allocId, S } from '../state/store';
import { say } from '../state/ui';
import { modal } from '../ui/modal';

export type HarmonizeRequest = { pattern: number; channel: number; sel: number[] | null };

const STYLES: HarmonyStyle[] = ['basic', 'emotional', 'jazz'];
const KEY_KINDS = ['project', 'infer', 'pick'] as const;
type KeyKind = (typeof KEY_KINDS)[number];
const KEY_KIND_KEY: Record<KeyKind, 'b.pr.harm.keyProject' | 'b.pr.harm.keyInfer' | 'b.pr.harm.keyPick'> = {
  project: 'b.pr.harm.keyProject',
  infer: 'b.pr.harm.keyInfer',
  pick: 'b.pr.harm.keyPick',
};
const STYLE_KEY: Record<HarmonyStyle, 'b.pr.harm.styleBasic' | 'b.pr.harm.styleEmotional' | 'b.pr.harm.styleJazz'> = {
  basic: 'b.pr.harm.styleBasic',
  emotional: 'b.pr.harm.styleEmotional',
  jazz: 'b.pr.harm.styleJazz',
};

/** The piano channel a pattern's harmonization lives on is the channel the apply created and
 *  marked with `harmonyOf` — a fact of the project, so it survives saves, Save As, other
 *  machines and other projects with the same ids, with nothing to remember here. */
let previewSeq = 0;



const keyLabel = (root: number, minor: boolean) => `${NOTE_NAMES[root % 12]} ${t(minor ? 'b.pr.harm.minor' : 'b.pr.harm.major')}`;

export function HarmonizeDialog(props: { req: HarmonizeRequest; onClose: () => void }) {
  const [keyKind, setKeyKind] = createSignal<KeyKind>('project');
  const [pickRoot, setPickRoot] = createSignal(S.project.key ?? 0);
  const [pickMinor, setPickMinor] = createSignal(false);
  const [style, setStyle] = createSignal<HarmonyStyle>('basic');
  const [density, setDensity] = createSignal(1);
  const [chosen, setChosen] = createSignal(0);
  const [playing, setPlaying] = createSignal<number | null>(null);
  /** The audition token allowed to publish or speak: a stop clears it, so a delayed stale
   *  response does nothing (it cannot stop a newer preview or surface its own cancellation). */
  let live = 0;

  const keyChoice = (): HarmonyKeyChoice => {
    const kind = keyKind();
    return kind === 'pick' ? { kind, root: pickRoot(), minor: pickMinor() } : { kind };
  };
  const [plan, setPlan] = createSignal<HarmonyPlan | null>(null);
  const [err, setErr] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  // one plan per option set; the read queues behind preceding edits (the roll snapshots its
  // selection from optimistic notes) and stays idempotent, so a plain re-run is enough
  effect(() => {
    const args = { pattern: props.req.pattern, channel: props.req.channel, select: props.req.sel, keyChoice: keyChoice(), style: style(), density: density() };
    void fetchPlan(args);
  });
  let run = 0;
  const fetchPlan = async (args: { pattern: number; channel: number; select: number[] | null; keyChoice: HarmonyKeyChoice; style: HarmonyStyle; density: number }) => {
    const mine = ++run;
    setBusy(true);
    setErr('');
    try {
      await settled();
      const got = await be().harmonizePlan({
        pattern: args.pattern, channel: args.channel,
        select: args.select ? { kind: 'indices', indices: args.select } : null,
        keyChoice: args.keyChoice, style: args.style, density: args.density,
      });
      if (mine !== run) return;
      setChosen(0);
      setPlan(got);
    } catch (e) {
      if (mine !== run) return;
      setPlan(null);
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      if (mine === run) setBusy(false);
    }
  };

  /** Cancels a pending audition render and stops a looping one — always both, even when
   *  nothing plays yet: the tokenized stop covers a render still under way, the plain one
   *  clears a running loop. Ownership is dropped either way. */
  const stopPreview = () => {
    if (live > 0) void be().previewStop(live);
    void be().previewStop();
    live = 0;
    setPlaying(null);
  };
  onCleanup(stopPreview);
  const preview = async (alt: HarmonyAlternative, i: number) => {
    if (busy()) return;
    if (playing() === i) { stopPreview(); return; }
    stopPreview();
    const token = ++previewSeq;
    live = token;
    try {
      await be().harmonizePreview({ pattern: props.req.pattern, notes: alt.notes, exclude: targetCh(), token });
      if (live === token) setPlaying(i);
    } catch (e) {
      if (live === token) say(String(e instanceof Error ? e.message : e));
    }
  };

  /** The channel this pattern's chords go to: the one a previous apply created and marked
   *  `harmonyOf` with this pattern (a fact of the project), else a new one. */
  const targetCh = () => (S.project.channels ?? []).find(c => c.harmonyOf === props.req.pattern)?.id ?? null;
  const destText = () => {
    const old = targetCh();
    if (old == null) return t('b.pr.harm.dest');
    const name = (S.project.channels ?? []).find(c => c.id === old)?.name ?? '';
    return t('b.pr.harm.destReplace', { name });
  };

  const apply = (alt: HarmonyAlternative) => {
    if (busy()) return;
    const pt = S.project.patterns.find(p => p.id === props.req.pattern);
    if (!pt) return;
    stopPreview();
    const old = targetCh();
    if (old != null) {
      // a re-harmonize: the pattern keeps one set of chords on that channel, replaced in place
      const kept = pt.notes.filter(n => n.ch !== old);
      const notes = alt.notes.map(n => ({ ch: old, step: n.step, len: n.len, p: n.key, v: n.v }));
      commit([putNotes(pt, [...kept, ...notes])], t('b.pr.harm.title'));
      say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: (S.project.channels ?? []).find(c => c.id === old)?.name ?? '' }));
    } else {
      const id = allocId();
      const chan = { ...keysChannel(id), name: t('b.pr.harm.chordCh'), harmonyOf: props.req.pattern };
      const notes = alt.notes.map(n => ({ ch: id, step: n.step, len: n.len, p: n.key, v: n.v }));
      commit([...addChannelOps([chan]), putNotes(pt, [...pt.notes, ...notes])], t('b.pr.harm.title'));
      say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: chan.name }));
    }
    props.onClose();
  };

  const close = () => {
    stopPreview();
    props.onClose();
    // the roll window takes the keyboard back: the next Alt+H must reach its shortcuts. The
    // dialog leaves the DOM when this batch flushes, and the removal resets the focus to
    // body — so the refocus lands after it.
    setTimeout(() => {
      // several roll windows exist (docked and detached); the open one takes the keyboard back
      (document.querySelector('.rollwin') as HTMLElement | null)?.focus({ preventScroll: true });
    }, 0);
  };
  const change = <T,>(set: (v: T) => void) => (v: T) => { stopPreview(); set(v); };

  const usedKey = () => {
    const p = plan();
    if (!p) return '';
    return keyLabel(p.root, p.minor) + (p.inferred ? ` · ${t('b.pr.harm.inferred')}` : '');
  };
  const planError = () => {
    const msg = err();
    if (!msg) return '';
    return msg.includes('melody notes') || msg.includes('unclear') ? `${msg} ${t('b.pr.harm.noNotes')}` : msg;
  };

  return (
    <div class="overlay" onClick={e => { if (e.target === e.currentTarget) close(); }}>
      <div class="dialog harm-dlg" role="dialog" aria-modal="true" onKeyDown={e => {
          // the dialog owns every key aimed at it: Escape closes it here (anything further
          // up closes the whole roll window, FL's Esc-closes-the-window), the rest never
          // reaches the roll's edit shortcuts; Tab keeps its natural order inside
          e.stopPropagation();
          if (e.key === 'Escape') { e.preventDefault(); close(); }
        }}
        ref={el => modal(el, { close }, document.activeElement as HTMLElement)}>
        <div class="hd"><span>{t('b.pr.harm.title')}</span><button onClick={close}>×</button></div>
        <div class="form">
          <label>{t('b.pr.harm.key')}</label>
          <div class="seg" role="radiogroup" aria-label={t('b.pr.harm.key')}>
            {(['project', 'infer', 'pick'] as const).map(kind => (
              <button role="radio" aria-checked={keyKind() === kind ? 'true' : 'false'} class={{ on: keyKind() === kind }} onClick={() => change(setKeyKind)(kind)}>{t(KEY_KIND_KEY[kind])}</button>
            ))}
          </div>
          <Show when={keyKind() === 'pick'}>
            <div class="row" style={{ gap: '6px', 'flex-wrap': 'wrap' }}>
              <select class="sel" aria-label={t('b.pr.harm.key')} value={String(pickRoot())} onChange={e => change(setPickRoot)(+e.currentTarget.value)}>
                <For each={NOTE_NAMES}>{(nm, i) => <option value={String(i())}>{nm}</option>}</For>
              </select>
              <select class="sel" aria-label={t('b.pr.harm.major')} value={pickMinor() ? 'm' : 'M'} onChange={e => change(setPickMinor)(e.currentTarget.value === 'm')}>
                <option value="M">{t('b.pr.harm.major')}</option>
                <option value="m">{t('b.pr.harm.minor')}</option>
              </select>
            </div>
          </Show>
          <label>{t('b.pr.harm.style')}</label>
          <div class="seg" role="radiogroup">
            {STYLES.map(s => (
              <button role="radio" aria-checked={style() === s ? 'true' : 'false'} class={{ on: style() === s }} onClick={() => change(setStyle)(s)}>{t(STYLE_KEY[s])}</button>
            ))}
          </div>
          <label>{t('b.pr.harm.density')}</label>
          <div class="seg" role="radiogroup">
            <button role="radio" aria-checked={density() === 1 ? 'true' : 'false'} class={{ on: density() === 1 }} onClick={() => change(setDensity)(1)}>{t('b.pr.harm.perBar')}</button>
            <button role="radio" aria-checked={density() === 2 ? 'true' : 'false'} class={{ on: density() === 2 }} onClick={() => change(setDensity)(2)}>{t('b.pr.harm.perHalf')}</button>
          </div>
        </div>
        <Show when={busy()}><div class="harm-note">{t('b.pr.harm.busy')}</div></Show>
        <Show when={planError()}><div class="harm-note" role="alert">{planError()}</div></Show>
        <Show when={plan()}>
          {p => (
            <>
              <div class="harm-note">{usedKey()}</div>
              <div class="harm-alts" role="listbox" aria-label={t('b.pr.harm.alts')}>
                <For each={p().alternatives}>{(alt, i) => (
                  <div class={['harm-alt', { on: chosen() === i() && !busy(), stale: busy() }]} role="option" aria-selected={chosen() === i() ? 'true' : 'false'} aria-disabled={busy() ? 'true' : 'false'}
                    tabindex={busy() ? -1 : (0 as unknown as number)}
                    onClick={() => { if (!busy()) setChosen(i()); }} onKeyDown={e => { if (e.key === 'Enter' && !busy()) { e.preventDefault(); setChosen(i()); } }}>
                    <button class="smallbtn" disabled={busy()} title={playing() === i() ? t('b.pe.previewStop') : t('b.pr.harm.previewTip')}
                      onClick={e => { e.stopPropagation(); void preview(alt, i()); }}>
                      <Show when={playing() === i()} fallback="▶">■</Show>
                    </button>
                    <div class="harm-alt-main">
                      <b>{alt.roman}</b>
                      <span>{alt.chords.map(c => c.name).join('  ·  ')}</span>
                    </div>
                  </div>
                )}</For>
              </div>
              <div class="harm-note">{destText()}</div>
              <div style={{ display: 'flex', 'justify-content': 'flex-end', gap: '8px' }}>
                <button class="smallbtn primary" disabled={busy() || !p().alternatives[chosen()]} onClick={() => { const alt = p().alternatives[chosen()]; if (alt) apply(alt); }}>{t('b.pr.harm.apply')}</button>
              </div>
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
