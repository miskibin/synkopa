// The guided start's screens (state/guide.ts): the genre picker, then one editor at a time
// — the real Channel Rack, Piano roll and Playlist — under a bar of the four steps, with a
// card that says what to do next and ticks it off as the project changes.
import { For, Show, createMemo } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { be } from '../api/backend';
import { t } from '../lib/i18n';
import { NOTE_NAMES } from '../lib/pitch';
import { keyName, songKey } from '../state/songKey';
import { notify } from '../state/notice';
import { Icon } from '../ui/icons';
import { projectNew } from '../state/actions';
import { setU, U } from '../state/ui';
import { S } from '../state/store';
import { G, GUIDE_STAGES, backingNames, closeGuide, melodyLimits, guideHeard, goStage, guideBackToPicker, guideClear, guideFill, guidePlay, guideStart, stageDone, tasks, type GuideStage } from '../state/guide';
import { STYLES, type StarterId } from '../state/starter';
import { askChatGPT } from './Ask';
import { PaneBody } from './PatDock';
import { Playlist } from './Playlist';
import { APP_GLYPH } from '../ui/menuIcons';
import { watch } from '../lib/reactive';

const discord = () => void be().openDiscord().catch(e => notify(t('a.mn.discordFailed', { error: String(e) })));

/** A genre card's mini beat: the recipe's drums over one bar, a column per step — tall
 *  blue for a kick, amber for the backbeat, short grey for hats and percussion. */
function MiniBeat(props: { id: StarterId }) {
  const style = STYLES.find(s => s.id === props.id)!;
  const kind = (st: number) => {
    const at = style.drums.filter(v => v.kit !== '808' && v.steps.includes(st)).map(v => v.kit);
    return at.includes('Kick') ? 'kick' : at.includes('Snare') || at.includes('Clap') ? 'snare' : at.length ? 'hat' : '';
  };
  return (
    <div class="gminibeat" aria-hidden="true">
      <For each={Array.from({ length: 16 }, (_, i) => i)}>{st => <span class={['gmb', kind(st)]}><i /></span>}</For>
    </div>
  );
}

export function GuidePicker() {
  const open = (id: StarterId) => void guideStart(id);
  return (
    <div class="guide gpick" role="dialog" aria-label={t('g.pick.title')}>
      <header class="gbar">
        <span class="gbrand">Synkopa</span>
        <span class="gspacer" />
        <HelpButtons />
      </header>
      <main class="gpickbody">
        <section class="gstart">
          <h1>{t('g.pick.title')}</h1>
          <p class="gsub">{t('g.pick.sub')}</p>
          <div class="gcards">
            <For each={STYLES}>{s => (
              <button class="gcard" data-testid={`guide-genre-${s.id}`} disabled={G.busy} onClick={() => open(s.id)}>
                <span class="gcardhd"><b>{t(`d.starter.${s.id}`)}</b><span class="gmeta">{s.bpm} BPM · {NOTE_NAMES[s.key]} {t(s.scale === 2 ? 'g.minor' : 'g.major')}</span></span>
                <span class="gdesc">{t(`g.pick.${s.id}`)}</span>
                <MiniBeat id={s.id} />
                <span class="gstartlink">{t('g.pick.start')} <Icon d="M5 12h14m-6-6 6 6-6 6" size={15} /></span>
              </button>
            )}</For>
          </div>
          <h2 class="galt">{t('g.pick.experienced')}</h2>
          <div class="gcards">
            <button class="groute" disabled={G.busy} onClick={() => { closeGuide(); void projectNew(true); }}>
              <Icon d="M3 5h18v14H3z M6 10v4m3-6v8m3-5v2m3-5v8m3-6v4" size={20} />
              {t('g.pick.demo')}
            </button>
            <button class="groute" disabled={G.busy} title={t('g.fullTip')} onClick={closeGuide}>
              <Icon d="M3 4h18v16H3z M8 4v16m0-6h13" size={20} />
              {t('g.full')}
            </button>
          </div>
          <Show when={G.busy}><p class="gloading" role="status">{t('g.pick.loading')}</p></Show>
        </section>
      </main>
    </div>
  );
}

function HelpButtons() {
  const ask = () => {
    const st = G.stage, cur = st ? tasks(st).find(x => !x.done) : undefined;
    void askChatGPT(st && G.genre
      ? t('g.ask.step', { genre: t(`d.starter.${G.genre}`), step: t(`g.st.${st}`), task: cur?.label ?? t('g.done') })
      : t('d.ask.starter'));
  };
  return (
    <>
      <button class="askbtn" title={t('d.ask.tip')} onClick={ask}>
        <svg width="13" height="13" viewBox={APP_GLYPH.ask.vb} aria-hidden="true"><path d={APP_GLYPH.ask.d} fill="currentColor" /></svg>
        <span>{t('g.askBtn')}</span>
      </button>
      <button class="smallbtn" title={t('d.news.discord.tip')} onClick={discord}>{t('d.news.discord')}</button>
    </>
  );
}

/** The step's editor: the real one, docked into the guide's frame. */
function StageBody(props: { stage: GuideStage }): JSX.Element {
  return (
    <div class={['gwork', props.stage]}>
      <Show when={props.stage === 'drums'}><PaneBody id="rack" /></Show>
      <Show when={props.stage === 'melody'}><PaneBody id="roll" /></Show>
      <Show when={props.stage === 'arrange' || props.stage === 'export'}><Playlist /></Show>
    </div>
  );
}

