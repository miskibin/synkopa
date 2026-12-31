// Synkopa Guitar: the fretboard with its moving strings over one quiet row of knobs, grouped as the
// sound travels: the right hand, the left hand, the strings, the room.
import type { Channel, GuitarParam } from '../api/types';
import { GUITAR_LABEL_KEY } from '../lib/automation';
import { GUITAR, guitarText } from '../lib/guitar';
import { t, type TranslationKey } from '../lib/i18n';
import { chanById, chanOp } from '../state/pattern';
import { FretboardView } from './FretboardView';
import { KnobGroups, PresetBar, type InstPanel } from './instPanel';
import './guitar.css';

type GuitarChannel = Extract<Channel, { kind: 'guitar' }>;

const TIP: Record<GuitarParam, TranslationKey> = {
  nail: 'd.gt.nailTip', pluck: 'd.gt.pluckTip', dynamics: 'd.gt.dynamicsTip', strum: 'd.gt.strumTip', mute: 'd.gt.muteTip', vibrato: 'd.gt.vibratoTip', hold: 'd.gt.holdTip',
  fingers: 'd.gt.fingersTip', sustain: 'd.gt.sustainTip', resonance: 'd.gt.resonanceTip', tune: 'd.gt.tuneTip', width: 'd.gt.widthTip', space: 'd.gt.spaceTip', room: 'd.gt.roomTip',
};
const GROUPS: { name: TranslationKey; params: GuitarParam[] }[] = [
  { name: 'd.gt.gRight', params: ['nail', 'pluck', 'dynamics', 'strum', 'mute'] },
  { name: 'd.gt.gLeft', params: ['vibrato', 'hold', 'fingers'] },
  { name: 'd.gt.gStrings', params: ['sustain', 'resonance', 'tune'] },
  { name: 'd.gt.gRoom', params: ['space', 'room', 'width'] },
];

export function GuitarPanel(props: { c: GuitarChannel }) {
  const live = () => (chanById(props.c.id) ?? props.c) as GuitarChannel;
  const p: InstPanel<GuitarParam> = {
    title: 'Synkopa Guitar', keys: 'guitar:' + props.c.id, chan: live, state: () => live().guitar, table: GUITAR, label: GUITAR_LABEL_KEY, tip: TIP, text: guitarText, color: 'var(--gp-brass)',
    round: (id, x) => (id === 'sustain' ? Number(x.toFixed(1)) : Math.round(x)),
    target: param => ({ kind: 'guitar', chanId: live().id, param }),
    write: next => [chanOp(live(), { guitar: next } as Partial<Channel>)],
  };
  return (
    <div class="gp-panel gt-panel">
      <div class="gp-stage">
        <FretboardView p={p} />
        <PresetBar p={p} />
        <span class="gt-beta" title={t('d.gt.betaTip')}>{t('d.gt.beta')}</span>
      </div>
      <KnobGroups p={p} groups={GROUPS} bipolar={['tune']} />
    </div>
  );
}
