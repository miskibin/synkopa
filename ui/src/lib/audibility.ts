import type { Channel, Id, Op, Track } from '../api/types';

/** A mirrored solo is enforced by the lane, so clips using other channels still play. A pattern
 *  played by itself (`patternAlone`) has no lanes: there it filters the rack like any other solo. */
export function channelSoloActive(channels: readonly Channel[], tracks: readonly Track[], patternAlone = false) {
  return channels.some(c => c.solo && (patternAlone || !tracks.some(t => t.solo && t.instrumentChannel === c.id)));
}

/** `track_audible_with`: not muted, and soloed while any track is. */
export function trackAudible(tracks: readonly Track[], index: number) {
  const tr = tracks[index];
  return !!tr && !tr.muted && (tr.solo || !tracks.some(t => t.solo));
}

type SoloTarget = { id: Id; solo: boolean };

/** A dark light joins an existing solo, or simply unmutes if nothing is soloed. */
export function toggleLight(audible: boolean, anySolo: boolean) {
  return { muted: audible, solo: !audible && anySolo };
}

/** Solo exclusively, or release the sole solo. Only the newly soloed target needs unmuting. */
export function exclusiveSoloOps<T extends SoloTarget>(
  targets: readonly T[], target: T, put: (item: T, solo: boolean, index: number) => Op | null,
): Op[] {
  const enable = !target.solo || targets.some(item => item.id !== target.id && item.solo);
  return targets.flatMap((item, index) => {
    const solo = enable && item.id === target.id;
    if (!!item.solo === solo) return [];
    const op = put(item, solo, index);
    return op ? [op] : [];
  });
}
