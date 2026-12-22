//! Vocal-first algorithmic reverb ("Reverb" built-in, v2).
//!
//! Signal path (all allocation in `prepare`, none in `process`):
//!
//! ```text
//! dry ─┬─ wet input HPF/LPF ─ pre-delay ─┬─ velvet-noise early reflections ────────────┐
//!      │                                  └─ 4 allpass diffusers ─ 16-line FDN ─ late ─┤
//!      │                                                                               ├─ width ─ duck ─ mix
//!      └── envelope (ducking side-chain) ──────────────────────────────────────────────┘
//! ```
//!
//! * Late field: 16-line feedback delay network (Jot & Chaigne 1991; Schlecht & Habets 2017)
//!   with an orthonormal 16×16 Hadamard feedback matrix (fast Walsh–Hadamard), mutually
//!   incommensurate line lengths, and slow per-line delay modulation (cubic Hermite reads)
//!   so the modes never settle into a metallic ring.
//! * Frequency-dependent decay: every line carries a first-order low shelf and high shelf
//!   whose gains give the requested RT60 at DC (Bass), mid (Decay) and Nyquist (Tone)
//!   for that line's own length (Jot's absorption-filter rule `g = 10^(-3·L/T60)`).
//! * Early field: sparse velvet-noise taps (Järveläinen & Karjalainen 2007; Välimäki et al.
//!   2017) with different patterns per channel for decorrelation; none for the plate.
//! * Size scales the whole room (line lengths and the early reflections' span) on top of that,
//!   without touching the decay. A new reflection pattern fades in over the old one.
//! * Macro controls stay usable at every position: the decay is capped at 20 s, the
//!   high-band RT60 is always below the mid one, the network size follows the decay
//!   (short decays use short lines, long decays longer ones) and the wet level is
//!   partly normalised for decay, so "Mix" means about the same at every setting.

// per-line / per-channel DSP loops index several parallel arrays at once
#![allow(clippy::needless_range_loop)]

use wide::f32x4;

use crate::processor::{ParamBlock, ProcessCtx, Processor};

use super::ducker::WetDucker;
use super::{Biquad, FilterType};

/// Parameter slots, in the order of `catalog::params(FxKind::Reverb)`.
pub mod idx {
    pub const SIZE: usize = 0;
    pub const PRE: usize = 1;
    pub const LO: usize = 2;
    pub const HI: usize = 3;
    pub const WIDTH: usize = 4;
    pub const MIX: usize = 5;
    pub const TONE: usize = 6;
    pub const SPACE: usize = 7;
    pub const DUCK: usize = 8;
    pub const EARLY: usize = 9;
    pub const BASS: usize = 10;
    pub const MOD: usize = 11;
    pub const ROOM: usize = 12;
}

const N: usize = 16;
/// The 16 lines are computed four at a time.
const Q: usize = N / 4;
/// Longest stretch the feed-forward stages process at once (samples).
const CHUNK: usize = 32;
const ER_TAPS: usize = 24;
const DIFF: usize = 4;
const MAX_PRE_MS: f32 = 150.0;
/// Longest span the early reflections stretch to in a big room.
const MAX_ER_MS: f32 = 300.0;
/// How far the network size follows the decay on its own (Size at 100 %).
const MAX_AUTO: f32 = 1.8;
const MIN_AUTO: f32 = 0.6;
/// Network scale limits with Size: a closet to a cathedral.
const MAX_SCALE: f32 = 3.0;
const MIN_SCALE: f32 = 0.25;
/// Size's range (%): 100 % is the space's own size.
pub const ROOM_RANGE: (f32, f32) = (25.0, 400.0);
const MAX_MOD_MS: f32 = 0.6;
/// Longest decay the reverb accepts (s): room for ambient washes and big halls, the long end
/// FL's Reeverb 2 and Valhalla's reverbs offer. Every line's gain stays below 1 at any decay
/// (`Absorb`), so a long decay only rings longer; the knob's log taper keeps 0.2–2 s in its
/// first half.
pub const MAX_DECAY: f32 = 20.0;

/// Decay's range before format 3 (s): automation saved then is normalised over it.
const OLD_MAX_DECAY: f32 = 6.0;

/// Remaps a normalised (log) automation value of Decay from the 0.2–6 s range of projects before
/// format 3 to today's 0.2–20 s, so it lands on the same seconds.
pub fn migrate_auto_size(v: f32) -> f32 {
    let s = 0.2 * (OLD_MAX_DECAY / 0.2).powf(v.clamp(0.0, 1.0));
    (s / 0.2).ln() / (MAX_DECAY / 0.2).ln()
}

/// Character of the space: line lengths, early reflections, diffusion.
#[derive(Clone, Copy)]
struct Space {
    /// shortest / longest FDN line at scale 1 (ms)
    lines: (f32, f32),
    /// decay at which the network has scale 1 (s)
    t_ref: f32,
    /// early reflections: span (ms) and level
    er_ms: f32,
    er_gain: f32,
    /// input allpass coefficient
    diff: f32,
    late_gain: f32,
}

const SPACES: [Space; 4] = [
    // Plate: dense from the first millisecond, no discrete reflections
    Space { lines: (11.0, 47.0), t_ref: 1.5, er_ms: 0.0, er_gain: 0.0, diff: 0.72, late_gain: 1.0 },
    // Room: strong short reflections, small network
    Space { lines: (7.0, 31.0), t_ref: 0.6, er_ms: 45.0, er_gain: 0.7, diff: 0.55, late_gain: 0.9 },
    // Hall: wide reflections, long lines
    Space { lines: (23.0, 97.0), t_ref: 2.0, er_ms: 110.0, er_gain: 0.45, diff: 0.65, late_gain: 1.0 },
    // Ambience: mostly early energy, a short soft tail
    Space { lines: (5.0, 23.0), t_ref: 0.5, er_ms: 35.0, er_gain: 1.0, diff: 0.5, late_gain: 0.6 },
];

const DIFF_MS: [[f32; DIFF]; 2] = [[3.13, 4.71, 7.93, 11.27], [3.41, 5.29, 7.13, 10.69]];
/// The outputs are rows 5 and 11 (negated) of the network's own Hadamard matrix: orthogonal, so
/// left and right are uncorrelated, and already computed by the feedback.
const OUT_L: usize = 5;
const OUT_R: usize = 11;
/// Input sign pattern (decorrelates the injection across lines).
const IN_SIGN: u16 = 0b1011_0010_1101_0110;

#[inline]
fn sign(mask: u16, k: usize) -> f32 {
    if mask >> k & 1 == 1 {
        -1.0
    } else {
        1.0
    }
}

/// One value per line, four lines to a vector.
fn lanes(f: impl Fn(usize) -> f32) -> [f32x4; Q] {
    std::array::from_fn(|q| f32x4::from_array(std::array::from_fn(|k| f(q * 4 + k))))
}

#[inline]
fn flush(x: f32) -> f32 {
    // the long decay tail sits at very small values, so this flushes earlier than the
    // house `dsp::flush` threshold
    super::flush_to(x, 1e-18)
}

/// [`flush`] on four lanes.
#[inline(always)]
fn flush4(x: f32x4) -> f32x4 {
    x.abs().simd_ge(f32x4::splat(1e-18)) & x
}

