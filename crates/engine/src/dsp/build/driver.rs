//! The BUILD driver: where the song is inside a build, and how far each module has gone.
//!
//! Everything here is a pure function of the beat, so the build stays locked to the song when
//! the playhead moves or the tempo changes, and the same beat always gives the same amounts
//! whatever the block size.

/// The global rise shapes ([`super::params::CURVES`]): 0 → 0, 1 → 1, never decreasing.
pub const LINEAR: usize = 0;
pub const RISE: usize = 1;
pub const S: usize = 2;
pub const LATE: usize = 3;

/// `curve` applied to `x` (clamped to 0..1).
#[inline]
pub fn shape(curve: usize, x: f32) -> f32 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
    match curve {
        // slightly exponential: (e^(kx) - 1) / (e^k - 1) with e^k = 8
        RISE => (8f32.powf(x) - 1.0) / 7.0,
        S => x * x * (3.0 - 2.0 * x),
        // stays low (a fifth of the way at three quarters), then climbs hard
        LATE => {
            if x < 0.75 {
                0.2 * x / 0.75
            } else {
                let t = (x - 0.75) / 0.25;
                0.2 + 0.8 * t * t * (3.0 - 2.0 * t)
            }
        }
        _ => x,
    }
}

/// A module's curve choice ([`super::params::MOD_CURVES`]) resolved against the global one.
#[inline]
pub fn module_curve(own: usize, global: usize) -> usize {
    if own == 0 {
        global
    } else {
        own - 1
    }
}

/// How far a module has gone (0..1, before its knob): it waits until the build's progress
/// passes `entry` (0..0.9) and then follows `curve` over the rest of the build.
#[inline]
pub fn module_progress(progress: f32, entry: f32, curve: usize) -> f32 {
    let entry = entry.clamp(0.0, 0.9);
    let m = ((progress - entry) / (1.0 - entry)).clamp(0.0, 1.0);
    shape(curve, m)
}

/// Where the song is relative to a timed build.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Outside any build (no drop known, transport stopped, before the build or long after).
    Idle,
    /// Inside the build, before the gap.
    Build,
    /// The near-silent gap just before the drop.
    Gap,
    /// The bar after the drop, when kept tails ring on.
    Tails,
}

/// The timing of one Bars-mode build, all in beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub drop: f64,
    pub len: f64,
    pub bar: f64,
    pub gap: f64,
}

/// One sample's place in a [`Timeline`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub phase: Phase,
    /// 0 at the build's start, rising to 1 at the drop (0 outside the build). For a Down
    /// build this is already flipped: 1 at the start, falling to 0 at the drop.
    pub progress: f32,
}

impl Timeline {
    pub fn start(&self) -> f64 {
        self.drop - self.len
    }

    /// The beat where the build peaks (Up: the drop; Down: its start), where a Hit plays.
    pub fn peak(&self, down: bool) -> f64 {
        if down {
            self.start()
        } else {
            self.drop
        }
    }

    pub fn place(&self, beat: f64, down: bool) -> Place {
        let start = self.start();
        if beat >= start && beat < self.drop {
            let p = ((beat - start) / self.len) as f32;
            let progress = if down { 1.0 - p } else { p };
            // a falling build has no gap: it ends quietly anyway
            let phase = if !down && self.gap > 0.0 && beat >= self.drop - self.gap { Phase::Gap } else { Phase::Build };
            Place { phase, progress }
        } else if !down && beat >= self.drop && beat < self.drop + self.bar {
            Place { phase: Phase::Tails, progress: 0.0 }
        } else {
            Place { phase: Phase::Idle, progress: 0.0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_end_at_one_and_never_fall() {
        for c in 0..4 {
            assert_eq!(shape(c, 0.0), 0.0);
            assert!((shape(c, 1.0) - 1.0).abs() < 1e-6, "curve {c}");
            let mut last = 0.0;
            for i in 0..=1000 {
                let y = shape(c, i as f32 / 1000.0);
                assert!(y + 1e-6 >= last, "curve {c} falls at {i}");
                last = y;
            }
        }
        assert!(shape(LATE, 0.75) <= 0.2 + 1e-6, "Late stays low until the last quarter");
        assert!(shape(RISE, 0.5) < 0.5, "Rise starts slow");
        assert_eq!(shape(RISE, f32::NAN), 0.0);
    }

    #[test]
    fn modules_wait_for_their_entry() {
        assert_eq!(module_progress(0.25, 0.25, LINEAR), 0.0);
        assert!((module_progress(0.625, 0.25, LINEAR) - 0.5).abs() < 1e-6);
        assert_eq!(module_progress(1.0, 0.5, RISE), 1.0);
    }

    #[test]
    fn timeline_places_build_gap_and_tails() {
        let t = Timeline { drop: 64.0, len: 32.0, bar: 4.0, gap: 2.0 };
        assert_eq!(t.place(31.9, false).phase, Phase::Idle);
        let p = t.place(32.0, false);
        assert_eq!((p.phase, p.progress), (Phase::Build, 0.0));
        assert_eq!(t.place(62.0, false).phase, Phase::Gap);
        assert_eq!(t.place(64.0, false).phase, Phase::Tails);
        assert_eq!(t.place(64.0, false).progress, 0.0, "back to zero on the drop's first beat");
        assert_eq!(t.place(68.0, false).phase, Phase::Idle);
        let d = t.place(32.0, true);
        assert_eq!((d.phase, d.progress), (Phase::Build, 1.0));
        assert_eq!(t.place(63.0, true).phase, Phase::Build, "no gap when falling");
    }
}