const FILL = { drums: 'g.fill.drums', arrange: 'g.fill.arrange' } as const;
const NEXT = { melody: 'g.next.melody', arrange: 'g.next.arrange', export: 'g.next.export' } as const;

function Coach(props: { stage: GuideStage }) {
  const list = createMemo(() => tasks(props.stage));
  const current = () => list().find(x => !x.done);
  const done = () => !current();
  const i = () => GUIDE_STAGES.indexOf(props.stage);
  const next = () => GUIDE_STAGES[i() + 1];
  // the melody is the user's own: no fill for it
  const fillable = () => props.stage === 'drums' || props.stage === 'arrange';
  const clearable = () => props.stage === 'drums' || props.stage === 'melody';
  const completed = () => list().filter(x => x.done).length;
  return (
    <aside class="gcoach">
      <div class="gcoachbody">
        <div class="ghead"><h2>{t(`g.st.${props.stage}`)}</h2><span>{completed()} / {list().length}</span></div>
        <progress value={completed()} max={Math.max(1, list().length)} aria-label={t(`g.st.${props.stage}`)} />
        <div aria-live="polite" aria-atomic="true">
          <Show when={current()}>{task => (
            <p class="gcurrent">{task().label}</p>
          )}</Show>
          <Show when={done()}><p class="gwin">✓ {props.stage === 'export' ? t('g.exported') : t('g.complete')}</p></Show>
        </div>
        <Show when={!done() && current()?.id !== 'listen'}>
          <p class="ghow">{t(`g.how.${props.stage}`)}</p>
        </Show>
        <div class="gtools">
          <button class={['smallbtn', 'gplay', { primary: current()?.id === 'listen' }]} data-testid="guide-play" title={t('g.playTip')} onClick={guidePlay}>
            <Icon d={U.playing ? 'M6 6h12v12H6z' : 'M6 4l13 8-13 8z'} size={15} />
            {U.playing ? t('g.stop') : t('g.play')}
          </button>
          <Show when={fillable() && !done() && current()?.id !== 'listen' && current()?.id !== '808'}>
            <button class="smallbtn" onClick={() => void guideFill(props.stage)}>{t(FILL[props.stage as 'drums' | 'arrange'])}</button>
          </Show>
          <Show when={clearable()}><button class="smallbtn gclear" onClick={() => void guideClear(props.stage)}>{t('g.clear')}</button></Show>
        </div>
        <Show when={props.stage === 'melody' && backingNames().length}>
          <p class="gadded">{t('g.added', { names: backingNames().join(', ') })}</p>
        </Show>
        <Show when={props.stage === 'melody' && melodyLimits()}>
          {lim => <p class="glimit">{t('g.limits', { key: keyName(songKey()), bars: lim().bars })}</p>}
        </Show>
        <details class="gdetails">
          <summary>{t('g.stepsLabel')}</summary>
          <p class="gwhy">{t(`g.why.${props.stage}`)}</p>
          <ol class="gtasks">
            <For each={list()}>{(x, k) => (
              <li class={['ggoal', { done: x.done, cur: x.id === current()?.id }]}>
                <span>{x.done ? '✓' : k() + 1}</span>{x.label}
              </li>
            )}</For>
          </ol>
        </details>
      </div>
      <div class="gacts">
        <Show when={i() > 0}><button class="smallbtn" onClick={() => goStage(GUIDE_STAGES[i() - 1])}>{t('g.previous')}</button></Show>
        <Show when={next()} fallback={
          <button class="smallbtn primary" onClick={() => G.exported ? closeGuide() : setU('exportOpen', true)}>{G.exported ? t('g.finish') : t('g.exportOpen')}</button>
        }>
          {n => <button class={['smallbtn', { primary: done(), gskip: !done() }]} data-testid="guide-next" onClick={() => goStage(n())}>{done() ? t(NEXT[n() as Exclude<GuideStage, 'drums'>]) : t('g.skip')}</button>}
        </Show>
      </div>
    </aside>
  );
}

export function GuideShell() {
  const stage = () => G.stage!;
  // any way of playing counts for a listening task (Space, the button, the transport)
  watch(() => (U.playing ? S.revision : -1), r => { if (r >= 0) guideHeard(); });
  return (
    <div class="guide gshell">
      <header class="gbar">
        <button class="smallbtn" title={t('g.backTip')} onClick={guideBackToPicker}>‹ {G.genre ? t(`d.starter.${G.genre}`) : ''}</button>
        <nav class="gsteps" aria-label={t('g.stepsLabel')}>
          <For each={GUIDE_STAGES}>{(st, k) => (
            <button class={['gstep', { on: st === stage(), ok: stageDone(st) }]} aria-current={st === stage() ? 'step' : undefined} onClick={() => goStage(st)}>
              {k() + 1}. {t(`g.st.${st}`)}
            </button>
          )}</For>
        </nav>
        <span class="gspacer" />
        <span class="gbpm" title={t('g.bpmTip')}>{Math.round(S.project.bpm)} BPM</span>
        <span class="gspacer" />
        <HelpButtons />
        <button class="smallbtn" title={t('g.fullTip')} onClick={closeGuide}>{t('g.full')}</button>
      </header>
      <div class="gmain">
        <StageBody stage={stage()} />
        <Show when={stage()} keyed>{st => <Coach stage={st} />}</Show>
      </div>
    </div>
  );
}