/// Cubic Hermite (Catmull–Rom) interpolation between x0 and x1, on four lanes.
#[inline(always)]
fn hermite(f: f32x4, xm1: f32x4, x0: f32x4, x1: f32x4, x2: f32x4) -> f32x4 {
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

/// Power-of-two ring buffer with fractional reads. Delay `d` (samples) ≥ 2.
///
/// The first [`CHUNK`] samples are repeated after the end, so any run of up to `CHUNK` samples
/// is contiguous in `buf`.
struct Ring {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}
impl Ring {
    fn new(min_len: usize) -> Self {
        let n = (min_len + 4).next_power_of_two().max(CHUNK);
        Self { buf: vec![0.0; n + CHUNK], mask: n - 1, w: 0 }
    }
    fn empty() -> Self {
        Self::new(0)
    }
    #[inline(always)]
    fn at(&self, d: usize) -> f32 {
        self.buf[self.w.wrapping_sub(d) & self.mask]
    }
    /// The four samples `d + 2`, `d + 1`, `d`, `d - 1` behind (oldest first).
    #[inline(always)]
    fn four(&self, d: usize) -> f32x4 {
        let i = self.w.wrapping_sub(d + 2) & self.mask;
        let s: [f32; 4] = self.buf[i..i + 4].try_into().unwrap();
        f32x4::from_array(s)
    }
    /// `n` ≤ [`CHUNK`] samples in time order, the first of them `d` behind.
    #[inline(always)]
    fn run(&self, d: usize, n: usize) -> &[f32] {
        let i = self.w.wrapping_sub(d) & self.mask;
        &self.buf[i..i + n]
    }
    #[inline(always)]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        if self.w < CHUNK {
            self.buf[self.w + self.mask + 1] = x;
        }
        self.w = (self.w + 1) & self.mask;
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// The early reflections of both channels: delays (whole samples) and gains.
#[derive(Clone, Copy, PartialEq)]
struct Taps {
    pos: [[f32; ER_TAPS]; 2],
    gain: [[f32; ER_TAPS]; 2],
}
impl Taps {
    const NONE: Taps = Taps { pos: [[2.0; ER_TAPS]; 2], gain: [[0.0; ER_TAPS]; 2] };
}

/// Schroeder allpass with an integer delay.
struct Allpass {
    ring: Ring,
    d: usize,
}

/// First-order low shelf × first-order high shelf × mid gain: one line's absorption.
#[derive(Clone, Copy, Default)]
struct Absorb {
    g: f32,
    // low shelf (DC gain gl/gm, Nyquist 1)
    lb0: f32,
    lb1: f32,
    la1: f32,
    // high shelf (DC 1, Nyquist gh/gm)
    hb0: f32,
    hb1: f32,
    ha1: f32,
}
impl Absorb {
    /// `wl`, `wh`: prewarped crossovers tan(π f / sr).
    fn design(&mut self, gl: f32, gm: f32, gh: f32, wl: f32, wh: f32) {
        self.g = gm;
        // H(s) = (s + G·wc)/(s + wc), bilinear
        let gls = gl / gm;
        let d = 1.0 + wl;
        self.lb0 = (1.0 + gls * wl) / d;
        self.lb1 = (gls * wl - 1.0) / d;
        self.la1 = (wl - 1.0) / d;
        // H(s) = (G·s + wc)/(s + wc)
        let ghs = gh / gm;
        let d = 1.0 + wh;
        self.hb0 = (ghs + wh) / d;
        self.hb1 = (wh - ghs) / d;
        self.ha1 = (wh - 1.0) / d;
    }
}

/// [`Absorb`] of four lines at once.
#[derive(Clone, Copy, Default)]
struct Absorb4 {
    g: f32x4,
    lb0: f32x4,
    lb1: f32x4,
    la1: f32x4,
    lz: f32x4,
    hb0: f32x4,
    hb1: f32x4,
    ha1: f32x4,
    hz: f32x4,
}
impl Absorb4 {
    /// Takes the coefficients of four designed lines; the filter state stays.
    fn load(&mut self, a: &[Absorb; 4]) {
        let f = |g: fn(&Absorb) -> f32| f32x4::from_array([g(&a[0]), g(&a[1]), g(&a[2]), g(&a[3])]);
        self.g = f(|a| a.g);
        self.lb0 = f(|a| a.lb0);
        self.lb1 = f(|a| a.lb1);
        self.la1 = f(|a| a.la1);
        self.hb0 = f(|a| a.hb0);
        self.hb1 = f(|a| a.hb1);
        self.ha1 = f(|a| a.ha1);
    }
    /// Moves the coefficients the part `k` (0..1) of the way to `to`; the filter state stays.
    fn towards(&mut self, to: &Self, k: f32) {
        let k = f32x4::splat(k);
        for (a, b) in [
            (&mut self.g, to.g),
            (&mut self.lb0, to.lb0),
            (&mut self.lb1, to.lb1),
            (&mut self.la1, to.la1),
            (&mut self.hb0, to.hb0),
            (&mut self.hb1, to.hb1),
            (&mut self.ha1, to.ha1),
        ] {
            *a += (b - *a) * k;
        }
    }
    #[inline(always)]
    fn tick(&mut self, x: f32x4) -> f32x4 {
        // transposed direct form I, first order
        let y = self.lb0 * x + self.lz;
        self.lz = flush4(self.lb1 * x - self.la1 * y);
        let z = self.hb0 * y + self.hz;
        self.hz = flush4(self.hb1 * y - self.ha1 * z);
        z * self.g
    }
}

/// Orthonormal 16-point Walsh–Hadamard transform.
#[inline(always)]
fn wht16(o: [f32x4; Q]) -> [f32x4; Q] {
    let [a, b, c, d] = f32x4::transpose(o);
    let (a, b, c, d) = (a + b, a - b, c + d, c - d);
    let [a, b, c, d] = f32x4::transpose([a + c, b + d, a - c, b - d]);
    let (a, b, c, d) = (a + b, a - b, c + d, c - d);
    [(a + c) * 0.25, (b + d) * 0.25, (a - c) * 0.25, (b - d) * 0.25]
}

/// Resolved, derived settings for a parameter set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Derived {
    pub t_mid: f32,
    pub t_low: f32,
    pub t_high: f32,
    pub x_low: f32,
    pub x_high: f32,
    pub space: usize,
    /// Size of the network (line lengths) against the space's own.
    pub scale: f32,
    /// The part of `scale` that comes from Size alone (1 at 100 %).
    pub room: f32,
}

