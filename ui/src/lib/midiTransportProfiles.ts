import type { AutoTarget, MidiAction, MidiActionConfig, MidiDevice } from '../api/types';

type Mapping = readonly [MidiAction, number];
export interface TransportProfile {
  id: 'nektar' | 'korg';
  name: string;
  /** A controller-role or combined MIDI port, never a partial USB product match. */
  port: RegExp;
  channel: number;
  controls: readonly Mapping[];
  /** Knobs and faders with one fixed meaning, any channel: links for every project (global links). */
  links?: readonly { cc: number; target: AutoTarget }[];
}

export const transportProfiles: readonly TransportProfile[] = [
  // USB Port Setup 000 / MIDI 1. Manufacturer setup instructions and CC facts:
  // https://support.nektartech.com/using-harrison-mixbus-or-ardour-with-impact/
  // https://github.com/Ardour/ardour/blob/master/share/midi_maps/Nektar_Impact_LX.map
  // (the transport row and the track − / + buttons send on channel 16 whatever the preset is).
  // The fader and the last pot are GM channel volume and pan in preset 1, as the user guide lists.
  { id: 'nektar', name: 'Nektar Impact LX+',
    port: /^(?:nektar )?impact lx(?:25|49|61|88) *(?:\+|plus)(?: midi\s*1(?: \(in\))?)?$/i,
    channel: 15, controls: [['loop', 102], ['rewind', 103], ['forward', 104], ['stop', 105], ['playPause', 106], ['record', 107], ['prevChannel', 109], ['nextChannel', 110]],
    links: [{ cc: 7, target: { kind: 'selChanVol' } }, { cc: 10, target: { kind: 'selChanPan' } }] },
  // nanoKONTROL2 CC mode, not the Mackie/DAW modes.
  // https://github.com/Ardour/ardour/blob/master/share/midi_maps/Korg_nanoKONTROL2.map
  { id: 'korg', name: 'Korg nanoKONTROL2',
    port: /^(?:korg )?nanokontrol2(?: slider\/knob| midi\s*1(?: \(in\))?)?$/i,
    channel: 0, controls: [['playPause', 41], ['stop', 42], ['record', 45], ['loop', 46]] },
];

const portName = (name: string) => name.trim().replace(/^\d+-\s*/, '')
  .replace(/\s+\d+:\d+$/, '').replace(/^.+?:\s*/, '').replace(/\s+/g, ' ');

function uniquePort(devices: MidiDevice[], pattern: RegExp) {
  const found = devices.filter(d => pattern.test(portName(d.name)));
  return found.length === 1 ? found[0] : undefined;
}

export const detectProfilePort = (devices: MidiDevice[], profile: TransportProfile) => uniquePort(devices, profile.port);

/** Akai documents this port role, but not a stable number+channel table for generic Note On. */
export const detectAkaiControlPort = (devices: MidiDevice[]) =>
  uniquePort(devices, /^(?:akai )?mpk mini (?:iv|mk\s*4) software control(?: port)?$/i);

/** User mappings win, both by action and by physical button. A profile only fills empty rows.
 *  `taken`: controls to leave alone (a parameter linked to one would go silent). */
export function applyTransportProfile(
  cfg: MidiActionConfig, profile: TransportProfile, device: MidiDevice, keyboard: MidiDevice | null,
  taken: (channel: number, cc: number) => boolean = () => false,
): MidiActionConfig {
  const input = device.id === keyboard?.id ? null : device;
  const bindings = [...cfg.bindings];
  for (const [action, number] of profile.controls) {
    if (taken(profile.channel, number) || bindings.some(b => b.action === action || ((b.device.id === device.id || b.device.name === device.name)
      && b.source.kind === 'cc' && b.source.channel === profile.channel && b.source.number === number))) continue;
    bindings.push({ action, device, source: { kind: 'cc', channel: profile.channel, number }, press: 'momentary' });
  }
  return { input, bindings };
}
