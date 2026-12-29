import { For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Channel, SynthCatalog } from '../api/types';
import { onCleanup } from '../lib/reactive';
import { t, tName } from '../lib/i18n';
import { isChoirSolo, withSynthParam } from '../lib/synth';
import { captureArmed, capturePair, noteManualTweak } from '../state/automation';
import { Gesture } from '../state/edit';
import { chanOp } from '../state/pattern';
import { track } from '../ui/drag';
import { Card, K, synthCtx, synthPresets, type Ctx } from './SynthPanel';
import { VocalTract } from './VocalTract';
import './choir.css';

const vowels = [
  ['EE', 0, 0], ['Ü', 36, 0], ['OO', 100, 0],
  ['IH', 16, 28], ['ʊ', 76, 24],
  ['EH', 0, 55], ['Ə', 49, 49], ['OH', 100, 52],
  ['Æ', 10, 91], ['AH', 50, 100], ['AW', 91, 91],
] as const;
const mint = '#66dbca';
const xy = (x: number, y: number) => ({ left: x + '%', top: y + '%' });

function VowelPad(props: { ctx: Ctx }) {
  const c = props.ctx;
  let finish: (() => void) | undefined;
  onCleanup(() => finish?.());
  const x = () => c.v('vowel_x'), y = () => c.v('vowel_y');
  const label = 'Vowel XY';
  const begin = () => {
    const tx = c.target('vowel_x'), ty = c.target('vowel_y');
    if (captureArmed()) return capturePair(label, tx, ty, mint);
    noteManualTweak(tx); noteManualTweak(ty);
    return null;
  };
  const set = (x: number, y: number) => {
    if (finish) return;
    const caps = begin();
    if (!caps) return c.setMany({ vowel_x: x, vowel_y: y }, label);
    caps[0].move(x / 100); caps[1].move(y / 100);
    caps.forEach(k => k.end());
  };
  const down = (e: PointerEvent) => {
    if (e.button !== 0 || finish) return;
    e.preventDefault();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const caps = begin();
    const g = caps ? null : new Gesture(label);
    const at = (ev: PointerEvent) => {
      const px = Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width));
      const py = Math.max(0, Math.min(1, (ev.clientY - r.top) / r.height));
      const hit = vowels.find(([, a, b]) => Math.hypot((px - a / 100) * r.width, (py - b / 100) * r.height) < 14);
      const nx = hit ? hit[1] / 100 : px, ny = hit ? hit[2] / 100 : py;
      if (caps) { caps[0].move(nx); caps[1].move(ny); }
      else {
        const next = withSynthParam(c.cat, c.ch(), 'vowel_x', nx * 100);
        g!.update([chanOp(withSynthParam(c.cat, next, 'vowel_y', ny * 100))]);
      }
    };
    at(e);
    const end = () => { finish = undefined; caps?.forEach(k => k.end()); g?.end(); };
    const cancel = track(at, end, 'grabbing', e.pointerId);
    finish = () => { cancel(); end(); };
  };
  return (
    <div class="choir-field flcd">
      <div class="choir-pad" role="group" aria-label={label} onPointerDown={down}>
        <div class="choir-point" style={xy(x(), y())} />
        <For each={vowels}>{([name, a, b]) =>
          <button type="button" class="choir-vowel" style={xy(a, b)}
            aria-pressed={Math.hypot(x() - a, y() - b) < 1 ? 'true' : 'false'}
            onClick={e => { if (!e.detail) set(a, b); }}>{name}</button>
        }</For>
      </div>
    </div>
  );
}

export function ChoirPanel(props: { cat: SynthCatalog; c: Channel; preview: number; pointerKey: number | null; side?: JSX.Element }) {
  const ctx = untrack(() => synthCtx(props));
  const { presetName, browseLoad } = synthPresets(ctx.cat, ctx.ch);
  const solo = () => isChoirSolo(ctx.v('choir'));
  const patches = () => props.cat.presets.filter(p => p.category === 'Choir');
  return (
    <div class="syn face face-synth choir">
      <div class="syn-top">
        <strong>Synkopa Choir<Show when={solo() && !presetName()}> · {ctx.def('choir')?.options?.[ctx.v('choir')]}</Show></strong>
        <div class="syn-tabs">
          <For each={patches()}>{p =>
            <button class={{ on: presetName() === p.name }} aria-pressed={presetName() === p.name ? 'true' : 'false'}
              onClick={() => browseLoad(p.name)}>{p.name.split(' • ').at(-1)}</button>
          }</For>
        </div>
      </div>
      <div class="choir-grid">
        <Card title="Vowel XY" color={mint} class="choir-map">
          <VowelPad ctx={ctx} />
          <div class="choir-params">
            <K ctx={ctx} id="vowel_x" label="X" color={mint} />
            <K ctx={ctx} id="vowel_y" label="Y" color={mint} />
            <K ctx={ctx} id="ch_tone" label={tName('Colour')} color={mint} />
            <Show when={solo()}><K ctx={ctx} id="ch_vib" label={tName('Vibrato')} color={mint} /></Show>
            <K ctx={ctx} id="ch_breath" label={tName('Breath')} color={mint} />
          </div>
        </Card>
        <Show when={solo()} fallback={
          <Card title={tName('Ensemble')} color="#b49afa">
            <div class="choir-params">
              <K ctx={ctx} id="ch_spread" label={tName('Scatter')} />
              <K ctx={ctx} id="ch_vib" label={tName('Vibrato')} />
              <K ctx={ctx} id="uni_width" label={tName('Width')} />
            </div>
          </Card>
        }>
          <VocalTract ctx={ctx} preview={props.preview} pointerKey={props.pointerKey} />
        </Show>
        <Card title={tName('Envelope')} color="#f0bd76">
          <div class="choir-params">
            <K ctx={ctx} id="amp_a" label={tName('Attack')} />
            <K ctx={ctx} id="amp_r" label={tName('Release')} />
            <Show when={solo()}><K ctx={ctx} id="v_glide" label={tName('Glide')} /></Show>
            {props.side}
          </div>
        </Card>
        <Card title={tName('Hall')} color="#79b8fc">
          <div class="choir-params">
            <K ctx={ctx} id="fx_reverb" label={tName('Reverb')} />
            <K ctx={ctx} id="fx_rsize" label={tName('Decay')} />
            <K ctx={ctx} id="fx_out" label={t('b.sp.output')} />
          </div>
        </Card>
      </div>
    </div>
  );
}
