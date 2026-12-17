//! One synth voice and its building blocks: envelope, state-variable filter, 2× oversampled
//! waveshaper. Everything here runs on the audio thread: no allocation, no locks.

use std::f32::consts::{FRAC_PI_4, PI, SQRT_2};

use super::analog::{self, Analog};
use super::params::{ix, Patch, DEST_SCALE, SLOTS};
use super::tables::{self, Bank, HB_TAPS, SAW, SINE, SQUARE, WIN};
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

/// A waveshaper run at twice the sample rate through a halfband FIR (31 taps) up and down.
/// Latency: 15 samples. One channel.
#[derive(Clone, Copy)]
pub struct Os2 {
    /// input history, newest last (doubled ring: `x[p..p+16]` is contiguous)
    x: [f32; 32],
    xp: usize,
    /// upsampled history: even-phase samples (8) and odd-phase samples (16)
    e: [f32; 16],
    ep: usize,
    o: [f32; 32],
    op: usize,
}

impl Default for Os2 {
    fn default() -> Self {
        Self { x: [0.0; 32], xp: 0, e: [0.0; 16], ep: 0, o: [0.0; 32], op: 0 }
    }
}

impl Os2 {
    #[inline(always)]
    fn push(buf: &mut [f32], p: &mut usize, half: usize, v: f32) {
        buf[*p] = v;
        buf[*p + half] = v;
        *p += 1;
        if *p == half {
            *p = 0;
        }
    }

    /// One input sample through `f` at 2× rate; returns one output sample. `f` sees the two
    /// sub-samples in time order (the even one, x[n−8], then the odd one half a sample later),
    /// so it may hold state (a filter).
    #[inline(always)]
    pub fn process(&mut self, x: f32, hb: &[f32; HB_TAPS], mut f: impl FnMut(f32) -> f32) -> f32 {
        Self::push(&mut self.x, &mut self.xp, 16, x);
        let h = &self.x[self.xp..self.xp + 16]; // h[15] = x[n], h[0] = x[n-15]
        let even = h[7];
        let mut odd = 0.0;
        for j in 0..HB_TAPS {
            odd += hb[j] * (h[7 - j] + h[8 + j]);
        }
        let a = f(even);
        let b = f(2.0 * odd);
        Self::push(&mut self.e, &mut self.ep, 8, a);
        Self::push(&mut self.o, &mut self.op, 16, b);
        let e = &self.e[self.ep..self.ep + 8]; // e[7] = newest
        let o = &self.o[self.op..self.op + 16]; // o[15] = newest
        let mut y = 0.5 * e[0];
        for j in 0..HB_TAPS {
            y += hb[j] * (o[7 - j] + o[8 + j]);
        }
        y
    }