/// Maps the user parameters to the decay targets per band (also used by tests and the tail estimate).
pub fn derive(v: &[f32; crate::processor::MAX_PARAMS]) -> Derived {
    let space = (v[idx::SPACE].round().max(0.0) as usize).min(SPACES.len() - 1);
    let sp = SPACES[space];
    let t_mid = v[idx::SIZE].clamp(0.2, MAX_DECAY);
    let tone = (v[idx::TONE] / 100.0).clamp(-1.0, 1.0);
    // dark ↔ bright: highs die at 0.25 … 0.5 … 0.85 of the mid decay, crossover 1.5 … 3 … 6 kHz
    let hf_ratio = if tone < 0.0 { 0.5 + 0.25 * tone } else { 0.5 + 0.35 * tone };
    let bass = v[idx::BASS].clamp(0.5, 1.5);
    let auto = (t_mid / sp.t_ref).powf(0.4).clamp(MIN_AUTO, MAX_AUTO);
    // 0: a parameter block built without Size (instrument buses): the space's own size
    let room = if v[idx::ROOM] > 0.0 { v[idx::ROOM].clamp(ROOM_RANGE.0, ROOM_RANGE.1) / 100.0 } else { 1.0 };
    let scale = (auto * room).clamp(MIN_SCALE, MAX_SCALE);
    Derived {
        t_mid,
        t_low: t_mid * bass,
        t_high: t_mid * hf_ratio,
        x_low: 250.0,
        x_high: 3000.0 * 2f32.powf(tone),
        space,
        scale,
        room: scale / auto,
    }
}

/// What the UI draws a space from (`ui/src/api/reverbSpaces.json`, checked by
/// `tests/reverb_spaces.rs`): its delay lines at scale 1, the decay at scale 1 and its early
/// reflections.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceInfo {
    pub name: &'static str,
    /// The 16 network lines at scale 1 (ms).
    pub line_ms: Vec<f32>,
    pub t_ref: f32,
    pub er_ms: f32,
    pub er_gain: f32,
    pub late_gain: f32,
}

pub const SPACE_NAMES: [&str; 4] = ["Plate", "Room", "Hall", "Ambience"];
/// Limits of the network scale that follows the decay by itself.
pub const AUTO_LIMITS: (f32, f32) = (MIN_AUTO, MAX_AUTO);
/// Network scale limits with Size on top.
pub const SCALE_LIMITS: (f32, f32) = (MIN_SCALE, MAX_SCALE);

pub fn space_info() -> Vec<SpaceInfo> {
    SPACES
        .iter()
        .zip(SPACE_NAMES)
        .map(|(sp, name)| SpaceInfo {
            name,
            line_ms: (0..N).map(|k| ReverbV2::line_ms(sp, k)).collect(),
            t_ref: sp.t_ref,
            er_ms: sp.er_ms,
            er_gain: sp.er_gain,
            late_gain: sp.late_gain,
        })
        .collect()
}

/// The size of a room whose echoes recur as often as the network's (m): the mean line delay is
/// the mean free path, `4V/S`, which for a cube of side `L` is `2L/3`. A plate has no room; the
/// number still compares spaces with each other.
pub fn equivalent_room_m(v: &[f32; crate::processor::MAX_PARAMS]) -> f32 {
    const SOUND_M_PER_S: f32 = 343.0;
    let d = derive(v);
    let sp = &SPACES[d.space];
    let mean_ms = (0..N).map(|k| ReverbV2::line_ms(sp, k)).sum::<f32>() / N as f32;
    1.5 * mean_ms * d.scale / 1000.0 * SOUND_M_PER_S
}

/// How long the effect keeps sounding after its input goes silent (s): down to −140 dB
/// (2.33 × the longest band RT60, rounded up) plus pre-delay, early reflections, diffusers
/// and the ducking release.
pub fn tail_seconds(v: &[f32; crate::processor::MAX_PARAMS]) -> f32 {
    let d = derive(v);
    let sp = SPACES[d.space];
    v[idx::PRE].clamp(0.0, MAX_PRE_MS) / 1000.0 + er_span_ms(&sp, &d) / 1000.0 + 2.5 * d.t_mid.max(d.t_low) + 0.3
}

/// The RT60 the network is designed to have at frequency `f` (s): the mean over lines of
/// −3·L / log10|H_line(f)|. Used by the tests (measured vs designed) and usable by a UI curve.
pub fn design_rt60(v: &[f32; crate::processor::MAX_PARAMS], f: f32, sr: f32) -> f32 {
    let d = derive(v);
    let sp = SPACES[d.space];
    let wl = (std::f32::consts::PI * d.x_low / sr).tan();
    let wh = (std::f32::consts::PI * d.x_high.min(sr * 0.4) / sr).tan();
    let w = 2.0 * std::f32::consts::PI * f / sr;
    let (c, s) = (w.cos(), -w.sin()); // z^-1
    let mag1 = |b0: f32, b1: f32, a1: f32| {
        let (nr, ni) = (b0 + b1 * c, b1 * s);
        let (dr, di) = (1.0 + a1 * c, a1 * s);
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    };
    let mut acc = 0f32;
    for k in 0..N {
        let len = ReverbV2::line_ms(&sp, k) * d.scale / 1000.0;
        let g = |t: f32| 10f32.powf(-3.0 * len / t);
        let mut a = Absorb::default();
        a.design(g(d.t_low), g(d.t_mid), g(d.t_high), wl, wh);
        let m = a.g * mag1(a.lb0, a.lb1, a.la1) * mag1(a.hb0, a.hb1, a.ha1);
        acc += -3.0 * len / m.log10();
    }
    acc / N as f32
}

/// The early reflections' span (ms): a bigger room's walls answer later.
fn er_span_ms(sp: &Space, d: &Derived) -> f32 {
    (sp.er_ms * d.room).min(MAX_ER_MS)
}

/// Wet-level normalisation: long decays get louder, but only gently.
fn wet_norm(t_mid: f32) -> f32 {
    0.62 * t_mid.max(0.2).powf(-0.3)
}

pub struct ReverbV2 {
    sr: f32,
    v: [f32; crate::processor::MAX_PARAMS],
    have_params: bool,
    // input
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    pre: [Ring; 2],
    pre_target: f32,
    pre_cur: f32,
    // early reflections
    er: Taps,
    /// The pattern being left while a new one fades in, and how far the fade is (1 = done).
    er_old: Taps,
    er_fade: f32,
    er_fade_step: f32,
    /// The newest pattern asked for (it waits for a running fade).
    er_next: Taps,
    er_lvl: f32,
    er_lp: [f32; 2],
    er_lp_k: f32,
    // diffusers and FDN
    diff: [[Allpass; DIFF]; 2],
    diff_g: f32,
    lines: [Ring; N],
    len_target: [f32x4; Q],
    len_cur: [f32x4; Q],
    absorb: [Absorb4; Q],
    /// Where `absorb` is going, and in how many samples: a step in the loop's gain would click.
    absorb_to: [Absorb4; Q],
    absorb_left: usize,
    /// Phasors (cos, sin) of the delay modulation, and their rotation per sample.
    lfo: [(f32x4, f32x4); Q],
    lfo_rot: [(f32x4, f32x4); Q],
    in_gain: [f32x4; Q],
    mod_depth: f32,
    late_gain: f32,
    /// `late_gain` as the last sample had it (it follows as the line lengths do).
    late_cur: f32,
    /// `norm` likewise: a new decay must not step the level.
    norm_cur: f32,
    // output
    width: f32,
    width_cur: f32,
    wet_g: f32,
    dry_g: f32,
    wet_cur: f32,
    dry_cur: f32,
    norm: f32,
    duck: WetDucker,
    k_param: f32,
    k_len: f32,
    /// Input gain while it fades in, and its step per sample.
    fade: (f32, f32),
    wet: Vec<f32>,
    wet_n: usize,
}

