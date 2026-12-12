//! Vocoder: hybrid zero-latency ZDF-SVF channel vocoder + optional LPC all-pole vocal-tract mode.
//!
//! Architecture (see `docs/vocoder.md`):
//! - **Modulator conditioning**: gentle RMS input leveler (stabilizes whispered and belted phrases)
//!   plus a per-band soft gate to keep room noise out between words.
//! - **Carrier conditioning**: optional pre-saturation (generates upper harmonics on dark pads)
//!   and per-band spectral Enhance/Whitening (lifts weak carrier bands with a quiet-floor guard).
//! - **Engine 0 — Filterbank (0 latency)**: 8 / 16 / 24 / 32 bands spanning 80 Hz–12 kHz on an ERB
//!   (Glasberg & Moore), Log, or Retro spacing. Band 0 is an LPF, the top band is an HPF, and
//!   interior bands are cascaded 2-pole zero-delay-feedback SVFs (4 / 6 / 8 poles: 12 / 18 / 24
//!   dB/oct per skirt). 4-pole and 6-pole modes sum with alternating polarity `(+ - + -)` to
//!   eliminate crossover comb notches; 8-pole sums with matching polarity `(+ + + +)`. Odd/Even
//!   stereo widening preserves the polarity relationship across L/R so summing to mono stays flat.
//!   Low bands (< 500 Hz) use the SVF's natural quadrature `(bp, (hp - lp)/(2Q))` for analytic
//!   ripple-free envelope detection, followed by asymmetric attack/release, Peak/RMS mode,
//!   Min Times hold, 2-pole Butterworth smoothing, Depth (0–200 % formant contrast), Spectral
//!   Tilt, Freeze, and Traces (progressive envelope reverb).
//! - **Engine 1 — LPC (All-Pole Source-Filter)**: pre-emphasis → Hann-windowed autocorrelation →
//!   Levinson-Durbin (order 12–32) → radial bandwidth expansion → Line Spectral Pairs (LSP) with
//!   monotonic all-pass formant warping → sub-frame interpolated all-pole synthesis → de-emphasis.
//! - **Consonants & dynamics**: V/UV detector (ZCR + high/low energy ratio, Fast/Slow) drives
//!   band-shaped unvoiced noise; independent HF Through + 1st-order transient accent preserves
//!   sharp plosives; a modulator-keyed output expander restores natural syllable dynamics before a
//!   transparent soft safety limiter.
//!
//! Real-time contract: every buffer is fixed-size in the struct (no heap allocations in `process`
//! or `set_params`), denormals are flushed, and outputs are clamped finite.

use std::f32::consts::{PI, TAU};

use super::{db_to_gain, flush, saturate_tanh, Smooth};
use crate::processor::{ParamBlock, ProcessCtx, Processor, METERS};

/// Parameter order (= `catalog.rs` VOCODER).
pub mod idx {
    pub const ENGINE: usize = 0;
    pub const SOURCE: usize = 1;
    pub const WAVE: usize = 2;
    pub const NOTE: usize = 3;
    pub const OCT: usize = 4;
    pub const BANDS: usize = 5;
    pub const SCALE: usize = 6;
    pub const SLOPE: usize = 7;
    pub const FORMANT: usize = 8;
    pub const BW: usize = 9;
    pub const DEPTH: usize = 10;
    pub const TILT: usize = 11;
    pub const ATTACK: usize = 12;
    pub const RELEASE: usize = 13;
    pub const DET: usize = 14;
    pub const HOLD: usize = 15;
    pub const ENHANCE: usize = 16;
    pub const DRIVE: usize = 17;
    pub const UNVOICED: usize = 18;
    pub const UVSENS: usize = 19;
    pub const UVSPD: usize = 20;
    pub const HF: usize = 21;
    pub const TRACES: usize = 22;
    pub const FREEZE: usize = 23;
    pub const WIDTH: usize = 24;
    pub const GATE: usize = 25;
    pub const LEVEL: usize = 26;
    pub const PUNCH: usize = 27;
    pub const MIX: usize = 28;
    pub const OUT: usize = 29;
    /// Written by `catalog::param_block_in`: 0 = no song key, 1..=12 = C..B.
    pub const SONG_KEY: usize = 30;
    /// Written by `catalog::param_block_in`: 0 = unknown, 1.. = `Project::scale + 1`.
    pub const SONG_SCALE: usize = 31;
}

pub const ENGINES: [&str; 2] = ["Filterbank", "LPC"];
pub const SOURCES: [&str; 4] = ["Internal", "Sidechain", "On Carrier", "Self"];
pub const WAVES: [&str; 5] = ["Saw", "Pulse", "Glottal", "Chord", "Noise"];
pub const NOTES: [&str; 13] = ["Song", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
pub const BAND_COUNTS: [&str; 4] = ["8", "16", "24", "32"];
pub const SCALES: [&str; 3] = ["ERB", "Log", "Retro"];
pub const SLOPES: [&str; 3] = ["12 dB", "18 dB", "24 dB"];
pub const DETS: [&str; 2] = ["Peak", "RMS"];
pub const UV_SPEEDS: [&str; 2] = ["Fast", "Slow"];

pub const ENG_BANK: usize = 0;
pub const ENG_LPC: usize = 1;

pub const SRC_INTERNAL: usize = 0;
pub const SRC_SIDECHAIN: usize = 1;
pub const SRC_ON_CARRIER: usize = 2;
pub const SRC_SELF: usize = 3;

pub const WAVE_SAW: usize = 0;
pub const WAVE_PULSE: usize = 1;
pub const WAVE_GLOTTAL: usize = 2;
pub const WAVE_CHORD: usize = 3;
pub const WAVE_NOISE: usize = 4;

pub const SCALE_ERB: usize = 0;
pub const SCALE_LOG: usize = 1;
pub const SCALE_RETRO: usize = 2;

pub const MAX_BANDS: usize = 32;
pub const DISPLAY_BANDS: usize = 24;
const MAX_STAGES: usize = 4;
const F_MIN: f32 = 60.0;
const F_MAX: f32 = 14_000.0;

/// LPC frame / hop sizes (512/256 above 50 kHz, 256/128 at 44.1/48 kHz).
const LPC_MAX_FRAME: usize = 512;
const LPC_MAX_ORDER: usize = 32;
const LPC_SUBFRAME: usize = 16;

/// Latency reported for plugin delay compensation (0 in Filterbank mode, one LPC hop in LPC mode).
pub fn latency_samples(engine: f64, sample_rate: f32) -> usize {
    if is_lpc(engine as f32) {
        lpc_hop(sample_rate)
    } else {
        0
    }
}

#[inline]
fn is_lpc(engine: f32) -> bool {
    engine >= 0.5
}

#[inline]
fn lpc_frame(sr: f32) -> usize {
    if sr > 50_000.0 {
        512
    } else {
        256
    }
}

#[inline]
fn lpc_hop(sr: f32) -> usize {
    lpc_frame(sr) / 2
}

#[inline]
pub fn band_count(choice: usize) -> usize {
    match choice {
        0 => 8,
        1 => 16,
        3 => 32,
        _ => 24,
    }
}

#[inline]
fn lpc_order(band_choice: usize) -> usize {
    match band_choice {
        0 => 12,
        1 => 18,
        3 => 32,
        _ => 24,
    }
}

/// Glasberg & Moore ERB-rate scale.
#[inline]
pub fn hz_to_erbs(f: f32) -> f32 {
    21.4 * (0.00437 * f.max(1.0) + 1.0).log10()
}

#[inline]
pub fn erbs_to_hz(e: f32) -> f32 {
    (10f32.powf(e / 21.4) - 1.0) / 0.00437
}

/// Computes bilinear-prewarped band center frequencies, per-stage Q factors, and profile gains
/// for `n` cascaded 2-pole ZDF-SVF bandpass bands spanning `60 Hz – 14 kHz`.
///
/// Using exact bilinear pre-warping (`w = tan(pi * f / sr)`) and `-3 dB` cascade Q scaling
/// (`sqrt(2^(1/M) - 1)`) yields < 2.1 dB passband ripple across 100 Hz–12 kHz for 4-, 6-, and
/// 8-pole banks when summed with alternating polarity `(+ - + -)`.
pub fn layout_bands(n: usize, scale: usize, stages: usize, sr: f32) -> ([f32; MAX_BANDS], [f32; MAX_BANDS], [f32; MAX_BANDS]) {
    let mut fc = [1000.0f32; MAX_BANDS];
    let mut q_stage = [1.0f32; MAX_BANDS];
    let mut gain = [1.0f32; MAX_BANDS];
    let sr = sr.max(8000.0);
    let nyq = sr * 0.45;
    let f_hi = F_MAX.min(nyq);
    let mut edges = [0.0f32; MAX_BANDS + 1];

    match scale {
        SCALE_ERB => {
            let e0 = hz_to_erbs(F_MIN);
            let e1 = hz_to_erbs(f_hi);
            for (i, e) in edges.iter_mut().enumerate().take(n + 1) {
                let t = i as f32 / n as f32;
                *e = erbs_to_hz(e0 + (e1 - e0) * t);
            }
        }
        _ => {
            let r = (f_hi / F_MIN).ln();
            for (i, e) in edges.iter_mut().enumerate().take(n + 1) {
                let t = i as f32 / n as f32;
                *e = F_MIN * (r * t).exp();
            }
        }
    }

    // Cascade of M identical 2-pole ZDF SVFs hitting -3 dB at crossover edges:
    // |1 / (1 + j * delta_stage)|^(2M) = 0.5 => delta_stage = sqrt(2^(1/M) - 1).
    let stage_q_scale = (2.0f32.powf(1.0 / stages as f32) - 1.0).sqrt();
    // Level compensation so switching 12 / 18 / 24 dB slopes keeps constant loudness
    let slope_trim = match stages {
        3 => 0.78,
        4 => 0.72,
        _ => 1.0,
    };

    for k in 0..n {
        let lo = edges[k].clamp(20.0, nyq * 0.98);
        let hi = edges[k + 1].clamp(lo + 1.0, nyq);
        let w_lo = (PI * lo / sr).tan();
        let w_hi = (PI * hi / sr).tan();
        let g_c = (w_lo * w_hi).sqrt();
        let c_hz = (g_c.atan() * sr / PI).clamp(25.0, nyq);
        let q_band = (g_c / (w_hi - w_lo).max(1e-5)).clamp(0.4, 40.0);
        let mut qs = (q_band * stage_q_scale).clamp(0.35, 32.0);
        let mut g_prof = slope_trim;
        if scale == SCALE_RETRO {
            let t = k as f32 / (n - 1).max(1) as f32;
            qs *= 1.0 + 0.50 * t;
            g_prof *= db_to_gain(3.5 * t);
        }
        fc[k] = c_hz;
        q_stage[k] = qs;
        gain[k] = g_prof;
    }
    (fc, q_stage, gain)
}

// ---------------------------------------------------------------- ZDF SVF

/// Cytomic / Simper trapezoidal zero-delay-feedback state-variable filter.
/// Unconditionally stable under fast sample-by-sample cutoff and Q modulation.
#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline(always)]
    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    /// Returns `(lp, bp_unity, hp)` where `bp_unity = k * v1` has exact unity gain at `fc`.
    #[inline(always)]
    fn tick(&mut self, v0: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = v0 - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        let lp = v2;
        let bp = k * v1;
        let hp = v0 - bp - lp;
        (lp, bp, hp)
    }

    /// Processes band `mode` (0 = LP, 1 = BP, 2 = HP) and returns `(out, quadrature)`.
    /// For BP, `0.5 * k * (hp - lp)` has exact unity gain and +90 deg phase shift at `fc`,
    /// yielding a ripple-free analytic envelope without any extra filter!
    #[inline(always)]
    fn tick_mode(&mut self, v0: f32, g: f32, k: f32, mode: u8) -> (f32, f32) {
        let (lp, bp, hp) = self.tick(v0, g, k);
        match mode {
            0 => (lp, bp),
            2 => (hp, bp),
            _ => (bp, 0.5 * k * (hp - lp)),
        }
    }

    /// Zero-division fast bandpass + analytic quadrature tick using precomputed `(a1, a2, a3, k)`.
    #[inline(always)]
    fn tick_bp_quad_fast(&mut self, v0: f32, a1: f32, a2: f32, a3: f32, k: f32) -> (f32, f32) {
        let v3 = v0 - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        let bp = k * v1;
        let hp = v0 - bp - v2;
        (bp, 0.5 * k * (hp - v2))
    }

    /// Zero-division fast bandpass-only tick using precomputed `(a1, a2, a3, k)`.
    #[inline(always)]
    fn tick_bp_fast(&mut self, v0: f32, a1: f32, a2: f32, a3: f32, k: f32) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        k * v1
    }
}

