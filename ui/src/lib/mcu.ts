/**
 * The Mackie Control (MCU) wire facts the browser side mirrors from `crates/mcu`: the fader
 * position mapping and the note numbers the mock's little surface emulation speaks. The Rust
 * codec computes positions in f32, TS in f64 — the last bits can differ, so tests compare
 * positions with a tolerance and never assert raw round-trips across the two.
 */
import { VOL_UNITY } from '../api/types';

/** Fader raw value of the 0 dB detent; the mapping anchors unity here (crates/mcu `RAW_UNITY`). */
export const MCU_RAW_UNITY = 0x2000;
/** Fader raw value at the top of travel. */
export const MCU_RAW_MAX = 0x3fff;

/** Wire raw 14-bit fader value → the project's fader position (crates/mcu `raw_to_position`). */
export function rawToPosition(raw: number, unity: number = VOL_UNITY): number {
  if (raw <= MCU_RAW_UNITY) return (raw / MCU_RAW_UNITY) * unity;
  return unity + ((raw - MCU_RAW_UNITY) / (MCU_RAW_MAX - MCU_RAW_UNITY)) * (1 - unity);
}

/** Fader position → wire raw value, rounded to the nearest step (crates/mcu `position_to_raw`). */
export function positionToRaw(pos: number, unity: number = VOL_UNITY): number {
  const raw =
    pos <= unity
      ? (pos / unity) * MCU_RAW_UNITY
      : MCU_RAW_UNITY + ((pos - unity) / (1 - unity)) * (MCU_RAW_MAX - MCU_RAW_UNITY);
  if (Number.isNaN(raw)) return 0;
  return Math.max(0, Math.min(MCU_RAW_MAX, Math.round(raw)));
}

/** Note numbers of the buttons the v1 surface uses, on MIDI channel 0 (crates/mcu `Button`). */
export const MCU_NOTES = {
  recBase: 0x00,
  soloBase: 0x08,
  muteBase: 0x10,
  selectBase: 0x18,
  bankLeft: 0x2e,
  bankRight: 0x2f,
  channelLeft: 0x30,
  channelRight: 0x31,
  stop: 0x5d,
  play: 0x5e,
  record: 0x5f,
} as const;

/** Strips on the surface; the master fader rides the ninth (pitch bend channel 8). */
export const MCU_STRIPS = 8;
