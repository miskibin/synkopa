//! Pump: ducking from a drawn curve, Kickstart-style. Mix sets how deep it ducks. It is Warp's
//! volume map with a front panel: the curves are Warp map points ([`WarpSlot`]) evaluated by the
//! same code, and the gain moves with Warp's smoothing.
//!
//! ```text
//!  in ─┬───────────── × g ─────────────┬─ out     g = 1 + (curve(phase') − 1) · mix · band amount
//!      └─ LR4 ─┬─ low  × g_lo ─┐       │          (Bands: Split — the high band its own amount)
//!              └─ high × g_hi ─┴─ (+) ─┘
//! ```
//!
//! * **Trigger.** *Sync*: the curve repeats every Length, locked to the song's beat. *Audio*: a
//!   transient in the sidechain (`Fx.key`, or the effect's own input without one) starts the curve
//!   once; *MIDI*: a note-on of a channel routed to the sidechain insert starts it at its exact
//!   sample ([`Processor::note_ons`]). A one-shot runs one Length, then the gain returns to 1; a new
//!   trigger restarts it. The audio detector is a peak follower (10 ms release) with a threshold,
//!   6 dB of hysteresis (it re-arms only after falling that far below) and a hold-off.
//! * **Slope** moves the end of a curve's active part (its *knee*) earlier or later, so a duck
//!   fits a short or a long kick: the phase is remapped piecewise-linearly so the knee lands at
//!   `knee · 2^(slope · 1.5)` (clamped), the curve's shape on both sides kept.
//! * **Bands: Split** ducks the low band (under the crossover) by Low and the high band by High;
//!   the LR4 bands sum flat (an all-pass). Switching it crossfades over 10 ms.
//! * Zero latency. Sync with a stopped transport passes the input, the gain gliding back to 1;
//!   Audio and MIDI keep listening.

use super::xover::Lr4;
use crate::model::{AutoPoint, WarpSlot};
use crate::processor::{ParamBlock, ProcessCtx, Processor, METERS};

/// Order of the parameter list in `catalog::params(FxKind::Pump)`.
pub mod idx {
    pub const CURVE: usize = 0;
    pub const LEN: usize = 1;
    pub const MIX: usize = 2;
    pub const SLOPE: usize = 3;
    pub const TRIG: usize = 4;
    pub const THR: usize = 5;
    pub const HOLD: usize = 6;
    pub const SPLIT: usize = 7;
    pub const XOVER: usize = 8;
    pub const LO: usize = 9;
    pub const HI: usize = 10;
    pub const COUNT: usize = 11;
}

pub const TRIGGERS: [&str; 3] = ["Sync", "Audio", "MIDI"];
pub const SPLITS: [&str; 2] = ["Full", "Split"];
/// Most note-ons one block carries to the effect (the rest of a block that dense is dropped).
pub const MAX_NOTE_ONS: usize = 64;
/// Split crossfade, seconds.
const SPLIT_XF_S: f32 = 0.01;
/// Where the crossover rests while Split is off, Hz: so low that the band path is the input to
/// within a few degrees of phase above 30 Hz, so the full-band and band paths crossfade without
/// a notch. Turning Split on glides the crossover from here to its frequency (and back).
const XO_PARK: f32 = 5.0;
/// The crossover's glide: the whole way from `XO_PARK` to 1 kHz, seconds.
const XO_GLIDE_S: f32 = 0.05;
/// Detector release, seconds.
const DET_REL_S: f32 = 0.01;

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
    /// smoothed gains: the full band / the low band, and the high band
    gain: f32,
    gain_hi: f32,
    /// 0 = full band, 1 = split (ramps on a change)
    xs: f32,
    xo: [Lr4; 2],
    /// the crossover's frequency now (gliding to the parameter, or parked)
    xo_cur: f32,
    /// one-shot: samples since the trigger, `None` = idle (gain 1)
    shot: Option<f64>,
    det: f32,
    armed: bool,
    since: f64,
    /// note-on offsets for the next block (MIDI trigger), sorted
    /// (capacity `MAX_NOTE_ONS`, from `prepare`: filling it never allocates)
    notes: Vec<u32>,
    m_phase: f32,
    m_gain: f32,
    m_gain_hi: f32,
    m_level: f32,
    m_trigs: f32,
    keyed: bool,
}