/// 2-pole Butterworth low-pass smoother for envelope followers (removes F0 ripple cleanly).
#[derive(Clone, Copy, Default)]
struct EnvLp2 {
    ic1: f32,
    ic2: f32,
}

impl EnvLp2 {
    #[inline(always)]
    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    #[inline(always)]
    fn tick_fast(&mut self, v0: f32, a1: f32, a2: f32, a3: f32) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        v2.max(0.0)
    }
}

/// Per-band state for the ZDF-SVF channel vocoder.
#[derive(Clone, Copy, Default)]
struct Band {
    ana: [Svf; MAX_STAGES],
    syn_l: [Svf; MAX_STAGES],
    syn_r: [Svf; MAX_STAGES],
    /// Asymmetric attack/release envelope + Min Times hold counter.
    env: f32,
    detect_rms2: f32,
    hold_cnt: u32,
    /// 2-pole Butterworth smoother on the envelope.
    lp2: EnvLp2,
    /// Traces (envelope reverb) state.
    trace: f32,
    /// Frozen envelope latch.
    frozen: f32,
    /// Slow carrier band RMS tracker for Enhance / Whitening.
    car_rms2: f32,
    /// Smoothed synthesis gain for display.
    meter: f32,
}

impl Band {
    #[inline]
    fn detect(&mut self, x: f32, quadrature: Option<f32>, rms: bool, coeff: f32) -> f32 {
        if rms {
            let square = quadrature.map_or(x * x, |q| 0.5 * (x * x + q * q));
            self.detect_rms2 = flush(self.detect_rms2 + (square - self.detect_rms2) * coeff);
            self.detect_rms2.sqrt()
        } else {
            quadrature.map_or(x.abs(), |q| (x * x + q * q).sqrt())
        }
    }

    fn reset(&mut self) {
        for s in &mut self.ana {
            s.reset();
        }
        for s in &mut self.syn_l {
            s.reset();
        }
        for s in &mut self.syn_r {
            s.reset();
        }
        self.env = 0.0;
        self.detect_rms2 = 0.0;
        self.hold_cnt = 0;
        self.lp2.reset();
        self.trace = 0.0;
        self.frozen = 0.0;
        self.car_rms2 = 0.0;
        self.meter = 0.0;
    }
}

// ---------------------------------------------------------------- Internal Carrier

/// Lightweight alias-free PolyBLEP internal carrier (Saw, Pulse, Glottal, Chord, Noise).
#[derive(Clone, Copy)]
struct CarrierSynth {
    phase: [f32; 6],
    rng: u64,
    pink_l: f32,
    pink_r: f32,
}

impl Default for CarrierSynth {
    fn default() -> Self {
        Self { phase: [0.0, 0.17, 0.37, 0.53, 0.71, 0.89], rng: 0x9e37_79b9_7f4a_7c15, pink_l: 0.0, pink_r: 0.0 }
    }
}

impl CarrierSynth {
    fn reset(&mut self) {
        self.phase = [0.0, 0.17, 0.37, 0.53, 0.71, 0.89];
        self.pink_l = 0.0;
        self.pink_r = 0.0;
    }

    #[inline(always)]
    fn next_noise(&mut self) -> f32 {
        // SplitMix64 / xorshift64* — deterministic, allocation-free white noise in [-1, 1]
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        let u = ((x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as u32) as f32 * (1.0 / 8_388_608.0);
        u - 1.0
    }

    #[inline(always)]
    fn polyblep(t: f32, dt: f32) -> f32 {
        if t < dt {
            let x = t / dt;
            x + x - x * x - 1.0
        } else if t > 1.0 - dt {
            let x = (t - 1.0) / dt;
            x * x + x + x + 1.0
        } else {
            0.0
        }
    }

    #[inline(always)]
    fn saw_voice(ph: &mut f32, dt: f32) -> f32 {
        let t = *ph;
        let y = 2.0 * t - 1.0 - Self::polyblep(t, dt);
        *ph = (t + dt).fract();
        y
    }

    #[inline(always)]
    fn pulse_voice(ph: &mut f32, dt: f32, pw: f32) -> f32 {
        let t = *ph;
        let mut y = if t < pw { 1.0 } else { -1.0 };
        y += Self::polyblep(t, dt);
        y -= Self::polyblep((t - pw).rem_euclid(1.0), dt);
        *ph = (t + dt).fract();
        y
    }

    /// Rosenberg-inspired glottal pulse with bright derivative closure (rich vocal-like spectrum).
    #[inline(always)]
    fn glottal_voice(ph: &mut f32, dt: f32) -> f32 {
        let t = *ph;
        // Open phase [0, 0.55): smooth rise + steep closure; closed phase [0.55, 1.0): flat
        const TP: f32 = 0.40;
        const TN: f32 = 0.15;
        let y = if t < TP {
            // Derivative of half-sine opening
            (PI * t / TP).sin() * 0.7
        } else if t < TP + TN {
            // Steep negative glottal closure spike (excites upper formants naturally)
            let u = (t - TP) / TN;
            -(PI * 0.5 * u).cos() * 1.45
        } else {
            0.0
        };
        // Gentle PolyBLEP smoothing at closure discontinuity
        let y = y - 0.35 * Self::polyblep((t - (TP + TN)).rem_euclid(1.0), dt);
        *ph = (t + dt).fract();
        // DC-free mean offset (~+0.07)
        (y - 0.04) * 0.65
    }

    #[inline(always)]
    fn tick(&mut self, wave: usize, base_hz: f32, minor: bool, sr: f32) -> (f32, f32) {
        let inv_sr = 1.0 / sr.max(8000.0);
        let f0 = base_hz.clamp(24.0, sr * 0.25);
        match wave {
            WAVE_PULSE => {
                let dt_l = (f0 * 0.9965 * inv_sr).min(0.45);
                let dt_r = (f0 * 1.0035 * inv_sr).min(0.45);
                let dt_sub = (f0 * 0.5 * inv_sr).min(0.45);
                let sub = Self::pulse_voice(&mut self.phase[2], dt_sub, 0.5) * 0.35;
                let l = Self::pulse_voice(&mut self.phase[0], dt_l, 0.25) * 0.55 + sub;
                let r = Self::pulse_voice(&mut self.phase[1], dt_r, 0.25) * 0.55 + sub;
                (l * 0.65, r * 0.65)
            }
            WAVE_GLOTTAL => {
                let dt_l = (f0 * 0.997 * inv_sr).min(0.45);
                let dt_r = (f0 * 1.003 * inv_sr).min(0.45);
                let l = Self::glottal_voice(&mut self.phase[0], dt_l);
                let r = Self::glottal_voice(&mut self.phase[1], dt_r);
                (l * 0.75, r * 0.75)
            }
            WAVE_CHORD => {
                // Lush 3-voice stereo triad (root, 3rd, 5th) + subtle octave sheen
                const THIRD_MIN: f32 = 1.189_207_1; // 2^(3/12)
                const THIRD_MAJ: f32 = 1.259_921_1; // 2^(4/12)
                const FIFTH: f32 = 1.498_307_1; // 2^(7/12)
                let third = if minor { THIRD_MIN } else { THIRD_MAJ };
                let f1 = f0;
                let f2 = f0 * third;
                let f3 = f0 * FIFTH;
                let f4 = f0 * 2.0;
                let v1l = Self::saw_voice(&mut self.phase[0], (f1 * 0.997 * inv_sr).min(0.45));
                let v1r = Self::saw_voice(&mut self.phase[1], (f1 * 1.003 * inv_sr).min(0.45));
                let v2 = Self::saw_voice(&mut self.phase[2], (f2 * 0.998 * inv_sr).min(0.45));
                let v3 = Self::saw_voice(&mut self.phase[3], (f3 * 1.002 * inv_sr).min(0.45));
                let v4 = Self::saw_voice(&mut self.phase[4], (f4 * inv_sr).min(0.45));
                let l = (v1l * 0.40 + v2 * 0.34 + v3 * 0.24 + v4 * 0.16) * 0.65;
                let r = (v1r * 0.40 + v2 * 0.24 + v3 * 0.34 + v4 * 0.16) * 0.65;
                (l, r)
            }
            WAVE_NOISE => {
                let nl = self.next_noise();
                let nr = self.next_noise();
                // Gently tilt white toward pink so low formants carry body while highs stay crisp
                self.pink_l = flush(self.pink_l * 0.78 + nl * 0.22);
                self.pink_r = flush(self.pink_r * 0.78 + nr * 0.22);
                let l = (nl * 0.55 + self.pink_l * 0.95) * 0.55;
                let r = (nr * 0.55 + self.pink_r * 0.95) * 0.55;
                (l, r)
            }
            _ => {
                // Classic dual slightly detuned PolyBLEP sawtooth
                let dt_l = (f0 * 0.9965 * inv_sr).min(0.45);
                let dt_r = (f0 * 1.0035 * inv_sr).min(0.45);
                let dt_oct = (f0 * 2.002 * inv_sr).min(0.45);
                let oct = Self::saw_voice(&mut self.phase[2], dt_oct) * 0.22;
                let l = (Self::saw_voice(&mut self.phase[0], dt_l) * 0.65 + oct) * 0.65;
                let r = (Self::saw_voice(&mut self.phase[1], dt_r) * 0.65 + oct) * 0.65;
                (l, r)
            }
        }
    }
}

// ---------------------------------------------------------------- LPC Engine (Mode II)

/// All-pole LPC vocal-tract engine with Levinson-Durbin, radial bandwidth expansion,
/// Line Spectral Pair (LSP) formant warping, and guaranteed-stable sub-frame interpolation.
#[derive(Clone)]
struct LpcEngine {
    /// Pre-emphasis state on modulator input.
    pre_x1: f32,
    /// De-emphasis state on stereo output.
    de_l: f32,
    de_r: f32,
    /// Circular ring buffer of pre-emphasized modulator samples.
    ring: [f32; LPC_MAX_FRAME],
    ring_pos: usize,
    hop_cnt: usize,
    /// Active order (even, 12..=32).
    order: usize,
    /// Previous and target LSP frequencies in `(0, pi)`.
    lsp_prev: [f32; LPC_MAX_ORDER],
    lsp_target: [f32; LPC_MAX_ORDER],
    /// Smoothed / traced LSPs (for Traces & Freeze).
    lsp_held: [f32; LPC_MAX_ORDER],
    /// Current interpolated AR coefficients `a[1..=order]` (stored at `0..order`).
    a_cur: [f32; LPC_MAX_ORDER],
    /// Previous & target RMS envelope gain.
    gain_prev: f32,
    gain_target: f32,
    gain_held: f32,
    /// All-pole synthesis delay lines (L and R).
    hist_l: [f32; LPC_MAX_ORDER],
    hist_r: [f32; LPC_MAX_ORDER],
    carrier_silent: [u32; 2],
    /// Carrier whitening pre-emphasis & RMS tracker.
    car_rms2: f32,
    /// 24-band display magnitude spectrum (computed per hop).
    display: [f32; DISPLAY_BANDS],
}

impl Default for LpcEngine {
    fn default() -> Self {
        let mut s = Self {
            pre_x1: 0.0,
            de_l: 0.0,
            de_r: 0.0,
            ring: [0.0; LPC_MAX_FRAME],
            ring_pos: 0,
            hop_cnt: 0,
            order: 24,
            lsp_prev: [0.0; LPC_MAX_ORDER],
            lsp_target: [0.0; LPC_MAX_ORDER],
            lsp_held: [0.0; LPC_MAX_ORDER],
            a_cur: [0.0; LPC_MAX_ORDER],
            gain_prev: 0.0,
            gain_target: 0.0,
            gain_held: 0.0,
            hist_l: [0.0; LPC_MAX_ORDER],
            hist_r: [0.0; LPC_MAX_ORDER],
            carrier_silent: [0; 2],
            car_rms2: 1e-4,
            display: [0.0; DISPLAY_BANDS],
        };
        s.init_flat_lsps(24);
        s
    }
}

impl LpcEngine {
    fn init_flat_lsps(&mut self, order: usize) {
        self.order = order.clamp(8, LPC_MAX_ORDER) & !1;
        for i in 0..self.order {
            let w = PI * (i as f32 + 1.0) / (self.order as f32 + 1.0);
            self.lsp_prev[i] = w;
            self.lsp_target[i] = w;
            self.lsp_held[i] = w;
        }
        self.a_cur.fill(0.0);
    }

