import { MB_RING } from '../api/types';
import { clamp } from './format';

/** How long a Music Box tine's fundamental rings (−60 dB), seconds: the engine's own law
 *  (`fundamental_t60` in `crates/engine/src/musicbox.rs`): long bass tines ring longest, and
 *  Ring scales the natural decay to 25..250 %. */
export function tineT60(f0: number, ringPct: number): number {
  const natural = 5 * Math.pow(180 / Math.max(20, f0), 0.35);
  const n = clamp((ringPct - MB_RING.min) / (MB_RING.max - MB_RING.min), 0, 1);
  return clamp(natural * (0.25 + 2.25 * n), 0.15, 12);
}