impl Default for ReverbV2 {
    fn default() -> Self {
        let mut v = [0f32; crate::processor::MAX_PARAMS];
        v[idx::SIZE] = 1.0;
        v[idx::PRE] = 25.0;
        v[idx::LO] = 300.0;
        v[idx::HI] = 7000.0;
        v[idx::WIDTH] = 100.0;
        v[idx::MIX] = 15.0;
        v[idx::EARLY] = 50.0;
        v[idx::BASS] = 1.0;
        v[idx::MOD] = 50.0;
        Self {
            sr: 0.0,
            v,
            have_params: false,
            hp: [Biquad::default(); 2],
            lp: [Biquad::default(); 2],
            pre: [Ring::empty(), Ring::empty()],
            pre_target: 0.0,
            pre_cur: 0.0,
            er: Taps::NONE,
            er_old: Taps::NONE,
            er_fade: 1.0,
            er_fade_step: 1.0,
            er_next: Taps::NONE,
            er_lvl: 0.0,
            er_lp: [0.0; 2],
            er_lp_k: 1.0,
            diff: std::array::from_fn(|_| std::array::from_fn(|_| Allpass { ring: Ring::empty(), d: 1 })),
            diff_g: 0.6,
            lines: std::array::from_fn(|_| Ring::empty()),
            len_target: [f32x4::splat(2.0); Q],
            len_cur: [f32x4::splat(2.0); Q],
            absorb: [Absorb4::default(); Q],
            absorb_to: [Absorb4::default(); Q],
            absorb_left: 0,
            lfo: [(f32x4::ONE, f32x4::ZERO); Q],
            lfo_rot: [(f32x4::ONE, f32x4::ZERO); Q],
            in_gain: lanes(|k| sign(IN_SIGN, k)),
            mod_depth: 0.0,
            late_gain: 1.0,
            late_cur: 1.0,
            norm_cur: 1.0,
            width: 1.0,
            width_cur: 1.0,
            wet_g: 0.3,
            dry_g: 1.0,
            wet_cur: 0.3,
            dry_cur: 1.0,
            norm: 1.0,
            duck: WetDucker::default(),
            k_param: 1.0,
            k_len: 1.0,
            fade: (1.0, 0.0),
            wet: vec![],
            wet_n: 0,
        }
    }
}

/// Small deterministic PRNG for the tap patterns (xorshift32).
fn rng(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn coef(sr: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (sr * ms / 1000.0)).exp()
}

/// Delay-modulation rate of line `k`: 0.25 … 1.1 Hz, spread across the lines.
fn lfo_hz(k: usize) -> f32 {
    0.25 + 0.85 * ((k as f32 * 0.381_966 + 0.13).fract())
}

impl ReverbV2 {
    /// Sets every LFO to its phase at time `t` (s); phases start spread by the golden angle.
    fn sync_lfo(&mut self, t: f64) {
        let ph: [f32; N] = std::array::from_fn(|k| {
            let cycles = (lfo_hz(k) as f64 * t).fract();
            (cycles * std::f64::consts::TAU) as f32 + k as f32 * 2.399_963
        });
        let (c, s) = (lanes(|k| ph[k].cos()), lanes(|k| ph[k].sin()));
        self.lfo = std::array::from_fn(|q| (c[q], s[q]));
    }

    fn line_ms(sp: &Space, k: usize) -> f32 {
        // geometric spread plus an irrational jitter keeps the lengths incommensurate
        let (a, b) = sp.lines;
        let t = k as f32 / (N - 1) as f32;
        let jitter = 1.0 + 0.06 * ((k as f32 * 0.618_034).fract() - 0.5);
        a * (b / a).powf(t) * jitter
    }

    /// Change just the smoothed mix targets. Instrument macros keep the room design fixed.
    pub(crate) fn set_mix(&mut self, percent: f32) {
        self.v[idx::MIX] = percent;
        let m = percent.clamp(0.0, 100.0) / 100.0;
        self.wet_g = (2.0 * m).min(1.0);
        self.dry_g = (2.0 * (1.0 - m)).min(1.0);
    }

    /// The absorption filters at their new settings; their state stays.
    fn land_absorb(&mut self) {
        for (a, to) in self.absorb.iter_mut().zip(&self.absorb_to) {
            *a = Absorb4 { lz: a.lz, hz: a.hz, ..*to };
        }
        self.absorb_left = 0;
    }

    /// The input fades in over the next `secs` (after a `reset` in the middle of a sound).
    pub(crate) fn fade_in(&mut self, secs: f32) {
        self.fade = (0.0, 1.0 / (secs * self.sr));
    }

    /// The exponential ramp never reaches zero exactly. Park below -100 dB.
    pub(crate) fn wet_faded(&self) -> bool {
        self.wet_g == 0.0 && self.wet_cur < 1e-5
    }

    fn apply(&mut self, first: bool) {
        if self.sr <= 0.0 {
            return;
        }
        let sr = self.sr;
        let v = self.v;
        let d = derive(&v);
        let sp = SPACES[d.space];
        // input filters on the wet
        let lo = v[idx::LO].clamp(20.0, 1000.0);
        let hi = v[idx::HI].clamp(1000.0, 20000.0).min(sr * 0.45);
        for c in 0..2 {
            self.hp[c].set(FilterType::Highpass, sr, lo, 0.707, 0.0);
            self.lp[c].set(FilterType::Lowpass, sr, hi, 0.707, 0.0);
        }
        self.pre_target = (v[idx::PRE].clamp(0.0, MAX_PRE_MS) / 1000.0 * sr).max(2.0);
        // early reflections: one velvet pulse per segment, sign random, level falls ~20 dB over the span
        let er_len = er_span_ms(&sp, &d) / 1000.0 * sr;
        let mut taps = Taps::NONE;
        for c in 0..2 {
            let mut s = 0x9E37_79B9u32 ^ (c as u32 + 1).wrapping_mul(0x85EB_CA6B) ^ (d.space as u32) << 7;
            let mut sum = 0f32;
            for t in 0..ER_TAPS {
                let pos = (t as f32 + rng(&mut s)) / ER_TAPS as f32;
                let sg = if rng(&mut s) < 0.5 { -1.0 } else { 1.0 };
                taps.pos[c][t] = (2.0 + pos * er_len).round();
                let g = (-2.3 * pos).exp();
                taps.gain[c][t] = sg * g;
                sum += g * g;
            }
            let n = if sum > 0.0 { 1.0 / sum.sqrt() } else { 0.0 };
            for g in taps.gain[c].iter_mut() {
                *g *= n;
            }
        }
        self.er_next = taps;
        if first {
            self.er = taps;
            self.er_fade = 1.0;
        }
        self.er_lvl = sp.er_gain * (v[idx::EARLY].clamp(0.0, 100.0) / 50.0);
        self.er_lp_k = 1.0 - (-2.0 * std::f32::consts::PI * (0.6 * hi).min(sr * 0.45) / sr).exp();
        self.diff_g = sp.diff;
        // a smaller network of the same decay recirculates more often and gets louder: level it, so
        // Size changes the room and not the Mix
        self.late_gain = if d.room == 1.0 { sp.late_gain } else { sp.late_gain * d.room.sqrt() };
        // FDN lengths and absorption
        let wl = (std::f32::consts::PI * d.x_low / sr).tan();
        let wh = (std::f32::consts::PI * d.x_high.min(sr * 0.4) / sr).tan();
        let mut absorb = [Absorb::default(); N];
        let len: [f32; N] = std::array::from_fn(|k| Self::line_ms(&sp, k) * d.scale / 1000.0 * sr);
        for k in 0..N {
            let ls = len[k] / sr;
            let g = |t: f32| 10f32.powf(-3.0 * ls / t);
            absorb[k].design(g(d.t_low), g(d.t_mid), g(d.t_high), wl, wh);
        }
        self.absorb_to.iter_mut().zip(absorb.as_chunks::<4>().0).for_each(|(a, b)| a.load(b));
        self.absorb_left = ((0.02 * sr) as usize).max(1);
        self.len_target = lanes(|k| len[k]);
        let w = |k: usize| 2.0 * std::f32::consts::PI * lfo_hz(k) / sr;
        let (c, s) = (lanes(|k| w(k).cos()), lanes(|k| w(k).sin()));
        self.lfo_rot = std::array::from_fn(|q| (c[q], s[q]));
        if first {
            self.len_cur = self.len_target;
            self.late_cur = self.late_gain;
            self.pre_cur = self.pre_target;
            self.land_absorb();
        }
        self.mod_depth = v[idx::MOD].clamp(0.0, 100.0) / 100.0 * MAX_MOD_MS / 1000.0 * sr;
        self.width = v[idx::WIDTH].clamp(0.0, 100.0) / 100.0;
        self.set_mix(v[idx::MIX]);
        self.norm = wet_norm(d.t_mid);
        self.duck.set_depth_db(v[idx::DUCK]);
        if first {
            self.norm_cur = self.norm;
            self.wet_cur = self.wet_g;
            self.dry_cur = self.dry_g;
            self.width_cur = self.width;
        }
    }
}

