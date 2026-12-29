//! One synth voice and its building blocks: envelope, state-variable filter, 2× oversampled
//! waveshaper. Everything here runs on the audio thread: no allocation, no locks.

use std::f32::consts::{FRAC_PI_4, PI, SQRT_2};
use std::ops::Range;

use wide::f32x4;

use super::analog::{self, Analog};
use super::params::{ix, Patch, DEST_SCALE, SLOTS};
use super::simd::{self, from_lanes, load, store, to_lanes, Analog4, Coef4, Col, Spot, VECS};
use super::tables::{self, Bank, Table, HB_TAPS, SAW, SINE, SQUARE, WIN};
use super::CHUNK;
use crate::dsp::saturate_tanh;
use crate::keys::{KeysBank, Pcm, Zone};
use crate::sfz::LoopMode;

pub const MAX_UNI: usize = 7;
/// Matrix source / destination indices (see `params::SOURCES` / `params::DESTS`).
pub mod src {
    pub const MOD_ENV: u8 = 1;
    pub const LFO1: u8 = 2;
    pub const LFO2: u8 = 3;
    pub const VEL: u8 = 4;
    pub const WHEEL: u8 = 5;
    pub const RANDOM: u8 = 6;
    pub const KEY: u8 = 7;
    pub const LFO1_WHEEL: u8 = 8;
    /// Macro 1..4 are 9..12.
    pub const MACRO1: u8 = 9;
    pub const N: usize = 13;
}
pub mod dst {
    pub const PITCH: usize = 0;
    pub const P1: usize = 1;
    pub const P2: usize = 2;
    pub const SHAPE1: usize = 3;
    pub const SHAPE2: usize = 4;
    pub const LVL1: usize = 5;
    pub const LVL2: usize = 6;
    pub const CUTOFF: usize = 7;
    pub const RES: usize = 8;
    pub const PAN: usize = 9;
    pub const DETUNE: usize = 10;
    pub const DRIVE: usize = 11;
    pub const AMP: usize = 12;
    pub const NOISE: usize = 13;
    pub const WARP1: usize = 14;
    pub const WARP2: usize = 15;
    // a Hybrid's own
    pub const LAYER_LEVEL: usize = 16;
    pub const LAYER_CUTOFF: usize = 17;
    pub const GRAIN_POS: usize = 18;
    pub const GRAIN_SIZE: usize = 19;
    pub const GRAIN_DENSITY: usize = 20;
    pub const BALANCE: usize = 21;
    pub const N: usize = 22;
}

// ---------------------------------------------------------------- envelope

/// Coefficients of an ADSR in Nigel Redmon's iterative form: each stage is a one-pole step
/// towards a target past its end point (attack aims at 1.3, decay/release 80 dB below), so
/// the curve is exponential and still reaches its end in the set time.
#[derive(Clone, Copy, Default)]
pub struct EnvCoef {
    ac: f32,
    ab: f32,
    dc: f32,
    db: f32,
    rc: f32,
    rb: f32,
    pub sus: f32,
}

const RATIO_A: f32 = 0.3;
const RATIO_DR: f32 = 1e-4;

fn coef(samples: f32, ratio: f32) -> f32 {
    if samples <= 1.0 {
        0.0
    } else {
        (-((1.0 + ratio) / ratio).ln() / samples).exp()
    }
}

impl EnvCoef {
    pub fn new(a_ms: f32, d_ms: f32, sus: f32, r_ms: f32, sr: f32) -> Self {
        let ms = sr / 1000.0;
        let ac = coef(a_ms * ms, RATIO_A);
        let dc = coef(d_ms * ms, RATIO_DR);
        let rc = coef(r_ms * ms, RATIO_DR);
        Self { ac, ab: (1.0 + RATIO_A) * (1.0 - ac), dc, db: (sus - RATIO_DR) * (1.0 - dc), rc, rb: -RATIO_DR * (1.0 - rc), sus }
    }
}

pub const IDLE: u8 = 0;
pub const ATTACK: u8 = 1;
pub const DECAY: u8 = 2;
pub const SUSTAIN: u8 = 3;
pub const RELEASE: u8 = 4;

#[derive(Clone, Copy, Default)]
pub struct Env {
    pub v: f32,
    pub st: u8,
}

impl Env {
    /// (Re)starts the attack from the current level (no jump on retrigger).
    pub fn gate(&mut self) {
        self.st = ATTACK;
    }
    pub fn release(&mut self) {
        if self.st != IDLE {
            self.st = RELEASE;
        }
    }
    #[inline(always)]
    pub fn tick(&mut self, c: &EnvCoef) -> f32 {
        match self.st {
            ATTACK => {
                self.v = c.ab + self.v * c.ac;
                if self.v >= 1.0 {
                    self.v = 1.0;
                    self.st = DECAY;
                }
            }
            DECAY => {
                self.v = c.db + self.v * c.dc;
                if self.v <= c.sus {
                    self.v = c.sus;
                    self.st = SUSTAIN;
                }
            }
            SUSTAIN => self.v = c.sus,
            RELEASE => {
                self.v = c.rb + self.v * c.rc;
                if self.v <= 0.0 {
                    self.v = 0.0;
                    self.st = IDLE;
                }
            }
            _ => self.v = 0.0,
        }
        self.v
    }
}

// ---------------------------------------------------------------- filter

/// Andrew Simper's (Cytomic) trapezoidal state-variable filter, one channel.
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

#[derive(Clone, Copy)]
pub struct SvfCoef {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoef {
    #[inline(always)]
    pub fn new(g: f32, k: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self { k, a1, a2, a3: g * a2 }
    }
}

pub const LP12: u8 = 0;
pub const LP24: u8 = 1;
pub const BP: u8 = 2;
pub const HP: u8 = 3;
pub const NOTCH: u8 = 4;

impl Svf {
    #[inline(always)]
    pub fn tick(&mut self, v0: f32, c: &SvfCoef, mode: u8) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match mode {
            BP => v1,
            HP => v0 - c.k * v1 - v2,
            NOTCH => v0 - c.k * v1,
            _ => v2,
        }
    }
    pub fn flush(&mut self) {
        if self.ic1.abs() < 1e-20 {
            self.ic1 = 0.0;
        }
        if self.ic2.abs() < 1e-20 {
            self.ic2 = 0.0;
        }
    }
}

// ---------------------------------------------------------------- 2× oversampled shaper

/// Up to twice the sample rate and back through a halfband FIR (31 taps), a chunk at a time,
/// for a waveshaper or filter in between. Latency: 15 samples. One channel.
#[derive(Clone, Copy, Default)]
pub struct Os2 {
    /// The last inputs, oldest first.
    x: [f32; 2 * HB_TAPS - 1],
    /// The last even and odd sub-samples handed back.
    e: [f32; HB_TAPS - 1],
    o: [f32; 2 * HB_TAPS - 1],
}

/// Adds Σ hb[j] · (h[7 − j] + h[8 + j]) for the window `h` ending at each sample of the chunk.
#[inline(always)]
fn halfband(h: &[f32; CHUNK + 2 * HB_TAPS - 1], hb: &[f32; HB_TAPS], y: &mut Col) {
    for j in 0..HB_TAPS {
        let (a, b) = (&h[HB_TAPS - 1 - j..][..CHUNK], &h[HB_TAPS + j..][..CHUNK]);
        for ((y, a), b) in y.iter_mut().zip(a).zip(b) {
            *y += hb[j] * (a + b);
        }
    }
}

/// `past` and then `new`; `past` moves on by `n` samples.
#[inline(always)]
fn window<const P: usize, const W: usize>(past: &mut [f32; P], new: &Col, n: usize) -> [f32; W] {
    let mut h = [0f32; W];
    h[..P].copy_from_slice(past);
    h[P..].copy_from_slice(new);
    past.copy_from_slice(&h[n..n + P]);
    h
}

impl Os2 {
    /// `n` input samples (the rest of `x` is ignored) → the two sub-samples of each, in time
    /// order: the even one, x[n−8], and the odd one half a sample later.
    pub fn up(&mut self, x: &Col, n: usize, hb: &[f32; HB_TAPS], even: &mut Col, odd: &mut Col) {
        let h: [f32; CHUNK + 2 * HB_TAPS - 1] = window(&mut self.x, x, n);
        even.copy_from_slice(&h[HB_TAPS - 1..][..CHUNK]);
        odd.fill(0.0);
        halfband(&h, hb, odd);
        odd.iter_mut().for_each(|x| *x *= 2.0);
    }

    /// The sub-samples back to one output sample each.
    pub fn down(&mut self, even: &Col, odd: &Col, n: usize, hb: &[f32; HB_TAPS], y: &mut Col) {
        let e: [f32; CHUNK + HB_TAPS - 1] = window(&mut self.e, even, n);
        let o: [f32; CHUNK + 2 * HB_TAPS - 1] = window(&mut self.o, odd, n);
        y.iter_mut().zip(&e).for_each(|(y, e)| *y = 0.5 * e);
        halfband(&o, hb, y);
    }
}

// ---------------------------------------------------------------- oscillator warp

/// Warp modes (see `params::WARPS1`).
pub mod warp {
    pub const OFF: u8 = 0;
    pub const SYNC: u8 = 1;
    pub const BEND: u8 = 2;
    pub const ASYM: u8 = 3;
    pub const FM: u8 = 4;
}

/// Width of the window that softens the sync reset (a fraction of the master cycle).
const SYNC_WIN: f32 = 0.035;
/// Asym at 100 %: depth of each of its two sine phase-distortion stages.
const ASYM_MAX: f32 = 0.95;
/// Phase deviation of FM at 100 %, in cycles (peak index 2π).
const FM_DEPTH: f32 = 1.0;

/// How much faster than the oscillator's own pitch a warp reads its table at most (the mip
/// level is chosen for that rate, so a warp never plays a harmonic above Nyquist from the
/// table itself). `fm_ratio`: modulator / carrier frequency.
#[inline(always)]
fn warp_speed(mode: u8, a: f32, fm_ratio: f32) -> f32 {
    match mode {
        warp::SYNC => 1.0 + 7.0 * a,
        warp::BEND => 1.0 + 2.0 * a,
        warp::ASYM => {
            let b = ASYM_MAX * a;
            (1.0 + b) * (1.0 + b)
        }
        warp::FM => 1.0 + std::f32::consts::TAU * FM_DEPTH * a * fm_ratio,
        _ => 1.0,
    }
}

/// `x.floor()` for |x| < 2³¹ (without a function call on x86-64's baseline).
#[inline(always)]
fn floor(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x {
        t - 1.0
    } else {
        t
    }
}

/// The table phase a warp reads at oscillator phase `ph` ∈ [0, 1), and the gain of that sample
/// (the sync window). `m`: the FM modulator's value (−1..1); `dt`: the oscillator's phase step;
/// `sine`: the sine table.
#[inline(always)]
fn warp_phase(mode: u8, a: f32, ph: f32, m: f32, dt: f32, sine: &Table) -> (f32, f32) {
    match mode {
        warp::SYNC => {
            // hard sync to the oscillator's own cycle (slave ratio 1..8); the reset is softened
            // by a short raised-cosine dip that deepens with the amount (a step at the reset
            // would alias)
            let q = ph * (1.0 + 7.0 * a);
            let e = ph.min(1.0 - ph);
            // at least eight samples wide: a narrower dip is itself a near-step and aliases
            let win = SYNC_WIN.max(8.0 * dt);
            let g = if e < win {
                let w = tables::read(sine, 0.25 * e / win);
                1.0 - (a * 6.0).min(1.0) * (1.0 - w * w)
            } else {
                1.0
            };
            (q - floor(q), g)
        }
        warp::BEND => {
            // cubic bend around the cycle's centre: content moves out to the cycle's ends
            let x = 2.0 * ph - 1.0;
            (0.5 + 0.5 * ((1.0 - a) * x + a * x * x * x), 1.0)
        }
        warp::ASYM => {
            // phase distortion, twice: q = p + b·sin(2πp)/2π speeds the start of the cycle up
            // (1 + b) and slows its end (1 − b), with a smooth phase curve (a kinked one, like
            // the classic two-segment PD, aliases)
            let b = ASYM_MAX * a * (1.0 / std::f32::consts::TAU);
            let q1 = ph + b * tables::read(sine, ph);
            let q1 = q1 - floor(q1);
            let q = q1 + b * tables::read(sine, q1);
            (q - floor(q), 1.0)
        }
        warp::FM => {
            let q = ph + a * FM_DEPTH * m;
            (q - floor(q), 1.0)
        }
        _ => (ph, 1.0),
    }
}

