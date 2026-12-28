import { createMemo, createRoot, Show } from 'solid-js';
import type { Channel, Id } from '../api/types';
import { S } from '../state/store';
import { channelDevice, DeviceIcon } from './deviceIcons';
import { channelHint, channelIcon, InstIcon } from './instIcons';

/** An Instrument Track owns one icon across all three views, even when the channel
 * would normally show device artwork or a different channel shares the insert. */
export const instrumentIcons = createRoot(() => createMemo(() => {
  const icons = new Map<Id, string>();
  const linked = S.project.tracks.filter(t => t.instrumentChannel != null);
  if (linked.length) {
    const channels = new Map(S.project.channels?.map(c => [c.id, c]));
    for (const t of linked) {
      const c = channels.get(t.instrumentChannel!);
      if (c) icons.set(c.id, t.icon ?? channelIcon(c));
    }
  }
  return icons;
}));

/**
 * A Channel Rack row's icon: what it plays when its sample or names say so (Kick, Lead), else its
 * instrument's own icon (the Synthesizer's artwork, a plugin's outline), else the sample glyph.
 */
export function ChannelIcon(p: { c: Channel; size: number; deviceSize?: number }) {
  const src = (id: number) => S.project.sources.find(s => s.id === id);
  const linked = () => instrumentIcons().get(p.c.id);
  const dev = () => (linked() || channelHint(p.c, src) ? null : channelDevice(p.c));
  return (
    <Show when={dev()} fallback={<InstIcon id={linked() ?? channelIcon(p.c, src)} size={p.size} />}>
      {d => <DeviceIcon d={d()} size={p.deviceSize ?? p.size} />}
    </Show>
  );
}
