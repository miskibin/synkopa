import { Show } from 'solid-js';
import type { Channel } from '../api/types';
import { S } from '../state/store';
import { channelDevice, DeviceIcon } from './deviceIcons';
import { channelHint, channelIcon, InstIcon } from './instIcons';

/**
 * A Channel Rack row's icon: what it plays when its sample or names say so (Kick, Lead), else its
 * instrument's own icon (the Synthesizer's artwork, a plugin's outline), else the sample glyph.
 */
export function ChannelIcon(p: { c: Channel; size: number; deviceSize?: number }) {
  const src = (id: number) => S.project.sources.find(s => s.id === id);
  const dev = () => (channelHint(p.c, src) ? null : channelDevice(p.c));
  return (
    <Show when={dev()} fallback={<InstIcon id={channelIcon(p.c, src)} size={p.size} />}>
      {d => <DeviceIcon d={d()} size={p.deviceSize ?? p.size} />}
    </Show>
  );
}