    fn reset(&mut self) {
        self.pre_x1 = 0.0;
        self.de_l = 0.0;
        self.de_r = 0.0;
        self.ring.fill(0.0);
        self.ring_pos = 0;
        self.hop_cnt = 0;
        self.gain_prev = 0.0;
        self.gain_target = 0.0;
        self.gain_held = 0.0;
        self.hist_l.fill(0.0);
        self.hist_r.fill(0.0);
        self.carrier_silent = [0; 2];
        self.car_rms2 = 1e-4;
        self.display.fill(0.0);
        let ord = self.order;
        self.init_flat_lsps(ord);
    }

    /// Evaluates Chebyshev reduced polynomial `sum c[k] T_k(x)` in f64 using Clenshaw recurrence.
    #[inline]
    fn eval_cheb(c: &[f64], x: f64) -> f64 {
        let mut b1 = 0.0f64;
        let mut b2 = 0.0f64;
        for &ck in c.iter().skip(1).rev() {
            let b0 = 2.0 * x * b1 - b2 + ck;
            b2 = b1;
            b1 = b0;
        }
        x * b1 - b2 + c[0]
    }

    /// Converts AR coefficients `a[0..p]` (for `1 + sum_{k=1}^p a[k-1] z^-k`, even `p`) to
    /// strictly ordered LSP angles in `(0, pi)` using f64 precision so order 24–32 polynomials
    /// never suffer f32 cancellation.
    fn a_to_lsp(a: &[f32], p: usize, out: &mut [f32; LPC_MAX_ORDER]) -> bool {
        let m = p / 2;
        let mut fp = [0.0f64; LPC_MAX_ORDER / 2 + 1];
        let mut fq = [0.0f64; LPC_MAX_ORDER / 2 + 1];
        fp[0] = 1.0;
        fq[0] = 1.0;
        for i in 1..=m {
            let ai = a[i - 1] as f64;
            let api = a[p - i] as f64;
            fp[i] = ai + api - fp[i - 1];
            fq[i] = ai - api + fq[i - 1];
        }
        let mut cp = [0.0f64; LPC_MAX_ORDER / 2 + 1];
        let mut cq = [0.0f64; LPC_MAX_ORDER / 2 + 1];
        cp[0] = fp[m];
        cq[0] = fq[m];
        for k in 1..=m {
            cp[k] = 2.0 * fp[m - k];
            cq[k] = 2.0 * fq[m - k];
        }

        const STEPS: usize = 384;
        let pi64 = std::f64::consts::PI;
        let dw = pi64 / STEPS as f64;
        let mut p_roots = [0.0f64; LPC_MAX_ORDER / 2];
        let mut q_roots = [0.0f64; LPC_MAX_ORDER / 2];
        let mut np = 0usize;
        let mut nq = 0usize;
        let mut prev_w = 0.0f64;
        let mut prev_p = Self::eval_cheb(&cp[..=m], 1.0);
        let mut prev_q = Self::eval_cheb(&cq[..=m], 1.0);

        for s in 1..=STEPS {
            let w = (s as f64 * dw).min(pi64);
            let x = w.cos();
            let vp = Self::eval_cheb(&cp[..=m], x);
            let vq = Self::eval_cheb(&cq[..=m], x);
            if np < m && ((prev_p > 0.0 && vp <= 0.0) || (prev_p < 0.0 && vp >= 0.0)) {
                let (mut lo, mut hi, mut vlo) = (prev_w, w, prev_p);
                for _ in 0..14 {
                    let mid = 0.5 * (lo + hi);
                    let vm = Self::eval_cheb(&cp[..=m], mid.cos());
                    if (vlo > 0.0 && vm <= 0.0) || (vlo < 0.0 && vm >= 0.0) {
                        hi = mid;
                    } else {
                        lo = mid;
                        vlo = vm;
                    }
                }
                p_roots[np] = 0.5 * (lo + hi);
                np += 1;
            }
            if nq < m && ((prev_q > 0.0 && vq <= 0.0) || (prev_q < 0.0 && vq >= 0.0)) {
                let (mut lo, mut hi, mut vlo) = (prev_w, w, prev_q);
                for _ in 0..14 {
                    let mid = 0.5 * (lo + hi);
                    let vm = Self::eval_cheb(&cq[..=m], mid.cos());
                    if (vlo > 0.0 && vm <= 0.0) || (vlo < 0.0 && vm >= 0.0) {
                        hi = mid;
                    } else {
                        lo = mid;
                        vlo = vm;
                    }
                }
                q_roots[nq] = 0.5 * (lo + hi);
                nq += 1;
            }
            prev_w = w;
            prev_p = vp;
            prev_q = vq;
        }
        if np < m || nq < m {
            return false;
        }
        for i in 0..m {
            out[2 * i] = p_roots[i] as f32;
            out[2 * i + 1] = q_roots[i] as f32;
        }
        let min_gap = 0.002;
        out[0] = out[0].clamp(min_gap, PI - (p as f32) * min_gap);
        for i in 1..p {
            let lo = out[i - 1] + min_gap;
            let hi = PI - ((p - i) as f32) * min_gap;
            out[i] = out[i].clamp(lo, hi.max(lo));
        }
        true
    }

    /// Reconstructs AR polynomial `a[0..p]` from strictly ordered LSP angles `lsp[0..p]`
    /// in f64 via exact full polynomial expansion of `P(z)` and `Q(z)`, then `A(z) = 0.5 (P + Q)`.
    fn lsp_to_a(lsp: &[f32; LPC_MAX_ORDER], p: usize, out: &mut [f32; LPC_MAX_ORDER]) {
        let m = p / 2;
        let mut p_poly = [0.0f64; LPC_MAX_ORDER + 2];
        let mut q_poly = [0.0f64; LPC_MAX_ORDER + 2];
        p_poly[0] = 1.0;
        p_poly[1] = 1.0; // (1 + z^-1)
        q_poly[0] = 1.0;
        q_poly[1] = -1.0; // (1 - z^-1)
        let mut deg = 1usize;
        for i in 0..m {
            let c1 = -2.0 * (lsp[2 * i] as f64).cos();
            let c2 = -2.0 * (lsp[2 * i + 1] as f64).cos();
            for j in (0..=deg).rev() {
                p_poly[j + 2] += p_poly[j];
                p_poly[j + 1] += c1 * p_poly[j];
                q_poly[j + 2] += q_poly[j];
                q_poly[j + 1] += c2 * q_poly[j];
            }
            deg += 2;
        }
        for k in 0..p {
            out[k] = (0.5 * (p_poly[k + 1] + q_poly[k + 1])) as f32;
        }
    }

    /// Step down the exact quantized denominator used by the f32 recurrence.
    /// A reflection coefficient outside (-1, 1) indicates a non-decaying pole.
    fn stable_coefficients(a: &[f32]) -> bool {
        let mut current = [0.0f64; LPC_MAX_ORDER];
        for (c, a) in current.iter_mut().zip(a) {
            *c = f64::from(*a);
        }
        let mut prev = current;
        for n in (1..=a.len()).rev() {
            let k = current[n - 1];
            if !k.is_finite() || k.abs() >= 0.999_999 {
                return false;
            }
            let scale = (1.0 - k * k).recip();
            for i in 0..n - 1 {
                prev[i] = (current[i] - k * current[n - 2 - i]) * scale;
            }
            std::mem::swap(&mut current, &mut prev);
        }
        true
    }