impl Pump {
    fn choice(&self, i: usize, n: usize) -> usize {
        (self.p[i].round().max(0.0) as usize).min(n - 1)
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], key: Option<&[f32]>, ctx: &ProcessCtx) {
        if self.slots.is_empty() || !self.have {
            return;
        }
        let sr = self.sr;
        let k = super::warp::coef(sr, SMOOTH_S * 1000.0);
        let mix = (self.p[idx::MIX] / 100.0).clamp(0.0, 1.0);
        let slope = (self.p[idx::SLOPE] / 100.0).clamp(-1.0, 1.0) as f64;
        let len = LENGTH_BEATS[self.choice(idx::LEN, LENGTH_BEATS.len())];
        let trig = self.choice(idx::TRIG, TRIGGERS.len());
        let split = self.choice(idx::SPLIT, SPLITS.len()) == 1;
        let (lo, hi) = ((self.p[idx::LO] / 100.0).clamp(0.0, 1.0), (self.p[idx::HI] / 100.0).clamp(0.0, 1.0));
        let thr = 10f32.powf(self.p[idx::THR].clamp(-80.0, 0.0) / 20.0);
        let rearm = thr * 0.5;
        let bpm = if ctx.bpm > 1.0 { ctx.bpm } else { 120.0 };
        let bps = bpm / 60.0 / sr as f64;
        let len_s = len / bps; // samples in one Length
        let hold_s = (self.p[idx::HOLD].clamp(5.0, 1000.0) * 0.001 * sr) as f64;
        let rel = (-1.0 / (DET_REL_S * sr)).exp();
        let xs_step = 1.0 / (SPLIT_XF_S * sr);
        let xf = self.p[idx::XOVER].clamp(30.0, 2000.0);
        let glide = (1000.0 / XO_PARK).ln() / (XO_GLIDE_S * sr / 32.0);
        let n_notes = self.notes.len();
        let mut note = 0;
        let (slot, knee) = &self.slots[self.choice(idx::CURVE, self.slots.len())];
        let knee = *knee;
        let mut phase = -1.0;
        let mut level = 0f32;
        // the source's peak this block, for the display (the kick drawn beside the bass)
        let key_pk = key.map(|kk| kk[..l.len()].iter().fold(0f32, |m, x| m.max(x.abs())));
        for i in 0..l.len() {
            // where in the curve: the song's beat (Sync) or the time since the last trigger
            let c = match trig {
                0 => {
                    self.shot = None;
                    if ctx.playing {
                        phase = (ctx.beat + i as f64 * bps).rem_euclid(len) / len;
                        Some(phase)
                    } else {
                        phase = -1.0;
                        None
                    }
                }
                _ => {
                    let mut fire = false;
                    if trig == 1 {
                        let x = match key {
                            Some(kk) => kk[i].abs(),
                            None => 0.5 * (l[i] + r[i]).abs(),
                        };
                        self.det = if x > self.det { x } else { self.det * rel };
                        level = level.max(self.det);
                        if self.det < rearm {
                            self.armed = true;
                        }
                        // a crossing counts once: inside the hold-off it is spent, not saved for later
                        if self.armed && self.det >= thr {
                            self.armed = false;
                            fire = self.since >= hold_s;
                        }
                    } else {
                        while note < n_notes && self.notes[note] as usize <= i {
                            if self.notes[note] as usize == i {
                                fire = true;
                            }
                            note += 1;
                        }
                    }
                    self.since += 1.0;
                    if fire {
                        self.shot = Some(0.0);
                        self.since = 0.0;
                        self.m_trigs += 1.0;
                    }
                    match self.shot {
                        Some(t) if t < len_s => {
                            self.shot = Some(t + 1.0);
                            phase = t / len_s;
                            Some(phase)
                        }
                        _ => {
                            self.shot = None;
                            phase = -1.0;
                            None
                        }
                    }
                }
            };
            let cv = c.map(|ph| curve_gain(slot, knee, ph, slope)).unwrap_or(1.0);
            let duck = (cv - 1.0) * mix;
            let (t_lo, t_hi) = if split { (1.0 + duck * lo, 1.0 + duck * hi) } else { (1.0 + duck, 1.0 + duck) };
            self.gain += (t_lo - self.gain) * k;
            self.gain_hi += (t_hi - self.gain_hi) * k;
            // Split on: crossfade into the band path at the parked crossover (where it is the input),
            // then glide the crossover up; off: glide down first, then crossfade back out
            if i % 32 == 0 {
                let want = if split && self.xs >= 1.0 { xf } else { XO_PARK };
                if self.xo_cur != want && self.xs > 0.0 {
                    let lr = (want / self.xo_cur).ln();
                    let st = lr.clamp(-glide, glide);
                    self.xo_cur = if (lr - st).abs() < 1e-6 { want } else { self.xo_cur * st.exp() };
                    for x in &mut self.xo {
                        x.set(self.xo_cur as f64, sr as f64);
                    }
                }
            }
            let target_xs = if split || self.xo_cur > XO_PARK * 1.001 { 1.0 } else { 0.0 };
            if self.xs != target_xs {
                if self.xs == 0.0 {
                    // the band path starts from rest, at the parked crossover
                    self.xo_cur = XO_PARK;
                    for x in &mut self.xo {
                        x.clear();
                        x.set(XO_PARK as f64, sr as f64);
                    }
                }
                self.xs = if target_xs > 0.5 { (self.xs + xs_step).min(1.0) } else { (self.xs - xs_step).max(0.0) };
            }
            if self.xs > 0.0 {
                let (g_lo, g_hi, w) = (self.gain as f64, self.gain_hi as f64, self.xs as f64);
                for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                    let (a, b) = self.xo[c].split(*x as f64);
                    let bands = a * g_lo + b * g_hi;
                    *x = (*x as f64 * self.gain as f64 * (1.0 - w) + bands * w) as f32;
                }
            } else {
                l[i] *= self.gain;
                r[i] *= self.gain;
            }
        }
        self.notes.clear();
        self.m_phase = phase as f32;
        self.m_gain = self.gain;
        self.m_gain_hi = self.gain_hi;
        self.m_level = match key_pk {
            Some(pk) => 20.0 * pk.max(1e-6).log10(),
            None if trig == 1 => 20.0 * level.max(1e-6).log10(),
            None => -120.0,
        };
        self.keyed = key.is_some();
    }
}

