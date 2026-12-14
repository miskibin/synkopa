// The Harmonize dialog (issue #570): chord progression alternatives under the melody the roll
// is showing. The plan comes from the engine (`harmonize_plan`, the browser mock's port agrees
// with it chord for chord); each alternative is auditioned through `harmonize_preview` (the
// pattern loops with its chords on a temporary piano) and applied as an ordinary op batch — a
// piano channel plus the melody pattern's notes, one undo step, the melody untouched.
import { For, Show, createRoot } from 'solid-js';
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
const STYLE_KEY: Record<HarmonyStyle, 'b.pr.harm.styleBasic' | 'b.pr.harm.styleEmotional' | 'b.pr.harm.styleJazz'> = {
  basic: 'b.pr.harm.styleBasic',
  emotional: 'b.pr.harm.styleEmotional',
  jazz: 'b.pr.harm.styleJazz',
};

/** The piano channel each pattern's applied harmonization lives on, keyed by the project's file
 *  path so another open project with the same ids never inherits it, and persisted (the same
 *  store the key suggestion uses) so a saved project keeps replacing its Harmony channel after
 *  a restart. A pattern never opened before reads straight from the store. */
const HARMONY_STORE = 'wave.harmonyCh';
const harmonyCh = new Map<string, number>();
const harmonyKey = (path: string | null, patternId: number) => `${path}:${patternId}`;
function readHarmonyStore(): Record<string, number> {
  try {
    return JSON.parse(localStorage.getItem(HARMONY_STORE) ?? '{}') as Record<string, number>;
  } catch {
    return {};
  }
}
function storedHarmonyCh(path: string | null, patternId: number): number | null {
  if (!path) return null;
  return readHarmonyStore()[harmonyKey(path, patternId)] ?? null;
}
let previewSeq = 0;

// A project harmonized before its first save has no path to key on (those entries stay
// session-only). The save that gives it a path carries them over — but only into the store
// when the saved project actually still contains the channel, so a different project taking
// the path can never inherit a destination.
createRoot(() => effect(() => {
  const path = S.path;
  if (!path) return;
  for (const [key, chId] of [...harmonyCh.entries()]) {
    if (!key.startsWith('null:')) continue;
    const patternId = Number(key.slice(4));
    harmonyCh.delete(key);
    const owns = (S.project.channels ?? []).some(c => c.id === chId) && S.project.patterns.find(p => p.id === patternId)?.notes.some(n => n.ch === chId);
    if (owns) rememberHarmonyCh(path, patternId, chId);
  }
}));

function rememberHarmonyCh(path: string | null, patternId: number, chId: number) {
  harmonyCh.set(harmonyKey(path, patternId), chId);
  if (!path) return;
  try {
    const all = readHarmonyStore();
    all[harmonyKey(path, patternId)] = chId;
    localStorage.setItem(HARMONY_STORE, JSON.stringify(all));
  } catch { /* a full or unavailable store only costs the restart persistence */ }
}

const keyLabel = (root: number, minor: boolean) => `${NOTE_NAMES[root % 12]} ${t(minor ? 'b.pr.harm.minor' : 'b.pr.harm.major')}`;

export function HarmonizeDialog(props: { req: HarmonizeRequest; onClose: () => void }) {
  const [keyKind, setKeyKind] = createSignal<'project' | 'infer' | 'pick'>('project');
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

  /** A remembered channel counts only while it exists and still carries this pattern's
   *  chords — the strongest ownership signal, immune to another project's same ids. */
  const harmonyYours = (id: number) => {
    if (id == null || !(S.project.channels ?? []).some(c => c.id === id)) return false;
    const pt = S.project.patterns.find(p => p.id === props.req.pattern);
    return !!pt && pt.notes.some(n => n.ch === id);
  };
  /** The channel this pattern's chords go to: the one a previous apply created (this project's
   *  path scopes the memory, so another project's same-id channels are never mistaken for it),
   *  else a new one. */
  const targetCh = () => {
    const old = harmonyCh.get(harmonyKey(S.path, props.req.pattern)) ?? storedHarmonyCh(S.path, props.req.pattern);
    return old != null && harmonyYours(old) ? old : null;
  };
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
      const chan = { ...keysChannel(id), name: t('b.pr.harm.chordCh') };
      const notes = alt.notes.map(n => ({ ch: id, step: n.step, len: n.len, p: n.key, v: n.v }));
      commit([...addChannelOps([chan]), putNotes(pt, [...pt.notes, ...notes])], t('b.pr.harm.title'));
      rememberHarmonyCh(S.path, props.req.pattern, id);
      say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: chan.name }));
    }
    props.onClose();
  };

  const close = () => { stopPreview(); props.onClose(); };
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
      <div class="dialog harm-dlg" role="dialog" aria-modal="true" onKeyDown={e => { if (e.key !== 'Escape') e.stopPropagation(); }}
        ref={el => modal(el, { close })}>
        <div class="hd"><span>{t('b.pr.harm.title')}</span><button onClick={close}>×</button></div>
        <div class="form">
          <label>{t('b.pr.harm.key')}</label>
          <div class="row" style={{ gap: '6px', 'flex-wrap': 'wrap' }}>
            <select value={keyKind()} onChange={e => change<'project' | 'infer' | 'pick'>(setKeyKind)(e.currentTarget.value as 'project' | 'infer' | 'pick')}>
              <option value="project">{t('b.pr.harm.keyProject')}</option>
              <option value="infer">{t('b.pr.harm.keyInfer')}</option>
              <option value="pick">{t('b.pr.harm.keyPick')}</option>
            </select>
            <Show when={keyKind() === 'pick'}>
              <select value={String(pickRoot())} onChange={e => change(setPickRoot)(+e.currentTarget.value)}>
                <For each={NOTE_NAMES}>{(nm, i) => <option value={String(i())}>{nm}</option>}</For>
              </select>
              <select value={pickMinor() ? 'm' : 'M'} onChange={e => change(setPickMinor)(e.currentTarget.value === 'm')}>
                <option value="M">{t('b.pr.harm.major')}</option>
                <option value="m">{t('b.pr.harm.minor')}</option>
              </select>
            </Show>
          </div>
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
                <button class="smallbtn" onClick={close}>{t('a.pl.cancel')}</button>
                <button class="smallbtn primary" disabled={busy() || !p().alternatives[chosen()]} onClick={() => { const alt = p().alternatives[chosen()]; if (alt) apply(alt); }}>{t('b.pr.harm.apply')}</button>
              </div>
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