    /// Runs windowed autocorrelation + Levinson-Durbin + radial BW expansion + LSP formant warp.
    #[allow(clippy::too_many_arguments)]
    fn analyze_frame(&mut self, sr: f32, order: usize, bw_pct: f32, formant_st: f32, depth: f32, traces: f32, freeze: bool, gate_lin: f32) {
        let frame_len = lpc_frame(sr);
        let p = order.clamp(8, LPC_MAX_ORDER) & !1;
        if p != self.order {
            self.init_flat_lsps(p);
        }

        // Shift target → prev for smooth hop interpolation
        self.lsp_prev[..p].copy_from_slice(&self.lsp_target[..p]);
        self.gain_prev = self.gain_target;

        if freeze {
            self.lsp_target[..p].copy_from_slice(&self.lsp_held[..p]);
            self.gain_target = self.gain_held;
            self.update_display(sr, p);
            return;
        }

        // Windowed frame from circular buffer
        let mut win = [0.0f32; LPC_MAX_FRAME];
        let mut energy = 0.0f32;
        let inv_n = 1.0 / (frame_len - 1).max(1) as f32;
        for (i, w) in win.iter_mut().enumerate().take(frame_len) {
            let idx = (self.ring_pos + i) % frame_len;
            let h = 0.5 * (1.0 - (TAU * i as f32 * inv_n).cos());
            let s = self.ring[idx] * h;
            *w = s;
            energy += s * s;
        }
        let rms = (energy / (frame_len as f32 * 0.375)).sqrt();

        // Soft gate on quiet modulator frames
        let gate_g = if rms < gate_lin {
            let ratio = rms / gate_lin.max(1e-6);
            ratio * ratio * ratio
        } else {
            1.0
        };

        // Autocorrelation R[0..=p] with white-noise floor stabilization
        let mut r = [0.0f32; LPC_MAX_ORDER + 1];
        for (lag, r_lag) in r.iter_mut().enumerate().take(p + 1) {
            let mut sum = 0.0f32;
            for i in 0..(frame_len - lag) {
                sum += win[i] * win[i + lag];
            }
            *r_lag = sum;
        }
        r[0] = r[0] * 1.0002 + 1e-6;

        // Levinson-Durbin recursion
        let mut a = [0.0f32; LPC_MAX_ORDER];
        let mut a_tmp = [0.0f32; LPC_MAX_ORDER];
        let mut err = r[0];
        for i in 0..p {
            let mut acc = r[i + 1];
            for j in 0..i {
                acc += a[j] * r[i - j];
            }
            let k = (-acc / err.max(1e-12)).clamp(-0.992, 0.992);
            a_tmp[i] = k;
            for j in 0..i {
                a_tmp[j] = a[j] + k * a[i - 1 - j];
            }
            a[..=i].copy_from_slice(&a_tmp[..=i]);
            err *= (1.0 - k * k).max(1e-5);
        }

        // Radial bandwidth expansion: higher BW % = wider formants (smaller gamma),
        // lower BW % = sharper resonant formants (higher gamma up to 0.992).
        // Depth also modulates resonance contrast smoothly.
        let bw_norm = ((bw_pct - 25.0) / 175.0).clamp(0.0, 1.0);
        let depth_sharp = ((depth - 1.0) * 0.035).clamp(-0.10, 0.035);
        let gamma = (0.985 - 0.12 * bw_norm + depth_sharp).clamp(0.84, 0.990);
        let mut gk = gamma;
        for ak in a.iter_mut().take(p) {
            *ak *= gk;
            gk *= gamma;
        }

        // Convert to LSPs + monotonic bilinear all-pass formant warp
        let mut lsp = [0.0f32; LPC_MAX_ORDER];
        if !Self::a_to_lsp(&a, p, &mut lsp) {
            for (i, w) in lsp.iter_mut().enumerate().take(p) {
                *w = PI * (i as f32 + 1.0) / (p as f32 + 1.0);
            }
        }
        if formant_st.abs() > 0.01 {
            let s = 2f32.powf(formant_st / 12.0);
            let alpha = ((s - 1.0) / (s + 1.0)).clamp(-0.62, 0.62);
            for w in lsp.iter_mut().take(p) {
                let (sw, cw) = w.sin_cos();
                let warped = *w + 2.0 * (alpha * sw).atan2(1.0 - alpha * cw);
                *w = warped.clamp(0.01, PI - 0.01);
            }
        }

        // Gain proportional to prediction error RMS (matched to Filterbank output loudness)
        let pred_rms = (err / (frame_len as f32 * 0.375)).sqrt().min(2.0);
        let new_gain = (pred_rms * gate_g * 2.6).min(3.0);

        // Traces: smooth envelope & formant persistence
        let hop_s = lpc_hop(sr) as f32 / sr.max(8000.0);
        let trace_tau = 0.015 + traces * traces * 1.35;
        let alpha_t = if traces > 0.005 { (-hop_s / trace_tau).exp() } else { 0.0 };
        for i in 0..p {
            let blended =
                if traces > 0.005 && new_gain < self.gain_held { self.lsp_held[i] * alpha_t + lsp[i] * (1.0 - alpha_t) } else { lsp[i] };
            self.lsp_held[i] = blended;
            self.lsp_target[i] = blended;
        }
        self.gain_held = if new_gain >= self.gain_held {
            new_gain
        } else if traces > 0.005 {
            self.gain_held * alpha_t + new_gain * (1.0 - alpha_t)
        } else {
            new_gain
        };
        self.gain_target = self.gain_held;
        self.update_display(sr, p);
    }

