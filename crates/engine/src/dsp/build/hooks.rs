//! Where Build's Pump, Motion and Stutter modules plug into the suite's shared engines.
//!
//! The approved suite plan has these three run on engines other devices own, so the sound is the
//! same everywhere and nothing is written twice: Pump on Contour's pump engine, Motion (phaser,
//! flanger, chorus) on Gyre's engines, Stutter (slices, tape stop, the half-time fake drop) on
//! Contour's time engine. Those engines do not exist yet. Build already works out everything
//! each module should do at every sample (the targets below, from its BUILD amount, entry,
//! curve and detail controls) and calls its slot at the right place in the chain:
//!
//! ```text
//! Sweep ─ Crush ─ Stutter ─ Pitch ─ Pump ─ Motion ─ Space ─ Width ─ Glue
//!                                  (Pump can also sit after Space)
//! ```
//!
//! Until an engine arrives its slot passes the sound through unchanged, so presets that use the
//! module play without it. Wiring an engine in means filling in that slot's `prepare`, `tick`
//! and `reset` (and `latency_samples` for Stutter, which the design gives 2 samples); nothing
//! else in Build changes. The targets also feed Build's meters, so the lanes on its panel move
//! before the sound does.

/// What Pump should do at one sample. Depth 0 = off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PumpTargets {
    /// 0..1: how deep the volume dips.
    pub depth: f32,
    /// Length of one pump, beats (1/4 note = 1.0, down to 1/32 = 0.125 at the top).
    pub rate_beats: f64,
    /// 0..1: how far it also swings left and right at the same rate.
    pub pan: f32,
    /// 0 smooth pump, 1 hard gate, 2 tremolo (see `params::PUMP_SHAPES`).
    pub shape: usize,
    /// Pump only above the low end.
    pub highs_only: bool,
}

/// What Motion should do at one sample. Mix 0 = off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionTargets {
    /// 0..0.4: wet share.
    pub mix: f32,
    /// LFO rate, Hz (0.2 → 4 Hz as it rises), or, with `sync`, beats per cycle.
    pub rate: f32,
    pub sync: bool,
    /// 0..1: sweep depth.
    pub depth: f32,
    /// 0 phaser, 1 flanger, 2 chorus (see `params::MOTION_TYPES`).
    pub kind: usize,
}

/// What Stutter should do at one sample. `slice_beats` 0 = off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StutterTargets {
    /// Length of the repeated slice, beats: 1/4 note (1.0) down to 1/64 (0.0625) at the drop.
    pub slice_beats: f64,
    /// 0..1 through the tape stop (1 = stopped), 0 when there is none.
    pub tape: f32,
    /// Play every second slice backwards.
    pub reverse: bool,
    /// This sample is in the half-time fake-drop bar.
    pub half_time: bool,
    /// Beat the current slices are counted from (the start of the stutter), for the time map.
    pub from_beat: f64,
}

/// Pump's slot (Contour's pump engine).
#[derive(Clone, Copy, Debug, Default)]
pub struct PumpSlot;

impl PumpSlot {
    pub fn prepare(&mut self, _sr: f32) {}
    /// One frame at `beat`. Passes the sound through until Contour's engine is wired in.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], _t: &PumpTargets, _beat: f64) -> [f32; 2] {
        x
    }
    pub fn reset(&mut self) {}
}

/// Motion's slot (Gyre's phaser, flanger and chorus engines).
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionSlot;

impl MotionSlot {
    pub fn prepare(&mut self, _sr: f32) {}
    /// One frame at `beat`. Passes the sound through until Gyre's engines are wired in.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], _t: &MotionTargets, _beat: f64) -> [f32; 2] {
        x
    }
    pub fn reset(&mut self) {}
}

/// Stutter's slot (Contour's time engine).
#[derive(Clone, Copy, Debug, Default)]
pub struct StutterSlot;

impl StutterSlot {
    pub fn prepare(&mut self, _sr: f32) {}
    /// One frame at `beat`. Passes the sound through until Contour's engine is wired in.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], _t: &StutterTargets, _beat: f64) -> [f32; 2] {
        x
    }
    pub fn reset(&mut self) {}
    /// Extra delay the engine adds (the design: 2 samples while Stutter is on).
    pub fn latency_samples(&self) -> usize {
        0
    }
}