// ---------------------------------------------------------------- the voice

/// Detune positions of the unison voices (symmetric pairs, irregular so the beating does not
/// fall into a pattern) and their stereo positions (neighbours alternate sides).
const UNI_OFF: [[f32; MAX_UNI]; 4] = [
    [0.0; MAX_UNI],
    [-1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, -0.45, 0.0, 0.45, 1.0, 0.0, 0.0],
    [-1.0, -0.6, -0.27, 0.0, 0.27, 0.6, 1.0],
];
const UNI_PAN: [[f32; MAX_UNI]; 4] = [
    [0.0; MAX_UNI],
    [-1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
    [-1.0, 0.5, 0.0, -0.5, 1.0, 0.0, 0.0],
    [-1.0, 0.67, -0.33, 0.0, 0.33, -0.67, 1.0],
];
/// Outer unison voices at 100 % detune: ± half a semitone (x² knob curve).
const MAX_SPREAD_ST: f32 = 0.5;

/// A voice card's fixed offsets (see [`card`]): osc 1 tune, osc 2 tune, cutoff, envelope times,
/// shape, glide time; each −1..1, scaled by Variance.
pub const CARD: usize = 6;
/// Variance at 100 %: the furthest a voice card sits from the patch.
const VAR_ST: f32 = 0.09;
const VAR_OCT: f32 = 0.3;
const VAR_TIME_OCT: f32 = 0.35;
const VAR_SHAPE: f32 = 0.06;
/// Drift at 100 %: how far the slow wander takes each oscillator's pitch and the cutoff.
const DRIFT_ST: f32 = 0.08;
const DRIFT_OCT: f32 = 0.12;
/// Drift: a new random target this often, approached with this time constant.
const DRIFT_HOLD_S: f32 = 0.35;
const DRIFT_TAU_S: f32 = 0.5;

/// The fixed character of voice card `slot` of a synth whose cards are seeded by `seed`: like
/// the voice boards of a polyphonic analog, each of the 16 voices is a little sharp or flat, a
/// little brighter or darker, a little faster or slower — the same every time it plays, so a
/// render repeats exactly.
pub fn card(seed: u32, slot: usize) -> [f32; CARD] {
    let mut s = (seed ^ (slot as u32 + 1).wrapping_mul(0x9E37_79B9)) | 1;
    for _ in 0..4 {
        xorshift(&mut s);
    }
    std::array::from_fn(|_| xorshift(&mut s))
}

/// Everything a voice reads that is shared by all voices for one control chunk.
pub struct Ctx<'a> {
    pub bank: &'static Bank,
    pub sr: f32,
    pub p: &'a Patch,
    pub lfo1: &'a [f32],
    pub lfo2: &'a [f32],
    pub lfo_hz: [f32; 2],
    pub wheel: f32,
    /// Pitch bend of live notes, semitones.
    pub bend: f32,
    pub amp: EnvCoef,
    pub menv: EnvCoef,
    /// The sample layer's own envelope (a Hybrid whose layer takes its own path).
    pub lenv: EnvCoef,
    /// Macro 1..4, 0..1.
    pub macros: [f32; 4],
    /// Active matrix slots: (source, destination, amount in destination units).
    pub slots: [(u8, usize, f32); SLOTS],
    pub nslots: usize,
    /// The recordings of the sample layer (a Hybrid channel whose instrument is loaded).
    pub keys: Option<&'a KeysBank>,
}

/// Recordings of the sample layer one note plays together (velocity layers that crossfade).
pub const LAYERS: usize = 2;

/// One recording of the sample layer sounding in a voice: a zone of the channel's
/// [`KeysBank`] and where it is in it. Plain data: a voice is cloned when it is stolen. The
/// samples are read in [`Voice::render_all`] and summed with the oscillators before the drive and
/// the filter, so the layer shares the voice's filter, envelopes, matrix and effects.
#[derive(Clone, Copy, Default)]
pub struct Layer {
    pub on: bool,
    zone: u16,
    /// Position in the recording, frames.
    pos: f64,
    /// Frames per output sample when the voice sounds A4 (the note's pitch scales it, so glide,
    /// bend and pitch modulation move the recording with the oscillators).
    rate: f64,
    /// Frames of the recording per output sample at its own speed (the grain playhead's scan).
    sr_ratio: f64,
    /// It has been round its loop.
    lapped: bool,
    gl: f32,
    gr: f32,
}

/// Grain slots per voice, and how many of them sound at once (a spawn waits for a free one).
pub const GRAINS: usize = 16;
const GRAIN_LIMIT: usize = 12;

/// One grain: where it reads, how fast (negative = backwards), where it is in its window.
#[derive(Clone, Copy, Default)]
struct Grain {
    on: bool,
    pos: f64,
    inc: f64,
    ph: f32,
    dph: f32,
    gl: f32,
    gr: f32,
}

/// A voice's grain cloud: a playhead moving through the recording (or frozen), a clock that
/// starts grains around it, and the grains sounding. Every grain keeps the pitch, size, pan and
/// direction it started with, so turning a knob never clicks a grain halfway.
#[derive(Clone, Copy)]
pub struct Grains {
    grains: [Grain; GRAINS],
    /// Playhead, frames of the recording (< 0: not placed yet).
    head: f64,
    /// The Position it was last placed at: moving the knob (or its automation) while a note
    /// holds moves the playhead for the grains still to start.
    pos: f32,
    /// Samples until the next grain.
    clock: f32,
    /// Level normalization (follows 1/√ of the overlapping windows' energy).
    norm: f32,
    rng: u32,
}

impl Default for Grains {
    fn default() -> Self {
        Self { grains: [Grain::default(); GRAINS], head: -1.0, pos: 0.0, clock: 0.0, norm: 1.0, rng: 0x2545_F491 }
    }
}

/// The granular knobs for one control chunk.
pub struct GrainCtl {
    sr: f32,
    pos: f32,
    scan: f64,
    size_ms: f32,
    density: f32,
    spray: f32,
    jitter: f32,
    pitch: f32,
    steps: u8,
    reverse: f32,
    spread: f32,
    shape: f32,
    norm_a: f32,
}

impl GrainCtl {
    fn new(p: &Patch, sr: f32) -> Self {
        let frozen = p[ix::GR_FREEZE] > 0.5;
        Self {
            sr,
            pos: p[ix::GR_POS] * 0.01,
            scan: if frozen { 0.0 } else { p[ix::GR_SCAN] as f64 * 0.01 },
            size_ms: p[ix::GR_SIZE],
            density: p[ix::GR_DENSITY],
            spray: (p[ix::GR_SPRAY] * 0.01).powi(2),
            jitter: p[ix::GR_JITTER] * 0.01,
            pitch: p[ix::GR_PITCH],
            steps: p[ix::GR_STEPS] as u8,
            reverse: p[ix::GR_REVERSE] * 0.01,
            spread: p[ix::GR_SPREAD] * 0.01,
            shape: p[ix::GR_SHAPE] * 0.01,
            norm_a: 1.0 - (-1.0 / (0.02 * sr)).exp(),
        }
    }
}

/// Grain window at `ph` (0..1): below 50 % Shape it morphs a narrow Gaussian (soft, airy) into
/// a Hann; above, the Hann opens into a flat top (a Tukey window: punchy, the source's attack
/// survives).
#[inline(always)]
fn grain_window(b: &Bank, ph: f32, shape: f32) -> f32 {
    let look = |t: &[f32; WIN + 1], u: f32| {
        let x = u.clamp(0.0, 1.0) * WIN as f32;
        let i = (x as usize).min(WIN - 1);
        t[i] + (t[i + 1] - t[i]) * (x - i as f32)
    };
    if shape <= 0.5 {
        let h = look(&b.hann, ph);
        let g = look(&b.gauss, ph);
        g + (h - g) * shape * 2.0
    } else {
        let flat = (shape - 0.5) * 1.7;
        let taper = (1.0 - flat) * 0.5;
        let u = if ph < taper {
            ph / taper * 0.5
        } else if ph > 1.0 - taper {
            0.5 + (ph - (1.0 - taper)) / taper * 0.5
        } else {
            0.5
        };
        look(&b.hann, u)
    }
}

/// Pitch scatter `s` semitones snapped to the steps: octaves, fifths and octaves, semitones.
fn snap(s: f32, steps: u8) -> f32 {
    match steps {
        1 => (s / 12.0).round() * 12.0,
        2 => {
            let a = s.abs();
            let q = [0.0f32, 7.0, 12.0, 19.0, 24.0].into_iter().fold(0.0f32, |b, x| if (x - a).abs() < (b - a).abs() { x } else { b });
            q * s.signum()
        }
        3 => s.round(),
        _ => s,
    }
}

impl Grains {
    #[inline]
    fn rand(&mut self) -> f32 {
        xorshift(&mut self.rng)
    }

    /// One output sample of the cloud reading `z`. `step`: the note's pitch in frames per
    /// sample per [`Layer::rate`] unit; `dpos`/`dsize`/`ddens`: matrix modulation (position in
    /// fractions of the recording, size and density in octaves).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn tick(
        &mut self,
        k: &GrainCtl,
        b: &Bank,
        z: &Zone,
        pcm: &Pcm,
        ly: &Layer,
        step: f64,
        dpos: f32,
        dsize: f32,
        ddens: f32,
    ) -> (f32, f32) {
        let (lo, hi) = (z.offset, z.end.max(z.offset + 2.0));
        let len = hi - lo;
        let wrap = |mut x: f64| {
            if x >= hi || x < lo {
                x = lo + (x - lo).rem_euclid(len);
            }
            x
        };
        if self.head < 0.0 || k.pos != self.pos {
            self.head = lo + k.pos as f64 * len;
            self.pos = k.pos;
        }
        self.head = wrap(self.head + k.scan * ly.sr_ratio);
        self.clock -= 1.0;
        if self.clock <= 0.0 {
            let rate = (k.density * ddens.exp2()).clamp(0.25, 240.0);
            self.clock += k.sr / rate * (1.0 + k.jitter * 0.9 * self.rand());
            if let Some(slot) = self.grains[..GRAIN_LIMIT].iter().position(|g| !g.on) {
                // spray scatters around the playhead but stays inside the recording: wrapping
                // would read its far end (a decayed tail) for grains near the start
                let spray = k.spray as f64 * 0.5 * pcm.sr as f64 * self.rand() as f64;
                let mut pos = (wrap(self.head + dpos as f64 * len) + spray).clamp(lo, hi - 1.0);
                let semis = snap(k.pitch * self.rand(), k.steps);
                let mut inc = ly.rate * step * ((semis / 12.0) as f64).exp2();
                let size = (k.size_ms * dsize.exp2()).clamp(2.0, 2000.0) * 0.001 * k.sr;
                if k.reverse > 0.0 && self.rand() * 0.5 + 0.5 < k.reverse {
                    // the same stretch of the recording, played from its end back to `pos`
                    pos = wrap(pos + inc * size as f64);
                    inc = -inc;
                }
                let th = (k.spread * self.rand() + 1.0) * FRAC_PI_4;
                self.grains[slot] = Grain {
                    on: true,
                    pos,
                    inc,
                    ph: 0.0,
                    dph: 1.0 / size.max(1.0),
                    gl: th.cos() * SQRT_2 * ly.gl,
                    gr: th.sin() * SQRT_2 * ly.gr,
                };
            }
        }
        let (mut al, mut ar, mut energy) = (0.0f32, 0.0f32, 0.0f32);
        for g in self.grains.iter_mut().filter(|g| g.on) {
            let w = grain_window(b, g.ph, k.shape);
            let (a, c) = pcm.sample(g.pos);
            al += a * w * g.gl;
            ar += c * w * g.gr;
            energy += w * w;
            g.pos = wrap(g.pos + g.inc);
            g.ph += g.dph;
            if g.ph >= 1.0 {
                g.on = false;
            }
        }
        self.norm += (1.0 / energy.max(1.0).sqrt() - self.norm) * k.norm_a;
        (al * self.norm, ar * self.norm)
    }
}