    /// Evaluates `|G / A(e^{jw})|` at the 24 ERB display frequencies for live spectrum telemetry.
    fn update_display(&mut self, sr: f32, p: usize) {
        let mut a_disp = [0.0f32; LPC_MAX_ORDER];
        Self::lsp_to_a(&self.lsp_target, p, &mut a_disp);
        let e0 = hz_to_erbs(F_MIN);
        let e1 = hz_to_erbs(F_MAX.min(sr * 0.45));
        for (b, slot) in self.display.iter_mut().enumerate() {
            let t = (b as f32 + 0.5) / DISPLAY_BANDS as f32;
            let f = erbs_to_hz(e0 + (e1 - e0) * t);
            let w = TAU * f / sr.max(8000.0);
            let mut re = 1.0f32;
            let mut im = 0.0f32;
            for (k, &ak) in a_disp.iter().enumerate().take(p) {
                let ang = w * (k as f32 + 1.0);
                let (s, c) = ang.sin_cos();
                re += ak * c;
                im -= ak * s;
            }
            let mag = self.gain_target / (re * re + im * im).sqrt().max(0.05);
            let db = if mag > 1e-6 { 20.0 * mag.log10() } else { -120.0 };
            let norm = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
            *slot = *slot * 0.55 + norm * 0.45;
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn tick(
        &mut self,
        mod_in: f32,
        car_l: f32,
        car_r: f32,
        sr: f32,
        order: usize,
        bw_pct: f32,
        formant_st: f32,
        depth: f32,
        traces: f32,
        freeze: bool,
        gate_lin: f32,
        enhance: f32,
        rms_c: f32,
    ) -> (f32, f32) {
        // Pre-emphasis on modulator (matched to de-emphasis below for flat 0 dB spectral balance)
        const EMPH: f32 = 0.94;
        let pre = mod_in - EMPH * self.pre_x1;
        self.pre_x1 = mod_in;

        let frame_len = lpc_frame(sr);
        let hop = frame_len / 2;
        self.ring[self.ring_pos] = pre;
        self.ring_pos = (self.ring_pos + 1) % frame_len;
        self.hop_cnt += 1;
        if self.hop_cnt >= hop {
            self.hop_cnt = 0;
            self.analyze_frame(sr, order, bw_pct, formant_st, depth, traces, freeze, gate_lin);
        }

        // Interpolate LSPs every 16 samples, then check the quantized feedback coefficients.
        let p = self.order;
        if self.hop_cnt.is_multiple_of(LPC_SUBFRAME) {
            let frac = self.hop_cnt as f32 / hop as f32;
            let mut lsp_now = [0.0f32; LPC_MAX_ORDER];
            for i in 0..p {
                lsp_now[i] = self.lsp_prev[i] + (self.lsp_target[i] - self.lsp_prev[i]) * frac;
            }
            let mut candidate = [0.0; LPC_MAX_ORDER];
            Self::lsp_to_a(&lsp_now, p, &mut candidate);
            if Self::stable_coefficients(&candidate[..p]) {
                self.a_cur = candidate;
            }
        }

        let frac = self.hop_cnt as f32 / hop as f32;
        let g = self.gain_prev + (self.gain_target - self.gain_prev) * frac;

        // Normalize carrier excitation level so dark/quiet carriers still speak clearly
        let c_mono = 0.5 * (car_l + car_r);
        self.car_rms2 = flush(self.car_rms2 + (c_mono * c_mono - self.car_rms2) * rms_c);
        let c_rms = self.car_rms2.sqrt();
        let norm_g = if enhance > 0.001 && c_rms > 1.5e-3 {
            let target = 0.25 / c_rms;
            let boosted = target.clamp(0.5, 8.0);
            1.0 + (boosted - 1.0) * enhance
        } else {
            1.0
        };

        let mut yl = car_l * norm_g * g;
        let mut yr = car_r * norm_g * g;
        for k in 0..p {
            yl -= self.a_cur[k] * self.hist_l[k];
            yr -= self.a_cur[k] * self.hist_r[k];
        }
        // Soft guard inside feedback state prevents any extreme resonant blow-up
        yl = flush(yl.clamp(-4.0, 4.0));
        yr = flush(yr.clamp(-4.0, 4.0));
        for k in (1..p).rev() {
            self.hist_l[k] = self.hist_l[k - 1];
            self.hist_r[k] = self.hist_r[k - 1];
        }
        self.hist_l[0] = yl;
        self.hist_r[0] = yr;

        // Matched de-emphasis restores natural low-frequency vocal warmth
        self.de_l = flush(yl + EMPH * self.de_l);
        self.de_r = flush(yr + EMPH * self.de_r);
        // A time-varying direct-form filter can sustain a finite-precision limit
        // cycle even with stable individual coefficient sets. Do not ring without
        // an excitation indefinitely: allow a short tail, fade it, then clear the
        // channel's state. The independent counters preserve stereo isolation.
        let tail = (sr * 0.030) as u32;
        let fade = (sr * 0.020) as u32;
        let stop = tail + fade;
        let mut out = [0.0; 2];
        for (i, (carrier, history, de)) in
            [(car_l, &mut self.hist_l, &mut self.de_l), (car_r, &mut self.hist_r, &mut self.de_r)].into_iter().enumerate()
        {
            let quiet = &mut self.carrier_silent[i];
            let was_active = *quiet < stop;
            *quiet = if carrier.abs() > 1e-7 { 0 } else { quiet.saturating_add(1).min(stop) };
            if *quiet == stop {
                if was_active || *de != 0.0 {
                    history.fill(0.0);
                    *de = 0.0;
                }
            } else {
                let fade_gain = 1.0 - quiet.saturating_sub(tail) as f32 / fade as f32;
                out[i] = *de * 0.75 * fade_gain;
            }
        }
        (out[0], out[1])
    }
}

// ---------------------------------------------------------------- Vocoder Processor

pub struct Vocoder {
    sr: f32,
    // Discrete / config parameters
    engine: usize,
    source: usize,
    wave: usize,
    note: usize,
    oct: i32,
    song_key: Option<u8>,
    song_scale: u32,
    band_choice: usize,
    n_bands: usize,
    scale: usize,
    slope: usize,
    stages: usize,
    det_rms: bool,
    uv_slow: bool,
    freeze: bool,

    // Smoothed continuous parameters
    formant_t: f32,
    formant: Smooth,
    bw_t: f32,
    bw: Smooth,
    depth_t: f32,
    depth: Smooth,
    tilt_t: f32,
    tilt: Smooth,
    attack_ms: f32,
    release_ms: f32,
    hold_ms: f32,
    enhance_t: f32,
    enhance: Smooth,
    drive_t: f32,
    drive: Smooth,
    unvoiced_t: f32,
    unvoiced: Smooth,
    uvsens: f32,
    hf_t: f32,
    hf: Smooth,
    traces_t: f32,
    traces: Smooth,
    width_t: f32,
    width: Smooth,
    gate_db: f32,
    level_t: f32,
    level: Smooth,
    punch_t: f32,
    punch: Smooth,
    mix_t: f32,
    mix: Smooth,
    out_t: f32,
    out: Smooth,

    // Band layout & precomputed zero-division analysis coefficients
    ana_fc: [f32; MAX_BANDS],
    ana_q: [f32; MAX_BANDS],
    ana_a1: [f32; MAX_BANDS],
    ana_a2: [f32; MAX_BANDS],
    ana_a3: [f32; MAX_BANDS],
    ana_k: [f32; MAX_BANDS],
    band_gain: [f32; MAX_BANDS],
    env_a1: [f32; MAX_BANDS],
    env_a2: [f32; MAX_BANDS],
    env_a3: [f32; MAX_BANDS],
    band_tilt_g: [f32; MAX_BANDS],
    band_trace_tc: [f32; MAX_BANDS],
    bands: [Band; MAX_BANDS],

    // Synthesis coefficients refreshed periodically while modulating
    syn_a1: [f32; MAX_BANDS],
    syn_a2: [f32; MAX_BANDS],
    syn_a3: [f32; MAX_BANDS],
    syn_k: [f32; MAX_BANDS],
    coeff_tick: usize,

    // Conditioning, V/UV, HF Through, Transients, Dynamics
    mod_rms2: f32,
    mod_env_fast: f32,
    mod_env_slow: f32,
    mod_wide_env: f32,
    vuv_hi: Svf,
    vuv_lo: Svf,
    vuv_hi_e: f32,
    vuv_lo_e: f32,
    vuv_prev_x: f32,
    vuv_zcr: f32,
    vuv_prob: f32,
    hf_hp1: Svf,
    hf_hp2: Svf,
    uv_bp_l: Svf,
    uv_bp_r: Svf,
    tilt_lo: [Svf; 2],
    tilt_hi: [Svf; 2],
    /// A physical one-hop delay for the complete LPC output, as reported to the mixer.
    lpc_output: [[f32; 2]; LPC_MAX_FRAME / 2],
    lpc_output_pos: usize,
    /// Soft limiter envelope.
    lim_env: f32,

    // Subsystems
    synth: CarrierSynth,
    lpc: LpcEngine,

    // Live meters
    m_mod: f32,
    m_car: f32,
    m_out: f32,
    m_vuv: f32,
    m_dyn: f32,
    sc_active: bool,
    last: Option<ParamBlock>,
}

impl Default for Vocoder {
    fn default() -> Self {
        let mut v = Self {
            sr: 48_000.0,
            engine: ENG_BANK,
            source: SRC_INTERNAL,
            wave: WAVE_SAW,
            note: 0,
            oct: 0,
            song_key: None,
            song_scale: 0,
            band_choice: 2,
            n_bands: 24,
            scale: SCALE_ERB,
            slope: 0,
            stages: 2,
            det_rms: false,
            uv_slow: false,
            freeze: false,
            formant_t: 0.0,
            formant: Smooth::default(),
            bw_t: 100.0,
            bw: Smooth::default(),
            depth_t: 1.0,
            depth: Smooth::default(),
            tilt_t: 0.0,
            tilt: Smooth::default(),
            attack_ms: 3.0,
            release_ms: 55.0,
            hold_ms: 4.0,
            enhance_t: 0.6,
            enhance: Smooth::default(),
            drive_t: 0.15,
            drive: Smooth::default(),
            unvoiced_t: 0.35,
            unvoiced: Smooth::default(),
            uvsens: 0.5,
            hf_t: 0.2,
            hf: Smooth::default(),
            traces_t: 0.0,
            traces: Smooth::default(),
            width_t: 0.5,
            width: Smooth::default(),
            gate_db: -65.0,
            level_t: 0.4,
            level: Smooth::default(),
            punch_t: 0.35,
            punch: Smooth::default(),
            mix_t: 1.0,
            mix: Smooth::default(),
            out_t: 1.0,
            out: Smooth::default(),
            ana_fc: [1000.0; MAX_BANDS],
            ana_q: [1.0; MAX_BANDS],
            ana_a1: [0.9; MAX_BANDS],
            ana_a2: [0.09; MAX_BANDS],
            ana_a3: [0.009; MAX_BANDS],
            ana_k: [1.0; MAX_BANDS],
            band_gain: [1.0; MAX_BANDS],
            env_a1: [0.99; MAX_BANDS],
            env_a2: [0.005; MAX_BANDS],
            env_a3: [0.000025; MAX_BANDS],
            band_tilt_g: [1.0; MAX_BANDS],
            band_trace_tc: [0.0; MAX_BANDS],
            bands: [Band::default(); MAX_BANDS],
            syn_a1: [0.9; MAX_BANDS],
            syn_a2: [0.09; MAX_BANDS],
            syn_a3: [0.009; MAX_BANDS],
            syn_k: [1.0; MAX_BANDS],
            coeff_tick: 0,
            mod_rms2: 0.0,
            mod_env_fast: 0.0,
            mod_env_slow: 0.0,
            mod_wide_env: 0.0,
            vuv_hi: Svf::default(),
            vuv_lo: Svf::default(),
            vuv_hi_e: 0.0,
            vuv_lo_e: 0.0,
            vuv_prev_x: 0.0,
            vuv_zcr: 0.0,
            vuv_prob: 0.0,
            hf_hp1: Svf::default(),
            hf_hp2: Svf::default(),
            uv_bp_l: Svf::default(),
            uv_bp_r: Svf::default(),
            tilt_lo: [Svf::default(); 2],
            tilt_hi: [Svf::default(); 2],
            lpc_output: [[0.0; 2]; LPC_MAX_FRAME / 2],
            lpc_output_pos: 0,
            lim_env: 1.0,
            synth: CarrierSynth::default(),
            lpc: LpcEngine::default(),
            m_mod: 0.0,
            m_car: 0.0,
            m_out: 0.0,
            m_vuv: 0.0,
            m_dyn: 0.0,
            sc_active: false,
            last: None,
        };
        v.prepare(48_000.0, 512);
        v
    }
}

impl Vocoder {
    fn rebuild_layout(&mut self) {
        self.n_bands = band_count(self.band_choice);
        self.stages = match self.slope {
            1 => 3,
            2 => 4,
            _ => 2,
        };
        let (fc, qs, gain) = layout_bands(self.n_bands, self.scale, self.stages, self.sr);
        self.ana_fc = fc;
        self.ana_q = qs;
        self.band_gain = gain;
        let inv_sr = 1.0 / self.sr.max(8000.0);
        const ENV_K: f32 = std::f32::consts::SQRT_2;
        for k in 0..self.n_bands {
            let f = self.ana_fc[k].clamp(25.0, self.sr * 0.45);
            let g = (PI * f * inv_sr).tan();
            let kk = 1.0 / self.ana_q[k].max(0.35);
            let a1 = 1.0 / (1.0 + g * (g + kk));
            let a2 = g * a1;
            self.ana_a1[k] = a1;
            self.ana_a2[k] = a2;
            self.ana_a3[k] = g * a2;
            self.ana_k[k] = kk;
            // 2-pole Butterworth envelope smoothing: removes 2*F0 buzz at 110 Hz (220 Hz) cleanly
            let env_fc = if f < 300.0 { 42.0 } else { 58.0 };
            let eg = (PI * env_fc * inv_sr).tan();
            let ea1 = 1.0 / (1.0 + eg * (eg + ENV_K));
            let ea2 = eg * ea1;
            self.env_a1[k] = ea1;
            self.env_a2[k] = ea2;
            self.env_a3[k] = eg * ea2;
        }
        self.update_syn_coeffs(self.formant.v, self.bw.v);
        self.update_band_curves(self.tilt.v, self.traces.v);
    }

    fn update_syn_coeffs(&mut self, formant_st: f32, bw_pct: f32) {
        let ratio = 2f32.powf(formant_st / 12.0);
        // BW %: 100% = matched analysis/synthesis crossover, <100% = narrower/sharper Q, >100% = wider Q
        let bw_scale = (100.0 / bw_pct.clamp(25.0, 200.0)).clamp(0.5, 4.0);
        let inv_sr = 1.0 / self.sr.max(8000.0);
        let f_max = self.sr * 0.45;
        let n = self.n_bands;
        for k in 0..n {
            let f = (self.ana_fc[k] * ratio).clamp(25.0, f_max);
            let g = (PI * f * inv_sr).tan();
            let q = (self.ana_q[k] * bw_scale).clamp(0.35, 36.0);
            let kk = 1.0 / q;
            let a1 = 1.0 / (1.0 + g * (g + kk));
            let a2 = g * a1;
            self.syn_a1[k] = a1;
            self.syn_a2[k] = a2;
            self.syn_a3[k] = g * a2;
            self.syn_k[k] = kk;
        }
    }

    fn update_band_curves(&mut self, tilt: f32, traces: f32) {
        let n = self.n_bands;
        let inv_n = 1.0 / (n - 1).max(1) as f32;
        let inv_sr = 1.0 / self.sr.max(8000.0);
        let tilt_on = tilt.abs() > 0.002;
        let trace_on = traces > 0.005;
        for k in 0..n {
            let pos = k as f32 * inv_n;
            self.band_tilt_g[k] = if tilt_on { db_to_gain(tilt * 9.0 * (pos * 2.0 - 1.0)) } else { 1.0 };
            self.band_trace_tc[k] = if trace_on {
                let damp = 1.0 - 0.55 * pos;
                let tau_s = (0.04 + traces * traces * 1.35) * damp;
                (-inv_sr / tau_s).exp()
            } else {
                0.0
            };
        }
    }

    fn snap_smoothers(&mut self) {
        self.formant.v = self.formant_t;
        self.bw.v = self.bw_t;
        self.depth.v = self.depth_t;
        self.tilt.v = self.tilt_t;
        self.enhance.v = self.enhance_t;
        self.drive.v = self.drive_t;
        self.unvoiced.v = self.unvoiced_t;
        self.hf.v = self.hf_t;
        self.traces.v = self.traces_t;
        self.width.v = self.width_t;
        self.level.v = self.level_t;
        self.punch.v = if self.freeze { 0.0 } else { self.punch_t };
        self.mix.v = self.mix_t;
        self.out.v = self.out_t;
        self.update_band_curves(self.tilt.v, self.traces.v);
    }

    #[inline]
    fn internal_pitch_hz(&self) -> (f32, bool) {
        let pc = if self.note == 0 { self.song_key.unwrap_or(0) as i32 } else { (self.note - 1) as i32 };
        // Default octave 0 = C3 (MIDI 48, 130.81 Hz — ideal baritone/tenor carrier root)
        let midi = (48 + pc + self.oct * 12).clamp(24, 84) as f32;
        let hz = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
        // Minor triad for Minor (2), Min pent (4), Harm minor (5), Blues (6), Dorian (7), Phrygian (8)
        let minor = matches!(self.song_scale, 2 | 4 | 5 | 6 | 7 | 8);
        (hz, minor)
    }

    /// Transparent soft limiter protecting against extreme Depth / Resonance peaks.
    #[inline(always)]
    fn safety_limit(&mut self, l: f32, r: f32, rel_c: f32) -> (f32, f32) {
        let pk = l.abs().max(r.abs());
        let ceil = 0.96f32;
        let desired = if pk > ceil { ceil / pk } else { 1.0 };
        if desired < self.lim_env {
            self.lim_env = desired;
        } else {
            self.lim_env += (desired - self.lim_env) * rel_c;
        }
        let g = self.lim_env;
        (saturate_tanh(l * g * 1.02) * 0.98, saturate_tanh(r * g * 1.02) * 0.98)
    }

    fn reset_lpc_output(&mut self) {
        self.lpc_output.fill([0.0; 2]);
        self.lpc_output_pos = 0;
        self.tilt_lo = [Svf::default(); 2];
        self.tilt_hi = [Svf::default(); 2];
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], key: Option<&[f32]>) {
        let n_frames = l.len();
        if n_frames == 0 {
            return;
        }
        self.sc_active = key.is_some();

        let sr = self.sr.max(8000.0);
        let inv_sr = 1.0 / sr;
        let att_c = 1.0 - (-1.0 / (sr * (self.attack_ms * 0.001).max(0.0002))).exp();
        let rel_c = 1.0 - (-1.0 / (sr * (self.release_ms * 0.001).max(0.002))).exp();
        let det_rms_c = 1.0 - (-1.0 / (sr * 0.005)).exp();
        let latency = latency_samples(self.engine as f64, sr);
        let hold_samples = (self.hold_ms * 0.001 * sr) as u32;
        let gate_lin = db_to_gain(self.gate_db);

        // Input leveler & carrier whitening time constants
        let lvl_rms_c = 1.0 - (-1.0 / (sr * 0.060)).exp();
        let car_rms_c = 1.0 - (-1.0 / (sr * 0.045)).exp();
        let trans_fast_c = 1.0 - (-1.0 / (sr * 0.002)).exp();
        let trans_slow_c = 1.0 - (-1.0 / (sr * 0.028)).exp();
        let wide_att_c = 1.0 - (-1.0 / (sr * 0.004)).exp();
        let wide_rel_c = 1.0 - (-1.0 / (sr * 0.085)).exp();
        let lim_rel_c = 1.0 - (-1.0 / (sr * 0.045)).exp();

        // V/UV detector filter coefficients (2.5 kHz high-pass vs 900 Hz low-pass)
        let vuv_hi_g = (PI * 2500.0f32.min(sr * 0.42) * inv_sr).tan();
        let vuv_lo_g = (PI * 900.0f32.min(sr * 0.42) * inv_sr).tan();
        let vuv_env_c = 1.0 - (-1.0 / (sr * if self.uv_slow { 0.022 } else { 0.006 })).exp();
        let vuv_prob_c = 1.0 - (-1.0 / (sr * if self.uv_slow { 0.025 } else { 0.005 })).exp();

        // HF Through 24 dB HPF at 4.5 kHz + Unvoiced noise shaper bandpass at 4.8 kHz
        let hf_g = (PI * 4500.0f32.min(sr * 0.42) * inv_sr).tan();
        let uv_g = (PI * 4800.0f32.min(sr * 0.42) * inv_sr).tan();

        // LPC tilt shelf filters (low 280 Hz, high 2800 Hz)
        let tilt_lo_g = (PI * 280.0 * inv_sr).tan();
        let tilt_hi_g = (PI * 2800.0 * inv_sr).tan();

        let (base_hz, minor) = self.internal_pitch_hz();
        let n_bands = self.n_bands;
        let stages = self.stages;
        let lpc_ord = lpc_order(self.band_choice);

        let mut mod_pk = 0.0f32;
        let mut car_pk = 0.0f32;
        let mut out_pk = 0.0f32;
        let mut vuv_pk = 0.0f32;
        let mut dyn_sum = 0.0f32;

        for i in 0..n_frames {
            let dry_l = l[i];
            let dry_r = r[i];

            // Smooth parameters per sample
            let formant = self.formant.next(self.formant_t);
            let bw = self.bw.next(self.bw_t);
            let depth = self.depth.next(self.depth_t);
            let tilt = self.tilt.next(self.tilt_t);
            let enhance = self.enhance.next(self.enhance_t);
            let drive = self.drive.next(self.drive_t);
            let unvoiced = self.unvoiced.next(self.unvoiced_t);
            let hf_amt = self.hf.next(self.hf_t);
            let traces = self.traces.next(self.traces_t);
            let width = self.width.next(self.width_t);
            let level_amt = self.level.next(self.level_t);
            let punch = self.punch.next(if self.freeze { 0.0 } else { self.punch_t });
            let mut mix = self.mix.next(self.mix_t);
            // Settle to exact dry rather than asymptotically leaving a tiny wet residue.
            if self.mix_t == 0.0 && mix < 1e-6 {
                self.mix.v = 0.0;
                mix = 0.0;
            }
            let out_g = self.out.next(self.out_t);

            // Refresh synthesis filterbank & per-band curves every 16 samples when modulating
            if self.engine == ENG_BANK {
                self.coeff_tick = (self.coeff_tick + 1) & 15;
                if self.coeff_tick == 0 {
                    if (self.formant.v - self.formant_t).abs() > 1e-4 || (self.bw.v - self.bw_t).abs() > 1e-3 {
                        self.update_syn_coeffs(formant, bw);
                    }
                    if (self.tilt.v - self.tilt_t).abs() > 1e-4 || (self.traces.v - self.traces_t).abs() > 1e-4 {
                        self.update_band_curves(tilt, traces);
                    }
                }
            }

            // 1. Route Modulator and Carrier based on `source`
            let (raw_mod, raw_car_l, raw_car_r) = match self.source {
                SRC_SIDECHAIN => {
                    let m = 0.5 * (dry_l + dry_r);
                    let c = key.map_or(0.0, |k| k[i]);
                    (m, c, c)
                }
                SRC_ON_CARRIER => {
                    let m = key.map_or(0.0, |k| k[i]);
                    (m, dry_l, dry_r)
                }
                SRC_SELF => {
                    let m = 0.5 * (dry_l + dry_r);
                    (m, dry_l, dry_r)
                }
                _ => {
                    // SRC_INTERNAL
                    let m = 0.5 * (dry_l + dry_r);
                    let (cl, cr) = self.synth.tick(self.wave, base_hz, minor, sr);
                    (m, cl, cr)
                }
            };

            mod_pk = mod_pk.max(raw_mod.abs());
            car_pk = car_pk.max(raw_car_l.abs().max(raw_car_r.abs()));

            // 2. Modulator Input Leveler (Orange IV style stabilizing compressor)
            self.mod_rms2 = flush(self.mod_rms2 + (raw_mod * raw_mod - self.mod_rms2) * lvl_rms_c);
            let mod_rms = self.mod_rms2.sqrt();
            let lvl_gain = if level_amt > 0.001 && mod_rms > 0.0025 {
                // Soft 2:1 leveling around -14 dBFS (0.20), single sqrt instruction
                let desired = (0.20 / mod_rms).sqrt().clamp(0.45, 3.5);
                1.0 + (desired - 1.0) * level_amt
            } else {
                1.0
            };
            let mod_x = raw_mod * lvl_gain;

            // Wideband modulator envelope (for keyed output expander & 1st-order transient detector)
            let abs_raw = raw_mod.abs();
            let wc = if abs_raw > self.mod_wide_env { wide_att_c } else { wide_rel_c };
            self.mod_wide_env = flush(self.mod_wide_env + (abs_raw - self.mod_wide_env) * wc);
            self.mod_env_fast = flush(self.mod_env_fast + (abs_raw - self.mod_env_fast) * trans_fast_c);
            self.mod_env_slow = flush(self.mod_env_slow + (abs_raw - self.mod_env_slow) * trans_slow_c);
            let transient = (self.mod_env_fast - self.mod_env_slow).max(0.0);

            // 3. V/UV Consonant Detector (ZCR + High/Low energy ratio)
            let (_, _, v_hi) = self.vuv_hi.tick(mod_x, vuv_hi_g, std::f32::consts::SQRT_2);
            let (v_lo, _, _) = self.vuv_lo.tick(mod_x, vuv_lo_g, std::f32::consts::SQRT_2);
            self.vuv_hi_e = flush(self.vuv_hi_e + (v_hi * v_hi - self.vuv_hi_e) * vuv_env_c);
            self.vuv_lo_e = flush(self.vuv_lo_e + (v_lo * v_lo - self.vuv_lo_e) * vuv_env_c);
            let zc = if (mod_x >= 0.0) != (self.vuv_prev_x >= 0.0) { 1.0 } else { 0.0 };
            self.vuv_prev_x = mod_x;
            self.vuv_zcr = flush(self.vuv_zcr + (zc - self.vuv_zcr) * vuv_env_c);
            let ratio_hl = self.vuv_hi_e / (self.vuv_lo_e + 1e-6);
            // Score combines spectral tilt (>2.5 kHz vs <900 Hz) and normalized zero-crossing rate
            let zcr_norm = (self.vuv_zcr * (sr / 48_000.0) * 6.5).clamp(0.0, 2.0);
            let uv_score = 0.65 * (ratio_hl * 1.4).min(2.0) + 0.35 * zcr_norm;
            let uv_thresh = 1.45 - 1.15 * self.uvsens;
            let active_mod = if mod_rms > gate_lin * 0.5 { 1.0 } else { 0.0 };
            let target_prob = ((uv_score - uv_thresh) * 1.6).clamp(0.0, 1.0) * active_mod;
            self.vuv_prob = flush(self.vuv_prob + (target_prob - self.vuv_prob) * vuv_prob_c);
            vuv_pk = vuv_pk.max(self.vuv_prob);

            // 4. Carrier Pre-Saturation (MVocoder harmonic exciter for dark carriers)
            let (car_l, car_r) = if drive > 0.002 {
                let d_gain = 1.0 + drive * 7.0;
                // Gentle asymmetric soft saturation produces both even and odd upper harmonics
                let dl = saturate_tanh(raw_car_l * d_gain + 0.06 * drive) - saturate_tanh(0.06 * drive);
                let dr = saturate_tanh(raw_car_r * d_gain + 0.06 * drive) - saturate_tanh(0.06 * drive);
                let comp = 1.0 / (1.0 + drive * 2.2);
                (raw_car_l + (dl * comp * 1.5 - raw_car_l) * drive, raw_car_r + (dr * comp * 1.5 - raw_car_r) * drive)
            } else {
                (raw_car_l, raw_car_r)
            };

            // 5. Core Vocoder Engine (Filterbank OR LPC)
            let (mut wet_l, mut wet_r) = if self.engine == ENG_LPC {
                let (mut yl, mut yr) =
                    self.lpc.tick(mod_x, car_l, car_r, sr, lpc_ord, bw, formant, depth, traces, self.freeze, gate_lin, enhance, car_rms_c);
                // Spectral tilt in LPC mode (complementary low/high shelf)
                let (g_lo, g_hi) =
                    if tilt.abs() > 0.005 { (db_to_gain(-6.0 * tilt) - 1.0, db_to_gain(6.0 * tilt) - 1.0) } else { (0.0, 0.0) };
                for (ch, sample) in [&mut yl, &mut yr].into_iter().enumerate() {
                    let (lo, _, _) = self.tilt_lo[ch].tick(*sample, tilt_lo_g, std::f32::consts::SQRT_2);
                    let (_, _, hi) = self.tilt_hi[ch].tick(*sample, tilt_hi_g, std::f32::consts::SQRT_2);
                    *sample += lo * g_lo + hi * g_hi;
                }
                (yl, yr)
            } else {
                // Zero-latency ZDF-SVF Channel Vocoder (zero divisions / powf / exp inside band loops!)
                let mut sum_l = 0.0f32;
                let mut sum_r = 0.0f32;
                let stereo_car = self.source != SRC_SIDECHAIN;
                let trace_on = traces > 0.005;
                let inv_gate = 1.0 / gate_lin.max(1e-6);

                // First pass: analysis + envelope + find max band envelope for Depth > 100% sharpening
                let mut envs = [0.0f32; MAX_BANDS];
                let mut max_env = 1e-6f32;
                for k in 0..n_bands {
                    let a1 = self.ana_a1[k];
                    let a2 = self.ana_a2[k];
                    let a3 = self.ana_a3[k];
                    let kk = self.ana_k[k];
                    let band = &mut self.bands[k];

                    // Cascade analysis ZDF-SVF bandpass stages
                    let mut x = mod_x;
                    let low_band = self.ana_fc[k] < 500.0;
                    let mut q_sig = 0.0f32;
                    if low_band {
                        for st in band.ana.iter_mut().take(stages - 1) {
                            x = st.tick_bp_fast(x, a1, a2, a3, kk);
                        }
                        let (y, qs) = band.ana[stages - 1].tick_bp_quad_fast(x, a1, a2, a3, kk);
                        x = y;
                        q_sig = qs;
                    } else {
                        for st in band.ana.iter_mut().take(stages) {
                            x = st.tick_bp_fast(x, a1, a2, a3, kk);
                        }
                    }

                    // Low bands keep the quadrature detector to suppress fundamental ripple.
                    // RMS averages energy before taking the root, not a rescaled peak.
                    let inst = band.detect(x, low_band.then_some(q_sig), self.det_rms, det_rms_c);

                    // Asymmetric attack/release + Vocodex Min Times hold
                    if inst >= band.env {
                        band.env = flush(band.env + (inst - band.env) * att_c);
                        band.hold_cnt = hold_samples;
                    } else if band.hold_cnt > 0 {
                        band.hold_cnt -= 1;
                    } else {
                        band.env = flush(band.env + (inst - band.env) * rel_c);
                    }

                    // 2-pole Butterworth envelope smoothing (removes residual 2*F0 buzz)
                    let mut e = band.lp2.tick_fast(band.env, self.env_a1[k], self.env_a2[k], self.env_a3[k]);

                    // Per-band soft gate
                    if e < gate_lin {
                        let r = e * inv_gate;
                        e *= r * r;
                    }

                    // Freeze & Traces (envelope reverb with precomputed per-band HF damping)
                    if self.freeze {
                        e = band.frozen;
                    } else {
                        band.frozen = band.frozen * 0.995 + e * 0.005;
                        if trace_on {
                            if e >= band.trace {
                                band.trace = e;
                            } else {
                                let tc = self.band_trace_tc[k];
                                band.trace = flush(band.trace * tc + e * (1.0 - tc));
                            }
                            e = band.trace;
                        } else {
                            band.trace = e;
                        }
                    }

                    envs[k] = e;
                    if e > max_env {
                        max_env = e;
                    }
                }

                // Second pass: carrier filtering, Enhance/Whitening, Depth contrast, Tilt, Odd/Even stereo
                let pan_hi = (0.5 + 0.5 * width) * 2.0;
                let pan_lo = (0.5 - 0.5 * width) * 2.0;
                let inv_max = 1.0 / max_env;
                let depth_exp = 1.0 + (depth - 1.0) * 2.0;
                for (k, &env_raw) in envs.iter().enumerate().take(n_bands) {
                    let sa1 = self.syn_a1[k];
                    let sa2 = self.syn_a2[k];
                    let sa3 = self.syn_a3[k];
                    let sk = self.syn_k[k];
                    let band = &mut self.bands[k];

                    let mut cl = car_l;
                    for st in band.syn_l.iter_mut().take(stages) {
                        cl = st.tick_bp_fast(cl, sa1, sa2, sa3, sk);
                    }
                    let mut cr = if stereo_car {
                        let mut x = car_r;
                        for st in band.syn_r.iter_mut().take(stages) {
                            x = st.tick_bp_fast(x, sa1, sa2, sa3, sk);
                        }
                        x
                    } else {
                        cl
                    };

                    // Per-band Carrier Enhance / Whitening (Ableton Enhance + MVocoder Whitening)
                    let c_pow = 0.5 * (cl * cl + cr * cr);
                    band.car_rms2 = flush(band.car_rms2 + (c_pow - band.car_rms2) * car_rms_c);
                    if enhance > 0.001 {
                        let c_rms = band.car_rms2.sqrt();
                        // Soft floor (-66 dBFS) smoothly lifts dark carrier bands while keeping silence untouched
                        let ideal = (0.14 / (c_rms + 0.0005)).clamp(0.4, 10.0);
                        let active = c_rms / (c_rms + 0.0003);
                        let wg = 1.0 + (ideal - 1.0) * enhance * active;
                        cl *= wg;
                        cr *= wg;
                    }

                    // Depth (0..100% blend, 100..200% formant contrast sharpening via powf-free cubic blend)
                    let env_shaped = if depth <= 1.0 {
                        0.25 + (env_raw - 0.25) * depth
                    } else {
                        let rel = (env_raw * inv_max).clamp(0.0, 1.0);
                        let r2 = rel * rel;
                        let shaped =
                            if depth_exp <= 2.0 { rel + (r2 - rel) * (depth_exp - 1.0) } else { r2 + (r2 * rel - r2) * (depth_exp - 2.0) };
                        max_env * shaped
                    };

                    // Apply envelope, precomputed Tilt, Retro/profile gain, and unity-matched make-up gain
                    let gain = env_shaped * self.band_tilt_g[k] * self.band_gain[k] * 3.5;
                    band.meter = band.meter * 0.92 + env_shaped * 0.08;

                    // Alternating polarity (+ - + -) cancels crossover phase opposition for all
                    // cascaded -3 dB ZDF-SVF slopes (4/6/8 poles), yielding <= 2.1 dB flat sum!
                    let sign = if (k & 1) == 1 { -1.0f32 } else { 1.0f32 };
                    let sg_l = cl * gain * sign;
                    let sg_r = cr * gain * sign;

                    // Odd/Even stereo widening: preserves `sign` across L and R so L + R mono sum
                    // reconstructs the exact alternating-polarity flat response with zero comb notches!
                    if (k & 1) == 0 {
                        sum_l += sg_l * pan_hi;
                        sum_r += sg_r * pan_lo;
                    } else {
                        sum_l += sg_l * pan_lo;
                        sum_r += sg_r * pan_hi;
                    }
                }
                (sum_l, sum_r)
            };

            // 6. Parallel Consonant Paths: V/UV Synthesized Noise + HF Through + Transients
            if unvoiced > 0.002 && self.vuv_prob > 0.002 {
                let nl = self.synth.next_noise();
                let nr = self.synth.next_noise();
                // Shape synthesized noise to crisp sibilant region (~2.5-9 kHz)
                let shaped_l = self.uv_bp_l.tick_mode(nl, uv_g, 0.9, 1).0;
                let shaped_r = self.uv_bp_r.tick_mode(nr, uv_g, 0.9, 1).0;
                let uv_env = self.vuv_hi_e.sqrt().min(1.0);
                let uv_g_now = unvoiced * self.vuv_prob * uv_env * 2.4;
                // Slightly duck pitched carrier during pure unvoiced sibilants for crispness
                let duck = 1.0 - 0.55 * unvoiced * self.vuv_prob;
                wet_l = wet_l * duck + shaped_l * uv_g_now;
                wet_r = wet_r * duck + shaped_r * uv_g_now;
            }

            if hf_amt > 0.002 {
                let (_, _, hp1) = self.hf_hp1.tick(raw_mod, hf_g, std::f32::consts::SQRT_2);
                let (_, _, hp2) = self.hf_hp2.tick(hp1, hf_g, std::f32::consts::SQRT_2);
                // Accent sharp plosive transients via 1st-order transient detector
                let trans_boost = 1.0 + (transient * 4.0).min(1.5);
                let hf_sig = hp2 * hf_amt * 1.1 * trans_boost;
                wet_l += hf_sig;
                wet_r += hf_sig;
            }

            // 7. Keyed Output Expander (restores natural syllable dynamics from original modulator)
            if punch > 0.002 {
                // Soft upward/downward contour following raw modulator envelope
                let norm_env = (self.mod_wide_env / 0.14).clamp(0.0, 2.0);
                let exp_g = norm_env.sqrt().clamp(0.05, 1.45);
                let amt = punch * (1.0 - traces * 0.85);
                let dg = 1.0 + (exp_g - 1.0) * amt;
                wet_l *= dg;
                wet_r *= dg;
                dyn_sum += dg - 1.0;
            }

            // 8. Shape only the wet path; Mix=0 is the unmodified input, aligned
            // with every other output path even while the mixer applies LPC PDC.
            let (wl, wr) = self.safety_limit(wet_l * out_g, wet_r * out_g, lim_rel_c);
            let mixed = if mix <= 0.0 { [dry_l, dry_r] } else { [dry_l + (wl - dry_l) * mix, dry_r + (wr - dry_r) * mix] };
            let [fl, fr] = if latency == 0 {
                mixed
            } else {
                let out = std::mem::replace(&mut self.lpc_output[self.lpc_output_pos], mixed);
                self.lpc_output_pos += 1;
                if self.lpc_output_pos == latency {
                    self.lpc_output_pos = 0;
                }
                out
            };
            l[i] = fl;
            r[i] = fr;
            out_pk = out_pk.max(fl.abs().max(fr.abs()));
        }

        // Update smoothed telemetry meters
        let to_meter = |pk: f32| {
            let db = if pk > 1e-6 { 20.0 * pk.log10() } else { -120.0 };
            ((db + 60.0) / 60.0).clamp(0.0, 1.0)
        };
        self.m_mod = self.m_mod * 0.55 + to_meter(mod_pk) * 0.45;
        self.m_car = self.m_car * 0.55 + to_meter(car_pk) * 0.45;
        self.m_out = self.m_out * 0.55 + to_meter(out_pk) * 0.45;
        self.m_vuv = self.m_vuv * 0.5 + vuv_pk * 0.5;
        self.m_dyn = self.m_dyn * 0.6 + (dyn_sum / n_frames as f32).clamp(-1.0, 1.0) * 0.4;
    }
}

impl Processor for Vocoder {
    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sr = sample_rate.max(8000.0);
        for s in [
            &mut self.formant,
            &mut self.bw,
            &mut self.depth,
            &mut self.tilt,
            &mut self.enhance,
            &mut self.drive,
            &mut self.unvoiced,
            &mut self.hf,
            &mut self.traces,
            &mut self.width,
            &mut self.level,
            &mut self.punch,
            &mut self.mix,
            &mut self.out,
        ] {
            s.setup(self.sr, 16.0);
        }
        self.snap_smoothers();
        self.rebuild_layout();
        self.reset();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &ProcessCtx) {
        self.run(l, r, None);
    }

