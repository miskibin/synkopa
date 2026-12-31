// Synkopa Piano: the open grand with its moving strings over one quiet row of knobs, grouped as the
// sound travels: the hammer, the strings, the microphones, the room, the pedals.
import type { Channel, PianoParam } from '../api/types';
import { t, type TranslationKey } from '../lib/i18n';
import { PIANO_LABEL_KEY } from '../lib/automation';
import { PIANO, pianoText } from '../lib/piano';
import { chanById, chanOp } from '../state/pattern';
import { GrandPianoView } from './GrandPianoView';
import { KnobGroups, PresetBar, shown, type InstPanel } from './instPanel';
import './piano.css';

type PianoChannel = Extract<Channel, { kind: 'piano' }>;

const TIP: Record<PianoParam, TranslationKey> = {
  hammer: 'd.gp.hammerTip', dynamics: 'd.gp.dynamicsTip', unison: 'd.gp.unisonTip', sustain: 'd.gp.sustainTip', resonance: 'd.gp.resonanceTip', action: 'd.gp.actionTip',
  lid: 'd.gp.lidTip', distance: 'd.gp.distanceTip', width: 'd.gp.widthTip', space: 'd.gp.spaceTip', room: 'd.gp.roomTip', tune: 'd.gp.tuneTip', pedal: 'd.gp.pedalTip', soft: 'd.gp.softTip',
};
const GROUPS: { name: TranslationKey; params: PianoParam[] }[] = [
  { name: 'd.gp.gHammer', params: ['hammer', 'dynamics', 'action'] },
  { name: 'd.gp.gStrings', params: ['sustain', 'resonance', 'unison', 'tune'] },
  { name: 'd.gp.gMics', params: ['lid', 'distance', 'width'] },
  { name: 'd.gp.gRoom', params: ['space', 'room'] },
  { name: 'd.gp.gPedals', params: ['pedal', 'soft'] },
];

export function PianoPanel(props: { c: PianoChannel }) {
  const live = () => (chanById(props.c.id) ?? props.c) as PianoChannel;
  const p: InstPanel<PianoParam> = {
    title: 'Synkopa Piano', keys: 'gp:' + props.c.id, chan: live, state: () => live().piano, table: PIANO, label: PIANO_LABEL_KEY, tip: TIP, text: pianoText, color: 'var(--gp-brass)',
    round: (id, x) => (id === 'sustain' ? Number(x.toFixed(1)) : Math.round(x)),
    target: param => ({ kind: 'piano', chanId: live().id, param }),
    write: next => [chanOp(live(), { piano: next } as Partial<Channel>)],
  };
  return (
    <div class="gp-panel pn-panel">
      <div class="gp-stage">
        <GrandPianoView chan={props.c.id} lid={() => shown(p, 'lid') / 100} pedal={() => shown(p, 'pedal') / 100} />
        <PresetBar p={p} />
        <div class="gp-legend" aria-hidden="true"><span class="own">{t('d.gp.legStruck')}</span><span class="along">{t('d.gp.legAlong')}</span></div>
      </div>
      <KnobGroups p={p} groups={GROUPS} bipolar={['tune']} />
    </div>
  );
}