#[derive(Clone)]
pub struct Voice {
    choir: Option<super::choir::Choir>,
    pub on: bool,
    /// The note's own pan (-1..1), added to the patch's pan.
    pub npan: f32,
    /// The note's fine pitch in semitones: added to the pitch for the voice's whole life, on
    /// top of glide, slides, bend and pitch modulation (a legato note keeps the voice's).
    pub fine: f32,
    pub note: u32,
    pub key: u8,
    pub vel: f32,
    pub live: bool,
    pub age: u64,
    /// Pitch now and its glide target, in semitones (MIDI key units).
    pub st: f32,
    st_target: f32,
    glide_step: f32,
    glide_left: u32,
    /// Samples since the note started (the LFO rise; a legato slide keeps counting).
    t: u32,
    // discrete settings captured when the note starts (changing them cannot click a ringing note)
    n_uni: usize,
    uni_row: usize,
    n_uni2: usize,
    uni_row2: usize,
    o2_uni_indep: bool,
    wave1: u8,
    wave2: u8,
    warp1: u8,
    warp2: u8,
    ftype: u8,
    /// Filter model (`analog::model`), captured at the note's start like the filter type.
    model: u8,
    /// This voice slot's card (see [`card`]).
    card: [f32; CARD],
    /// Drift of osc 1, osc 2 and the cutoff (−1..1, slewed towards `drift_t`), and samples
    /// until the next target.
    drift: [f32; 3],
    drift_t: [f32; 3],
    drift_left: u32,
    sub_div: f32,
    drive_on: bool,
    ph1: [f32; MAX_UNI],
    ph2: [f32; MAX_UNI],
    /// Last output of each unison copy of each oscillator (the FM modulator).
    last1: [f32; MAX_UNI],
    last2: [f32; MAX_UNI],
    /// The unison spread of each oscillator, kept while its settings hold still.
    uni: [Uni; 2],
    ph_sub: f32,
    rng: u32,
    rnd: f32,
    noise_lp: f32,
    noise_lp_r: f32,
    noise_hp_l: f32,
    noise_hp_r: f32,
    noise_mode: u8,
    /// Per-voice LFO state (used when `l1_mode` / `l2_mode` is Voice or Trigger).
    vlfo_mode: [u8; 2],
    vlfo_ph: [f32; 2],
    vlfo_sh: [f32; 2],
    vlfo_prev: [f32; 2],
    vlfo_out: [f32; 2],
    vlfo_rng: [u32; 2],
    svf: [[Svf; 2]; 2],
    an: [Analog; 2],
    os: [Os2; 2],
    pub amp: Env,
    pub menv: Env,
    /// Steal fade: gain and its per-sample step (0 = not fading).
    pub fade: f32,
    pub fade_step: f32,
    /// Fade-in (a restart that takes over from a sounding voice): gain and per-sample step.
    fin: f32,
    fin_step: f32,
    pub layers: [Layer; LAYERS],
    /// The sample layer takes its own path (filter, envelope, pan) instead of the synth's
    /// filter; captured at the note's start, like the play mode and the layer's filter type.
    own: bool,
    granular: bool,
    ltype: u8,
    lsvf: [[Svf; 2]; 2],
    pub lenv: Env,
    grains: Grains,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            choir: None,
            on: false,
            npan: 0.0,
            fine: 0.0,
            note: 0,
            key: 0,
            vel: 0.0,
            live: false,
            age: 0,
            st: 60.0,
            st_target: 60.0,
            glide_step: 0.0,
            glide_left: 0,
            t: 0,
            n_uni: 1,
            uni_row: 0,
            n_uni2: 1,
            uni_row2: 0,
            o2_uni_indep: false,
            wave1: SAW,
            wave2: SAW,
            warp1: warp::OFF,
            warp2: warp::OFF,
            ftype: LP12,
            model: analog::model::CLEAN,
            card: [0.0; CARD],
            drift: [0.0; 3],
            drift_t: [0.0; 3],
            drift_left: 0,
            sub_div: 0.5,
            drive_on: false,
            ph1: [0.0; MAX_UNI],
            ph2: [0.0; MAX_UNI],
            last1: [0.0; MAX_UNI],
            last2: [0.0; MAX_UNI],
            uni: [Uni::default(); 2],
            ph_sub: 0.0,
            rng: 1,
            rnd: 0.0,
            noise_lp: 0.0,
            noise_lp_r: 0.0,
            noise_hp_l: 0.0,
            noise_hp_r: 0.0,
            noise_mode: 0,
            vlfo_mode: [0; 2],
            vlfo_ph: [0.0; 2],
            vlfo_sh: [0.0; 2],
            vlfo_prev: [0.0; 2],
            vlfo_out: [0.0; 2],
            vlfo_rng: [1, 3],
            svf: [[Svf::default(); 2]; 2],
            an: [Analog::default(); 2],
            os: [Os2::default(); 2],
            amp: Env::default(),
            menv: Env::default(),
            fade: 1.0,
            fade_step: 0.0,
            fin: 1.0,
            fin_step: 0.0,
            layers: [Layer::default(); LAYERS],
            own: false,
            granular: false,
            ltype: 0,
            lsvf: [[Svf::default(); 2]; 2],
            lenv: Env::default(),
            grains: Grains::default(),
        }
    }
}

/// Smoothstep: the gain curve of the steal and take-over fades (a linear fade has a corner at
/// each end, which a loud low note turns into an audible tick).
#[inline(always)]
fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

#[inline(always)]
fn xorshift(s: &mut u32) -> f32 {
    *s ^= *s << 13;
    *s ^= *s >> 17;
    *s ^= *s << 5;
    (*s as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// One oscillator's tables for one sample: two mip levels × up to two frames, or a pulse
/// made of two saws.
struct Osc<'a> {
    t00: &'a Table,
    t01: &'a Table,
    t10: &'a Table,
    t11: &'a Table,
    w: f32,
    fm: f32,
    morph: bool,
    pw: f32,
    pulse: bool,
}

impl<'a> Osc<'a> {
    #[inline(always)]
    fn new(b: &'a Bank, wave: u8, shape: f32, mip: f32) -> Self {
        let (j0, j1, w) = b.select_at(mip);
        if wave == SQUARE {
            let t0 = b.table(SAW, 0, j0);
            let t1 = b.table(SAW, 0, j1);
            return Self { t00: t0, t01: t1, t10: t0, t11: t1, w, fm: 0.0, morph: false, pw: 0.5 - 0.45 * shape, pulse: true };
        }
        // Shape is the position between the wave's frames: two frames morph, a wavetable scans
        let pos = shape * (tables::frames(wave) - 1) as f32;
        let f0 = (pos as usize).min(tables::frames(wave) - 1);
        let fm = pos - f0 as f32;
        let morph = fm > 1e-4;
        Self {
            t00: b.table(wave, f0, j0),
            t01: b.table(wave, f0, j1),
            t10: b.table(wave, f0 + 1, j0),
            t11: b.table(wave, f0 + 1, j1),
            w,
            fm,
            morph,
            pw: 0.5,
            pulse: false,
        }
    }
    #[inline(always)]
    fn lv(&self, a: &Table, b: &Table, ph: f32) -> f32 {
        let x = tables::read(a, ph);
        if self.w >= 1.0 {
            x
        } else {
            let y = tables::read(b, ph);
            y + (x - y) * self.w
        }
    }
    #[inline(always)]
    fn sample(&self, ph: f32) -> f32 {
        let a = self.lv(self.t00, self.t01, ph);
        if self.pulse {
            let mut q = ph + self.pw;
            if q >= 1.0 {
                q -= 1.0;
            }
            return a - self.lv(self.t00, self.t01, q);
        }
        if self.morph {
            a + (self.lv(self.t10, self.t11, ph) - a) * self.fm
        } else {
            a
        }
    }
    #[inline(always)]
    fn lv4(&self, a: &Table, b: &Table, at: &Spot) -> f32x4 {
        let x = at.read(a);
        if self.w >= 1.0 {
            x
        } else {
            let y = at.read(b);
            y + (x - y) * self.w
        }
    }
    /// [`Self::sample`] at four phases.
    #[inline(always)]
    fn sample4(&self, ph: f32x4) -> f32x4 {
        let at = Spot::new(ph);
        let a = self.lv4(self.t00, self.t01, &at);
        if self.pulse {
            let q = ph + self.pw;
            let q = q - (q.simd_ge(f32x4::ONE) & f32x4::ONE);
            return a - self.lv4(self.t00, self.t01, &Spot::new(q));
        }
        if self.morph {
            a + (self.lv4(self.t10, self.t11, &at) - a) * self.fm
        } else {
            a
        }
    }
}

/// What the unison copies of an oscillator played over a chunk; row 0 is the sample before it.
type Copies = [[f32; 8]; CHUNK + 1];

/// A voice's signals over one chunk, on their way from stage to stage. Scratch: nothing in it
/// outlives [`Voice::render_all`].
pub struct Work {
    /// The voice's sound, left and right.
    x: [Col; 2],
    /// The sample layer on its own path, and its envelope.
    y: [Col; 2],
    le: Col,
    own: bool,
    /// Mod and amp envelopes.
    me: Col,
    ae: Col,
    /// The amp envelope is not in its release (the recordings' loops follow it).
    held: [bool; CHUNK],
    /// Pitch in semitones, and as a phase step (cycles per sample).
    note: Col,
    dt: Col,
    /// Matrix destinations; only those in the bit set `has` hold anything.
    d: [Col; dst::N],
    has: u32,
    /// Filter: tan of the cutoff, damping or loop gain, input gain.
    g: Col,
    k: Col,
    comp: Col,
    /// Drive: gain, make-up, mix.
    shape: [Col; 3],
}

impl Default for Work {
    fn default() -> Self {
        let z = [0.0; CHUNK];
        Self {
            x: [z; 2],
            y: [z; 2],
            le: z,
            own: false,
            me: z,
            ae: z,
            held: [false; CHUNK],
            note: z,
            dt: z,
            d: [z; dst::N],
            has: 0,
            g: z,
            k: z,
            comp: z,
            shape: [z; 3],
        }
    }
}

impl Work {
    /// Whether the matrix reaches destination `ds`.
    #[inline(always)]
    fn on(&self, ds: usize) -> bool {
        self.has >> ds & 1 == 1
    }
    /// A 0..1 setting moved by destination `ds`.
    #[inline(always)]
    fn moved(&self, ds: usize, x: f32) -> Col {
        if self.on(ds) {
            self.d[ds].map(|d| (x + d).clamp(0.0, 1.0))
        } else {
            [x.clamp(0.0, 1.0); CHUNK]
        }
    }
}

/// Left and right gain of a balance control −1..1.
#[inline(always)]
fn balance(p: f32) -> (f32, f32) {
    let p = p.clamp(-1.0, 1.0);
    (1.0 - p.max(0.0), 1.0 + p.min(0.0))
}

/// Damping of the Clean filter at resonance `res` 0..1.
#[inline(always)]
fn damp(res: f32, lp24: bool) -> f32 {
    if lp24 {
        1.0 / (1.3066 * 15.3f32.powf(res))
    } else {
        2.0 * 40f32.powf(-res)
    }
}

/// Cutoffs in octaves (log2 Hz) → tan(`w`·Hz), Hz limited to 16..`max`.
#[inline(always)]
fn cutoff(c: &mut Col, n: usize, max: f32, w: f32) {
    if simd::flat(c, n) {
        *c = [(c[0].exp2().clamp(16.0, max) * w).tan(); CHUNK];
    } else {
        let (lo, hi) = (f32x4::splat(16.0), f32x4::splat(max));
        simd::map(c, |x| simd::tan(simd::exp2(x).fast_max(lo).fast_min(hi) * w));
    }
}

/// `$run::<…, MODE>` for a filter type known at run time.
macro_rules! by_mode {
    ($run:ident [$($m:expr)?], $mode:expr) => {
        match $mode {
            LP24 => $run::<$({ $m },)? LP24>,
            BP => $run::<$({ $m },)? BP>,
            HP => $run::<$({ $m },)? HP>,
            NOTCH => $run::<$({ $m },)? NOTCH>,
            _ => $run::<$({ $m },)? LP12>,
        }
    };
}

type Lanes = [f32x4; CHUNK];

/// An analog model over a chunk of even (`a`) and odd (`b`) sub-samples.
fn analog_run<const MODEL: u8, const MODE: u8>(st: &mut Analog4, a: &mut [f32x4], b: &mut [f32x4], g: &Lanes, k: &Lanes, comp: &Lanes) {
    for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
        let c = Coef4::new(g[i], k[i], comp[i]);
        *a = st.tick::<MODEL, MODE>(*a, &c);
        *b = st.tick::<MODEL, MODE>(*b, &c);
    }
}