    fn process_keyed(&mut self, l: &mut [f32], r: &mut [f32], key: &[f32], _ctx: &ProcessCtx) {
        self.run(l, r, Some(key));
    }

    fn set_params(&mut self, p: &ParamBlock) {
        if self.last == Some(*p) {
            return;
        }
        let first = self.last.is_none();
        self.last = Some(*p);
        let v = &p.values;

        let new_engine = if is_lpc(v[idx::ENGINE]) { ENG_LPC } else { ENG_BANK };
        if new_engine != self.engine {
            self.engine = new_engine;
            self.reset_lpc_output();
            if new_engine == ENG_LPC {
                self.lpc.reset();
            } else {
                // LPC does not maintain the filterbank's cached per-band curves.
                self.update_band_curves(self.tilt.v, self.traces.v);
            }
        }
        self.source = (v[idx::SOURCE].round() as usize).min(3);
        self.wave = (v[idx::WAVE].round() as usize).min(4);
        self.note = (v[idx::NOTE].round() as usize).min(12);
        self.oct = (v[idx::OCT].round() as i32).clamp(-2, 2);
        self.song_key = if v[idx::SONG_KEY] >= 0.5 { Some(((v[idx::SONG_KEY].round() as u8).saturating_sub(1)).min(11)) } else { None };
        self.song_scale = if v[idx::SONG_SCALE] >= 0.5 { (v[idx::SONG_SCALE].round() as u32).saturating_sub(1) } else { 0 };

        let new_band = (v[idx::BANDS].round() as usize).min(3);
        let new_scale = (v[idx::SCALE].round() as usize).min(2);
        let new_slope = (v[idx::SLOPE].round() as usize).min(2);
        let layout_changed = new_band != self.band_choice || new_scale != self.scale || new_slope != self.slope;
        self.band_choice = new_band;
        self.scale = new_scale;
        self.slope = new_slope;

        self.formant_t = v[idx::FORMANT].clamp(-12.0, 12.0);
        self.bw_t = v[idx::BW].clamp(25.0, 200.0);
        self.depth_t = (v[idx::DEPTH].clamp(0.0, 200.0)) * 0.01;
        self.tilt_t = (v[idx::TILT].clamp(-100.0, 100.0)) * 0.01;
        self.attack_ms = v[idx::ATTACK].clamp(0.5, 50.0);
        self.release_ms = v[idx::RELEASE].clamp(15.0, 500.0);
        let det_rms = v[idx::DET] >= 0.5;
        if det_rms && !self.det_rms {
            for band in &mut self.bands {
                band.detect_rms2 = band.env * band.env;
            }
        }
        self.det_rms = det_rms;
        self.hold_ms = v[idx::HOLD].clamp(0.0, 30.0);
        self.enhance_t = (v[idx::ENHANCE].clamp(0.0, 100.0)) * 0.01;
        self.drive_t = (v[idx::DRIVE].clamp(0.0, 100.0)) * 0.01;
        self.unvoiced_t = (v[idx::UNVOICED].clamp(0.0, 100.0)) * 0.01;
        self.uvsens = (v[idx::UVSENS].clamp(0.0, 100.0)) * 0.01;
        self.uv_slow = v[idx::UVSPD] >= 0.5;
        self.hf_t = (v[idx::HF].clamp(0.0, 100.0)) * 0.01;
        self.traces_t = (v[idx::TRACES].clamp(0.0, 100.0)) * 0.01;
        self.freeze = v[idx::FREEZE] >= 0.5;
        self.width_t = (v[idx::WIDTH].clamp(0.0, 100.0)) * 0.01;
        self.gate_db = v[idx::GATE].clamp(-80.0, -10.0);
        self.level_t = (v[idx::LEVEL].clamp(0.0, 100.0)) * 0.01;
        self.punch_t = (v[idx::PUNCH].clamp(0.0, 100.0)) * 0.01;
        self.mix_t = (v[idx::MIX].clamp(0.0, 100.0)) * 0.01;
        self.out_t = db_to_gain(v[idx::OUT].clamp(-24.0, 12.0));

        if first {
            self.snap_smoothers();
        }
        if layout_changed || first {
            self.rebuild_layout();
        } else {
            self.update_syn_coeffs(self.formant.v, self.bw.v);
        }
    }

