// Synkopa Choir: the mouth that shapes the sound, the plane of vowels it moves on, and the stage with
// every singer where the mix has them, over the knobs. Mouth, plane and stage show what the engine's
// singers do (telemetry `choirs`); at rest, how they stand ready.
import { For, Show } from 'solid-js';
import type { Channel, ChoirParam } from '../api/types';
import { CHOIR_LABEL_KEY } from '../lib/automation';
import { CHOIR, choirParts, choirRound, choirText } from '../lib/choir';
import { t, type TranslationKey } from '../lib/i18n';
import { commit, wheelEdit } from '../state/edit';
import { chanById, chanOp } from '../state/pattern';
import { radioKeys } from '../ui/radioKeys';
import { ChoirMouth } from './ChoirMouth';
import { ChoirStage } from './ChoirStage';
import { gestName, KnobGroups, PresetBar, setOps, shown, type InstPanel } from './instPanel';
import { VowelPad } from './VowelPad';
import './choir.css';

type ChoirChannel = Extract<Channel, { kind: 'choir' }>;

const TIP: Partial<Record<ChoirParam, TranslationKey>> = {
  hum: 'd.ch.humTip', strength: 'd.ch.strengthTip', vibrato: 'd.ch.vibratoTip', human: 'd.ch.humanTip', life: 'd.ch.lifeTip', breath: 'd.ch.breathTip', tone: 'd.ch.toneTip',
  attack: 'd.ch.attackTip', release: 'd.ch.releaseTip', glide: 'd.ch.glideTip', inhale: 'd.ch.inhaleTip', width: 'd.ch.widthTip', space: 'd.ch.spaceTip', room: 'd.ch.roomTip', tune: 'd.ch.tuneTip',
};
const GROUPS: { name: TranslationKey; params: ChoirParam[] }[] = [
  { name: 'd.ch.gVoice', params: ['strength', 'vibrato', 'life', 'breath', 'tone', 'hum'] },
  { name: 'd.ch.gLine', params: ['attack', 'release', 'glide', 'inhale'] },
  { name: 'd.ch.gTogether', params: ['human', 'width', 'tune'] },
  { name: 'd.ch.gRoom', params: ['space', 'room'] },
];
const SECTIONS: TranslationKey[] = ['d.ch.all', 'd.ch.women', 'd.ch.men', 'd.ch.sopranos', 'd.ch.altos', 'd.ch.tenors', 'd.ch.basses'];
const TEXTS: TranslationKey[] = ['d.ch.tVowel', 'd.ch.tMa', 'd.ch.tLa', 'd.ch.tWords'];

export function ChoirPanel(props: { c: ChoirChannel }) {
  const live = () => (chanById(props.c.id) ?? props.c) as ChoirChannel;
  const p: InstPanel<ChoirParam> = {
    title: 'Synkopa Choir', keys: 'choir:' + props.c.id, chan: live, state: () => live().choir, table: CHOIR, label: CHOIR_LABEL_KEY, tip: TIP, text: choirText, round: choirRound, color: 'var(--gp-brass)',
    target: param => ({ kind: 'choir', chanId: live().id, param }),
    // a preset is a voice: whether the notes' words are sung stays
    write: next => [chanOp(live(), { choir: next.preset ? { ...next, lyrics: live().choir.lyrics } : next } as Partial<Channel>)],
  };
  const v = (id: ChoirParam) => shown(p, id), set = (id: ChoirParam, x: number) => { if (p.state()[id] !== x) commit(setOps(p, id, x), gestName(p, id)); };
  const lyrics = () => {
    const now = live().choir, preset = now.preset ?? (CHOIR.untouched(now) ? CHOIR.presets[0].name : null);
    commit([chanOp(live(), { choir: { ...now, preset, lyrics: now.lyrics ? 0 : 1 } } as Partial<Channel>)], gestName(p, 'lyrics'));
  };
  const parts = () => choirParts(v('section'));

  const pick = (id: ChoirParam, options: TranslationKey[], tip: TranslationKey) => (
    <div class="ch-seg" role="radiogroup" aria-label={t(CHOIR_LABEL_KEY[id])} title={t(tip)} onKeyDown={radioKeys}>
      <For each={options}>{(k, i) => (
        <button role="radio" aria-checked={v(id) === i() ? 'true' : 'false'} tabindex={v(id) === i() ? 0 : -1} onClick={() => set(id, i())}>{t(k)}</button>
      )}</For>
    </div>
  );
  const step = (id: ChoirParam, tip: TranslationKey) => {
    const k = CHOIR.knob(id), to = (d: number) => Math.max(k.min, Math.min(k.max, v(id) + d)), go = (d: number) => set(id, to(d));
    return (
      <div class="ch-step" role="spinbutton" tabindex="0" title={t(tip)} aria-label={t(CHOIR_LABEL_KEY[id])} aria-valuenow={v(id)} aria-valuemin={k.min} aria-valuemax={k.max}
        onWheel={e => {
          e.preventDefault();
          const d = e.deltaY || e.deltaX; if (!d) return;
          const x = to(d < 0 ? 1 : -1);
          if (x !== v(id)) wheelEdit(p.keys + id, gestName(p, id), setOps(p, id, x));
        }}
        onKeyDown={e => { const d = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key]; if (d) { e.preventDefault(); go(d); } }}>
        <button tabindex="-1" aria-hidden="true" disabled={v(id) <= k.min} onClick={() => go(-1)}>−</button>
        <b>{v(id)}</b>
        <button tabindex="-1" aria-hidden="true" disabled={v(id) >= k.max} onClick={() => go(1)}>+</button>
        <span>{t(CHOIR_LABEL_KEY[id])}</span>
      </div>
    );
  };

  return (
    <div class="gp-panel ch-panel">
      <div class="ch-top">
        <section class="ch-mouth">
          <ChoirMouth chan={props.c.id} front={() => v('front') / 100} open={() => v('open') / 100} hum={() => v('hum') / 100} />
          <PresetBar p={p} />
        </section>
        <section class="ch-vowels">
          <VowelPad p={p} />
          {pick('text', TEXTS, 'd.ch.textTip')}
          <button class="ch-lyrics" role="switch" aria-checked={v('lyrics') ? 'true' : 'false'} title={t('d.ch.lyricsTip')} onClick={lyrics}>{t('d.ch.lyrics')}</button>
        </section>
        <section class="ch-room">
          {pick('section', SECTIONS, 'd.ch.sectionTip')}
          <ChoirStage p={p} />
          <div class="ch-cast">
            {step('voices', 'd.ch.voicesTip')}
            <Show when={parts().length === 1 || v('voices') === 1}>{step('singer', 'd.ch.singerTip')}</Show>
            <button class="ch-line" role="switch" aria-checked={v('solo') ? 'true' : 'false'} title={t('d.ch.soloTip')} onClick={() => set('solo', v('solo') ? 0 : 1)}>{t('d.ch.solo')}</button>
          </div>
        </section>
      </div>
      <KnobGroups p={p} groups={GROUPS} bipolar={['strength', 'tone', 'tune']} />
    </div>
  );
}