impl ReverbV2 {
    /// At most [`CHUNK`] samples, `at` samples into the block.
    fn stretch(&mut self, l: &mut [f32], r: &mut [f32], at: usize) {
        let n = l.len();
        let kp = self.k_param;
        let kl = self.k_len;
        // ducking side-chain from the dry input (the target moves slowly: every 16 samples)
        let mut duck = [0f32; CHUNK];
        for i in 0..n {
            duck[i] = self.duck.tick(l[i], r[i], (at + i).is_multiple_of(16));
        }

        // pre-delay per sample; settled: the early taps sit on whole samples, no interpolation
        let mut pd = [0f32; CHUNK];
        for p in &mut pd[..n] {
            self.pre_cur += (self.pre_target - self.pre_cur) * kp;
            *p = self.pre_cur;
        }
        let settled = (self.pre_target - pd[0]).abs() < 1e-3;
        let pd_i = self.pre_target.round() as usize;
        let dg = self.diff_g;
        // a new tap pattern (Size, Space) fades in over the old one: taps never jump
        if self.er_fade >= 1.0 && self.er_next != self.er {
            self.er_old = self.er;
            self.er = self.er_next;
            self.er_fade = 0.0;
        }
        let fade0 = self.er_fade;
        let mut er = [[0f32; CHUNK]; 2];
        let mut dif = [[0f32; CHUNK]; 2];
        for (c, x) in [&*l, &*r].into_iter().enumerate() {
            // wet input: band-limit, then into the pre-delay
            let ring = &mut self.pre[c];
            let mut gain = self.fade.0;
            for &x in x {
                gain = (gain + self.fade.1).min(1.0);
                ring.push(flush(self.lp[c].tick(self.hp[c].tick(x * gain))));
            }
            if self.er_lvl > 0.0 {
                let pre = settled.then_some(pd_i);
                let mut s = [0f32; CHUNK];
                sum_taps(ring, &self.er, c, pre, &pd, &mut s[..n]);
                if fade0 < 1.0 {
                    let mut old = [0f32; CHUNK];
                    sum_taps(ring, &self.er_old, c, pre, &pd, &mut old[..n]);
                    for i in 0..n {
                        let k = (fade0 + self.er_fade_step * (i + 1) as f32).min(1.0);
                        s[i] = old[i] + (s[i] - old[i]) * k;
                    }
                }
                for i in 0..n {
                    self.er_lp[c] = flush(self.er_lp[c] + (s[i] - self.er_lp[c]) * self.er_lp_k);
                    er[c][i] = self.er_lp[c] * self.er_lvl;
                }
            }
            // input diffusion: every allpass delay is at least one stretch long
            let x = &mut dif[c];
            for i in 0..n {
                x[i] = read_lin(ring, pd[i], n - 1 - i);
            }
            for a in self.diff[c].iter_mut() {
                let mut v = [0f32; CHUNK];
                for ((v, x), z) in v[..n].iter_mut().zip(&mut x[..n]).zip(a.ring.run(a.d, n)) {
                    let y = -dg * *x + z;
                    *v = flush(*x + dg * y);
                    *x = y;
                }
                v[..n].iter().for_each(|v| a.ring.push(*v));
            }
        }

        self.fade.0 = (self.fade.0 + self.fade.1 * n as f32).min(1.0);
        self.er_fade = (fade0 + self.er_fade_step * n as f32).min(1.0);

        if self.absorb_left > n {
            let k = n as f32 / self.absorb_left as f32;
            self.absorb.iter_mut().zip(&self.absorb_to).for_each(|(a, to)| a.towards(to, k));
            self.absorb_left -= n;
        } else if self.absorb_left > 0 {
            self.land_absorb();
        }

        // late field
        let mut late = [[0f32; CHUNK]; 2];
        let depth = f32x4::splat(self.mod_depth);
        for i in 0..n {
            let mut o = [f32x4::ZERO; Q];
            for q in 0..Q {
                self.len_cur[q] += (self.len_target[q] - self.len_cur[q]) * kl;
                let (c, s) = self.lfo[q];
                let (rc, rs) = self.lfo_rot[q];
                self.lfo[q] = (c * rc - s * rs, c * rs + s * rc);
                let d = (self.len_cur[q] + depth * (1.0 + s)).max(f32x4::splat(2.0));
                let di = d.trunc_int();
                let f = d - f32x4::from_i32x4(di);
                let di = di.to_array();
                let ln = &self.lines[q * 4..q * 4 + 4];
                let [x2, x1, x0, xm1] = f32x4::transpose([
                    ln[0].four(di[0] as usize),
                    ln[1].four(di[1] as usize),
                    ln[2].four(di[2] as usize),
                    ln[3].four(di[3] as usize),
                ]);
                o[q] = self.absorb[q].tick(hermite(f, xm1, x0, x1, x2));
            }
            let o = wht16(o);
            late[0][i] = o[OUT_L / 4].to_array()[OUT_L % 4];
            late[1][i] = -o[OUT_R / 4].to_array()[OUT_R % 4];
            let (a, b) = (dif[0][i], dif[1][i]);
            let x = f32x4::from_array([a, b, a, b]);
            for q in 0..Q {
                let v = flush4(o[q] + x * self.in_gain[q] * 0.35).to_array();
                for (ln, v) in self.lines[q * 4..q * 4 + 4].iter_mut().zip(v) {
                    ln.push(v);
                }
            }
        }

        // output
        for i in 0..n {
            self.norm_cur += (self.norm - self.norm_cur) * kp;
            let g = self.norm_cur * duck[i];
            self.late_cur += (self.late_gain - self.late_cur) * kl;
            let wl = (late[0][i] * self.late_cur + er[0][i]) * g;
            let wr = (late[1][i] * self.late_cur + er[1][i]) * g;
            self.width_cur += (self.width - self.width_cur) * kp;
            self.wet_cur += (self.wet_g - self.wet_cur) * kp;
            self.dry_cur += (self.dry_g - self.dry_cur) * kp;
            let mid = (wl + wr) * 0.5;
            let side = (wl - wr) * 0.5 * self.width_cur;
            if at + i < self.wet_n {
                self.wet[at + i] = mid;
            }
            l[i] = l[i] * self.dry_cur + (mid + side) * self.wet_cur;
            r[i] = r[i] * self.dry_cur + (mid - side) * self.wet_cur;
        }
    }
}

