// FL Studio's Cut / Cut by (Channel settings ▸ Miscellaneous) for sampler channels, as the engine's
// `SamplerState::set_cut` / `set_cut_by` keep them: a note of a channel whose Cut is N silences the
// channels whose Cut by is N. An absent `cutBy` is "the same as Cut" (linked), which is how every
// project from before the two were apart plays: a group that chokes itself and the rest of the group.
import type { SamplerState } from '../api/types';

type Cut = Pick<SamplerState, 'cut' | 'cutBy'>;

/** The group whose notes silence this channel. */
export const cutByOf = (s: Cut): number => s.cutBy ?? s.cut;

/** The patch for a new Cut: a Cut by that was the same group follows it (stays linked). */
export function withCut(s: Cut, cut: number): Cut {
  return { cut, cutBy: s.cutBy === undefined || s.cutBy === s.cut ? undefined : s.cutBy };
}

/** The patch for a new Cut by: the same group as Cut is stored linked (absent). */
export function withCutBy(s: Cut, by: number): Cut {
  return { cut: s.cut, cutBy: by === s.cut ? undefined : by };
}

/** Whether the channel takes part in any cut (the Functions tab's light). */
export const cutActive = (s: Cut): boolean => s.cut > 0 || cutByOf(s) > 0;
