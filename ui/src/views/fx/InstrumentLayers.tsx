import { createSignal, For, Show } from 'solid-js';
import type { Channel, NoteCable } from '../../api/types';
import { noteName } from '../../lib/pitch';
import { plain, S } from '../../state/store';
import { openMenu, type MenuItem } from '../../state/ui';
import { commit } from '../../state/edit';
import { addLayer, layerOps, disconnectLayer } from '../../state/instrumentPatch';
import { audition, setChannel, selectChannel } from '../../state/pattern';
import { instrumentItems } from '../patternShared';
import { showChannelWindow } from '../ChannelWindow';

export function InstrumentLayers(props: { root: Channel }) {
  const members = () => [props.root, ...(S.project.channels ?? []).filter(c => c.id !== props.root.id && c.func?.layer?.input === props.root.id)];
  const [linking, setLinking] = createSignal(false);
  const available = () => (S.project.channels ?? []).filter(c => !c.func?.layer && !c.frozen && !c.midiOut);
  const connect = (c: Channel) => {
    const z = props.root.func?.layer;
    if (!z || c.func?.layer || members().length >= 8) return;
    setLinking(false);
    void commit(layerOps(c, props.root.id, z.bus), 'Connect instrument to Patcher');
  };
  function add(e: MouseEvent) {
    const pick = (p: Parameters<typeof addLayer>[1]) => addLayer(props.root, p);
    const samples: MenuItem[] = S.project.sources.map(s => ({ t: 'item', label: s.name, act: () => pick({ kind: 'sample', source: s.id }) }));
    openMenu(e.clientX, e.clientY, [...(samples.length ? [{ t: 'sub' as const, label: 'Project samples', items: samples }] : []), ...instrumentItems(pick)]);
  }
  return <section class="iplayer" onKeyDown={e => { if (e.key === 'Escape') { if (!linking()) return; setLinking(false); } e.stopPropagation(); }}>
      <button class="smallbtn" disabled={members().length >= 8} onClick={add}>+ Instrument</button>
      <button class={['smallbtn',{on:linking()}]} disabled={!available().length || members().length >= 8}
        title="Click or drag to connect an existing channel to this bus" draggable="true"
        onDragStart={e => { e.dataTransfer?.setData('application/x-synkopa-note', String(props.root.id)); setLinking(true); }}
        onDragEnd={() => setLinking(false)} onClick={() => setLinking(!linking())}>MIDI out</button>
      <button class="smallbtn" onClick={() => { selectChannel(props.root.id); audition(props.root.id, 64, .82, true); }}>Play layers</button>
      <span class="patchhint" title={props.root.name}>{members().length}/8</span>
    <Show when={linking()}>
      <div class="patchbar iptargets">
        <span>Route channel to this bus</span>
        <For each={available()}>{c => <button class="smallbtn" onClick={() => connect(c)}
          onDragOver={e => { if (e.dataTransfer?.types.includes('application/x-synkopa-note')) e.preventDefault(); }}
          onDrop={e => { e.preventDefault(); if (e.dataTransfer?.getData('application/x-synkopa-note') === String(props.root.id)) connect(c); }}
        >{c.name}</button>}</For>
      </div>
    </Show>
  </section>;
}

export function LayerInspector(props: { channel: Channel }) {
  return <section onKeyDown={e => e.stopPropagation()}>
    <For each={[props.channel]}>{c => {
      const z = () => c.func!.layer!;
      const field = (key: Exclude<keyof NoteCable,'input'|'bus'>, label: string, lo: number, hi: number) =>
        <input aria-label={c.name + ' ' + label} type="number" min={lo} max={hi} value={z()[key]}
          title={key.startsWith('key') ? noteName(z()[key]) : label}
          onChange={e => {
            const v = e.currentTarget.valueAsNumber;
            if (Number.isInteger(v) && v >= lo && v <= hi) setChannel(c, { func: { ...plain(c.func!), layer: { ...plain(z()), [key]: v } } }, 'Edit note cable');
            else e.currentTarget.value = String(z()[key]);
          }} />;
      const name = () => c.kind === 'synth' ? c.synth.preset || c.name : c.kind === 'plugin' ? c.plugin.name : c.name;
      return <>
      <div class="iprow iphead"><span>Note input</span><span>Instrument</span><span>Keys</span><span>Velocity</span><span>Semitones</span><span>Level</span></div>
      <div class="iprow" data-edit-layer={c.id}>
        <span class="ipwire">{c.id === z().input ? 'MIDI' : '•'}<i /></span>
        <button class="smallbtn ipname" title={S.fxErrors[c.id] || 'Open instrument'} onClick={() => showChannelWindow(c.id)}>{S.fxErrors[c.id] ? '⚠ ' : ''}{name()}</button>
        <span>{field('keyLo','Low key',0,z().keyHi)} – {field('keyHi','High key',z().keyLo,127)}
          <small>{noteName(z().keyLo)} – {noteName(z().keyHi)}</small></span>
        <span>{field('velLo','Low velocity',1,z().velHi)} – {field('velHi','High velocity',z().velLo,127)}</span>
        <span>{field('transpose','Transpose',-48,48)}</span>
        <input type="range" min="0" max="1" step=".01" aria-label={c.name + ' level'} value={c.vol} onChange={e => setChannel(c,{vol:e.currentTarget.valueAsNumber},'Layer level')} />
        <button class={['smallbtn',{on:c.mute}]} aria-pressed={c.mute ? 'true' : 'false'} title="Mute layer" onClick={() => setChannel(c,{mute:!c.mute},'Mute layer')}>M</button>
        <button class="smallbtn" disabled={c.id === z().input} title="Disconnect note cable and keep the channel" onClick={() => disconnectLayer(c)}>×</button>
      </div></>;
    }}</For>
  </section>;
}