/// The early reflections of channel `c` added into `out`. `pre`: the settled pre-delay in whole
/// samples (no interpolation), otherwise `pd` has it per sample.
#[inline(always)]
fn sum_taps(ring: &Ring, taps: &Taps, c: usize, pre: Option<usize>, pd: &[f32; CHUNK], out: &mut [f32]) {
    let n = out.len();
    for (&pos, &g) in taps.pos[c].iter().zip(&taps.gain[c]) {
        if let Some(pre) = pre {
            for (s, x) in out.iter_mut().zip(ring.run(pre + pos as usize + n - 1, n)) {
                *s += x * g;
            }
        } else {
            for (i, s) in out.iter_mut().enumerate() {
                *s += read_lin(ring, pd[i] + pos, n - 1 - i) * g;
            }
        }
    }
}

/// Linear read `d` behind the sample that was newest `later` pushes ago.
#[inline(always)]
fn read_lin(ring: &Ring, d: f32, later: usize) -> f32 {
    let di = d as usize;
    let f = d - di as f32;
    let a = ring.at(di + later);
    a + (ring.at(di + 1 + later) - a) * f
}

impl Processor for ReverbV2 {
    fn prepare(&mut self, sr: f32, max: usize) {
        self.sr = sr;
        let ms = |x: f32| (x / 1000.0 * sr) as usize;
        self.pre = [Ring::new(ms(MAX_PRE_MS + MAX_ER_MS) + 8), Ring::new(ms(MAX_PRE_MS + MAX_ER_MS) + 8)];
        for c in 0..2 {
            for (i, a) in self.diff[c].iter_mut().enumerate() {
                let d = ms(DIFF_MS[c][i]).max(1);
                *a = Allpass { ring: Ring::new(d + 2), d };
            }
        }
        let longest = SPACES.iter().map(|s| s.lines.1).fold(0.0, f32::max) * 1.04 * MAX_SCALE + MAX_MOD_MS + 1.0;
        for ln in self.lines.iter_mut() {
            *ln = Ring::new(ms(longest) + 8);
        }
        self.sync_lfo(0.0);
        self.k_param = coef(sr, 30.0);
        self.k_len = coef(sr, 120.0);
        self.er_fade_step = 1.0 / (0.03 * sr);
        self.duck.prepare(sr);
        self.wet = vec![0.0; max.max(1)];
        self.reset();
        self.apply(true);
    }