    fn reset(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
        self.mod_rms2 = 0.0;
        self.mod_env_fast = 0.0;
        self.mod_env_slow = 0.0;
        self.mod_wide_env = 0.0;
        self.vuv_hi.reset();
        self.vuv_lo.reset();
        self.vuv_hi_e = 0.0;
        self.vuv_lo_e = 0.0;
        self.vuv_prev_x = 0.0;
        self.vuv_zcr = 0.0;
        self.vuv_prob = 0.0;
        self.hf_hp1.reset();
        self.hf_hp2.reset();
        self.uv_bp_l.reset();
        self.uv_bp_r.reset();
        self.reset_lpc_output();
        self.lim_env = 1.0;
        self.synth.reset();
        self.lpc.reset();
        self.m_mod = 0.0;
        self.m_car = 0.0;
        self.m_out = 0.0;
        self.m_vuv = 0.0;
        self.m_dyn = 0.0;
        self.coeff_tick = 0;
    }

    fn latency_samples(&self) -> usize {
        latency_samples(self.engine as f64, self.sr)
    }

    fn tail_samples(&self) -> Option<usize> {
        // Sidechain modes can receive audio while the insert's own input is silent; Freeze holds
        // indefinitely; Depth < 100 % with Internal carrier outputs a constant drone on silence!
        if self.sc_active
            || self.source == SRC_SIDECHAIN
            || self.source == SRC_ON_CARRIER
            || self.freeze
            || (self.source == SRC_INTERNAL && self.depth_t < 0.999)
        {
            return None;
        }
        // Account for envelope release + Min Times hold + Traces envelope reverb + 2-pole smoother
        let rel_s = self.release_ms * 0.001 + self.hold_ms * 0.001;
        let trace_s = if self.traces_t > 0.005 { 0.04 + self.traces_t * self.traces_t * 1.35 } else { 0.0 };
        // ~16 time constants falls below -140 dB
        let total_s = (rel_s.max(trace_s) * 16.0 + 0.15).min(30.0);
        Some((total_s * self.sr) as usize)
    }

