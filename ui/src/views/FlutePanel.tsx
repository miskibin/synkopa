import { For, untrack } from 'solid-js';
import { commit } from '../state/edit';
import type { Channel, FluteParam, Id } from '../api/types';
import { be } from '../api/backend';
import { onCleanup, onMount } from '../lib/reactive';
import { t, type TranslationKey } from '../lib/i18n';
import { FLUTE_LABEL_KEY } from '../lib/automation';
import { FLUTE, fluteBodies, fluteText } from '../lib/flute';
import { drawFlute, drawPlaying, fluteKey } from '../lib/fluteView';
import { wakeFrames } from '../lib/wake';
import { chanById, chanOp } from '../state/pattern';
import { tele } from '../state/telemetry';
import { say } from '../state/ui';
import { motionOK } from '../ui/editMotion';
import { addFrameTask, fitCanvas, Layer, releaseCanvases } from '../ui/frameLoop';
import { dprOf } from '../ui/surfaces';
import { art, picture } from '../ui/art';
import lake from '../art/flute/lake.webp';
import concert from '../art/flute/concert.webp';
import alto from '../art/flute/alto.webp';
import traverso from '../art/flute/traverso.webp';
import piccolo from '../art/flute/piccolo.webp';
import { gestName, KnobGroups, PresetBar, setOps, type InstPanel } from './instPanel';
import './flute.css';

type FluteChannel = Extract<Channel, { kind: 'flute' }>;

/** By `fluteBodies` index. */
const flutes = [concert, alto, traverso, piccolo];
const groups: { name: TranslationKey; params: FluteParam[] }[] = [
  { name: 'd.fl.air', params: ['breath', 'brightness', 'flutter'] },
  { name: 'd.ch.gLine', params: ['attack', 'release', 'legato', 'dynamics'] },
  { name: 'd.ch.vibrato', params: ['vibrato', 'rate'] },
  { name: 'd.ch.gTogether', params: ['section', 'tune', 'space'] },
];

export function FlutePanel(props: { c: FluteChannel }) {
  const live = () => (chanById(props.c.id) ?? props.c) as FluteChannel;
  const p: InstPanel<FluteParam> = {
    title: 'Synkopa Flute', keys: 'fl:' + untrack(() => props.c.id), chan: live, state: () => live().flute,
    table: FLUTE, label: FLUTE_LABEL_KEY, text: fluteText, color: 'var(--gp-brass)',
    tip: { legato: 'd.fl.slur', section: 'd.fl.players', flutter: 'd.fl.roll' },
    round: (id, x) => id === 'rate' ? Number(x.toFixed(1)) : Math.round(x),
    target: param => ({ kind: 'flute', chanId: live().id, param }),
    write: next => [chanOp(live(), { flute: next } as Partial<Channel>)],
  };
  return <div class="gp-panel fl-panel">
    <div class="gp-stage">
      <FluteView chan={props.c.id} body={p.state().body} />
      <div class="fl-bodies" role="group" aria-label={t('d.fl.body')}>
        <For each={fluteBodies}>{(b, i) => <button type="button" aria-pressed={p.state().body === i() ? 'true' : 'false'}
          onClick={() => { if (p.state().body !== i()) commit(setOps(p, 'body', i()), gestName(p, 'body')); }}>
          {t(b.label)}
        </button>}</For>
        <output>{fluteBodies[p.state().body].range}</output>
      </div>
      <PresetBar p={p} />
    </div>
    <KnobGroups p={p} groups={groups} bipolar={['tune']} />
  </div>;
}

function FluteView(props: { chan: Id; body: number }) {
  let cv!: HTMLCanvasElement;
  const still = new Layer(), empty = new Uint8Array(8);
  let down: number | null = null, last = '', moving = false;
  const send = (key: number, vel: number, on: boolean) => {
    wakeFrames();
    be().typingNote({ ch: props.chan, key, vel, on }).catch(e => say(t('b.pk.fail', { err: String(e) })));
  };
  const release = () => { if (down != null) send(down, 0, false); down = null; };
  const play = (e: PointerEvent) => {
    const rect = cv.getBoundingClientRect();
    const h = fluteKey((e.clientX - rect.left) * 980 / rect.width, (e.clientY - rect.top) * 350 / rect.height, props.body);
    if (!h || h.key === down) return;
    const old = down;
    down = h.key;
    send(h.key, h.vel, true);
    if (old != null) send(old, 0, false);
  };
  onMount(() => {
    const stop = addFrameTask(now => {
      const w = cv.clientWidth, h = cv.clientHeight, dpr = dprOf(cv);
      if (!w || !h) return;
      const frame = tele.frame.flutes.get(props.chan), size = w + 'x' + h + '@' + dpr + ':' + props.body + ':' + art.epoch;
      if (!frame && !moving && size === last && down == null) return;
      moving = !!frame || down != null;
      last = size;
      fitCanvas(cv, w, h);
      const g = cv.getContext('2d');
      if (!g) return;
      const back = still.get(w, h, size, x => { x.save(); x.scale(w / 980, h / 350); drawFlute(x, props.body, picture(lake), picture(flutes[props.body])); x.restore(); }, dpr);
      g.setTransform(1, 0, 0, 1, 0, 0);
      if (back) g.drawImage(back as CanvasImageSource, 0, 0);
      g.setTransform(cv.width / 980, 0, 0, cv.height / 350, 0, 0);
      drawPlaying(g, frame ?? empty, down, motionOK() ? now / 1000 : 0, props.body);
    });
    window.addEventListener('blur', release);
    onCleanup(() => { window.removeEventListener('blur', release); release(); stop(); releaseCanvases(cv, still); });
  });
  return <canvas ref={cv} class="fl-view" role="img" aria-label={t(fluteBodies[props.body].label) + ' ' + fluteBodies[props.body].range} title={t('d.fl.play')}
    onPointerDown={e => { if (e.button === 0 && down == null) { cv.setPointerCapture(e.pointerId); play(e); } }}
    onPointerMove={e => { if (down != null) play(e); }}
    onPointerUp={release} onPointerCancel={release} onLostPointerCapture={release} />;
}