/// The Clean filter over a chunk (see [`Svf`]); LP24 is two of them, `st[0]` first.
fn svf_run<const MODE: u8>(st: &mut [[f32x4; 2]; 2], x: &mut [f32x4], g: &Lanes, k: &Lanes) {
    #[inline(always)]
    fn tick<const MODE: u8>(s: &mut [f32x4; 2], v0: f32x4, g: f32x4, k: f32x4) -> f32x4 {
        let a1 = 1.0 / (g * (g + k) + 1.0);
        let a2 = g * a1;
        let a3 = g * a2;
        let [ic1, ic2] = *s;
        let v3 = v0 - ic2;
        let v1 = a1 * ic1 + a2 * v3;
        let v2 = ic2 + a2 * ic1 + a3 * v3;
        *s = [2.0 * v1 - ic1, 2.0 * v2 - ic2];
        match MODE {
            BP => v1,
            HP => v0 - k * v1 - v2,
            NOTCH => v0 - k * v1,
            _ => v2,
        }
    }
    let [s0, s1] = st;
    for (i, x) in x.iter_mut().enumerate() {
        *x = if MODE == LP24 {
            tick::<LP12>(s1, tick::<LP12>(s0, *x, g[i], f32x4::splat(1.0 / 0.5412)), g[i], k[i])
        } else {
            tick::<MODE>(s0, *x, g[i], k[i])
        };
    }
}

/// The unison copies of one oscillator for a chunk: detune ratios and stereo gains.
#[derive(Clone, Copy)]
struct Uni {
    n: usize,
    ratio: [f32x4; 2],
    gl: [f32x4; 2],
    gr: [f32x4; 2],
    /// The sharpest copy's ratio (it picks the mip level).
    rmax: f32,
    /// What it was computed from: row, spread, width, blend.
    key: (usize, f32, f32, f32),
}

impl Default for Uni {
    fn default() -> Self {
        let z = [f32x4::ZERO; 2];
        Self { n: 0, ratio: z, gl: z, gr: z, rmax: 1.0, key: (0, 0.0, 0.0, 0.0) }
    }
}

impl Uni {
    fn set(&mut self, n: usize, row: usize, spread: f32, width: f32, blend: f32) {
        let key = (row, spread, width, blend);
        if self.n == n && self.key == key {
            return;
        }
        let off = &UNI_OFF[row];
        let weight = |k: usize| if n == 1 || off[k] == 0.0 { 1.0 } else { blend };
        let energy = (0..n).fold(0f32, |a, k| a + weight(k) * weight(k));
        let norm = 1.0 / energy.max(1e-6).sqrt();
        let (mut ratio, mut gl, mut gr) = ([1f32; 8], [0f32; 8], [0f32; 8]);
        self.rmax = 1.0;
        for k in 0..n {
            ratio[k] = (off[k] * spread / 12.0).exp2();
            self.rmax = self.rmax.max(ratio[k]);
            let th = (UNI_PAN[row][k] * width + 1.0) * FRAC_PI_4;
            gl[k] = th.cos() * SQRT_2 * norm * weight(k);
            gr[k] = th.sin() * SQRT_2 * norm * weight(k);
        }
        (self.n, self.key) = (n, key);
        (self.ratio, self.gl, self.gr) = (pairs(&ratio), pairs(&gl), pairs(&gr));
    }
}

#[inline(always)]
fn pairs(x: &[f32; 8]) -> [f32x4; 2] {
    std::array::from_fn(|g| f32x4::from_array(x[g * 4..g * 4 + 4].try_into().unwrap()))
}

/// What one oscillator plays over a chunk.
struct OscIn {
    wave: u8,
    warp: u8,
    shape: Col,
    amt: Col,
    dt: Col,
    /// Mip position ([`Bank::mip`]).
    mip: Col,
    /// Shape and mip position hold still: one set of tables for the chunk.
    still: bool,
}

impl OscIn {
    /// `dt`: the oscillator's phase steps; `other`: the FM modulator's.
    #[allow(clippy::too_many_arguments)]
    fn new(wave: u8, warp: u8, shape: Col, amt: Col, dt: Col, other: &Col, rmax: f32, n: usize) -> Self {
        // the fastest the table is read
        let mut mip = dt;
        for i in 0..CHUNK {
            mip[i] *= rmax * warp_speed(warp, amt[i], other[i] / dt[i]);
        }
        let steady = simd::flat(&mip, n);
        if steady {
            mip = [Bank::mip(mip[0]); CHUNK];
        } else {
            let lo = f32x4::splat(1e-9);
            simd::map(&mut mip, |x| simd::log2(x.fast_max(lo) * (2.0 * tables::MAX_H as f32)) * tables::LPO);
        }
        let still = steady && simd::flat(&shape, n);
        Self { wave, warp, shape, amt, dt, mip, still }
    }

    /// Plays samples `at` of the chunk: the sum of the copies into `out`, and each one's output
    /// in `y[1 + sample]`. `fm[sample]`: the modulator's `nfm` copies.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        b: &Bank,
        u: &Uni,
        ph: &mut [f32; MAX_UNI],
        at: Range<usize>,
        fm: &[[f32; 8]],
        nfm: usize,
        y: &mut Copies,
        out: &mut [Col; 2],
    ) {
        macro_rules! go {
            ($g:expr) => {
                match self.warp {
                    warp::SYNC => self.play::<$g, { warp::SYNC }>(b, u, ph, at, fm, nfm, y, out),
                    warp::BEND => self.play::<$g, { warp::BEND }>(b, u, ph, at, fm, nfm, y, out),
                    warp::ASYM => self.play::<$g, { warp::ASYM }>(b, u, ph, at, fm, nfm, y, out),
                    warp::FM => self.play::<$g, { warp::FM }>(b, u, ph, at, fm, nfm, y, out),
                    _ => self.play::<$g, { warp::OFF }>(b, u, ph, at, fm, nfm, y, out),
                }
            };
        }
        match u.n {
            0 | 1 => go!(0),
            2..=4 => go!(1),
            _ => go!(2),
        }
    }

    /// [`Self::run`] with `G` vectors of copies (0: a single copy, without vectors).
    #[allow(clippy::too_many_arguments)]
    fn play<const G: usize, const WARP: u8>(
        &self,
        b: &Bank,
        u: &Uni,
        ph: &mut [f32; MAX_UNI],
        at: Range<usize>,
        fm: &[[f32; 8]],
        nfm: usize,
        y: &mut Copies,
        out: &mut [Col; 2],
    ) {
        let sine = b.table(SINE, 0, 0);
        let mut osc = Osc::new(b, self.wave, self.shape[at.start], self.mip[at.start]);
        let [ol, or] = out;
        if G == 0 {
            let (gl, gr) = (u.gl[0].to_array()[0], u.gr[0].to_array()[0]);
            for i in at {
                if !self.still {
                    osc = Osc::new(b, self.wave, self.shape[i], self.mip[i]);
                }
                let (q, wg) = warp_phase(WARP, self.amt[i], ph[0], fm[i][0], self.dt[i], sine);
                let s = osc.sample(q) * wg;
                y[i + 1][0] = s;
                ol[i] = s * gl;
                or[i] = s * gr;
                ph[0] += self.dt[i];
                if ph[0] >= 1.0 {
                    ph[0] -= 1.0;
                }
            }
            return;
        }
        let mut lanes = [0f32; 8];
        lanes[..MAX_UNI].copy_from_slice(ph);
        let mut p = pairs(&lanes);
        for i in at {
            if !self.still {
                osc = Osc::new(b, self.wave, self.shape[i], self.mip[i]);
            }
            let m = if WARP == warp::FM { pairs(&std::array::from_fn(|k| fm[i][k % nfm])) } else { [f32x4::ZERO; 2] };
            let (mut al, mut ar) = (f32x4::ZERO, f32x4::ZERO);
            for g in 0..G {
                let (q, wg) = warp_phase4::<WARP>(self.amt[i], p[g], m[g], self.dt[i], sine);
                let s = osc.sample4(q) * wg;
                y[i + 1][g * 4..g * 4 + 4].copy_from_slice(&s.to_array());
                al += s * u.gl[g];
                ar += s * u.gr[g];
                let next = p[g] + u.ratio[g] * self.dt[i];
                p[g] = next - (next.simd_ge(f32x4::ONE) & f32x4::ONE);
            }
            ol[i] = al.reduce_add();
            or[i] = ar.reduce_add();
        }
        for (g, p) in p.iter().enumerate() {
            lanes[g * 4..g * 4 + 4].copy_from_slice(&p.to_array());
        }
        ph.copy_from_slice(&lanes[..MAX_UNI]);
    }
}

/// [`warp_phase`] of four unison copies.
#[inline(always)]
fn warp_phase4<const WARP: u8>(a: f32, ph: f32x4, m: f32x4, dt: f32, sine: &Table) -> (f32x4, f32x4) {
    match WARP {
        warp::SYNC => {
            let e = ph.fast_min(1.0 - ph);
            let win = SYNC_WIN.max(8.0 * dt);
            let w = Spot::new((e * (0.25 / win)).fast_min(f32x4::splat(0.25))).read(sine);
            let dip = 1.0 - (a * 6.0).min(1.0) * (1.0 - w * w);
            (simd::fract(ph * (1.0 + 7.0 * a)), simd::pick(e.simd_lt(f32x4::splat(win)), dip, f32x4::ONE))
        }
        warp::BEND => {
            let x = 2.0 * ph - 1.0;
            (0.5 + 0.5 * ((1.0 - a) * x + a * x * x * x), f32x4::ONE)
        }
        warp::ASYM => {
            let b = ASYM_MAX * a * (1.0 / std::f32::consts::TAU);
            let q1 = simd::fract(ph + b * Spot::new(ph).read(sine));
            (simd::fract(q1 + b * Spot::new(q1).read(sine)), f32x4::ONE)
        }
        warp::FM => (simd::fract(ph + a * FM_DEPTH * m), f32x4::ONE),
        _ => (ph, f32x4::ONE),
    }
}

