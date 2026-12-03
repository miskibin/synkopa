import type { Id, Op } from '../api/types';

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
