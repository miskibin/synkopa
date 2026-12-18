// The Harmonize dialog (issue #570): chord progression alternatives under the melody the roll
// is showing. The plan comes from the engine (`harmonize_plan`, the browser mock's port agrees
// with it chord for chord); each alternative is auditioned through `harmonize_preview` (the
// pattern loops with its chords on a temporary piano) and applied as an ordinary op batch — a
// piano channel plus the melody pattern's notes, one undo step, the melody untouched.
//
// Auto chords (a `song` request) runs the same dialog on what the Playlist plays between two beats
// (`harmonize_song`, audio loops included): Apply writes a Chords channel, a chord pattern and its
// Playlist clip at the range start, one undo step; a re-run over the same range replaces those chords.
import { For, Show } from 'solid-js';
import { createSignal, effect, onCleanup } from '../lib/reactive';

import type { Clip, HarmonyAlternative, HarmonyKeyChoice, HarmonyLock, HarmonyPlan, HarmonySlotAlternative, HarmonyStyle, Op, Pattern, Project } from '../api/types';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { NOTE_NAMES } from '../lib/pitch';
import { barAt, barBeatsAt, beatAtBar, compiledSig } from '../lib/signatures';
import { insertTrackOps, newClip } from '../lib/clipOps';
import { commit, settled } from '../state/edit';
import { addChannelOps, keysChannel, putNotes } from '../state/pattern';
import { allocId, rawOf, S } from '../state/store';
import { say } from '../state/ui';
import { modal } from '../ui/modal';

/** A pattern's melody (the Piano roll's Harmonize), or what the Playlist plays from beat `from` to `to`
 *  (Auto chords). */
export type HarmonizeRequest =
  | { kind?: 'pattern'; pattern: number; channel: number; sel: number[] | null }
  | { kind: 'song'; from: number; to: number };
type SongRequest = Extract<HarmonizeRequest, { kind: 'song' }>;
type PatternRequest = Exclude<HarmonizeRequest, SongRequest>;
const songOf = (r: HarmonizeRequest): SongRequest | null => (r.kind === 'song' ? r : null);

/** The range Auto chords harmonizes from a Playlist clip: the loop region when it overlaps the clip, else the
 *  clip's span — widened to whole bars either way, so the chords sit on the bar grid. */
export function autoChordsRange(p: Pick<Project, 'loop' | 'sigPoints'>, clip: Pick<Clip, 'start' | 'len'>): { from: number; to: number } {
  const map = compiledSig(p.sigPoints);
  const l = p.loop;
  const [a, b] = l && l.b > l.a && l.a < clip.start + clip.len && l.b > clip.start ? [l.a, l.b] : [clip.start, clip.start + clip.len];
  const from = beatAtBar(map, barAt(map, Math.max(0, a)));
  let to = beatAtBar(map, barAt(map, b));
  if (to < b - 1e-6) to = beatAtBar(map, barAt(map, b) + 1);
  return { from, to: Math.max(to, beatAtBar(map, barAt(map, from) + 1)) };
}

/** The chords a previous Auto chords run wrote for this range: a channel marked `harmonyOf` its own chord
 *  pattern (notes on that channel only) whose Playlist clip covers exactly `from..to`. */
