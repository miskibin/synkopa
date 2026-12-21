//! The fader position mapping between the wire and the project.
//!
//! Synkopa stores mixer volumes as a **fader position** 0..1 (the engine's
//! `VOL_UNITY`, gain = 2·t³, so 0.7937 is 0 dB and 1.0 is +6 dB). The wire
//! carries the MCU 14-bit fader value. The mapping is two straight segments
//! anchored so the hardware's 0 dB detent ([`RAW_UNITY`]) writes unity and
//! the ends of the travel are the ends of the position range: bottom is
//! silence, top is +6 dB, and the printed detent reads true. It is the same
//! function in both directions, so a motorized write-back lands exactly
//! where the UI value says.

use crate::{RAW_MAX, RAW_UNITY};

/// Wire raw value → fader position.
pub fn raw_to_position(raw: u16, unity: f32) -> f32 {
    if raw <= RAW_UNITY {
        raw as f32 / RAW_UNITY as f32 * unity
    } else {
        unity + (raw - RAW_UNITY) as f32 / (RAW_MAX - RAW_UNITY) as f32 * (1.0 - unity)
    }
}

/// Fader position → wire raw value (inverse of [`raw_to_position`], rounded
/// to the nearest step; out-of-range and NaN positions clamp to the ends).
pub fn position_to_raw(pos: f32, unity: f32) -> u16 {
    let raw = if pos <= unity {
        pos / unity * RAW_UNITY as f32
    } else {
        RAW_UNITY as f32 + (pos - unity) / (1.0 - unity) * (RAW_MAX - RAW_UNITY) as f32
    };
    if raw.is_nan() {
        return 0;
    }
    raw.round().clamp(0.0, RAW_MAX as f32) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNITY: f32 = 0.7937; // the engine's VOL_UNITY

    #[test]
    fn anchors_pin_the_mapping() {
        assert_eq!(raw_to_position(0, UNITY), 0.0);
        assert_eq!(raw_to_position(RAW_UNITY, UNITY), 0.7937);
        assert_eq!(raw_to_position(RAW_MAX, UNITY), 1.0);
        assert_eq!(position_to_raw(0.0, UNITY), 0);
        assert_eq!(position_to_raw(0.7937, UNITY), RAW_UNITY);
        assert_eq!(position_to_raw(1.0, UNITY), RAW_MAX);
    }

    #[test]
    fn mapping_is_monotonic_and_round_trips_within_one_step() {
        let mut prev = -0.0f32;
        for raw in 0..=RAW_MAX {
            let pos = raw_to_position(raw, UNITY);
            assert!(pos >= prev, "position must not fall at raw {raw}");
            assert!((0.0..=1.0).contains(&pos));
            prev = pos;
            assert!((position_to_raw(pos, UNITY) as i32 - raw as i32).abs() <= 1, "round trip off by more than one step at raw {raw}");
        }
        // And the other way on the position grid.
        for i in 0..=512 {
            let pos = i as f32 / 512.0;
            let back = raw_to_position(position_to_raw(pos, UNITY), UNITY);
            assert!((back - pos).abs() < 0.0005, "round trip off at pos {pos}");
        }
    }

    #[test]
    fn out_of_range_positions_clamp() {
        assert_eq!(position_to_raw(-1.0, UNITY), 0);
        assert_eq!(position_to_raw(2.0, UNITY), RAW_MAX);
        assert_eq!(position_to_raw(f32::NAN, UNITY), 0);
    }
}