impl Voice {
    /// Starts a note in this (free) slot, whose voice card is `card`. `from`: pitch to glide
    /// from (`None` = start on the note).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        p: &Patch,
        card: &[f32; CARD],
        note: u32,
        key: u8,
        vel: f32,
        live: bool,
        age: u64,
        seed: u32,
        from: Option<f32>,
        glide_samples: f32,
    ) {
        let mut rng = seed | 1;
        let row = (p[ix::UNI_VOICES] as usize).min(3);
        let n_uni = [1, 3, 5, 7][row];
        let o2u = (p[ix::O2_UNI] as usize).min(4);
        let o2_uni_indep = o2u > 0;
        let uni_row2 = if o2_uni_indep { o2u - 1 } else { row };
        let n_uni2 = [1, 3, 5, 7][uni_row2];
        let drive_mod = (0..SLOTS).any(|s| p[ix::M1_SRC + 3 * s] > 0.5 && p[ix::M1_DST + 3 * s] as usize == dst::DRIVE);
        *self = Voice {
            choir: (p[ix::CH_SOURCE] > 0.5).then(|| {
                let between_syllables = p[ix::V_MODE] as u8 == 2 && self.on && self.fade_step == 0. && self.released();
                let previous = if between_syllables { self.choir.as_ref() } else { None };
                super::choir::Choir::new(seed, p[ix::CH_SOURCE], previous)
            }),
            on: true,
            note,
            key,
            vel,
            live,
            age,
            n_uni,
            uni_row: row,
            n_uni2,
            uni_row2,
            o2_uni_indep,
            wave1: p[ix::O1_WAVE] as u8,
            wave2: p[ix::O2_WAVE] as u8,
            warp1: p[ix::O1_WARP] as u8,
            warp2: p[ix::O2_WARP] as u8,
            ftype: p[ix::FLT_TYPE] as u8,
            model: p[ix::FLT_MODEL] as u8,
            card: *card,
            sub_div: if p[ix::SUB_OCT] > 0.5 { 0.25 } else { 0.5 },
            drive_on: p[ix::FLT_DRIVE] > 0.0 || drive_mod,
            noise_mode: p[ix::NOISE_MODE] as u8,
            vlfo_mode: [p[ix::L1_MODE] as u8, p[ix::L2_MODE] as u8],
            own: p[ix::SMP_ROUTE] > 0.5,
            granular: p[ix::SMP_PLAY] > 0.5,
            ltype: p[ix::LF_TYPE] as u8,
            grains: Grains { rng: seed.rotate_left(9) ^ 0x2545_F491 | 1, ..Grains::default() },
            ..Voice::default()
        };
        let free = p[ix::AN_PHASE] > 0.5;
        if !o2_uni_indep {
            if n_uni > 1 || free {
                // free-running oscillators (or unison copies): every note meets them mid-cycle
                for k in 0..n_uni {
                    self.ph1[k] = xorshift(&mut rng) * 0.5 + 0.5;
                    self.ph2[k] = xorshift(&mut rng) * 0.5 + 0.5;
                }
            } else if self.wave2 != SINE && self.wave2 != tables::TRI && self.warp1 != warp::FM {
                // a single osc 1 starts at phase 0 (a clean, repeatable attack, 808s); osc 2 at a
                // random phase so two bright waves do not stack their edges note after note
                self.ph2[0] = xorshift(&mut rng) * 0.5 + 0.5;
            }
        } else {
            if n_uni > 1 || free {
                for p in self.ph1.iter_mut().take(n_uni) {
                    *p = xorshift(&mut rng) * 0.5 + 0.5;
                }
            }
            if n_uni2 > 1 || free {
                for p in self.ph2.iter_mut().take(n_uni2) {
                    *p = xorshift(&mut rng) * 0.5 + 0.5;
                }
            } else if self.wave2 != SINE && self.wave2 != tables::TRI && self.warp1 != warp::FM {
                self.ph2[0] = xorshift(&mut rng) * 0.5 + 0.5;
            }
        }
        if free {
            self.ph_sub = xorshift(&mut rng) * 0.5 + 0.5;
        }
        self.rnd = xorshift(&mut rng);
        self.rng = rng;
        // per-voice LFOs get their own independent RNG stream so existing patches keep identical noise
        for j in 0..2 {
            let mut lr = seed.rotate_left(7 + 11 * j as u32) ^ (0x517C_C1B7u32.wrapping_mul(j as u32 + 1)) | 1;
            self.vlfo_prev[j] = xorshift(&mut lr);
            self.vlfo_sh[j] = xorshift(&mut lr);
            self.vlfo_ph[j] = if self.vlfo_mode[j] == 1 { xorshift(&mut lr) * 0.5 + 0.5 } else { 0.0 };
            self.vlfo_rng[j] = lr;
        }
        // drift starts somewhere along its wander, not at the centre (its own stream, so the
        // noise of a patch without drift is what it always was)
        let mut dr = seed.rotate_left(16) ^ 0x6A09_E667 | 1;
        for j in 0..3 {
            self.drift[j] = xorshift(&mut dr);
            self.drift_t[j] = self.drift[j];
        }
        self.st_target = key as f32;
        self.st = from.unwrap_or(key as f32);
        let var = p[ix::AN_VAR] * 0.01;
        self.set_glide(glide_samples * (card[5] * var * VAR_TIME_OCT).exp2());
        self.amp.gate();
        self.menv.gate();
        self.lenv.gate();
    }

    /// After [`Self::start`]: recording `zone` of the sample layer starts at frame `pos`, read at
    /// `rate` frames per sample on the struck key, at `gain` and `pan` (-1..1).
    /// `sr_ratio`: the recording's sample rate over the output's.
    #[allow(clippy::too_many_arguments)]
    pub fn set_layer(&mut self, i: usize, zone: u16, pos: f64, rate: f64, sr_ratio: f64, gain: f32, pan: f32) {
        let th = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
        self.layers[i] = Layer {
            on: true,
            lapped: false,
            zone,
            pos,
            sr_ratio,
            rate: rate / ((self.key as f64 - 69.0) / 12.0).exp2(),
            gl: th.cos() * SQRT_2 * gain,
            gr: th.sin() * SQRT_2 * gain,
        };
    }

    /// The sample layer stops (its recordings were replaced).
    pub fn clear_layers(&mut self) {
        self.layers = [Layer::default(); LAYERS];
        self.grains = Grains { rng: self.grains.rng, ..Grains::default() };
    }

    /// After [`Self::start`]: take over from a voice that is still sounding (mono retrigger).
    /// The envelopes continue from its levels and this voice fades in over `samples` while the
    /// old one fades out, so the restart (oscillators from phase 0) has no jump.
    pub fn take_over(&mut self, amp: f32, menv: f32, samples: f32) {
        self.amp.v = amp;
        self.menv.v = menv;
        self.fin = 0.0;
        self.fin_step = 1.0 / samples.max(1.0);
    }

    /// Moves the pitch target to `key` (legato / mono / slide).
    pub fn retarget(&mut self, key: u8, glide_samples: f32, vel: f32) {
        if let Some(choir) = &mut self.choir {
            choir.legato(vel);
        }
        self.key = key;
        self.st_target = key as f32;
        self.set_glide(glide_samples);
    }

    /// Where the pitch is headed (semitones).
    pub fn goal(&self) -> f32 {
        self.st_target
    }

    /// A slide note: the pitch glides `by` semitones from where it is headed, over `samples`.
    pub fn slide_by(&mut self, by: f32, samples: f32) {
        self.st_target += by;
        self.set_glide(samples);
    }

    fn set_glide(&mut self, samples: f32) {
        if samples >= 1.0 && (self.st_target - self.st).abs() > 1e-4 {
            self.glide_left = samples as u32;
            self.glide_step = (self.st_target - self.st) / samples;
        } else {
            self.st = self.st_target;
            self.glide_left = 0;
        }
    }

    pub fn release(&mut self) {
        self.amp.release();
        self.menv.release();
        self.lenv.release();
    }

    pub fn released(&self) -> bool {
        self.amp.st == RELEASE || self.amp.st == IDLE
    }

    /// Renders and adds these voices into `l`/`r` (at most [`CHUNK`] samples), in order. Clears
    /// `on` of the ones that have finished.
    ///
    /// Each voice goes through stages that work on the whole chunk: control signals, oscillators,
    /// drive and filter, amp. Two neighbours with the same filter share its four lanes; what a
    /// voice sounds like does not depend on having one.
    pub fn render_all(voices: &mut [Voice], c: &Ctx, w: &mut [Work; 2], l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let [w0, w1] = w;
        let mut on = voices.iter_mut().filter(|v| v.on);
        let mut next = on.next();
        while let Some(a) = next {
            next = on.next();
            a.sound(c, n, w0);
            let mate = next.take_if(|b| b.model == a.model && b.ftype == a.ftype && b.drive_on == a.drive_on);
            if let Some(b) = mate {
                b.sound(c, n, w1);
                Self::filter(c, n, &mut [(&mut *a, &mut *w0), (&mut *b, &mut *w1)]);
                a.finish(c, w0, l, r);
                b.finish(c, w1, l, r);
                next = on.next();
            } else {
                Self::filter(c, n, &mut [(&mut *a, &mut *w0)]);
                a.finish(c, w0, l, r);
            }
        }
    }

    /// The voice up to its filter: envelopes, modulation, oscillators, noise and sample layer into
    /// `w.x`, and what the later stages need.
    fn sound(&mut self, c: &Ctx, n: usize, w: &mut Work) {
        let p = c.p;
        let b = c.bank;
        let inv_sr = 1.0 / c.sr;
        let dt_a4 = 440.0 * inv_sr;
        let lvl1 = p[ix::O1_LEVEL] * 0.01;
        let lvl2 = p[ix::O2_LEVEL] * 0.01;
        // analog character: this voice card's fixed offsets (Variance) and the slow wander
        // (Drift), both constant over the chunk
        let var = p[ix::AN_VAR] * 0.01;
        let drift = p[ix::AN_DRIFT] * 0.01;
        if drift > 0.0 {
            self.wander(n, c.sr);
        }
        let cd = self.card;
        let sh_var = var * VAR_SHAPE * cd[4];
        let sh1 = p[ix::O1_SHAPE] * 0.01 + sh_var;
        let sh2 = p[ix::O2_SHAPE] * 0.01 + sh_var;
        let c1 = p[ix::O1_COARSE] + var * VAR_ST * cd[0] + drift * DRIFT_ST * self.drift[0];
        let c2 = p[ix::O2_COARSE] + p[ix::O2_FINE] * 0.01 + var * VAR_ST * cd[1] + drift * DRIFT_ST * self.drift[1];
        let (amp_c, menv_c) = if var > 0.0 {
            let s = (cd[3] * var * VAR_TIME_OCT).exp2();
            let es = super::env_scale(p);
            (
                EnvCoef::new(p[ix::AMP_A] * s * es, p[ix::AMP_D] * s, p[ix::AMP_S] * 0.01, p[ix::AMP_R] * s * es, c.sr),
                EnvCoef::new(p[ix::MOD_A] * s, p[ix::MOD_D] * s, p[ix::MOD_S] * 0.01, p[ix::MOD_R] * s, c.sr),
            )
        } else {
            (c.amp, c.menv)
        };

        // control signals of every sample: envelopes, LFOs, the matrix
        let slots = &c.slots[..c.nslots];
        let mut held = [0f32; src::N];
        self.sources(c, &mut held);
        let start = self.t;
        let age = |i: usize| start.saturating_add(i as u32 + 1);
        let lfo_wave = [p[ix::L1_WAVE] as u8, p[ix::L2_WAVE] as u8];
        // LFO rise: each LFO's depth fades in over its rise time from the note's start
        let rise = [p[ix::L1_RISE] * 0.001 * c.sr, p[ix::L2_RISE] * 0.001 * c.sr];
        // detune modulation is sampled once per chunk, before the envelopes and LFOs move
        let det_mod = if slots.iter().any(|s| s.1 == dst::DETUNE) {
            let mut s = held;
            s[src::MOD_ENV as usize] = self.menv.v;
            for j in 0..2 {
                let mut v = if self.vlfo_mode[j] != 0 { self.peek_vlfo(j, lfo_wave[j]) } else { [c.lfo1, c.lfo2][j][0] };
                if rise[j] > 1.0 && (start as f32) < rise[j] {
                    v *= start as f32 / rise[j];
                }
                s[src::LFO1 as usize + j] = v;
                if j == 0 {
                    s[src::LFO1_WHEEL as usize] = v * c.wheel;
                }
            }
            slots.iter().filter(|x| x.1 == dst::DETUNE).fold(0.0, |a, x| a + s[x.0 as usize] * x.2)
        } else {
            0.0
        };
        for i in 0..n {
            w.me[i] = self.menv.tick(&menv_c);
            w.ae[i] = self.amp.tick(&amp_c);
            w.held[i] = self.amp.st != RELEASE;
        }
        w.me[n..].fill(0.0);
        let mut lfo = [[0f32; CHUNK]; 2];
        let lfo_slew = 1.0 - (-1.0 / (0.002 * c.sr)).exp();
        for (j, col) in lfo.iter_mut().enumerate() {
            if self.vlfo_mode[j] != 0 {
                for v in &mut col[..n] {
                    *v = self.tick_vlfo(j, lfo_wave[j], c.lfo_hz[j] * inv_sr, lfo_slew);
                }
            } else {
                col[..n].copy_from_slice(&[c.lfo1, c.lfo2][j][..n]);
            }
            if rise[j] > 1.0 {
                for i in (0..n).take_while(|i| (age(*i) as f32) < rise[j]) {
                    col[i] *= age(i) as f32 / rise[j];
                }
            }
        }
        w.has = 0;
        for &(sr, ds, amt) in slots {
            let d = &mut w.d[ds];
            if w.has >> ds & 1 == 0 {
                w.has |= 1 << ds;
                d.fill(0.0);
            }
            let (col, amt) = match sr {
                src::MOD_ENV => (&w.me, amt),
                src::LFO1 => (&lfo[0], amt),
                src::LFO2 => (&lfo[1], amt),
                src::LFO1_WHEEL => (&lfo[0], c.wheel * amt),
                _ => {
                    let x = held[sr as usize] * amt;
                    d.iter_mut().for_each(|d| *d += x);
                    continue;
                }
            };
            d.iter_mut().zip(col).for_each(|(d, s)| *d += s * amt);
        }

        // pitch: the note, then each oscillator's phase step
        let bend = if self.live { c.bend } else { 0.0 };
        let steady = self.glide_left == 0 && !w.on(dst::PITCH);
        for note in &mut w.note[..n] {
            if self.glide_left > 0 {
                self.st += self.glide_step;
                self.glide_left -= 1;
                if self.glide_left == 0 {
                    self.st = self.st_target;
                }
            }
            *note = self.st + self.fine + bend;
        }
        w.note[n..].fill(self.st + self.fine + bend);
        if w.on(dst::PITCH) {
            w.note.iter_mut().zip(&w.d[dst::PITCH]).for_each(|(x, d)| *x += d);
        }
        if steady {
            w.dt.fill(dt_a4 * ((w.note[0] - 69.0) / 12.0).exp2());
        } else {
            for v in 0..VECS {
                store(&mut w.dt, v, simd::exp2((load(&w.note, v) - 69.0) * (1.0 / 12.0)) * dt_a4);
            }
        }
        let released = self.released();
        if let Some(choir) = &mut self.choir {
            choir.render(p, c.sr, &w.dt[..n], self.vel, released, &mut w.x);
        } else {
            let (mut dt1, mut dt2) = (w.dt, w.dt);
            for (dt, tune, ds) in [(&mut dt1, c1, dst::P1), (&mut dt2, c2, dst::P2)] {
                if w.on(ds) {
                    for v in 0..VECS {
                        let f = simd::exp2((load(&w.d[ds], v) + tune) * (1.0 / 12.0));
                        store(dt, v, load(dt, v) * f);
                    }
                } else {
                    let f = (tune / 12.0).exp2();
                    dt.iter_mut().for_each(|x| *x *= f);
                }
            }

            // unison: detune ratios and stereo gains for this chunk
            let width = p[ix::UNI_WIDTH] * 0.01;
            let blend = (p[ix::UNI_BLEND] * 0.01).clamp(0.0, 1.0);
            let spread = |det: f32| {
                let det = (det * 0.01 + det_mod).clamp(0.0, 1.0);
                MAX_SPREAD_ST * det * det
            };
            let sp1 = spread(p[ix::UNI_DETUNE]);
            self.uni[0].set(self.n_uni, self.uni_row, sp1, width, blend);
            let sp2 = if self.o2_uni_indep { spread(p[ix::O2_DETUNE]) } else { sp1 };
            self.uni[1].set(self.n_uni2, self.uni_row2, sp2, width, blend);

            // oscillators
            let wamt1 = p[ix::O1_WAMT] * 0.01;
            let wamt2 = p[ix::O2_WAMT] * 0.01;
            let warp1 = if wamt1 > 0.0 || w.on(dst::WARP1) { self.warp1 } else { warp::OFF };
            let warp2 = if wamt2 > 0.0 || w.on(dst::WARP2) { self.warp2 } else { warp::OFF };
            // osc 2 runs when it is heard or when it is osc 1's FM modulator
            let do2 = lvl2 > 0.0 || slots.iter().any(|s| s.1 == dst::LVL2 && s.2 > 0.0) || warp1 == warp::FM;
            let o1 = OscIn::new(self.wave1, warp1, w.moved(dst::SHAPE1, sh1), w.moved(dst::WARP1, wamt1), dt1, &dt2, self.uni[0].rmax, n);
            // what each unison copy played, row 0 the sample before the chunk: osc 2 is osc 1's FM
            // modulator in the same sample, osc 1 is osc 2's one sample later
            let mut y1: Copies = [[0f32; 8]; CHUNK + 1];
            let mut y2: Copies = [[0f32; 8]; CHUNK + 1];
            y1[0][..MAX_UNI].copy_from_slice(&self.last1);
            let mut a1 = [[0f32; CHUNK]; 2];
            if do2 {
                let o2 =
                    OscIn::new(self.wave2, warp2, w.moved(dst::SHAPE2, sh2), w.moved(dst::WARP2, wamt2), dt2, &dt1, self.uni[1].rmax, n);
                let mut a2 = [[0f32; CHUNK]; 2];
                let (n1, n2) = (self.n_uni, self.n_uni2);
                let [u1, u2] = &self.uni;
                let (ph1, ph2) = (&mut self.ph1, &mut self.ph2);
                let mut run1 = |at: Range<usize>, y1: &mut Copies, y2: &Copies| o1.run(b, u1, ph1, at, &y2[1..], n2, y1, &mut a1);
                let mut run2 = |at: Range<usize>, y1: &Copies, y2: &mut Copies| o2.run(b, u2, ph2, at, y1, n1, y2, &mut a2);
                match (warp1 == warp::FM, warp2 == warp::FM) {
                    // each modulates the other: sample by sample
                    (true, true) => {
                        for i in 0..n {
                            run2(i..i + 1, &y1, &mut y2);
                            run1(i..i + 1, &mut y1, &y2);
                        }
                    }
                    (false, true) => {
                        run1(0..n, &mut y1, &y2);
                        run2(0..n, &y1, &mut y2);
                    }
                    _ => {
                        run2(0..n, &y1, &mut y2);
                        run1(0..n, &mut y1, &y2);
                    }
                }
                self.last2.copy_from_slice(&y2[n][..MAX_UNI]);
                let g = w.moved(dst::LVL2, lvl2);
                let (gl, gr) = balance(p[ix::O2_PAN] * 0.01);
                for i in 0..CHUNK {
                    w.x[0][i] = a2[0][i] * g[i] * gl;
                    w.x[1][i] = a2[1][i] * g[i] * gr;
                }
            } else {
                o1.run(b, &self.uni[0], &mut self.ph1, 0..n, &y2[1..], 1, &mut y1, &mut a1);
                w.x = [[0.0; CHUNK]; 2];
            }
            self.last1.copy_from_slice(&y1[n][..MAX_UNI]);
            let g = w.moved(dst::LVL1, lvl1);
            let (gl, gr) = balance(p[ix::O1_PAN] * 0.01);
            for i in 0..CHUNK {
                w.x[0][i] += a1[0][i] * g[i] * gl;
                w.x[1][i] += a1[1][i] * g[i] * gr;
            }
            let sub = p[ix::SUB_LEVEL] * 0.01;
            if sub > 0.0 {
                let sine = b.table(SINE, 0, 0);
                for i in 0..n {
                    let s = tables::read(sine, self.ph_sub) * sub;
                    self.ph_sub += w.dt[i] * self.sub_div;
                    if self.ph_sub >= 1.0 {
                        self.ph_sub -= 1.0;
                    }
                    w.x[0][i] += s;
                    w.x[1][i] += s;
                }
            }
            if p[ix::NOISE_LEVEL] > 0.0 || w.on(dst::NOISE) {
                let nl = w.moved(dst::NOISE, p[ix::NOISE_LEVEL] * 0.01);
                self.hiss(p[ix::NOISE_COLOR] * 0.01, c.sr, &nl[..n], &mut w.x);
            }
        }
        // a Hybrid's oscillators can come in under the recording's attack: a struck string or bar
        // takes 10-20 ms to speak, an oscillator none, and the ear hears the two as a flam
        let osc_fade = p[ix::SMP_OSCFADE] * 0.001 * c.sr;
        if osc_fade > 1.0 {
            for i in (0..n).take_while(|i| (age(*i) as f32) < osc_fade) {
                let g = smooth(age(i) as f32 / osc_fade);
                w.x[0][i] *= g;
                w.x[1][i] *= g;
            }
        }
        self.t = start.saturating_add(n as u32);

        // balance: -1 = the oscillators alone, +1 = the sample layer alone, 0 = both in full
        let bal0 = p[ix::HY_BALANCE] * 0.01;
        let bal = |w: &Work, i: usize| if w.on(dst::BALANCE) { (bal0 + w.d[dst::BALANCE][i]).clamp(-1.0, 1.0) } else { bal0 };
        if bal0 > 0.0 || w.on(dst::BALANCE) {
            for i in 0..n {
                let g = 1.0 - bal(w, i).max(0.0);
                w.x[0][i] *= g;
                w.x[1][i] *= g;
            }
        }
        // sample layer: the zones this voice reads (a recording that is gone stops its layer)
        let mut zones = [None; LAYERS];
        for (ly, z) in self.layers.iter_mut().zip(zones.iter_mut()) {
            if ly.on {
                *z = c.keys.and_then(|k| k.zone(ly.zone).map(|zn| (zn, k.pcm(zn))));
                ly.on = z.is_some();
            }
        }
        let layered = zones.iter().any(|z| z.is_some());
        w.own = self.own && layered;
        if layered {
            self.recordings(c, n, zones, dt_a4, w);
            let smp = p[ix::SMP_LEVEL] * 0.01;
            for i in 0..n {
                let g = if w.on(dst::LAYER_LEVEL) { (smp + w.d[dst::LAYER_LEVEL][i]).clamp(0.0, 2.0) } else { smp };
                let g = g * (1.0 + bal(w, i).min(0.0));
                w.y[0][i] *= g;
                w.y[1][i] *= g;
            }
            if !w.own {
                // Hybrid 1's routing: the recording goes into the synth's filter and envelope
                for i in 0..n {
                    w.x[0][i] += w.y[0][i];
                    w.x[1][i] += w.y[1][i];
                }
            }
        }

        // filter: the cutoff in octaves, then coefficients for every sample
        let cut_oct = p[ix::FLT_CUTOFF].log2() + var * VAR_OCT * cd[2] + drift * DRIFT_OCT * self.drift[2];
        let analog = self.model != analog::model::CLEAN;
        // the analog models run at 2× and may open to 0.9·fs (a four-pole needs room above
        // 20 kHz to sound open)
        let (max_fc, half) = if analog { (0.9 * c.sr, 0.5) } else { (0.45 * c.sr, 1.0) };
        let (ktrack, envamt) = (p[ix::FLT_KEY] * 0.01, p[ix::FLT_ENV]);
        for i in 0..CHUNK {
            w.g[i] = cut_oct + ktrack * (w.note[i] - 60.0) / 12.0 + envamt * w.me[i];
        }
        if w.on(dst::CUTOFF) {
            w.g.iter_mut().zip(&w.d[dst::CUTOFF]).for_each(|(x, d)| *x += d);
        }
        cutoff(&mut w.g, n, max_fc, PI * inv_sr * half);
        let res0 = p[ix::FLT_RES] * 0.01;
        if w.on(dst::RES) {
            let res = w.moved(dst::RES, res0);
            if analog {
                for i in 0..CHUNK {
                    let (f, k, comp) = simd::coef_parts(self.model, self.ftype, res[i]);
                    w.g[i] *= f;
                    w.k[i] = k;
                    w.comp[i] = comp;
                }
            } else {
                w.k = res.map(|r| damp(r, self.ftype == LP24));
            }
        } else if analog {
            let (f, k, comp) = simd::coef_parts(self.model, self.ftype, res0);
            w.g.iter_mut().for_each(|g| *g *= f);
            w.k.fill(k);
            w.comp.fill(comp);
        } else {
            w.k.fill(damp(res0, self.ftype == LP24));
        }
        if self.drive_on {
            let shaper = |fd: f32| {
                let g = 1.0 + 24.0 * fd * fd;
                (g, 1.0 / g.sqrt().sqrt(), (fd * 20.0).min(1.0))
            };
            let fd = p[ix::FLT_DRIVE] * 0.01;
            if w.on(dst::DRIVE) {
                let fd = w.moved(dst::DRIVE, fd);
                for i in 0..CHUNK {
                    (w.shape[0][i], w.shape[1][i], w.shape[2][i]) = shaper(fd[i]);
                }
            } else {
                let (g, comp, mix) = shaper(fd);
                w.shape = [[g; CHUNK], [comp; CHUNK], [mix; CHUNK]];
            }
        }
    }

    /// The recordings of the sample layer into `w.y`.
    fn recordings(&mut self, c: &Ctx, n: usize, zones: [Option<(&Zone, &Pcm)>; LAYERS], dt_a4: f32, w: &mut Work) {
        let p = c.p;
        w.y = [[0.0; CHUNK]; 2];
        let tune = (((p[ix::SMP_COARSE] + p[ix::SMP_FINE] * 0.01) / 12.0).exp2() / dt_a4) as f64;
        let cloud = if self.granular && self.layers[0].on { zones[0].map(|z| (GrainCtl::new(p, c.sr), z)) } else { None };
        let moved = |w: &Work, ds: usize, i: usize| if w.on(ds) { w.d[ds][i] } else { 0.0 };
        for i in 0..n {
            // the recording follows the note's pitch: glide, bend and pitch modulation
            let step = w.dt[i] as f64 * tune;
            let held = if w.own { self.lenv.st != RELEASE } else { w.held[i] };
            if w.own {
                w.le[i] = self.lenv.tick(&c.lenv);
            }
            if let Some((k, (z, pcm))) = &cloud {
                let (pos, size) = (moved(w, dst::GRAIN_POS, i), moved(w, dst::GRAIN_SIZE, i));
                let (a, b) = self.grains.tick(k, c.bank, z, pcm, &self.layers[0], step, pos, size, moved(w, dst::GRAIN_DENSITY, i));
                w.y[0][i] = a;
                w.y[1][i] = b;
                continue;
            }
            for (ly, z) in self.layers.iter_mut().zip(zones.iter()) {
                let Some((z, pcm)) = z else { continue };
                if !ly.on {
                    continue;
                }
                let looping = z.loop_len > 0.0 && (held || z.loop_mode == LoopMode::Continuous);
                if looping && ly.pos >= z.loop_start + z.loop_len {
                    ly.pos -= z.loop_len * ((ly.pos - z.loop_start) / z.loop_len).floor();
                    ly.lapped = true;
                }
                if ly.pos >= z.end {
                    ly.on = false;
                    continue;
                }
                let (a, b) = z.read(pcm, ly.pos, ly.rate * step, looping, ly.lapped);
                w.y[0][i] += a * ly.gl;
                w.y[1][i] += b * ly.gr;
                ly.pos += ly.rate * step;
            }
        }
    }

    /// The noise source at colour `ncol` (−1..1), added to `x` at level `nl` per sample.
    fn hiss(&mut self, ncol: f32, sr: f32, nl: &[f32], x: &mut [Col; 2]) {
        let inv_sr = 1.0 / sr;
        let nlp_a = 1.0 - (-2.0 * PI * 1200.0 * inv_sr).exp();
        let [xl, xr] = x;
        let out = nl.iter().zip(xl.iter_mut().zip(xr)).filter(|(nl, _)| **nl > 0.0);
        match self.noise_mode {
            1 => {
                // Stereo tilt noise
                for (nl, (xl, xr)) in out {
                    let wl = xorshift(&mut self.rng);
                    let wr = xorshift(&mut self.rng);
                    self.noise_lp += (wl - self.noise_lp) * nlp_a;
                    self.noise_lp_r += (wr - self.noise_lp_r) * nlp_a;
                    let sl = if ncol < 0.0 { wl + (self.noise_lp - wl) * -ncol } else { wl - self.noise_lp * ncol };
                    let sr_ = if ncol < 0.0 { wr + (self.noise_lp_r - wr) * -ncol } else { wr - self.noise_lp_r * ncol };
                    *xl += sl * 0.5 * nl;
                    *xr += sr_ * 0.5 * nl;
                }
            }
            2 => {
                // Air: silky high-passed stereo breath
                let nhp_a = 1.0 - (-2.0 * PI * 3400.0 * inv_sr).exp();
                for (nl, (xl, xr)) in out {
                    let wl = xorshift(&mut self.rng);
                    let wr = xorshift(&mut self.rng);
                    self.noise_hp_l += (wl - self.noise_hp_l) * nhp_a;
                    self.noise_hp_r += (wr - self.noise_hp_r) * nhp_a;
                    let al = wl - self.noise_hp_l;
                    let ar = wr - self.noise_hp_r;
                    self.noise_lp += (al - self.noise_lp) * nlp_a;
                    self.noise_lp_r += (ar - self.noise_lp_r) * nlp_a;
                    let sl = if ncol < 0.0 { al + (self.noise_lp - al) * -ncol } else { al };
                    let sr_ = if ncol < 0.0 { ar + (self.noise_lp_r - ar) * -ncol } else { ar };
                    *xl += sl * 0.45 * nl;
                    *xr += sr_ * 0.45 * nl;
                }
            }
            3 => {
                // Tape: warm band-limited stereo hiss with subtle micro-dust; its cutoff tracks
                // Colour (-1 = warm dark cassette ~1.6 kHz, +1 = open reel ~11 kHz)
                let tape_fc = (4200.0 * 2f32.powf(ncol * 1.4)).min(0.45 * sr);
                let ntape_a = 1.0 - (-2.0 * PI * tape_fc * inv_sr).exp();
                let ntape_hp = 1.0 - (-2.0 * PI * 320.0 * inv_sr).exp();
                for (nl, (xl, xr)) in out {
                    let wl = xorshift(&mut self.rng);
                    let wr = xorshift(&mut self.rng);
                    let dust = if wl.abs() > 0.996 { wl * 1.4 } else { 0.0 };
                    self.noise_lp += (wl + dust - self.noise_lp) * ntape_a;
                    self.noise_lp_r += (wr - self.noise_lp_r) * ntape_a;
                    self.noise_hp_l += (self.noise_lp - self.noise_hp_l) * ntape_hp;
                    self.noise_hp_r += (self.noise_lp_r - self.noise_hp_r) * ntape_hp;
                    *xl += (self.noise_lp - self.noise_hp_l) * 0.45 * nl;
                    *xr += (self.noise_lp_r - self.noise_hp_r) * 0.45 * nl;
                }
            }
            _ => {
                for (nl, (xl, xr)) in out {
                    let w = xorshift(&mut self.rng);
                    self.noise_lp += (w - self.noise_lp) * nlp_a;
                    let s = if ncol < 0.0 { w + (self.noise_lp - w) * -ncol } else { w - self.noise_lp * ncol } * 0.5 * nl;
                    *xl += s;
                    *xr += s;
                }
            }
        }
    }

    /// Drive and filter of one voice, or of two whose filter settings match.
    fn filter(c: &Ctx, n: usize, vs: &mut [(&mut Voice, &mut Work)]) {
        let hb = &c.bank.hb;
        let (model, ftype, drive) = (vs[0].0.model, vs[0].0.ftype, vs[0].0.drive_on);
        let analog = model != analog::model::CLEAN;
        // channels: left and right of the first voice, then of the second; a voice alone leaves
        // two lanes idle
        let mut even = [[0f32; CHUNK]; 4];
        let mut odd = [[0f32; CHUNK]; 4];
        let at2x = analog || drive;
        if at2x {
            for (j, (v, w)) in vs.iter_mut().enumerate() {
                for ch in 0..2 {
                    let (e, o) = (&mut even[j * 2 + ch], &mut odd[j * 2 + ch]);
                    v.os[ch].up(&w.x[ch], n, hb, e, o);
                    if drive {
                        let [g, comp, mix] = &w.shape;
                        for x in [e, o] {
                            for i in 0..CHUNK {
                                x[i] += (saturate_tanh(g[i] * x[i]) * comp[i] - x[i]) * mix[i];
                            }
                        }
                    }
                }
            }
        }
        let zero = [f32x4::ZERO; CHUNK];
        let (mut g, mut k, mut a) = (zero, zero, zero);
        let last = vs.len() - 1;
        to_lanes([&vs[0].1.g, &vs[0].1.g, &vs[last].1.g, &vs[last].1.g], &mut g);
        to_lanes([&vs[0].1.k, &vs[0].1.k, &vs[last].1.k, &vs[last].1.k], &mut k);
        if analog {
            let (mut comp, mut b) = (zero, zero);
            to_lanes([&vs[0].1.comp, &vs[0].1.comp, &vs[last].1.comp, &vs[last].1.comp], &mut comp);
            to_lanes([&even[0], &even[1], &even[2], &even[3]], &mut a);
            to_lanes([&odd[0], &odd[1], &odd[2], &odd[3]], &mut b);
            let idle = [Analog::default(); 2];
            let mate = if last > 0 { vs[1].0.an } else { idle };
            let [a0, a1] = &vs[0].0.an;
            let mut st = Analog4::load([a0, a1, &mate[0], &mate[1]]);
            let run = match model {
                analog::model::CASCADE => by_mode!(analog_run[analog::model::CASCADE], ftype),
                analog::model::BITE => by_mode!(analog_run[analog::model::BITE], ftype),
                _ => by_mode!(analog_run[analog::model::LADDER], ftype),
            };
            run(&mut st, &mut a[..n], &mut b[..n], &g, &k, &comp);
            from_lanes(&a, &mut even);
            from_lanes(&b, &mut odd);
            for (j, (v, _)) in vs.iter_mut().enumerate() {
                for (ch, an) in v.an.iter_mut().enumerate() {
                    st.save(j * 2 + ch, an);
                    an.flush();
                }
            }
        }
        if at2x {
            for (j, (v, w)) in vs.iter_mut().enumerate() {
                for ch in 0..2 {
                    v.os[ch].down(&even[j * 2 + ch], &odd[j * 2 + ch], n, hb, &mut w.x[ch]);
                }
            }
        }
        if analog {
            return;
        }
        let idle = [[0f32; CHUNK]; 2];
        let mate = if last > 0 { &vs[1].1.x } else { &idle };
        to_lanes([&vs[0].1.x[0], &vs[0].1.x[1], &mate[0], &mate[1]], &mut a);
        let mut st = [[[0f32; 4]; 2]; 2];
        for (j, (v, _)) in vs.iter().enumerate() {
            for (st, svf) in st.iter_mut().zip(&v.svf) {
                for ch in 0..2 {
                    st[0][j * 2 + ch] = svf[ch].ic1;
                    st[1][j * 2 + ch] = svf[ch].ic2;
                }
            }
        }
        let mut lanes = st.map(|s| s.map(f32x4::from_array));
        by_mode!(svf_run[], ftype)(&mut lanes, &mut a[..n], &g, &k);
        let st = lanes.map(|s| s.map(f32x4::to_array));
        from_lanes(&a, &mut even);
        for (j, (v, w)) in vs.iter_mut().enumerate() {
            for ch in 0..2 {
                w.x[ch] = even[j * 2 + ch];
            }
            for (st, svf) in st.iter().zip(&mut v.svf) {
                for ch in 0..2 {
                    svf[ch] = Svf { ic1: st[0][j * 2 + ch], ic2: st[1][j * 2 + ch] };
                    svf[ch].flush();
                }
            }
        }
    }

    /// Amp, pan and the sample layer's own path: adds the voice to the output.
    fn finish(&mut self, c: &Ctx, w: &mut Work, l: &mut [f32], r: &mut [f32]) {
        let p = c.p;
        let mut n = l.len();
        let velg = (0.2 + 0.8 * self.vel).powi(2);
        // everything but the envelope: amp modulation, fade-in and steal fade
        let mut a = self.choir.as_ref().and_then(|c| c.velocity_gain()).copied().unwrap_or([velg; CHUNK]);
        if w.on(dst::AMP) {
            a.iter_mut().zip(&w.d[dst::AMP]).for_each(|(a, d)| *a *= (1.0 + d).max(0.0));
        }
        if self.fin_step > 0.0 {
            for a in &mut a[..n] {
                self.fin = (self.fin + self.fin_step).min(1.0);
                *a *= smooth(self.fin);
            }
            if self.fin >= 1.0 {
                self.fin_step = 0.0;
            }
        }
        if self.fade_step > 0.0 {
            for (i, a) in a[..n].iter_mut().enumerate() {
                self.fade -= self.fade_step;
                if self.fade <= 0.0 {
                    self.on = false;
                    n = i;
                    break;
                }
                *a *= smooth(self.fade);
            }
        }
        let (gl, gr) = balance(self.npan);
        let (mut pl, mut pr) = ([gl; CHUNK], [gr; CHUNK]);
        if w.on(dst::PAN) {
            for i in 0..CHUNK {
                (pl[i], pr[i]) = balance(w.d[dst::PAN][i] + self.npan);
            }
        }
        for i in 0..n {
            let g = w.ae[i] * a[i];
            l[i] += w.x[0][i] * g * pl[i];
            r[i] += w.x[1][i] * g * pr[i];
        }
        if w.own {
            // the layer's own path: filter (cutoff from its knob, the mod env, the key and the
            // matrix), its envelope, its pan
            if self.ltype != 0 {
                let lp24 = self.ltype == 2;
                let (oct, env, key) = (p[ix::LF_CUTOFF].log2(), p[ix::LF_ENV], p[ix::LF_KEY] * 0.01);
                for i in 0..CHUNK {
                    w.g[i] = oct + env * w.me[i] + key * (w.note[i] - 60.0) / 12.0;
                }
                if w.on(dst::LAYER_CUTOFF) {
                    w.g.iter_mut().zip(&w.d[dst::LAYER_CUTOFF]).for_each(|(x, d)| *x += d);
                }
                cutoff(&mut w.g, l.len(), 0.45 * c.sr, PI / c.sr);
                let lk = damp(p[ix::LF_RES] * 0.01, lp24);
                let mode = match self.ltype {
                    3 => BP,
                    4 => HP,
                    _ => LP12,
                };
                let [s0, s1] = &mut self.lsvf;
                for i in 0..n {
                    let cf = SvfCoef::new(w.g[i], lk);
                    let ca = SvfCoef::new(w.g[i], 1.0 / 0.5412);
                    for ch in 0..2 {
                        let y = &mut w.y[ch][i];
                        *y = if lp24 { s1[ch].tick(s0[ch].tick(*y, &ca, LP12), &cf, LP12) } else { s0[ch].tick(*y, &cf, mode) };
                    }
                }
            }
            let (gl, gr) = balance(p[ix::SMP_PAN] * 0.01);
            for i in 0..n {
                let g = w.le[i] * a[i];
                l[i] += w.y[0][i] * g * pl[i] * gl;
                r[i] += w.y[1][i] * g * pr[i] * gr;
            }
        }
        for s in [&mut self.noise_lp, &mut self.noise_lp_r, &mut self.noise_hp_l, &mut self.noise_hp_r] {
            if s.abs() < 1e-20 {
                *s = 0.0;
            }
        }
        for s in self.lsvf.iter_mut().flatten() {
            s.flush();
        }
        let silent_sustain = self.amp.st == SUSTAIN && c.amp.sus < 1e-4 && self.amp.v < 1e-4;
        // a layer on its own path keeps the voice alive while its envelope (and a recording or
        // the grain cloud) still sounds
        let layer_live = self.own
            && self.layers.iter().any(|ly| ly.on)
            && self.lenv.st != IDLE
            && !(self.lenv.st == SUSTAIN && c.lenv.sus < 1e-4 && self.lenv.v < 1e-4);
        if (self.amp.st == IDLE || silent_sustain) && !layer_live {
            self.on = false;
        }
    }

    #[inline(always)]
    fn peek_vlfo(&self, j: usize, wave: u8) -> f32 {
        let ph = self.vlfo_ph[j];
        match wave {
            0 => tables::read(tables::bank().table(SINE, 0, 0), ph),
            1 => {
                if ph < 0.25 {
                    4.0 * ph
                } else if ph < 0.75 {
                    2.0 - 4.0 * ph
                } else {
                    4.0 * ph - 4.0
                }
            }
            2 => 1.0 - 2.0 * ph,
            3 | 4 => self.vlfo_out[j],
            _ => {
                let s = ph * ph * (3.0 - 2.0 * ph);
                self.vlfo_prev[j] + (self.vlfo_sh[j] - self.vlfo_prev[j]) * s
            }
        }
    }

    #[inline(always)]
    fn tick_vlfo(&mut self, j: usize, wave: u8, dt: f32, slew: f32) -> f32 {
        let ph = self.vlfo_ph[j];
        let v = match wave {
            0 => tables::read(tables::bank().table(SINE, 0, 0), ph),
            1 => {
                if ph < 0.25 {
                    4.0 * ph
                } else if ph < 0.75 {
                    2.0 - 4.0 * ph
                } else {
                    4.0 * ph - 4.0
                }
            }
            2 => 1.0 - 2.0 * ph,
            3 => {
                if ph < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => self.vlfo_sh[j],
            _ => {
                let s = ph * ph * (3.0 - 2.0 * ph);
                self.vlfo_prev[j] + (self.vlfo_sh[j] - self.vlfo_prev[j]) * s
            }
        };
        let out = if wave == 3 || wave == 4 { self.vlfo_out[j] + (v - self.vlfo_out[j]) * slew } else { v };
        self.vlfo_out[j] = out;
        let next = ph + dt;
        if next >= 1.0 {
            self.vlfo_ph[j] = next - next.floor();
            self.vlfo_prev[j] = self.vlfo_sh[j];
            self.vlfo_sh[j] = xorshift(&mut self.vlfo_rng[j]);
        } else {
            self.vlfo_ph[j] = next;
        }
        out
    }

    /// Drift over `n` samples: every [`DRIFT_HOLD_S`] each wander picks a new random target,
    /// which it approaches with time constant [`DRIFT_TAU_S`] (a slow, smooth, never-repeating
    /// movement, like an analog oscillator's temperature drift).
    fn wander(&mut self, n: usize, sr: f32) {
        if self.drift_left as usize <= n {
            self.drift_left = (DRIFT_HOLD_S * sr) as u32;
            for j in 0..3 {
                self.drift_t[j] = xorshift(&mut self.rng);
            }
        } else {
            self.drift_left -= n as u32;
        }
        let a = 1.0 - (-(n as f32) / (DRIFT_TAU_S * sr)).exp();
        for j in 0..3 {
            self.drift[j] += (self.drift_t[j] - self.drift[j]) * a;
        }
    }

    /// The matrix sources that hold still over a chunk.
    fn sources(&self, c: &Ctx, s: &mut [f32; src::N]) {
        s[src::VEL as usize] = self.vel;
        s[src::WHEEL as usize] = c.wheel;
        s[src::RANDOM as usize] = self.rnd;
        s[src::KEY as usize] = (self.key as f32 - 60.0) / 60.0;
        s[src::MACRO1 as usize..src::MACRO1 as usize + 4].copy_from_slice(&c.macros);
    }
}