impl Processor for Pump {
    fn prepare(&mut self, sr: f32, _max_block: usize) {
        self.sr = sr;
        self.slots = curves().into_iter().map(|c| (WarpSlot { name: c.name, points: c.points }, c.knee)).collect();
        self.gain = 1.0;
        self.gain_hi = 1.0;
        self.m_phase = -1.0;
        self.xo_cur = XO_PARK;
        self.armed = true;
        self.since = f64::MAX / 2.0;
        self.notes = Vec::with_capacity(MAX_NOTE_ONS);
    }

    fn set_params(&mut self, pb: &ParamBlock) {
        self.p.copy_from_slice(&pb.values[..idx::COUNT]);
        self.have = true;
    }

    fn note_ons(&mut self, offsets: &[u32]) {
        self.notes.clear();
        let n = offsets.len().min(self.notes.capacity());
        self.notes.extend_from_slice(&offsets[..n]);
        self.notes.sort_unstable();
        // a chord or stacked layers are one onset
        self.notes.dedup();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &ProcessCtx) {
        self.run(l, r, None, ctx);
    }

    fn process_keyed(&mut self, l: &mut [f32], r: &mut [f32], key: &[f32], ctx: &ProcessCtx) {
        self.run(l, r, Some(key), ctx);
    }

    fn reset(&mut self) {
        self.gain = 1.0;
        self.gain_hi = 1.0;
        self.shot = None;
        self.det = 0.0;
        self.armed = true;
        self.since = f64::MAX / 2.0;
        self.notes.clear();
        for x in &mut self.xo {
            x.clear();
        }
    }

    fn runs_in_silence(&self, _keyed: bool) -> bool {
        // its duck follows the beat (Sync) or another track (Audio, MIDI), not its own input
        true
    }

    fn tail_samples(&self) -> Option<usize> {
        // following a kick, it must keep listening (and run a started duck out) while its own
        // input is silent: a bass that enters just after a kick is still ducked
        if self.choice(idx::TRIG, TRIGGERS.len()) > 0 {
            None
        } else {
            // the crossover's state settles within a few ms; the gain has no memory worth keeping
            Some((self.sr * 0.02) as usize)
        }
    }

    fn meters(&self, out: &mut [f32; METERS]) {
        out[0] = self.m_phase;
        out[1] = self.m_gain;
        out[2] = self.m_gain_hi;
        out[3] = self.m_level;
        out[4] = self.m_trigs;
        out[5] = if self.keyed { 1.0 } else { 0.0 };
    }
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