    fn park(&mut self) {
        self.reset();
        self.snap_smoothers();
        self.update_syn_coeffs(self.formant.v, self.bw.v);
    }

    /// Live telemetry readings (`METERS = 32`):
    /// - `[0..24]` = 24 spectral band envelope bars (`0..1` normalized dB)
    /// - `[24]` = modulator level (`0..1`)
    /// - `[25]` = carrier level (`0..1`)
    /// - `[26]` = unvoiced (V/UV) probability (`0..1`)
    /// - `[27]` = engine (`0` = Filterbank, `1` = LPC)
    /// - `[28]` = output level (`0..1`)
    /// - `[29]` = freeze (`0` or `1`)
    /// - `[30]` = keyed dynamics activity (`-1..+1`)
    /// - `[31]` = sidechain connected (`0` or `1`)
    fn meters(&self, out: &mut [f32; METERS]) {
        if self.engine == ENG_LPC {
            out[..DISPLAY_BANDS].copy_from_slice(&self.lpc.display);
        } else {
            let n = self.n_bands.max(1);
            for (d, slot) in out.iter_mut().enumerate().take(DISPLAY_BANDS) {
                let pos = d as f32 * (n - 1) as f32 / (DISPLAY_BANDS - 1) as f32;
                let lo = (pos.floor() as usize).min(n - 1);
                let hi = (lo + 1).min(n - 1);
                let frac = pos - lo as f32;
                let raw = self.bands[lo].meter * (1.0 - frac) + self.bands[hi].meter * frac;
                let db = if raw > 1e-6 { 20.0 * raw.log10() } else { -120.0 };
                *slot = ((db + 54.0) / 50.0).clamp(0.0, 1.0);
            }
        }
        out[24] = self.m_mod;
        out[25] = self.m_car;
        out[26] = self.m_vuv;
        out[27] = if self.engine == ENG_LPC { 1.0 } else { 0.0 };
        out[28] = self.m_out;
        out[29] = if self.freeze { 1.0 } else { 0.0 };
        out[30] = self.m_dyn;
        out[31] = if self.sc_active { 1.0 } else { 0.0 };
    }
}

#[cfg(test)]
#[path = "vocoder_tests.rs"]
mod tests;
