//! Pump: tempo-synced ducking (the "sidechain pump" without a sidechain), Kickstart-style. One
//! curve repeats every Length (1/8 … 1 bar, locked to the song's beat); Mix sets how deep it
//! ducks. It is Warp's volume map with a front panel: the curves are Warp map points
//! ([`WarpSlot`]) evaluated by the same code, and the gain moves with Warp's smoothing.
//!
//! ```text
//!  in ── × g ── out          g = 1 + (curve(phase') − 1) · mix,  smoothed over ~1 ms
//!                            phase = (beat / Length) mod 1,  phase' = slope remap of phase
//! ```
//!
//! * Slope moves the end of a curve's active part (its *knee*) earlier or later, so a duck
//!   fits a short or a long kick: the phase is remapped piecewise-linearly so the knee lands
//!   at `knee · 2^(slope · 1.5)` (clamped), the curve's shape on both sides kept.
//! * Zero latency; no memory beyond the smoother (a stopped transport passes the input, the
//!   gain gliding back to 1).

use crate::model::{AutoPoint, WarpSlot};
use crate::processor::{ParamBlock, ProcessCtx, Processor, METERS};

/// Order of the parameter list in `catalog::params(FxKind::Pump)`.
pub mod idx {
    pub const CURVE: usize = 0;
    pub const LEN: usize = 1;
    pub const MIX: usize = 2;
    pub const SLOPE: usize = 3;
    pub const COUNT: usize = 4;
}

pub const LENGTHS: [&str; 4] = ["1/8", "1/4", "1/2", "1/1"];
pub const LENGTH_BEATS: [f64; 4] = [0.5, 1.0, 2.0, 4.0];
pub const CURVE_NAMES: [&str; 16] = [
    "Punch",
    "Dip",
    "Classic",
    "Smooth",
    "Linear",
    "Late",
    "Tight",
    "Wide",
    "Sub",
    "Sub hold",
    "Trim",
    "Trim fade",
    "Suck",
    "Swell",
    "Pulse",
    "Bounce",
];
/// Gain smoothing, seconds: long enough that a gate curve's edge does not click.
const SMOOTH_S: f32 = 0.001;

/// One of the 16 curves: Warp map points over one cycle (`t` 0..1), its group, and where its
/// active part ends (`knee`, the point Slope moves).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PumpCurve {
    pub name: String,
    /// Sidechain, Sub bass, Kick trim, Reverse, Rhythm.
    pub group: String,
    pub knee: f64,
    pub points: Vec<AutoPoint>,
}

/// The curves, in button order: `src/pump_curves.json` (the UI's mock reads the same file).
/// Two rows of eight, grouped the way Kickstart 2 lays them out: 8 sidechain, 2 sub bass
/// (slower fade-up, down again before the next kick), 2 kick trim (keep the hit, cut the tail),
/// 2 reverse (duck after the beat, swell into the next) and 2 rhythm.
pub fn curves() -> Vec<PumpCurve> {
    serde_json::from_str(include_str!("../pump_curves.json")).expect("pump_curves.json is valid")
}

/// Where the knee moves for `slope` −1..1 (×2^±1.5), kept inside the cycle.
pub fn knee_at(knee: f64, slope: f64) -> f64 {
    (knee * 2f64.powf(slope.clamp(-1.0, 1.0) * 1.5)).clamp(0.02, 0.95)
}

/// The curve's phase for `phase` 0..1 with the knee moved from `knee` to `to`.
#[inline]
pub fn remap(phase: f64, knee: f64, to: f64) -> f64 {
    if phase < to {
        phase * knee / to
    } else {
        knee + (phase - to) * (1.0 - knee) / (1.0 - to).max(1e-9)
    }
}

/// Gain 0..1 of curve `c` at `phase` with `slope` (the shared Warp map evaluation).
pub fn curve_gain(slot: &WarpSlot, knee: f64, phase: f64, slope: f64) -> f32 {
    let x = remap(phase.clamp(0.0, 1.0), knee, knee_at(knee, slope));
    slot.value_at(x, 0.0).clamp(0.0, 1.0)
}

#[derive(Default)]
pub struct Pump {
    sr: f32,
    p: [f32; idx::COUNT],
    have: bool,
    /// Built in `prepare` (off the audio thread).
    slots: Vec<(WarpSlot, f64)>,
    gain: f32,
    m_phase: f32,
    m_gain: f32,
}

impl Pump {
    fn choice(&self, i: usize, n: usize) -> usize {
        (self.p[i].round().max(0.0) as usize).min(n - 1)
    }
}

impl Processor for Pump {
    fn prepare(&mut self, sr: f32, _max_block: usize) {
        self.sr = sr;
        self.slots = curves().into_iter().map(|c| (WarpSlot { name: c.name, points: c.points }, c.knee)).collect();
        self.gain = 1.0;
        self.m_phase = -1.0;
    }

    fn set_params(&mut self, pb: &ParamBlock) {
        self.p.copy_from_slice(&pb.values[..idx::COUNT]);
        self.have = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &ProcessCtx) {
        if self.slots.is_empty() || !self.have {
            return;
        }
        let k = super::warp::coef(self.sr, SMOOTH_S * 1000.0);
        let mix = (self.p[idx::MIX] / 100.0).clamp(0.0, 1.0);
        let slope = (self.p[idx::SLOPE] / 100.0).clamp(-1.0, 1.0) as f64;
        let len = LENGTH_BEATS[self.choice(idx::LEN, LENGTH_BEATS.len())];
        let (slot, knee) = &self.slots[self.choice(idx::CURVE, self.slots.len())];
        let bpm = if ctx.bpm > 1.0 { ctx.bpm } else { 120.0 };
        let bps = bpm / 60.0 / self.sr as f64;
        let mut phase = 0.0;
        for i in 0..l.len() {
            let target = if ctx.playing {
                phase = (ctx.beat + i as f64 * bps).rem_euclid(len) / len;
                1.0 + (curve_gain(slot, *knee, phase, slope) - 1.0) * mix
            } else {
                1.0
            };
            self.gain += (target - self.gain) * k;
            l[i] *= self.gain;
            r[i] *= self.gain;
        }
        self.m_phase = if ctx.playing { phase as f32 } else { -1.0 };
        self.m_gain = self.gain;
    }

    fn reset(&mut self) {
        self.gain = 1.0;
    }

    fn tail_samples(&self) -> Option<usize> {
        Some(0)
    }

    fn meters(&self, out: &mut [f32; METERS]) {
        out[0] = self.m_phase;
        out[1] = self.m_gain;
    }
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