    fn set_params(&mut self, p: &ParamBlock) {
        self.v = p.values;
        let first = !self.have_params;
        self.have_params = true;
        self.apply(first);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], c: &ProcessCtx) {
        if self.sr <= 0.0 {
            return;
        }
        self.wet_n = l.len().min(self.wet.len());
        if c.playing && c.bpm > 0.0 {
            // follow the playhead, so a render is the same whether or not silent stretches
            // were skipped (and a re-render is bit-identical)
            self.sync_lfo(c.beat * 60.0 / c.bpm);
        } else {
            // free-running: renormalise the phasors once per block (rotation drifts by rounding)
            for p in self.lfo.iter_mut() {
                let m = f32x4::ONE / (p.0 * p.0 + p.1 * p.1).sqrt();
                p.0 *= m;
                p.1 *= m;
            }
        }
        // the feed-forward stages run on whole stretches no longer than the shortest diffuser
        let step = self.diff.iter().flatten().map(|a| a.d).min().unwrap_or(1).clamp(1, CHUNK);
        for (k, (l, r)) in l.chunks_mut(step).zip(r.chunks_mut(step)).enumerate() {
            self.stretch(l, r, k * step);
        }
    }

    fn reset(&mut self) {
        for c in 0..2 {
            self.pre[c].clear();
            self.hp[c].reset();
            self.lp[c].reset();
            for a in self.diff[c].iter_mut() {
                a.ring.clear();
            }
        }
        for ln in self.lines.iter_mut() {
            ln.clear();
        }
        for a in self.absorb.iter_mut() {
            a.lz = f32x4::ZERO;
            a.hz = f32x4::ZERO;
        }
        self.er_lp = [0.0; 2];
        self.er = self.er_next;
        self.er_fade = 1.0;
        self.duck.reset();
        self.fade = (1.0, 0.0);
    }

    fn tail_samples(&self) -> Option<usize> {
        if self.sr <= 0.0 {
            return Some(0);
        }
        // a pre-delay or decay still gliding towards a new value: count the longer one
        let mut v = self.v;
        v[idx::PRE] = v[idx::PRE].max(self.pre_cur / self.sr * 1000.0);
        Some((tail_seconds(&v) * self.sr) as usize)
    }

    fn park(&mut self) {
        self.reset();
        self.pre_cur = self.pre_target;
        self.len_cur = self.len_target;
        self.norm_cur = self.norm;
        self.late_cur = self.late_gain;
        self.land_absorb();
        self.wet_cur = self.wet_g;
        self.dry_cur = self.dry_g;
        self.width_cur = self.width;
    }

    fn wet_tap(&self) -> Option<&[f32]> {
        Some(&self.wet[..self.wet_n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{load_preset, new_fx, param_block, presets};
    use crate::model::FxKind;

    const BLK: usize = 128;

    fn preset(name: &str) -> ParamBlock {
        let mut fx = new_fx(1, FxKind::Reverb, 120.0);
        let i = presets(FxKind::Reverb).iter().position(|p| p.name == name).unwrap();
        load_preset(&mut fx, i, 120.0);
        param_block(&fx)
    }

    fn make(pb: &ParamBlock, sr: f32) -> ReverbV2 {
        let mut p = ReverbV2::default();
        p.prepare(sr, BLK);
        p.set_params(pb);
        p
    }

    fn ctx(sr: f32, frame: usize) -> ProcessCtx {
        ProcessCtx { sample_rate: sr, bpm: 120.0, beat: frame as f64 / sr as f64 * 2.0, playing: true }
    }

    /// Wet-only impulse response (mono sum).
    fn ir(pb: &ParamBlock, sr: f32, secs: f32) -> Vec<f32> {
        let mut v = *pb;
        v.values[idx::MIX] = 100.0;
        let mut p = make(&v, sr);
        let n = (sr * secs) as usize / BLK * BLK;
        let mut out = Vec::with_capacity(n);
        for b in 0..n / BLK {
            let mut l = [0f32; BLK];
            let mut r = [0f32; BLK];
            if b == 0 {
                l[0] = 1.0;
                r[0] = 1.0;
            }
            p.process(&mut l, &mut r, &ctx(sr, b * BLK));
            out.extend(l.iter().zip(&r).map(|(a, b)| a + b));
        }
        out
    }

    fn bandpass(x: &[f32], f: f32, sr: f32) -> Vec<f32> {
        let (mut a, mut b) = (Biquad::default(), Biquad::default());
        a.set(FilterType::Bandpass, sr, f, 1.414, 0.0);
        b.set(FilterType::Bandpass, sr, f, 1.414, 0.0);
        x.iter().map(|&s| b.tick(a.tick(s))).collect()
    }

    /// Schroeder backward integration, line fit −5 … −35 dB.
    fn rt60(h: &[f32], sr: f32) -> f32 {
        let mut edc = vec![0f64; h.len()];
        let mut acc = 0f64;
        for i in (0..h.len()).rev() {
            acc += (h[i] as f64).powi(2);
            edc[i] = acc;
        }
        let pts: Vec<(f64, f64)> = edc
            .iter()
            .enumerate()
            .map(|(i, e)| (i as f64 / sr as f64, 10.0 * (e / edc[0]).log10()))
            .filter(|p| p.1 <= -5.0 && p.1 >= -35.0)
            .collect();
        let n = pts.len() as f64;
        let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
        let sxy: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
        let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
        (-60.0 * sxx / sxy) as f32
    }

    #[test]
    fn rt60_per_band_matches_the_design() {
        for sr in [44100.0, 96000.0] {
            for (space, size) in [(0.0, 1.0), (2.0, 2.5)] {
                let mut pb = preset("Vocal Plate");
                pb.values[idx::SPACE] = space;
                pb.values[idx::SIZE] = size;
                pb.values[idx::LO] = 20.0;
                pb.values[idx::HI] = 16000.0;
                let h = ir(&pb, sr, size * 2.5);
                for f in [250.0, 1000.0, 4000.0] {
                    let m = rt60(&bandpass(&h, f, sr), sr);
                    let d = design_rt60(&pb.values, f, sr);
                    assert!((m - d).abs() / d < 0.15, "sr {sr} space {space} {f} Hz: measured {m:.2} s, design {d:.2} s");
                }
                // the mid band is the Decay knob itself
                let mid = rt60(&bandpass(&h, 1000.0, sr), sr);
                assert!((mid - size).abs() / size < 0.15, "mid RT60 {mid} vs {size}");
            }
        }
    }

    #[test]
    fn tone_makes_highs_die_faster_or_slower() {
        let mut v = preset("Vocal Plate").values;
        v[idx::TONE] = -100.0;
        let dark = design_rt60(&v, 8000.0, 48000.0);
        v[idx::TONE] = 100.0;
        let bright = design_rt60(&v, 8000.0, 48000.0);
        assert!(dark < 0.4 && bright > 0.7 && bright < v[idx::SIZE], "dark {dark} bright {bright}");
    }

    #[test]
    fn every_corner_is_stable_finite_and_settles() {
        // extreme macro corners at both ends of the supported rates: no NaN, no blow-up,
        // the tail is gone (below −140 dB) by the reported tail length, no denormals left
        for sr in [44100.0, 96000.0] {
            for space in 0..4 {
                for (size, tone, bass, md, room) in [
                    (0.2, -100.0, 0.5, 0.0, 25.0),
                    (6.0, 100.0, 1.5, 100.0, 100.0),
                    (6.0, -100.0, 1.5, 100.0, 400.0),
                    (6.0, 100.0, 1.5, 100.0, 25.0),
                ] {
                    let mut pb = preset("Vocal Plate");
                    let v = &mut pb.values;
                    v[idx::SPACE] = space as f32;
                    v[idx::SIZE] = size;
                    v[idx::TONE] = tone;
                    v[idx::BASS] = bass;
                    v[idx::MOD] = md;
                    v[idx::ROOM] = room;
                    v[idx::MIX] = 100.0;
                    v[idx::DUCK] = 12.0;
                    let mut p = make(&pb, sr);
                    let tail = p.tail_samples().unwrap();
                    let mut peak = 0f32;
                    let mut last = 0f32;
                    let mut frame = 0;
                    let burst = (sr * 0.5) as usize;
                    let mut s = 1u32;
                    while frame < burst + tail + BLK {
                        let mut l = [0f32; BLK];
                        let mut r = [0f32; BLK];
                        if frame < burst {
                            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                                s ^= s << 13;
                                s ^= s >> 17;
                                s ^= s << 5;
                                *a = (s as f32 / u32::MAX as f32 - 0.5) * 1.6;
                                *b = *a;
                            }
                        }
                        p.process(&mut l, &mut r, &ctx(sr, frame));
                        for x in l.iter().chain(&r) {
                            assert!(x.is_finite(), "NaN/inf at space {space} size {size}");
                            peak = peak.max(x.abs());
                            if frame >= burst + tail {
                                last = last.max(x.abs());
                            }
                        }
                        frame += BLK;
                    }
                    assert!(peak < 4.0, "space {space} size {size}: peak {peak}");
                    assert!(last < 1e-7, "space {space} size {size}: {last} still ringing after the tail");
                    for ln in &p.lines {
                        assert!(ln.buf.iter().all(|x| *x == 0.0 || x.is_normal()), "denormals left in a line");
                    }
                }
            }
        }
    }

    #[test]
    fn the_longest_decay_is_stable_and_really_decays() {
        // 20 s with the bass at 1.5× (a 30 s low band), full modulation: the network must stay
        // bounded, ring for the time asked and be gone by the reported tail
        let sr = 44100.0;
        for space in [0usize, 2] {
            let mut pb = preset("Vocal Plate");
            let v = &mut pb.values;
            v[idx::SPACE] = space as f32;
            v[idx::SIZE] = MAX_DECAY;
            v[idx::BASS] = 1.5;
            v[idx::MOD] = 100.0;
            v[idx::LO] = 20.0;
            v[idx::HI] = 16000.0;
            // the mid band decays at the knob's value
            let h = ir(&pb, sr, MAX_DECAY * 2.5);
            assert!(h.iter().all(|x| x.is_finite() && x.abs() < 4.0), "space {space}: unbounded IR");
            let mid = rt60(&bandpass(&h, 1000.0, sr), sr);
            assert!((mid - MAX_DECAY).abs() / MAX_DECAY < 0.15, "space {space}: mid RT60 {mid} s");
            let low = rt60(&bandpass(&h, 125.0, sr), sr);
            let d = design_rt60(&pb.values, 125.0, sr);
            assert!((low - d).abs() / d < 0.2 && low > mid, "space {space}: low RT60 {low} s (design {d} s)");
            // a loud burst: bounded, and silent by the tail length
            pb.values[idx::MIX] = 100.0;
            let mut p = make(&pb, sr);
            let tail = p.tail_samples().unwrap();
            let burst = (sr * 0.5) as usize;
            let (mut peak, mut last, mut frame, mut s) = (0f32, 0f32, 0, 1u32);
            while frame < burst + tail + BLK {
                let mut l = [0f32; BLK];
                if frame < burst {
                    for a in l.iter_mut() {
                        s ^= s << 13;
                        s ^= s >> 17;
                        s ^= s << 5;
                        *a = (s as f32 / u32::MAX as f32 - 0.5) * 1.6;
                    }
                }
                let mut r = l;
                p.process(&mut l, &mut r, &ctx(sr, frame));
                for x in l.iter().chain(&r) {
                    assert!(x.is_finite());
                    peak = peak.max(x.abs());
                    if frame >= burst + tail {
                        last = last.max(x.abs());
                    }
                }
                frame += BLK;
            }
            assert!(peak < 4.0, "space {space}: peak {peak}");
            assert!(last < 1e-7, "space {space}: {last} still ringing after the tail");
        }
    }

    #[test]
    fn modest_default_and_dry_kept() {
        // the default preset keeps the dry at unity and the wet well below it
        let pb = preset("Vocal Plate");
        assert!(pb.values[idx::MIX] <= 20.0);
        let sr = 48000.0;
        let mut p = make(&pb, sr);
        let n = 48000;
        let mut s = 9u32;
        let x: Vec<f32> = (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        for (i, (a, b)) in l.chunks_mut(BLK).zip(r.chunks_mut(BLK)).enumerate() {
            p.process(a, b, &ctx(sr, i * BLK));
        }
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        let wet: Vec<f32> = l.iter().zip(&x).map(|(o, d)| o - d).collect();
        let ratio_db = 10.0 * (e(&wet) / e(&x)).log10();
        assert!(ratio_db < -9.0 && ratio_db > -30.0, "wet at {ratio_db} dB re dry");
    }

    #[test]
    fn parking_equals_processing_silence() {
        // burst, long silence, burst: skipping the silence (park) must give the same second burst
        let sr = 48000.0;
        let pb = preset("Vocal Plate");
        let mut a = make(&pb, sr);
        let mut b = make(&pb, sr);
        let gap = a.tail_samples().unwrap() / BLK * BLK + 20 * BLK;
        let total = 2 * 24000 + gap;
        let mut s = 5u32;
        let mut diff = 0f32;
        let mut frame = 0;
        let mut parked = false;
        while frame < total {
            let loud = frame < 24000 || frame >= 24000 + gap;
            let mut la = [0f32; BLK];
            if loud {
                for v in la.iter_mut() {
                    s ^= s << 13;
                    s ^= s >> 17;
                    s ^= s << 5;
                    *v = s as f32 / u32::MAX as f32 - 0.5;
                }
            }
            let (mut ra, mut lb, mut rb) = (la, la, la);
            a.process(&mut la, &mut ra, &ctx(sr, frame));
            if !loud && frame >= 24000 + gap / 2 {
                if !parked {
                    b.park();
                    parked = true;
                }
            } else {
                b.process(&mut lb, &mut rb, &ctx(sr, frame));
                for i in 0..BLK {
                    diff = diff.max((la[i] - lb[i]).abs()).max((ra[i] - rb[i]).abs());
                }
            }
            frame += BLK;
        }
        assert!(diff < 1e-6, "parked reverb differs by {diff}");
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 9u32;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s as f32 / u32::MAX as f32 - 0.5
            })
            .collect()
    }

    #[test]
    fn size_changes_the_room_and_keeps_the_decay_and_the_level() {
        let sr = 48000.0;
        for space in 0..4 {
            let mut level = vec![];
            for room in [ROOM_RANGE.0, 50.0, 100.0, 200.0, ROOM_RANGE.1] {
                let mut pb = preset("Room");
                pb.values[idx::SPACE] = space as f32;
                pb.values[idx::SIZE] = 1.5;
                pb.values[idx::ROOM] = room;
                pb.values[idx::MIX] = 100.0;
                let mid = rt60(&bandpass(&ir(&pb, sr, 4.0), 1000.0, sr), sr);
                assert!((mid - 1.5).abs() / 1.5 < 0.2, "space {space} size {room}: {mid} s");
                // the wet level on steady noise
                let mut p = make(&pb, sr);
                let (mut l, mut r) = (noise(144_000), noise(144_000));
                for (i, (a, b)) in l.chunks_mut(BLK).zip(r.chunks_mut(BLK)).enumerate() {
                    p.process(a, b, &ctx(sr, i * BLK));
                }
                level.push(10.0 * (l[96_000..].iter().map(|x| x * x).sum::<f32>() / 48_000.0).log10());
            }
            let (lo, hi) = level.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            println!("space {space}: wet level over Size {level:.1?}");
            assert!(hi - lo < 3.0, "space {space}: Size moves the wet level by {} dB", hi - lo);
        }
        // and the room really is another size: 25 % to 400 %, a closet to a cathedral
        let mut v = preset("Room").values;
        v[idx::ROOM] = ROOM_RANGE.0;
        assert!(equivalent_room_m(&v) < 3.0);
        v[idx::SPACE] = 2.0;
        v[idx::ROOM] = ROOM_RANGE.1;
        assert!(equivalent_room_m(&v) > 60.0);
    }

    #[test]
    fn a_block_without_size_is_the_space_at_its_own_size() {
        let mut v = preset("Room").values;
        v[idx::ROOM] = 100.0;
        let own = derive(&v);
        assert_eq!(own.room, 1.0);
        v[idx::ROOM] = 0.0;
        assert_eq!(derive(&v), own);
    }

    #[test]
    fn dragging_the_size_over_a_tone_does_not_click() {
        // a 220 Hz tone into the reverb while Size is dragged from end to end: the wet stays free
        // of steps (a jumping reflection would put one into the first difference)
        let sr = 48000.0;
        let mut worst = vec![];
        for moving in [false, true] {
            let mut pb = preset("Room");
            pb.values[idx::MIX] = 100.0;
            pb.values[idx::EARLY] = 100.0;
            pb.values[idx::MOD] = 0.0;
            pb.values[idx::HI] = 16000.0;
            let mut p = make(&pb, sr);
            let (mut prev, mut before, mut step) = (0f32, 0f32, 0f32);
            for b in 0..750 {
                if moving && b >= 200 && b % 6 == 0 {
                    pb.values[idx::ROOM] = 25.0 * 16f32.powf((b - 200) as f32 / 550.0);
                    p.set_params(&pb);
                }
                let mut l: [f32; BLK] = std::array::from_fn(|i| ((b * BLK + i) as f32 * 220.0 / sr * std::f32::consts::TAU).sin() * 0.5);
                let mut r = l;
                p.process(&mut l, &mut r, &ctx(sr, b * BLK));
                for x in l {
                    // second difference: large only where the waveform breaks
                    if b >= 200 {
                        step = step.max((x - 2.0 * prev + before).abs());
                    }
                    before = prev;
                    prev = x;
                }
            }
            worst.push(step);
        }
        // the tone itself bends while the lines change length, so some growth is right; before the
        // loop's gains glided this measured 0.03
        println!("largest second difference: still {:.5}, dragged {:.5}", worst[0], worst[1]);
        assert!(worst[1] < worst[0] * 6.0, "clicks while dragging: {worst:?}");
    }
}