export function songChords(r: SongRequest): { ch: number; pattern: Pattern } | null {
  for (const c of S.project.channels ?? []) {
    if (c.harmonyOf == null) continue;
    const pt = S.project.patterns.find(p => p.id === c.harmonyOf);
    if (!pt || pt.notes.some(n => n.ch !== c.id)) continue;
    // an untrimmed clip: one trimmed at its start reads from later in the pattern than new notes are written
    const exact = S.project.clips.some(cl => cl.kind === 'pat' && cl.ref === pt.id && Math.abs(cl.offset) < 1e-6 && Math.abs(cl.start - r.from) < 1e-6 && Math.abs(cl.len - (r.to - r.from)) < 1e-6);
    if (exact) return { ch: c.id, pattern: pt };
  }
  return null;
}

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
  /** The working progression: the chosen alternative with the user's per-slot swaps applied.
   *  Preview and Apply speak this, not the stored plan. */
  const [current, setCurrent] = createSignal<HarmonyAlternative | null>(null);
  /** Locked slots (FL's padlock): a re-plan keeps their chords. Locked by slot, cleared when
   *  the melody's shape changes (a density change re-numbers slots). */
  const [locks, setLocks] = createSignal(new Map<number, HarmonyLock>());
  /** Per-slot alternative lists, fetched when a card's menu opens. */
  const [slotAlts, setSlotAlts] = createSignal<Record<number, HarmonySlotAlternative[]>>({});
  const [slotMenu, setSlotMenu] = createSignal<number | null>(null);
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
    void fetchPlan(props.req, { keyChoice: keyChoice(), style: style(), density: density() });
  });
  let run = 0;
  /** Which generation of the working progression a slot-alternatives response belongs to:
   *  anything that changes the progression (a re-plan, a pick, a swap) invalidates every
   *  cached list and every reply still in flight. */
  let slotGen = 0;
  const fetchPlan = async (req: HarmonizeRequest, opts: { keyChoice: HarmonyKeyChoice; style: HarmonyStyle; density: number }) => {
    const mine = ++run;
    slotGen++;
    setBusy(true);
    setErr('');
    try {
      await settled();
      const song = songOf(req);
      const got = song
        ? await be().harmonizeSong({ from: song.from, to: song.to, ...opts })
        : await be().harmonizePlan({
          pattern: (req as PatternRequest).pattern, channel: (req as PatternRequest).channel,
          select: (req as PatternRequest).sel ? { kind: 'indices', indices: (req as PatternRequest).sel! } : null,
          ...opts,
          locked: [...locks().values()],
        });
      if (mine !== run) return;
      setChosen(0);
      setPlan(got);
      setCurrent(JSON.parse(JSON.stringify(got.alternatives[0])) as HarmonyAlternative);
      setSlotAlts({});
      setSlotMenu(null);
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
      const song = songOf(props.req);
      if (song) await be().harmonizeSongPreview({ from: song.from, to: song.to, notes: alt.notes, exclude: targetCh(), token });
      else await be().harmonizePreview({ pattern: (props.req as PatternRequest).pattern, notes: alt.notes, exclude: targetCh(), token });
      if (live === token) setPlaying(i);
    } catch (e) {
      if (live === token) say(String(e instanceof Error ? e.message : e));
    }
  };

  /** The channel this pattern's chords go to: the one a previous apply created and marked
   *  `harmonyOf` with this pattern (a fact of the project), else a new one. */
  const targetCh = () => {
    const song = songOf(props.req);
    if (song) return songChords(song)?.ch ?? null;
    const pattern = (props.req as PatternRequest).pattern;
    return (S.project.channels ?? []).find(c => c.harmonyOf === pattern)?.id ?? null;
  };
  const destText = () => {
    const old = targetCh();
    if (old == null) return t(songOf(props.req) ? 'b.pr.harm.songDest' : 'b.pr.harm.dest');
    const name = (S.project.channels ?? []).find(c => c.id === old)?.name ?? '';
    return t('b.pr.harm.destReplace', { name });
  };

  const apply = (alt: HarmonyAlternative) => {
    if (busy()) return;
    const song = songOf(props.req);
    if (song) { applySong(song, alt); return; }
    const pt = S.project.patterns.find(p => p.id === (props.req as PatternRequest).pattern);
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
      // beside a soloed melody the chord channel is soloed too, so it is heard (as Auto chords does)
      const chan = { ...keysChannel(id), name: t('b.pr.harm.chordCh'), harmonyOf: pt.id, solo: (S.project.channels ?? []).some(c => c.solo) };
      const notes = alt.notes.map(n => ({ ch: id, step: n.step, len: n.len, p: n.key, v: n.v }));
      commit([...addChannelOps([chan]), putNotes(pt, [...pt.notes, ...notes])], t('b.pr.harm.title'));
      say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: chan.name }));
    }
    props.onClose();
  };

  /** Auto chords' apply: the chords of `alt` as a pattern from the range start, on the first track with room
   *  (else a new one at the bottom), played by a new Chords channel marked `harmonyOf` that pattern — or, on a
   *  re-run over the same range, the notes of the chords written before replaced. One undo step. */
  const applySong = (r: SongRequest, alt: HarmonyAlternative) => {
    stopPreview();
    const prev = songChords(r);
    const name = () => (S.project.channels ?? []).find(c => c.id === (prev?.ch ?? -1))?.name ?? t('b.pr.harm.chordCh');
    if (prev) {
      const notes = alt.notes.map(n => ({ ch: prev.ch, step: n.step, len: n.len, p: n.key, v: n.v }));
      commit([putNotes(prev.pattern, notes)], t('b.pl.autoChords'));
      say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: name() }));
      props.onClose();
      return;
    }
    const proj = rawOf(S.project);
    const ch = allocId(), pid = allocId(), len = r.to - r.from;
    // beside a soloed channel the chord channel is soloed too, so it is heard
    const chan = { ...keysChannel(ch), name: t('b.pr.harm.chordCh'), solo: (proj.channels ?? []).some(c => c.solo) };
    const made = addChannelOps([chan]);
    // the pattern is as long as the range (its length is the notes' end rounded up to a bar, at least
    // `minLen`), with the bars of the signature where it starts
    const bar = barBeatsAt(compiledSig(S.project.sigPoints), r.from);
    const pattern: Pattern = {
      id: pid, name: t('b.pr.harm.chordCh'), color: '#e0a44a', len, minLen: len, bar,
      notes: alt.notes.map(n => ({ ch, step: n.step, len: n.len, p: n.key, v: n.v })),
    };
    // a free track that plays: not muted, and soloed when another track is
    const trackSolo = proj.tracks.some(tr => tr.solo);
    const plays = (i: number) => !proj.tracks[i].muted && (!trackSolo || proj.tracks[i].solo);
    const busy = (i: number) => proj.clips.some(c => c.track === i && c.start < r.to - 1e-9 && c.start + c.len > r.from + 1e-9);
    let track = proj.tracks.findIndex((_, i) => plays(i) && !busy(i));
    const ops: Op[] = [...made, { op: 'putPattern', pattern }];
    // the channel can name its pattern only once the pattern exists
    const last = made[made.length - 1];
    if (last?.op === 'putChannel') ops.push({ op: 'putChannel', channel: { ...last.channel, harmonyOf: pid } });
    if (track < 0) {
      track = proj.tracks.length;
      const add = insertTrackOps(proj, track, allocId());
      ops.push(...add);
      // beside a soloed track the new one is soloed too, so the chords are heard
      const made = add[add.length - 1];
      if (trackSolo && made?.op === 'putTrack') ops.push({ op: 'putTrack', track: { ...made.track, solo: true } });
    }
    const clip: Clip = newClip(allocId(), track, r.from, len, 'pat', pid);
    ops.push({ op: 'putClips', clips: [clip] });
    commit(ops, t('b.pl.autoChords'));
    say(t('b.pr.harm.applied', { n: String(alt.chords.length), name: chan.name }));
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

  /** Choose a whole progression: the working copy follows it — except where a lock pins a
   *  slot. An alternative was planned before the newest locks, so a locked slot keeps the
   *  chord and notes the padlock labels (the next re-plan replays that same pin). */
  const pickAlternative = (i: number) => {
    setChosen(i);
    const alt = plan()?.alternatives[i];
    if (!alt) return;
    const next = JSON.parse(JSON.stringify(alt)) as HarmonyAlternative;
    const cur = current();
    if (cur) {
      for (const slot of locks().keys()) {
        const c = cur.chords[slot];
        if (!c || slot >= next.chords.length) continue;
        next.chords[slot] = c;
        const { from, to } = slotSteps(cur, slot);
        const inSlot = (step: number) => {
          const b = step / 4;
          return b >= from && b < to;
        };
        next.notes = [...next.notes.filter(n => !inSlot(n.step)), ...cur.notes.filter(n => inSlot(n.step))];
      }
    }
    setCurrent(next);
    slotGen++;
    setSlotAlts({});
    setSlotMenu(null);
  };

  /** Lock a slot to its chord (FL's padlock): re-plans keep it until unlocked. */
  const toggleLock = (slot: number) => {
    const next = new Map(locks());
    if (next.has(slot)) next.delete(slot);
    else {
      const c = current()?.chords[slot];
      if (!c) return;
      next.set(slot, { slot, root: c.root, suffix: c.suffix });
    }
    setLocks(next);
  };

  /** The slot's alternatives (fetched when its menu opens) — then picking one swaps only
   *  that slot: the chord and its voiced notes, the rest of the working copy untouched. */
  const openSlotMenu = async (slot: number) => {
    if (slotMenu() === slot) { setSlotMenu(null); return; }
    // per-slot options live on a pattern's plan; a song plan's alternatives are whole progressions
    const req = props.req;
    if (req.kind === 'song') return;
    setSlotMenu(slot);
    // the response is only accepted while the working progression it was scored against is
    // still the one on screen: anything that changes it (a swap, another pick, a re-plan)
    // bumps the generation, so a delayed reply cannot repopulate a cleared cache
    const mine = ++slotGen;
    try {
      const got = await be().harmonizeSlotAlternatives({
        pattern: req.pattern, channel: req.channel,
        select: req.sel ? { kind: 'indices', indices: req.sel } : null,
        keyChoice: keyChoice(), style: style(), density: density(),
        slot,
        progression: (current()?.chords ?? []).map(c => ({ root: c.root, suffix: c.suffix })),
      });
      if (mine !== slotGen) return;
      setSlotAlts({ ...slotAlts(), [slot]: got.alternatives });
    } catch (e) {
      if (mine !== slotGen) return;
      say(String(e instanceof Error ? e.message : e));
      setSlotMenu(null);
    }
  };

  /** The steps of one slot of the working copy: slots start where the plan started (the
   *  melody's first slot, not beat 0), so the anchor is the chord's own start. */
  const slotSteps = (cur: HarmonyAlternative, slot: number) => {
    const slotLen = (S.project.patterns.find(x => x.id === (props.req as PatternRequest).pattern)?.bar ?? 4) / density();
    const chordStart = cur.chords[slot]?.start ?? 0;
    return { from: chordStart, to: chordStart + slotLen };
  };

  const swapSlot = (slot: number, opt: HarmonySlotAlternative) => {
    const cur = current();
    if (!cur) return;
    // what plays must be what is shown: the old chord's loop stops before the swap
    stopPreview();
    const { from, to } = slotSteps(cur, slot);
    const inSlot = (step: number) => {
      const b = step / 4;
      return b >= from && b < to;
    };
    setCurrent({
      ...cur,
      chords: cur.chords.map((c, ix) => (ix === slot ? opt.chord : c)),
      notes: [...cur.notes.filter(n => !inSlot(n.step)), ...opt.notes],
    });
    const next = new Map(locks());
    if (next.has(slot)) next.set(slot, { slot, root: opt.chord.root, suffix: opt.chord.suffix });
    setLocks(next);
    // the working progression changed: every cached option list was scored against the old one
    slotGen++;
    setSlotAlts({});
    setSlotMenu(null);
  };

  const usedKey = () => {
    const p = plan();
    if (!p) return '';
    return keyLabel(p.root, p.minor) + (p.inferred ? ` · ${t('b.pr.harm.inferred')}` : '');
  };
  const planError = () => {
    const msg = err();
    if (!msg) return '';
    if (songOf(props.req) && msg.includes('nothing melodic')) return t('b.pl.autoChordsNone');
    const long = songOf(props.req) && /too long — at most (\d+) bars/.exec(msg);
    if (long) return t('b.pl.autoChordsTooLong', { n: long[1] });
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
        <div class="hd"><span>{songOf(props.req) ? t('b.pl.autoChords') : t('b.pr.harm.title')}</span><button onClick={close}>×</button></div>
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
            <button role="radio" aria-checked={density() === 1 ? 'true' : 'false'} class={{ on: density() === 1 }} onClick={() => { setLocks(new Map()); change(setDensity)(1); }}>{t('b.pr.harm.perBar')}</button>
            <button role="radio" aria-checked={density() === 2 ? 'true' : 'false'} class={{ on: density() === 2 }} onClick={() => { setLocks(new Map()); change(setDensity)(2); }}>{t('b.pr.harm.perHalf')}</button>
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
                    onClick={() => { if (!busy()) pickAlternative(i()); }} onKeyDown={e => { if (e.key === 'Enter' && !busy()) { e.preventDefault(); pickAlternative(i()); } }}>
                    <button class="smallbtn" disabled={busy()} title={playing() === i() ? t('b.pe.previewStop') : t(songOf(props.req) ? 'b.pl.autoChordsPreviewTip' : 'b.pr.harm.previewTip')}
                      onClick={e => { e.stopPropagation(); const alt2 = chosen() === i() && current() ? current() : alt; if (alt2) void preview(alt2, i()); }}>
                      <Show when={playing() === i()} fallback="▶">■</Show>
                    </button>
                    <div class="harm-alt-main">
                      <b>{alt.roman}</b>
                      <span>{alt.chords.map(c => c.name).join('  ·  ')}</span>
                    </div>
                  </div>
                )}</For>
              </div>
              <Show when={current()}>
                {cur => (
                  <>
                    <div class="harm-cards" role="listbox" aria-label={t('b.pr.harm.chords')}>
                      <For each={cur().chords}>{(c, i) => (
                        <div class={['harm-card', { locked: locks().has(i()) }]} role="group" aria-label={c.name}>
                          <div class="harm-card-main">
                            <b>{c.name}</b>
                            <span>{c.roman}</span>
                          </div>
                          <div class="harm-card-btns">
                            <button class="smallbtn" title={songOf(props.req) ? t('b.pr.harm.songNoPerChord') : locks().has(i()) ? t('b.pr.harm.lockedTip') : t('b.pr.harm.lockTip')}
                              aria-pressed={locks().has(i()) ? 'true' : 'false'}
                              disabled={busy() || !!songOf(props.req)} onClick={e => { e.stopPropagation(); toggleLock(i()); }}>
                              {locks().has(i()) ? '🔒' : '🔓'}
                            </button>
                            <button class="smallbtn" title={songOf(props.req) ? t('b.pr.harm.songNoPerChord') : t('b.pr.harm.slotAltsTip')} aria-haspopup="listbox"
                              aria-expanded={slotMenu() === i() ? 'true' : 'false'}
                              disabled={busy() || !!songOf(props.req)} onClick={e => { e.stopPropagation(); void openSlotMenu(i()); }}>▾</button>
                          </div>
                          <Show when={slotMenu() === i()}>
                            <div class="harm-slotmenu" role="listbox" aria-label={t('b.pr.harm.slotAlts', { name: c.name })}>
                              <Show when={slotAlts()[i()]} fallback={<div class="harm-note">{t('b.pr.harm.busy')}</div>}>
                                {alts => (
                                  <For each={alts()}>{(opt: HarmonySlotAlternative) => (
                                    <button role="option" aria-selected="false" disabled={busy()} onClick={e => { e.stopPropagation(); swapSlot(i(), opt); }}>
                                      <b>{opt.name}</b><span>{opt.roman}</span>
                                    </button>
                                  )}</For>
                                )}
                              </Show>
                            </div>
                          </Show>
                        </div>
                      )}</For>
                    </div>
                    <div class="harm-note">{destText()}</div>
                  </>
                )}
              </Show>
              <div style={{ display: 'flex', 'justify-content': 'flex-end', gap: '8px' }}>
                <button class="smallbtn primary" disabled={busy() || !current()} onClick={() => { const alt = current(); if (alt) apply(alt); }}>{t('b.pr.harm.apply')}</button>
              </div>
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