    pub fn reset(&mut self) {
        *self = Self::default();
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

/// The table phase a warp reads at oscillator phase `ph` ∈ [0, 1), and the gain of that sample
/// (the sync window). `m`: the FM modulator's value (−1..1); `dt`: the oscillator's phase step;
/// `sine`: the sine table.
#[inline(always)]
fn warp_phase(mode: u8, a: f32, ph: f32, m: f32, dt: f32, sine: &[f32]) -> (f32, f32) {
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
            (q - q.floor(), g)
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
            let q1 = q1 - q1.floor();
            let q = q1 + b * tables::read(sine, q1);
            (q - q.floor(), 1.0)
        }
        warp::FM => {
            let q = ph + a * FM_DEPTH * m;
            (q - q.floor(), 1.0)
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
/// samples are read in [`Voice::render`] and summed with the oscillators before the drive and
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
fn window(b: &Bank, ph: f32, shape: f32) -> f32 {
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
            let w = window(b, g.ph, k.shape);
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
    t00: &'a [f32],
    t01: &'a [f32],
    t10: &'a [f32],
    t11: &'a [f32],
    w: f32,
    fm: f32,
    morph: bool,
    pw: f32,
    pulse: bool,
}

impl<'a> Osc<'a> {
    #[inline(always)]
    fn new(b: &'a Bank, wave: u8, shape: f32, dt: f32) -> Self {
        let (j0, j1, w) = b.select(dt);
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
    fn lv(&self, a: &[f32], b: &[f32], ph: f32) -> f32 {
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
    pub fn retarget(&mut self, key: u8, glide_samples: f32) {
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

    /// Renders and adds this voice into `l`/`r`. Clears `on` when the voice has finished.
    pub fn render(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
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
            self.wander(l.len(), c.sr);
        }
        let cd = &self.card;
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
        let sub = p[ix::SUB_LEVEL] * 0.01;
        let noise = p[ix::NOISE_LEVEL] * 0.01;
        let ncol = p[ix::NOISE_COLOR] * 0.01;
        let cut_oct = p[ix::FLT_CUTOFF].log2() + var * VAR_OCT * cd[2] + drift * DRIFT_OCT * self.drift[2];
        let res0 = p[ix::FLT_RES] * 0.01;
        let fdrive0 = p[ix::FLT_DRIVE] * 0.01;
        let ktrack = p[ix::FLT_KEY] * 0.01;
        let envamt = p[ix::FLT_ENV];
        let max_fc = 0.45 * c.sr;
        // the analog models run at 2× and may open to 0.9·fs (a four-pole needs room above
        // 20 kHz to sound open)
        let model = self.model;
        let analog = model != analog::model::CLEAN;
        let max_fc_an = 0.9 * c.sr;
        let velg = (0.2 + 0.8 * self.vel).powi(2);
        let n = self.n_uni;
        let n2 = self.n_uni2;
        let bend = if self.live { c.bend } else { 0.0 };
        let nlp_a = 1.0 - (-2.0 * PI * 1200.0 * inv_sr).exp();
        let nhp_a = 1.0 - (-2.0 * PI * 3400.0 * inv_sr).exp();
        // Tape hiss cutoff tracks noise Colour (-1 = warm dark cassette ~1.6 kHz, +1 = open reel ~11 kHz)
        let tape_fc = (4200.0 * 2f32.powf(ncol * 1.4)).min(0.45 * c.sr);
        let ntape_a = 1.0 - (-2.0 * PI * tape_fc * inv_sr).exp();
        let ntape_hp = 1.0 - (-2.0 * PI * 320.0 * inv_sr).exp();
        let p1 = (p[ix::O1_PAN] * 0.01).clamp(-1.0, 1.0);
        let (p1l, p1r) = (if p1 > 0.0 { 1.0 - p1 } else { 1.0 }, if p1 < 0.0 { 1.0 + p1 } else { 1.0 });
        let p2 = (p[ix::O2_PAN] * 0.01).clamp(-1.0, 1.0);
        let (p2l, p2r) = (if p2 > 0.0 { 1.0 - p2 } else { 1.0 }, if p2 < 0.0 { 1.0 + p2 } else { 1.0 });
        let wamt1 = p[ix::O1_WAMT] * 0.01;
        let wamt2 = p[ix::O2_WAMT] * 0.01;
        let wmod1 = c.slots[..c.nslots].iter().any(|s| s.1 == dst::WARP1);
        let wmod2 = c.slots[..c.nslots].iter().any(|s| s.1 == dst::WARP2);
        let warp1 = if wamt1 > 0.0 || wmod1 { self.warp1 } else { warp::OFF };
        let warp2 = if wamt2 > 0.0 || wmod2 { self.warp2 } else { warp::OFF };
        // osc 2 runs when it is heard or when it is osc 1's FM modulator
        let do2 = lvl2 > 0.0 || c.slots[..c.nslots].iter().any(|s| s.1 == dst::LVL2 && s.2 > 0.0) || warp1 == warp::FM;
        // filter damping and drive curve: per sample only when the matrix moves them
        let res_mod = c.slots[..c.nslots].iter().any(|s| s.1 == dst::RES);
        let drive_mod = c.slots[..c.nslots].iter().any(|s| s.1 == dst::DRIVE);
        let damp = |res: f32, lp24: bool| if lp24 { 1.0 / (1.3066 * 15.3f32.powf(res)) } else { 2.0 * 40f32.powf(-res) };
        let lp24 = self.ftype == LP24;
        let k_chunk = damp(res0, lp24);
        let shaper = |fd: f32| {
            let g = 1.0 + 24.0 * fd * fd;
            (g, g.powf(-0.25), (fd * 20.0).min(1.0))
        };
        let drive_chunk = shaper(fdrive0);

        let lfo_wave = [p[ix::L1_WAVE] as u8, p[ix::L2_WAVE] as u8];
        let lfo_dt = [c.lfo_hz[0] * inv_sr, c.lfo_hz[1] * inv_sr];
        let lfo_slew = 1.0 - (-1.0 / (0.002 * c.sr)).exp();
        // LFO rise: each LFO's depth fades in over its rise time from the note's start
        let rise = [p[ix::L1_RISE] * 0.001 * c.sr, p[ix::L2_RISE] * 0.001 * c.sr];

        // unison: detune ratios and stereo gains for this chunk (detune modulation sampled once)
        let mut srcv = [0f32; src::N];
        let mut dmod = [0f32; dst::N];
        self.sources(c, 0, &mut srcv);
        for j in 0..2 {
            if self.vlfo_mode[j] != 0 {
                let v = self.peek_vlfo(j, lfo_wave[j]);
                srcv[src::LFO1 as usize + j] = v;
                if j == 0 {
                    srcv[src::LFO1_WHEEL as usize] = v * c.wheel;
                }
            }
            if rise[j] > 1.0 && (self.t as f32) < rise[j] {
                let g = self.t as f32 / rise[j];
                srcv[src::LFO1 as usize + j] *= g;
                if j == 0 {
                    srcv[src::LFO1_WHEEL as usize] *= g;
                }
            }
        }
        Self::matrix(c, &srcv, &mut dmod);
        let det = (p[ix::UNI_DETUNE] * 0.01 + dmod[dst::DETUNE]).clamp(0.0, 1.0);
        let spread = MAX_SPREAD_ST * det * det;
        let width = p[ix::UNI_WIDTH] * 0.01;
        let blend = (p[ix::UNI_BLEND] * 0.01).clamp(0.0, 1.0);
        let build_uni = |count: usize, row: usize, sp: f32| {
            let mut rat = [1f32; MAX_UNI];
            let mut l = [0f32; MAX_UNI];
            let mut r = [0f32; MAX_UNI];
            let mut rm = 1f32;
            let mut energy = 0f32;
            for &off in UNI_OFF[row].iter().take(count) {
                let w = if count == 1 || off == 0.0 { 1.0 } else { blend };
                energy += w * w;
            }
            let norm = 1.0 / energy.max(1e-6).sqrt();
            for k in 0..count {
                rat[k] = (UNI_OFF[row][k] * sp / 12.0).exp2();
                rm = rm.max(rat[k]);
                let w = if count == 1 || UNI_OFF[row][k] == 0.0 { 1.0 } else { blend };
                let th = (UNI_PAN[row][k] * width + 1.0) * FRAC_PI_4;
                l[k] = th.cos() * SQRT_2 * norm * w;
                r[k] = th.sin() * SQRT_2 * norm * w;
            }
            (rat, l, r, rm)
        };
        let (ratio, gl, gr, rmax) = build_uni(n, self.uni_row, spread);
        let (ratio2, gl2, gr2, rmax2) = if self.o2_uni_indep {
            let det2 = (p[ix::O2_DETUNE] * 0.01 + dmod[dst::DETUNE]).clamp(0.0, 1.0);
            build_uni(n2, self.uni_row2, MAX_SPREAD_ST * det2 * det2)
        } else {
            (ratio, gl, gr, rmax)
        };
        let sine = b.table(SINE, 0, 0);

        // sample layer: the zones this voice reads (a recording that is gone stops its layer)
        let smp = p[ix::SMP_LEVEL] * 0.01;
        let smp_tune = (((p[ix::SMP_COARSE] + p[ix::SMP_FINE] * 0.01) / 12.0).exp2() / dt_a4) as f64;
        let mut zones = [None; LAYERS];
        for (ly, z) in self.layers.iter_mut().zip(zones.iter_mut()) {
            if ly.on {
                *z = c.keys.and_then(|k| k.zone(ly.zone).map(|zn| (zn, k.pcm(zn))));
                ly.on = z.is_some();
            }
        }
        let layered = zones.iter().any(|z| z.is_some());
        // a Hybrid's oscillators can come in under the recording's attack: a struck string or bar
        // takes 10-20 ms to speak, an oscillator none, and the ear hears the two as a flam
        let osc_fade = p[ix::SMP_OSCFADE] * 0.001 * c.sr;
        // the layer's own path: its filter, pan and envelope, after the synth's filter
        let own = self.own && layered;
        let gran = self.granular && layered && self.layers[0].on;
        let gk = if gran { Some(GrainCtl::new(p, c.sr)) } else { None };
        let lvl_mod = c.slots[..c.nslots].iter().any(|s| s.1 == dst::LAYER_LEVEL);
        let bal0 = p[ix::HY_BALANCE] * 0.01;
        let bal_mod = c.slots[..c.nslots].iter().any(|s| s.1 == dst::BALANCE);
        let lcut_oct = p[ix::LF_CUTOFF].log2();
        let lres = p[ix::LF_RES] * 0.01;
        let lenv_amt = p[ix::LF_ENV];
        let lkey = p[ix::LF_KEY] * 0.01;
        let ltype = self.ltype;
        let lk = damp(lres, ltype == 2);
        let lp = (p[ix::SMP_PAN] * 0.01).clamp(-1.0, 1.0);
        let (lpl, lpr) = (if lp > 0.0 { 1.0 - lp } else { 1.0 }, if lp < 0.0 { 1.0 + lp } else { 1.0 });

        for i in 0..l.len() {
            self.t = self.t.saturating_add(1);
            let me = self.menv.tick(&menv_c);
            let ae = self.amp.tick(&amp_c);
            self.sources(c, i, &mut srcv);
            srcv[src::MOD_ENV as usize] = me;
            for j in 0..2 {
                if self.vlfo_mode[j] != 0 {
                    let v = self.tick_vlfo(j, lfo_wave[j], lfo_dt[j], lfo_slew);
                    srcv[src::LFO1 as usize + j] = v;
                    if j == 0 {
                        srcv[src::LFO1_WHEEL as usize] = v * c.wheel;
                    }
                }
            }
            for (j, r) in rise.iter().enumerate() {
                if *r > 1.0 && (self.t as f32) < *r {
                    let g = self.t as f32 / r;
                    srcv[src::LFO1 as usize + j] *= g;
                    if j == 0 {
                        srcv[src::LFO1_WHEEL as usize] *= g;
                    }
                }
            }
            let mut d = [0f32; dst::N];
            Self::matrix(c, &srcv, &mut d);
            if self.glide_left > 0 {
                self.st += self.glide_step;
                self.glide_left -= 1;
                if self.glide_left == 0 {
                    self.st = self.st_target;
                }
            }
            let note = self.st + self.fine + bend + d[dst::PITCH];
            let dt_note = dt_a4 * ((note - 69.0) / 12.0).exp2();

            // oscillators: osc 2 first (it is osc 1's FM modulator, same sample); osc 2's own FM
            // reads osc 1 one sample late
            let dt1 = dt_note * ((c1 + d[dst::P1]) / 12.0).exp2();
            let dt2 = dt_note * ((c2 + d[dst::P2]) / 12.0).exp2();
            let (mut xl, mut xr) = (0.0, 0.0);
            if do2 {
                let wa = if wmod2 { (wamt2 + d[dst::WARP2]).clamp(0.0, 1.0) } else { wamt2 };
                let o2 = Osc::new(b, self.wave2, (sh2 + d[dst::SHAPE2]).clamp(0.0, 1.0), dt2 * rmax2 * warp_speed(warp2, wa, dt1 / dt2));
                let (mut a2l, mut a2r) = (0.0, 0.0);
                for k in 0..n2 {
                    let ph = self.ph2[k];
                    let (q, wg) = warp_phase(warp2, wa, ph, self.last1[k % n], dt2, sine);
                    let s = o2.sample(q) * wg;
                    self.last2[k] = s;
                    a2l += s * gl2[k];
                    a2r += s * gr2[k];
                    let mut ph = ph + dt2 * ratio2[k];
                    if ph >= 1.0 {
                        ph -= 1.0;
                    }
                    self.ph2[k] = ph;
                }
                let g2 = (lvl2 + d[dst::LVL2]).clamp(0.0, 1.0);
                xl += a2l * g2 * p2l;
                xr += a2r * g2 * p2r;
            }
            let wa = if wmod1 { (wamt1 + d[dst::WARP1]).clamp(0.0, 1.0) } else { wamt1 };
            let o1 = Osc::new(b, self.wave1, (sh1 + d[dst::SHAPE1]).clamp(0.0, 1.0), dt1 * rmax * warp_speed(warp1, wa, dt2 / dt1));
            let (mut a1l, mut a1r) = (0.0, 0.0);
            for k in 0..n {
                let ph = self.ph1[k];
                let (q, wg) = warp_phase(warp1, wa, ph, self.last2[k % n2], dt1, sine);
                let s = o1.sample(q) * wg;
                self.last1[k] = s;
                a1l += s * gl[k];
                a1r += s * gr[k];
                let mut ph = ph + dt1 * ratio[k];
                if ph >= 1.0 {
                    ph -= 1.0;
                }
                self.ph1[k] = ph;
            }
            let g1 = (lvl1 + d[dst::LVL1]).clamp(0.0, 1.0);
            xl += a1l * g1 * p1l;
            xr += a1r * g1 * p1r;
            if sub > 0.0 {
                let s = tables::read(sine, self.ph_sub) * sub;
                self.ph_sub += dt_note * self.sub_div;
                if self.ph_sub >= 1.0 {
                    self.ph_sub -= 1.0;
                }
                xl += s;
                xr += s;
            }
            let nl = (noise + d[dst::NOISE]).clamp(0.0, 1.0);
            if nl > 0.0 {
                match self.noise_mode {
                    1 => {
                        // Stereo tilt noise
                        let wl = xorshift(&mut self.rng);
                        let wr = xorshift(&mut self.rng);
                        self.noise_lp += (wl - self.noise_lp) * nlp_a;
                        self.noise_lp_r += (wr - self.noise_lp_r) * nlp_a;
                        let sl = if ncol < 0.0 { wl + (self.noise_lp - wl) * -ncol } else { wl - self.noise_lp * ncol };
                        let sr_ = if ncol < 0.0 { wr + (self.noise_lp_r - wr) * -ncol } else { wr - self.noise_lp_r * ncol };
                        xl += sl * 0.5 * nl;
                        xr += sr_ * 0.5 * nl;
                    }
                    2 => {
                        // Air: silky high-passed stereo breath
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
                        xl += sl * 0.45 * nl;
                        xr += sr_ * 0.45 * nl;
                    }
                    3 => {
                        // Tape: warm band-limited stereo hiss with subtle micro-dust
                        let wl = xorshift(&mut self.rng);
                        let wr = xorshift(&mut self.rng);
                        let dust = if wl.abs() > 0.996 { wl * 1.4 } else { 0.0 };
                        self.noise_lp += (wl + dust - self.noise_lp) * ntape_a;
                        self.noise_lp_r += (wr - self.noise_lp_r) * ntape_a;
                        self.noise_hp_l += (self.noise_lp - self.noise_hp_l) * ntape_hp;
                        self.noise_hp_r += (self.noise_lp_r - self.noise_hp_r) * ntape_hp;
                        xl += (self.noise_lp - self.noise_hp_l) * 0.45 * nl;
                        xr += (self.noise_lp_r - self.noise_hp_r) * 0.45 * nl;
                    }
                    _ => {
                        let w = xorshift(&mut self.rng);
                        self.noise_lp += (w - self.noise_lp) * nlp_a;
                        let s = if ncol < 0.0 { w + (self.noise_lp - w) * -ncol } else { w - self.noise_lp * ncol } * 0.5 * nl;
                        xl += s;
                        xr += s;
                    }
                }
            }
            if osc_fade > 1.0 && (self.t as f32) < osc_fade {
                let g = smooth(self.t as f32 / osc_fade);
                xl *= g;
                xr *= g;
            }
            // balance: -1 = the oscillators alone, +1 = the sample layer alone, 0 = both in full
            let bal = if bal_mod { (bal0 + d[dst::BALANCE]).clamp(-1.0, 1.0) } else { bal0 };
            let (syn_g, lay_g) = (1.0 - bal.max(0.0), 1.0 + bal.min(0.0));
            xl *= syn_g;
            xr *= syn_g;
            let (mut yl, mut yr) = (0.0f32, 0.0f32);
            if layered {
                // the recording follows the note's pitch: glide, bend and pitch modulation
                let step = dt_note as f64 * smp_tune;
                if let (Some(k), Some((z, pcm))) = (&gk, zones[0]) {
                    let (a, b) =
                        self.grains.tick(k, b, z, pcm, &self.layers[0], step, d[dst::GRAIN_POS], d[dst::GRAIN_SIZE], d[dst::GRAIN_DENSITY]);
                    yl += a;
                    yr += b;
                } else {
                    let held = if own { self.lenv.st != RELEASE } else { self.amp.st != RELEASE };
                    for (ly, z) in self.layers.iter_mut().zip(zones.iter()) {
                        let Some((z, pcm)) = z else { continue };
                        if !ly.on {
                            continue;
                        }
                        let looping = z.loop_len > 0.0 && (held || z.loop_mode == LoopMode::Continuous);
                        if looping && ly.pos >= z.loop_start + z.loop_len {
                            ly.pos -= z.loop_len * ((ly.pos - z.loop_start) / z.loop_len).floor();
                        }
                        if ly.pos >= z.end {
                            ly.on = false;
                            continue;
                        }
                        let (a, b) = z.read(pcm, ly.pos, looping);
                        yl += a * ly.gl;
                        yr += b * ly.gr;
                        ly.pos += ly.rate * step;
                    }
                }
                let g = if lvl_mod { (smp + d[dst::LAYER_LEVEL]).clamp(0.0, 2.0) } else { smp } * lay_g;
                yl *= g;
                yr *= g;
                if !own {
                    // Hybrid 1's routing: the recording goes into the synth's filter and envelope
                    xl += yl;
                    xr += yr;
                }
            }

            // filter: cutoff in octaves, coefficients every sample
            let oct = cut_oct + ktrack * (note - 60.0) / 12.0 + envamt * me + d[dst::CUTOFF];
            let res = if res_mod { (res0 + d[dst::RES]).clamp(0.0, 1.0) } else { res0 };
            let shape = if !self.drive_on {
                None
            } else if drive_mod {
                Some(shaper((fdrive0 + d[dst::DRIVE]).clamp(0.0, 1.0)))
            } else {
                Some(drive_chunk)
            };
            if analog {
                // drive and the analog model together at 2× (one up/down conversion)
                let fc = oct.exp2().clamp(16.0, max_fc_an);
                let mode = self.ftype;
                let cf = analog::Coef::new(model, mode, (PI * fc * inv_sr * 0.5).tan(), res);
                let (os, an) = (&mut self.os, &mut self.an);
                let [an0, an1] = an;
                let [os0, os1] = os;
                if let Some((g, comp, w)) = shape {
                    xl = os0.process(xl, &b.hb, |x| an0.tick(x + (saturate_tanh(g * x) * comp - x) * w, &cf, model, mode));
                    xr = os1.process(xr, &b.hb, |x| an1.tick(x + (saturate_tanh(g * x) * comp - x) * w, &cf, model, mode));
                } else {
                    xl = os0.process(xl, &b.hb, |x| an0.tick(x, &cf, model, mode));
                    xr = os1.process(xr, &b.hb, |x| an1.tick(x, &cf, model, mode));
                }
            } else {
                // drive into the filter
                if let Some((g, comp, w)) = shape {
                    let f = |x: f32| x + (saturate_tanh(g * x) * comp - x) * w;
                    xl = self.os[0].process(xl, &b.hb, f);
                    xr = self.os[1].process(xr, &b.hb, f);
                }
                let fc = oct.exp2().clamp(16.0, max_fc);
                let g = (PI * fc * inv_sr).tan();
                let k = if res_mod { damp(res, lp24) } else { k_chunk };
                if self.ftype == LP24 {
                    let ca = SvfCoef::new(g, 1.0 / 0.5412);
                    let cb = SvfCoef::new(g, k);
                    let [s0, s1] = &mut self.svf;
                    xl = s1[0].tick(s0[0].tick(xl, &ca, LP12), &cb, LP12);
                    xr = s1[1].tick(s0[1].tick(xr, &ca, LP12), &cb, LP12);
                } else {
                    let cf = SvfCoef::new(g, k);
                    xl = self.svf[0][0].tick(xl, &cf, self.ftype);
                    xr = self.svf[0][1].tick(xr, &cf, self.ftype);
                }
            }

            // amp, pan
            let amt = (1.0 + d[dst::AMP]).max(0.0);
            let mut vg = 1.0;
            if self.fin_step > 0.0 {
                self.fin += self.fin_step;
                if self.fin >= 1.0 {
                    self.fin = 1.0;
                    self.fin_step = 0.0;
                }
                vg *= smooth(self.fin);
            }
            if self.fade_step > 0.0 {
                self.fade -= self.fade_step;
                if self.fade <= 0.0 {
                    self.on = false;
                    break;
                }
                vg *= smooth(self.fade);
            }
            let a = ae * velg * amt * vg;
            let pan = (d[dst::PAN] + self.npan).clamp(-1.0, 1.0);
            let (pl, pr) = (if pan > 0.0 { 1.0 - pan } else { 1.0 }, if pan < 0.0 { 1.0 + pan } else { 1.0 });
            l[i] += xl * a * pl;
            r[i] += xr * a * pr;
            if own {
                // the layer's own path: filter (cutoff from its knob, the mod env, the key and the
                // matrix), its envelope, its pan
                let le = self.lenv.tick(&c.lenv);
                if ltype != 0 {
                    let oct = lcut_oct + lenv_amt * me + lkey * (note - 60.0) / 12.0 + d[dst::LAYER_CUTOFF];
                    let g = (PI * oct.exp2().clamp(16.0, max_fc) * inv_sr).tan();
                    let [s0, s1] = &mut self.lsvf;
                    match ltype {
                        2 => {
                            let ca = SvfCoef::new(g, 1.0 / 0.5412);
                            let cb = SvfCoef::new(g, lk);
                            yl = s1[0].tick(s0[0].tick(yl, &ca, LP12), &cb, LP12);
                            yr = s1[1].tick(s0[1].tick(yr, &ca, LP12), &cb, LP12);
                        }
                        t => {
                            let mode = match t {
                                3 => BP,
                                4 => HP,
                                _ => LP12,
                            };
                            let cf = SvfCoef::new(g, lk);
                            yl = s0[0].tick(yl, &cf, mode);
                            yr = s0[1].tick(yr, &cf, mode);
                        }
                    }
                }
                let la = le * velg * amt * vg;
                l[i] += yl * la * pl * lpl;
                r[i] += yr * la * pr * lpr;
            }
        }
        for s in self.svf.iter_mut().flatten() {
            s.flush();
        }
        if analog {
            for a in self.an.iter_mut() {
                a.flush();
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
            0 => (std::f32::consts::TAU * ph).sin(),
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
            0 => (std::f32::consts::TAU * ph).sin(),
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

    #[inline(always)]
    fn sources(&self, c: &Ctx, i: usize, s: &mut [f32; src::N]) {
        s[src::MOD_ENV as usize] = self.menv.v;
        s[src::LFO1 as usize] = c.lfo1[i];
        s[src::LFO2 as usize] = c.lfo2[i];
        s[src::VEL as usize] = self.vel;
        s[src::WHEEL as usize] = c.wheel;
        s[src::RANDOM as usize] = self.rnd;
        s[src::KEY as usize] = (self.key as f32 - 60.0) / 60.0;
        s[src::LFO1_WHEEL as usize] = c.lfo1[i] * c.wheel;
        s[src::MACRO1 as usize..src::MACRO1 as usize + 4].copy_from_slice(&c.macros);
    }

    #[inline(always)]
    fn matrix(c: &Ctx, s: &[f32; src::N], d: &mut [f32; dst::N]) {
        for &(sr, ds, amt) in &c.slots[..c.nslots] {
            d[ds] += s[sr as usize] * amt;
        }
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
    let o = Osc::new(b, wave, shape, dt * warp_speed(mode, amt, 1.0));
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