/// Active matrix slots from (source, destination, amount %), amounts in destination units.
pub fn slots(m: &[(u8, usize, f32); SLOTS]) -> ([(u8, usize, f32); SLOTS], usize) {
    let mut out = [(0u8, 0usize, 0f32); SLOTS];
    let mut n = 0;
    for &(srcv, ds, amt) in m {
        let ds = ds.min(dst::N - 1);
        let amt = amt * 0.01 * DEST_SCALE[ds];
        if srcv > 0 && (srcv as usize) < src::N && amt != 0.0 {
            out[n] = (srcv, ds, amt);
            n += 1;
        }
    }
    (out, n)
}

/// One oscillator alone (the exact table/mip path a voice uses), for measurements: `n`
/// samples of `wave` with `shape` 0..1 at `freq` Hz.
pub fn render_osc(wave: u8, shape: f32, freq: f32, sr: f32, n: usize) -> Vec<f32> {
    render_warped(wave, shape, warp::OFF, 0.0, freq, sr, n)
}

/// [`render_osc`] through a warp (FM: by a sine at the oscillator's own pitch).
pub fn render_warped(wave: u8, shape: f32, mode: u8, amt: f32, freq: f32, sr: f32, n: usize) -> Vec<f32> {
    let b = tables::bank();
    let dt = freq / sr;
    let o = Osc::new(b, wave, shape, Bank::mip(dt * warp_speed(mode, amt, 1.0)));
    let mut ph = 0f32;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let (q, g) = warp_phase(mode, amt, ph, (std::f32::consts::TAU * ph).sin(), dt, b.table(SINE, 0, 0));
        out.push(o.sample(q) * g);
        ph += dt;
        if ph >= 1.0 {
            ph -= 1.0;
        }
    }
    out
}
