//! Resonator: the physical-modeling instrument behind Channel Rack channels of kind `resonator`.
//!
//! Signal flow:
//!
//! ```text
//! per voice:  exciter (Strike / Pluck / Bow / Dust + 2x-oversampled Grit)
//!               ├──► 24-mode impulse-invariant modal bank (+ 3 beating modes for Life)
//!               └──► Karplus-Strong waveguide (String end of Material, exact allpass tuning)
//!               └──► DC blocker
//!   + Contact (the knock of the hit itself) + Rattle (snare wires / sizzle, fed by the body)
//!               └──► per-note stereo pan → voice sum
//! per channel: stereo voice sum ──► Ensemble (3-voice 120° BBD chorus) ──► Space (ReverbV2)
//! ```
//!
//! Real-time rules: all delay lines and scratch buffers are allocated off the audio thread
//! (`ResVoice::new`, `ChannelFx::new`). `ResVoice::sample`, `ResVoice::note_on`, and
//! `ChannelFx::process` perform zero allocations, locks, I/O, or panics.

use std::f32::consts::{PI, TAU};

use crate::dsp::flush;
use crate::dsp::reverb_v2::{idx as rv_idx, ReverbV2};
use crate::model::Id;
use crate::processor::{ParamBlock, ProcessCtx, Processor};

/// Number of modal resonators per voice (constant CPU across the keyboard).
pub const MODES: usize = 24;
/// Extra detuned beating modes for the Life control (doubles the 3 lowest/loudest modes).
const BEAT_MODES: usize = 3;
/// Lowest pitch the Karplus-Strong waveguide's preallocated delay line can hold. The modal bank
/// has no such floor.
const WG_MIN_HZ: f32 = 18.0;

/// Number of distinct material anchor tables interpolated by the Material knob.
pub const MATERIALS: usize = 5;
/// Material anchor names at 0 %, 25 %, 50 %, 75 %, 100 %.
pub const MATERIAL_NAMES: [&str; MATERIALS] = ["String", "Wood", "Glass", "Metal", "Membrane"];

/// Exciter mode names (`0..=3`).
pub const EXCITER_NAMES: [&str; 4] = ["Strike", "Pluck", "Bow", "Dust"];
/// Motion target names (`0..=2`).
pub const MOTION_TARGET_NAMES: [&str; 3] = ["Position", "Brightness", "Shimmer"];

// ---- Parameter ranges: (min, max, default). Mirrored in `ui/src/api/types.ts` and verified by
// `ui/src/lib/resonatorParity.test.ts`.

/// Exciter type: 0 = Strike, 1 = Pluck, 2 = Bow, 3 = Dust.
pub const EXCITER: (f32, f32, f32) = (0.0, 3.0, 0.0);
/// Mallet/plectrum hardness: 0 % (soft felt/thumb) .. 100 % (hard metal/sharp pick).
pub const HARDNESS: (f32, f32, f32) = (0.0, 100.0, 45.0);
/// Exciter noise & soft saturation grit: breath, rosin, nail noise (0..100 %).
pub const GRIT: (f32, f32, f32) = (0.0, 100.0, 15.0);
/// Exciter duration / bow swell time / dust density (0..100 %).
pub const SUSTAIN: (f32, f32, f32) = (0.0, 100.0, 20.0);
/// Resonator material morph: 0 = String, 25 = Wood, 50 = Glass, 75 = Metal, 100 = Membrane.
pub const MATERIAL: (f32, f32, f32) = (0.0, 100.0, 25.0);
/// Mode ratio stretching / inharmonicity: 0 % (pure/in-tune) .. 100 % (stretched/clangorous).
pub const STRUCTURE: (f32, f32, f32) = (0.0, 100.0, 18.0);
/// Excitation position: 0 % (center, hollow/dark) .. 100 % (edge/bridge, bright).
pub const POSITION: (f32, f32, f32) = (0.0, 100.0, 30.0);
/// High-frequency brilliance & damping balance (0..100 %).
pub const BRIGHTNESS: (f32, f32, f32) = (0.0, 100.0, 55.0);
/// Global fundamental decay time T60 in seconds: 0.08 s (short tock) .. 10.0 s (long gong).
pub const DECAY_S: (f32, f32, f32) = (0.08, 10.0, 1.6);
/// Velocity sensitivity driving level, Hardness and Brightness simultaneously (0..100 %).
pub const DYNAMICS: (f32, f32, f32) = (0.0, 100.0, 65.0);
/// Slow internal modulator depth (sine + gentle random drift, 0..100 %).
pub const MOTION: (f32, f32, f32) = (0.0, 100.0, 12.0);
/// Slow modulator destination: 0 = Position, 1 = Brightness, 2 = Shimmer.
pub const MOTION_TARGET: (f32, f32, f32) = (0.0, 2.0, 0.0);
/// Organic acoustic imperfections: per-note micro-detune, position jitter, beating mode doubles (0..100 %).
pub const LIFE: (f32, f32, f32) = (0.0, 100.0, 25.0);
/// Stereo BBD-style 3-voice ensemble chorus (0..100 %).
pub const ENSEMBLE: (f32, f32, f32) = (0.0, 100.0, 0.0);
/// Acoustic space: early body reflections → diffuse room → lush ambient tail (0..100 %).
pub const SPACE: (f32, f32, f32) = (0.0, 100.0, 22.0);

/// Output headroom so a single full-velocity note sits near -12 dBFS and a 6-note chord stays
/// comfortably below 0 dBFS without clipping across all presets.
pub const HEADROOM: f32 = 0.067;

/// Mode frequency ratios for the 5 physical materials (all sorted ascending and anchored at
/// mode 0 = `1.000` so sweeping `Material` never jumps pitch by an octave):
///
/// 0. **String**: ideal harmonic integer series `1, 2, 3, ..., 24`. Stiffness dispersion
///    `f_k = k * sqrt(1 + B * (k-1)^2)` is applied dynamically via `Structure`.
/// 1. **Wood (Tuned Bar / Marimba)**: arch-undercut concert marimba bar whose 2nd flexural mode
///    is tuned near `3.93` (~2 octaves) and 3rd near `9.20`, interspersed with lower-weight
///    lateral/torsional bar modes so the transient knock sounds authentically woody while the
///    ringing tone stays pitched and clean.
/// 2. **Glass / Bell**: classic Fletcher & Rossing / Risset prime-anchored bell partial series
///    (`1.000` prime, `1.183` minor-third tierce, `1.506` quint, `2.000` nominal octave, `2.514`
///    decime, `2.662`, `3.011`, `3.550`, `4.070`, ...).
/// 3. **Metal Plate / Gong**: dense inharmonic Kirchhoff plate eigenvalues (`m^2 + alpha * n^2`
///    spread), rich metallic shimmer and gong clangor while keeping mode 0 pitched.
/// 4. **Membrane (Circular Drumhead)**: exact Bessel function zero ratios `z_{m,n} / z_{0,1}`
///    (`z_{0,1} = 2.404826`, Fletcher & Rossing, *Physics of Musical Instruments*).
pub const MATERIAL_RATIOS: [[f32; MODES]; MATERIALS] = [
    // 0: String (harmonic series)
    [
        1.000, 2.000, 3.000, 4.000, 5.000, 6.000, 7.000, 8.000, 9.000, 10.000, 11.000, 12.000, 13.000, 14.000, 15.000, 16.000, 17.000,
        18.000, 19.000, 20.000, 21.000, 22.000, 23.000, 24.000,
    ],
    // 1: Wood bar / marimba (1.00, 3.93 tuned 2nd flexural, 9.20 3rd flexural + bar/edge modes)
    [
        1.000, 2.756, 3.930, 5.404, 6.820, 8.120, 9.200, 10.850, 12.400, 13.950, 15.600, 17.300, 19.100, 20.950, 22.850, 24.800, 26.850,
        28.950, 31.100, 33.350, 35.650, 38.000, 40.450, 42.950,
    ],
    // 2: Glass / Bell (prime-anchored carillon / crystal bell partials)
    [
        1.000, 1.183, 1.506, 2.000, 2.514, 2.662, 3.011, 3.550, 4.070, 4.540, 5.180, 5.830, 6.460, 7.120, 7.890, 8.640, 9.480, 10.350,
        11.240, 12.180, 13.160, 14.200, 15.300, 16.450,
    ],
    // 3: Metal plate / gong (dense inharmonic Kirchhoff plate modes)
    [
        1.000, 1.414, 1.732, 2.118, 2.449, 2.828, 3.162, 3.464, 3.873, 4.243, 4.690, 5.099, 5.568, 6.000, 6.481, 7.000, 7.550, 8.124,
        8.718, 9.327, 10.000, 10.720, 11.490, 12.290,
    ],
    // 4: Membrane (exact Bessel function roots z_{m,n} / z_{0,1})
    [
        1.000, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.500, 3.598, 3.647, 4.059, 4.132, 4.230, 4.601, 4.611, 4.832, 4.903, 5.085,
        5.131, 5.412, 5.540, 5.556, 5.651, 5.975,
    ],
];

/// Relative excitation coupling weights for each material's 24 modes (before Position & Brightness).
pub const MATERIAL_WEIGHTS: [[f32; MODES]; MATERIALS] = [
    // 0: String — smooth natural harmonic roll-off
    [
        1.00, 0.78, 0.62, 0.50, 0.42, 0.36, 0.31, 0.27, 0.24, 0.21, 0.19, 0.17, 0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.095, 0.09, 0.085,
        0.08, 0.075, 0.07,
    ],
    // 1: Wood — dominant fundamental (1.0) and tuned 2nd flexural (3.93) + woody 3rd (9.20)
    [
        1.00, 0.26, 0.72, 0.22, 0.18, 0.16, 0.38, 0.15, 0.13, 0.12, 0.11, 0.10, 0.09, 0.085, 0.08, 0.075, 0.07, 0.065, 0.06, 0.055, 0.05,
        0.048, 0.045, 0.042,
    ],
    // 2: Glass / Bell — prime, tierce (1.183), quint (1.506), nominal octave (2.0), decime (2.514)
    [
        1.00, 0.56, 0.42, 0.78, 0.52, 0.36, 0.44, 0.30, 0.34, 0.24, 0.22, 0.19, 0.17, 0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.09, 0.085,
        0.08, 0.075, 0.07,
    ],
    // 3: Metal plate — dense broadband shimmer across modes
    [
        0.92, 0.68, 0.60, 0.54, 0.50, 0.46, 0.44, 0.40, 0.38, 0.35, 0.33, 0.30, 0.28, 0.26, 0.24, 0.22, 0.20, 0.19, 0.18, 0.17, 0.16, 0.15,
        0.14, 0.13,
    ],
    // 4: Membrane — strong fundamental punch + clear 1.593 / 2.136 / 2.295 drumhead overtones
    [
        1.00, 0.62, 0.45, 0.48, 0.34, 0.32, 0.26, 0.24, 0.22, 0.20, 0.18, 0.17, 0.16, 0.15, 0.14, 0.13, 0.12, 0.11, 0.10, 0.095, 0.09,
        0.085, 0.08, 0.075,
    ],
];

/// How fast each material loses its highs relative to its fundamental, as a multiplier on the
/// `(f_k / f0)^2` damping term of [`mode_t60`]. Internal friction is what the ear reads as the
/// material: wood swallows its overtones within a few cycles, glass and metal keep them ringing.
/// The fundamental's own T60 is untouched, so Decay means the same on every material.
pub const MATERIAL_HF_LOSS: [f32; MATERIALS] = [1.0, 1.8, 0.35, 0.16, 1.3];

/// Contact noise of a hit, per material: `(level, centre Hz)` at full Hardness.
const CONTACT: [(f32, f32); MATERIALS] = [(0.30, 3200.0), (0.75, 1700.0), (0.40, 6000.0), (0.50, 5200.0), (0.85, 2300.0)];

/// Contact time of a mallet relative to a soft body: stiff glass and metal throw it back sooner.
const CONTACT_TIME: [f32; MATERIALS] = [0.9, 1.0, 0.65, 0.55, 1.0];

/// Peak upward pitch of a hard hit on Membrane (a struck skin is briefly tighter), and how fast it
/// settles back.
const TENSION_DEPTH: f32 = 0.09;
const TENSION_TAU_S: f32 = 0.022;

/// Detuning offsets in cents for the 3 doubled beating modes when Life > 0.
const BEAT_CENTS: [f32; BEAT_MODES] = [4.5, -6.2, 8.1];

/// Resolved real-time parameters for a Resonator channel (continuous knobs normalized to `0..1`,
/// `decay` in seconds, `exciter` in `0..=3`, `motion_target` in `0..=2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub exciter: u8,
    pub hardness: f32,
    pub grit: f32,
    pub sustain: f32,
    pub material: f32,
    pub structure: f32,
    pub position: f32,
    pub brightness: f32,
    pub decay: f32,
    pub dynamics: f32,
    pub motion: f32,
    pub motion_target: u8,
    pub life: f32,
    pub ensemble: f32,
    pub space: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            exciter: EXCITER.2 as u8,
            hardness: HARDNESS.2 / 100.0,
            grit: GRIT.2 / 100.0,
            sustain: SUSTAIN.2 / 100.0,
            material: MATERIAL.2 / 100.0,
            structure: STRUCTURE.2 / 100.0,
            position: POSITION.2 / 100.0,
            brightness: BRIGHTNESS.2 / 100.0,
            decay: DECAY_S.2,
            dynamics: DYNAMICS.2 / 100.0,
            motion: MOTION.2 / 100.0,
            motion_target: MOTION_TARGET.2 as u8,
            life: LIFE.2 / 100.0,
            ensemble: ENSEMBLE.2 / 100.0,
            space: SPACE.2 / 100.0,
        }
    }
}

/// Validates a Resonator channel's settings (`Op::PutChannel`, CLI `--ch --param`).
#[allow(clippy::too_many_arguments)]
pub fn check(
    exciter: u8,
    hardness: f32,
    grit: f32,
    sustain: f32,
    material: f32,
    structure: f32,
    position: f32,
    brightness: f32,
    decay: f32,
    dynamics: f32,
    motion: f32,
    motion_target: u8,
    life: f32,
    ensemble: f32,
    space: f32,
) -> Result<(), String> {
    if exciter > 3 {
        return Err("resonator exciter must be 0..3 (Strike, Pluck, Bow, Dust)".into());
    }
    if motion_target > 2 {
        return Err("resonator motionTarget must be 0..2 (Position, Brightness, Shimmer)".into());
    }
    for (v, (lo, hi, _), name) in [
        (hardness, HARDNESS, "hardness"),
        (grit, GRIT, "grit"),
        (sustain, SUSTAIN, "sustain"),
        (material, MATERIAL, "material"),
        (structure, STRUCTURE, "structure"),
        (position, POSITION, "position"),
        (brightness, BRIGHTNESS, "brightness"),
        (dynamics, DYNAMICS, "dynamics"),
        (motion, MOTION, "motion"),
        (life, LIFE, "life"),
        (ensemble, ENSEMBLE, "ensemble"),
        (space, SPACE, "space"),
    ] {
        if !(v.is_finite() && (lo..=hi).contains(&v)) {
            return Err(format!("resonator {name} must be {lo}..{hi} %"));
        }
    }
    if !(decay.is_finite() && (DECAY_S.0..=DECAY_S.1).contains(&decay)) {
        return Err(format!("resonator decay must be {}..{} s", DECAY_S.0, DECAY_S.1));
    }
    Ok(())
}

/// Maps normalized `0..1` decay travel logarithmically to seconds (`DECAY_S.0..=DECAY_S.1`).
#[inline]
pub fn decay_from_norm(t: f32) -> f32 {
    DECAY_S.0 * (DECAY_S.1 / DECAY_S.0).powf(t.clamp(0.0, 1.0))
}

/// Maps seconds (`DECAY_S.0..=DECAY_S.1`) logarithmically to normalized `0..1` travel.
#[inline]
pub fn decay_to_norm(sec: f32) -> f32 {
    ((sec.clamp(DECAY_S.0, DECAY_S.1) / DECAY_S.0).ln() / (DECAY_S.1 / DECAY_S.0).ln()).clamp(0.0, 1.0)
}

/// Computes the `(ratio, weight)` for mode `k` given normalized `material` (0..1) and `structure` (0..1).
/// Mode 0 is always anchored at ratio `1.0` so pitch accuracy holds across all settings.
#[inline]
pub fn mode_ratio_weight(k: usize, material: f32, structure: f32) -> (f32, f32) {
    let m = material.clamp(0.0, 1.0) * (MATERIALS - 1) as f32;
    let i0 = (m.floor() as usize).min(MATERIALS - 2);
    let i1 = i0 + 1;
    let frac = m - i0 as f32;
    let base_r = MATERIAL_RATIOS[i0][k] + (MATERIAL_RATIOS[i1][k] - MATERIAL_RATIOS[i0][k]) * frac;
    let weight = MATERIAL_WEIGHTS[i0][k] + (MATERIAL_WEIGHTS[i1][k] - MATERIAL_WEIGHTS[i0][k]) * frac;
    if k == 0 {
        return (1.0, weight);
    }
    let s = structure.clamp(0.0, 1.0);
    let r = if s < 0.2 {
        // Below 20 %: pull gently toward nearest harmonic integer for extra consonance.
        let pull = (0.2 - s) / 0.2 * 0.45;
        let harm = soft_round(base_r).max(1.0);
        base_r + (harm - base_r) * pull
    } else {
        // Above 20 %: stiff-string / thick-bar dispersion plus progressive inharmonic stretch.
        let u = (s - 0.2) / 0.8;
        let b = 0.0045 * u * u;
        let kf = k as f32;
        base_r.powf(1.0 + 0.14 * u) * (1.0 + b * kf * kf).sqrt()
    };
    (r, weight)
}

/// A continuous stand-in for `round`: flat at every integer, with no jump at the half-integers,
/// so a Material sweep moves each partial smoothly toward its nearest harmonic. Mirrored in
/// `ui/src/lib/resonator.ts`.
#[inline]
pub fn soft_round(x: f32) -> f32 {
    let once = x - (TAU * x).sin() / TAU;
    once - (TAU * once).sin() / TAU
}

/// Strike position coordinate `x` in `[0.06, 0.50]` from normalized `position` (`0` = center/hollow, `1` = edge/bright).
#[inline]
pub fn strike_x(position: f32) -> f32 {
    (0.50 - 0.44 * position.clamp(0.0, 1.0)).clamp(0.04, 0.50)
}

/// Position coupling gain for mode `k` at strike coordinate `x`.
/// Mode 0 keeps a gentle floor so striking near the edge stays full-bodied while upper modes surge.
#[inline]
pub fn position_gain(k: usize, x: f32) -> f32 {
    let s = (PI * (k + 1) as f32 * x).sin();
    if k == 0 {
        0.55 + 0.45 * s.abs()
    } else {
        s
    }
}

/// Spectral excitation tilt for mode `k` given its ratio `r >= 1` and effective brightness `0..1`.
#[inline]
pub fn spectral_tilt(ratio: f32, brightness: f32) -> f32 {
    let exp = -(1.35 - 1.15 * brightness.clamp(0.0, 1.0));
    ratio.max(1.0).powf(exp)
}

/// Fundamental decay time `T60_0` normalized softly to `f0` so bass notes do not ring endlessly
/// relative to treble notes.
#[inline]
pub fn fundamental_t60(f0: f32, decay_s: f32) -> f32 {
    let pitch_scale = (261.6256 / f0.max(20.0)).powf(0.08);
    (decay_s.clamp(DECAY_S.0, DECAY_S.1) * pitch_scale).clamp(0.04, 14.0)
}

/// Linear interpolation of a per-material table at normalized `material`.
#[inline]
fn material_lerp(material: f32, table: impl Fn(usize) -> f32) -> f32 {
    let m = material.clamp(0.0, 1.0) * (MATERIALS - 1) as f32;
    let i = (m as usize).min(MATERIALS - 2);
    let t = m - i as f32;
    table(i) + (table(i + 1) - table(i)) * t
}

/// [`MATERIAL_HF_LOSS`] at normalized `material`.
#[inline]
pub fn hf_loss(material: f32) -> f32 {
    material_lerp(material, |i| MATERIAL_HF_LOSS[i])
}

/// How much of the body's motion shakes something loose, `0..=1`: nothing up to Glass, a sizzle on
/// Metal, full snare wires on Membrane. Squared in Grit, so the low settings most sounds use stay clean.
#[inline]
pub fn rattle_amount(material: f32, grit: f32) -> f32 {
    let m = material.clamp(0.0, 1.0);
    let metal = ((m - 0.55) / 0.20).clamp(0.0, 1.0) * 0.45;
    let skin = ((m - 0.75) / 0.25).clamp(0.0, 1.0) * 0.55;
    let g = grit.clamp(0.0, 1.0);
    (metal + skin) * g * g
}

/// How much of a drum skin the material is, `0..=1` (starts past Metal).
#[inline]
fn skin_amount(material: f32) -> f32 {
    ((material - 0.75) / 0.25).clamp(0.0, 1.0)
}

/// Per-mode decay time `T60_k` in seconds: normalized to `f0` via `R_k = b1 * (1 + c_hf * (r^2 - 1))`
/// plus gentle absolute-Hz air absorption so high partials die naturally before the fundamental.
/// `material` scales the frequency-dependent part ([`MATERIAL_HF_LOSS`]).
#[inline]
pub fn mode_t60(f0: f32, ratio: f32, decay_s: f32, brightness: f32, material: f32) -> f32 {
    let t60_0 = fundamental_t60(f0, decay_s);
    let b1 = 1.0 / t60_0;
    let inv_b = 1.0 - brightness.clamp(0.0, 1.0);
    let c_hf = (0.025 + 0.85 * inv_b * inv_b) * hf_loss(material);
    let r = ratio.max(1.0);
    let fk = f0 * r;
    let air = 0.00022 * (fk * 0.001) * (fk * 0.001);
    let rate = b1 * (1.0 + c_hf * (r * r - 1.0)) + air;
    (1.0 / rate).clamp(0.006, 14.0)
}

/// Smooth cosine fade-out as mode frequency approaches `0.45 * fs` (zero hard switching / clicks).
#[inline]
fn nyquist_fade(freq: f32, sr: f32) -> f32 {
    let nu = freq / sr;
    if nu <= 0.36 {
        1.0
    } else if nu >= 0.45 {
        0.0
    } else {
        let t = (nu - 0.36) / (0.45 - 0.36);
        0.5 * (1.0 + (PI * t).cos())
    }
}

/// Computes `(ratio, relative_level, relative_decay)` for each of the 24 modes for UI mode-spectrum
/// visualization. Mirrored in `ui/src/lib/resonator.ts` and pinned by `resonatorParity.test.ts`.
pub fn mode_profile(material: f32, structure: f32, position: f32, brightness: f32, decay_s: f32) -> [(f32, f32, f32); MODES] {
    let x = strike_x(position);
    let f0 = 261.6256;
    let t0 = fundamental_t60(f0, decay_s);
    let mut out = [(1.0, 0.0, 0.0); MODES];
    for (k, slot) in out.iter_mut().enumerate() {
        let (r, w) = mode_ratio_weight(k, material, structure);
        let lvl = (position_gain(k, x).abs() * w * spectral_tilt(r, brightness)).min(1.0);
        let rel_t = (mode_t60(f0, r, decay_s, brightness, material) / t0).clamp(0.0, 1.0);
        *slot = (r, lvl, rel_t);
    }
    out
}

/// Waveguide crossfade weight on the String end of Material (`0..0.30`).
#[inline]
fn string_wg_mix(material: f32) -> f32 {
    let t = ((0.30 - material.clamp(0.0, 1.0)) / 0.30).clamp(0.0, 1.0);
    // smoothstep * 0.72 so even at Material = 0 the modal bank contributes ~38% body/structure
    (t * t * (3.0 - 2.0 * t)) * 0.72
}

/// Deterministic xorshift32 PRNG returning `(-1.0..=1.0)`.
#[inline]
fn next_noise(rng: &mut u32) -> f32 {
    let mut x = *rng;
    if x == 0 {
        x = 0x9E37_79B9;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    ((x >> 8) as f32 / 8_388_608.0) - 1.0
}

/// Deterministic uniform `[0, 1)` from xorshift32.
#[inline]
fn next_u01(rng: &mut u32) -> f32 {
    (next_noise(rng) + 1.0) * 0.5
}

/// Loudest level gain Grit may add. The knob is for texture: it used to reach +15 dB.
const GRIT_MAX_GAIN: f32 = 1.6;

/// `tanh` to within 3 %, reaching exactly 1 at 3 with a flat slope. Grit runs it twice per voice
/// and sample, where the library `tanh` alone cost a fifth of the whole instrument.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// 2x oversampled soft saturation for exciter Grit. `peak` is the exciter's running peak: the curve
/// is driven relative to it, because exciter samples are a few hundredths at most and an absolute
/// curve would stay in its linear part and only make them louder. `norm` is `1 / soft_clip(drive)`,
/// worked out at the control rate.
#[inline]
fn grit_saturate_2x(x: f32, prev_x: &mut f32, drive: f32, norm: f32, peak: f32) -> f32 {
    if drive <= 1.001 || peak < 1e-9 {
        *prev_x = x;
        return x;
    }
    let mid = 0.5 * (*prev_x + x);
    *prev_x = x;
    let k = drive / peak;
    let y0 = soft_clip(k * mid) * norm;
    let y1 = soft_clip(k * x) * norm;
    0.5 * (y0 + y1) * peak * (drive * norm).min(GRIT_MAX_GAIN)
}

/// One impulse-invariant two-pole modal resonator (`y = a1*s1 + a2*s2 + b0*x`).
#[derive(Clone, Copy, Default)]
struct Mode {
    a1: f32,
    a2: f32,
    b0: f32,
    s1: f32,
    s2: f32,
}

impl Mode {
    #[inline(always)]
    fn process(&mut self, x: f32) -> f32 {
        let y = flush(self.a1 * self.s1 + self.a2 * self.s2 + self.b0 * x);
        self.s2 = self.s1;
        self.s1 = y;
        y
    }

    fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

/// Per-voice Resonator DSP state, preallocated in `VoicePool` (zero allocations in `process`).
pub struct ResVoice {
    sr: f32,
    key: u8,
    f0: f32,
    vel: f32,
    /// Per-note deterministic PRNG state.
    rng: u32,
    /// Per-note Life offsets (fixed at note-on from deterministic RNG).
    detune_note: f32,
    pos_offset: f32,
    /// Per-note stereo spread (-1..1).
    pub pan: f32,
    /// Smoothly updated continuous parameters (no zipper noise).
    s_hard: f32,
    s_grit: f32,
    s_sus: f32,
    s_mat: f32,
    s_struct: f32,
    s_pos: f32,
    s_bright: f32,
    s_decay: f32,
    s_dyn: f32,
    s_motion: f32,
    s_life: f32,
    /// Control-rate coefficient update counter (recalculates mode coefficients smoothly every 32 samples).
    ctrl_cnt: u8,
    /// Fixed 24 impulse-invariant modal resonators.
    modes: [Mode; MODES],
    /// 3 detuned beating doubles of the loudest modes for Life.
    beat: [Mode; BEAT_MODES],
    /// Karplus-Strong waveguide ring buffer (preallocated for `sr / 20 Hz`).
    wg_buf: Vec<f32>,
    wg_mask: usize,
    wg_w: usize,
    wg_lp_prev: f32,
    wg_ap_x1: f32,
    wg_ap_y1: f32,
    wg_ap_c: f32,
    wg_d_int: usize,
    wg_lp_g: f32,
    wg_rho: f32,
    /// The waveguide sat out (Material away from String) since it last ran: its delay line holds
    /// an old strike that must not replay when Material returns to String.
    wg_stale: bool,
    /// Pick-position comb buffer for waveguide excitation (preallocated, small).
    comb_buf: Vec<f32>,
    comb_mask: usize,
    comb_w: usize,
    /// Exciter state.
    exciter: u8,
    exc_t: u32,
    exc_dur: u32,
    exc_lp: f32,
    exc_hp: f32,
    exc_grit_prev: f32,
    /// Running peak of the exciter, the reference Grit's saturation is driven against.
    exc_peak: f32,
    grit_drive: f32,
    grit_norm: f32,
    k_peak: f32,
    /// Contact noise: PRNG of its own (the exciter's sequence is unchanged), envelope and band.
    air_rng: u32,
    hit_env: f32,
    hit_k: f32,
    hit_lp: f32,
    hit_hp: f32,
    hit_lp_a: f32,
    hit_hp_a: f32,
    hit_gain: f32,
    /// Rattle: follower of the body's motion that opens the wires, and their band.
    rat_env: f32,
    rat_atk: f32,
    rat_rel: f32,
    rat_lp: f32,
    rat_hp: f32,
    rat_lp_a: f32,
    rat_hp_a: f32,
    rat_gain: f32,
    /// Extra pitch of a freshly struck skin (0 once it has settled).
    tension: f32,
    tension_k: f32,
    /// Bow continuous friction phase & ASR envelope.
    bow_phase: f32,
    bow_env: f32,
    /// Dust stochastic grain countdown & grain decay.
    dust_wait: u32,
    dust_amp: f32,
    /// Internal Motion modulator (sine phase + smooth random drift).
    lfo_phase: f32,
    lfo_rate: f32,
    drift: f32,
    drift_target: f32,
    drift_cnt: u32,
    /// Output DC blocker & energy follower for `spent()`.
    dc_x1: f32,
    dc_y1: f32,
    energy: f32,
    /// Smooth release damping ramp (1.0 while active, falls gently after note-off or voice steal).
    released: bool,
    rel_gain: f32,
    steal_fading: bool,
    /// Last output sample for gentle bow feedback coupling.
    last_y: f32,
    /// Cached sample-rate & per-note constants (zero per-sample exp/powf in `sample`).
    k_sm: f32,
    k_drift: f32,
    k_hp_grit: f32,
    k_env: f32,
    dc_r: f32,
    steal_fade_k: f32,
    vel_pow: f32,
    exc_lp_a: f32,
    bow_t60_cached: f32,
    /// Cached previous bend so pitch slides / bends refresh mode frequencies immediately.
    last_bend: f32,
}

impl ResVoice {
    /// Preallocates all buffers for `sr` (called off the audio thread).
    pub fn new(sr: f32) -> Self {
        let max_period = ((sr / WG_MIN_HZ).ceil() as usize + 16).next_power_of_two().max(512);
        let comb_len = max_period;
        Self {
            sr,
            key: 60,
            f0: 261.6256,
            vel: 0.8,
            rng: 0x2545_F491,
            detune_note: 1.0,
            pos_offset: 0.0,
            pan: 0.0,
            s_hard: 0.45,
            s_grit: 0.15,
            s_sus: 0.2,
            s_mat: 0.25,
            s_struct: 0.18,
            s_pos: 0.3,
            s_bright: 0.55,
            s_decay: 1.6,
            s_dyn: 0.65,
            s_motion: 0.12,
            s_life: 0.25,
            ctrl_cnt: 0,
            modes: [Mode::default(); MODES],
            beat: [Mode::default(); BEAT_MODES],
            wg_buf: vec![0.0; max_period],
            wg_mask: max_period - 1,
            wg_w: 0,
            wg_lp_prev: 0.0,
            wg_ap_x1: 0.0,
            wg_ap_y1: 0.0,
            wg_ap_c: 0.0,
            wg_d_int: 100,
            wg_lp_g: 0.25,
            wg_rho: 0.99,
            wg_stale: false,
            comb_buf: vec![0.0; comb_len],
            comb_mask: comb_len - 1,
            comb_w: 0,
            exciter: 0,
            exc_t: 0,
            exc_dur: 128,
            exc_lp: 0.0,
            exc_hp: 0.0,
            exc_grit_prev: 0.0,
            exc_peak: 0.0,
            grit_drive: 1.0,
            grit_norm: 1.0,
            k_peak: (-1.0 / (0.010 * sr)).exp(),
            air_rng: 0x1F12_3BB5,
            hit_env: 0.0,
            hit_k: 0.0,
            hit_lp: 0.0,
            hit_hp: 0.0,
            hit_lp_a: 0.3,
            hit_hp_a: 0.1,
            hit_gain: 0.0,
            rat_env: 0.0,
            rat_atk: 1.0 - (-1.0 / (0.0008 * sr)).exp(),
            rat_rel: 0.0,
            rat_lp: 0.0,
            rat_hp: 0.0,
            rat_lp_a: 0.5,
            rat_hp_a: 0.2,
            rat_gain: 0.0,
            tension: 0.0,
            tension_k: (-1.0 / (TENSION_TAU_S * sr)).exp(),
            bow_phase: 0.0,
            bow_env: 0.0,
            dust_wait: 0,
            dust_amp: 0.0,
            lfo_phase: 0.0,
            lfo_rate: 0.55,
            drift: 0.0,
            drift_target: 0.0,
            drift_cnt: 0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            energy: 0.0,
            released: false,
            rel_gain: 1.0,
            steal_fading: false,
            last_y: 0.0,
            k_sm: 1.0 - (-1.0 / (0.015 * sr)).exp(),
            k_drift: 1.0 - (-1.0 / (0.45 * sr)).exp(),
            k_hp_grit: 1.0 - (-TAU * 1200.0 / sr).exp(),
            k_env: 1.0 - (-1.0 / (0.05 * sr)).exp(),
            dc_r: 1.0 - (TAU * 12.0 / sr).min(0.05),
            steal_fade_k: (-6.907_755_3 / (0.006 * sr)).exp(),
            vel_pow: 0.8_f32.powf(1.45),
            exc_lp_a: 0.3,
            bow_t60_cached: 1.6,
            last_bend: 1.0,
        }
    }

    /// Initializes the voice in-place for a new note (zero allocations).
    pub fn note_on(&mut self, key: u8, vel: f32, p: &Params, seed: u32) {
        self.key = key;
        self.f0 = crate::synth::mtof(key as f32);
        self.vel = vel.clamp(0.0, 1.0);
        self.vel_pow = self.vel.powf(1.45);
        // Deterministic per-note seed
        self.rng = seed ^ 0x2545_F491 ^ (u32::from(key).wrapping_mul(0x9E37_79B9));
        if self.rng == 0 {
            self.rng = 0xA5A5_5A5A;
        }
        let life = p.life.clamp(0.0, 1.0);
        // Per-note random micro-detune (±6 cents scaled by Life)
        let detune_cents = next_noise(&mut self.rng) * 6.0 * life;
        self.detune_note = 2.0_f32.powf(detune_cents / 1200.0);
        // Per-note random Position offset (±3 % scaled by Life)
        self.pos_offset = next_noise(&mut self.rng) * 0.03 * life;
        // Subtle organic stereo placement scaled by Life
        let key_spread = (((key as i32) - 60) as f32 / 36.0).clamp(-1.0, 1.0);
        self.pan = (key_spread * 0.25 + next_noise(&mut self.rng) * 0.12) * life;

        // Snap smoothers to starting parameters so note-on starts immediately on target
        self.s_hard = p.hardness.clamp(0.0, 1.0);
        self.s_grit = p.grit.clamp(0.0, 1.0);
        self.s_sus = p.sustain.clamp(0.0, 1.0);
        self.s_mat = p.material.clamp(0.0, 1.0);
        self.s_struct = p.structure.clamp(0.0, 1.0);
        self.s_pos = p.position.clamp(0.0, 1.0);
        self.s_bright = p.brightness.clamp(0.0, 1.0);
        self.s_decay = p.decay.clamp(DECAY_S.0, DECAY_S.1);
        self.s_dyn = p.dynamics.clamp(0.0, 1.0);
        self.s_motion = p.motion.clamp(0.0, 1.0);
        self.s_life = life;

        for m in &mut self.modes {
            m.reset();
        }
        for b in &mut self.beat {
            b.reset();
        }
        // cleared lazily by the first sample that uses the waveguide: a Material far from
        // String never pays the delay lines' memset (128 KB per note at 192 kHz)
        self.wg_stale = true;

        self.exciter = p.exciter.min(3);
        self.exc_t = 0;
        self.exc_lp = 0.0;
        self.exc_hp = 0.0;
        self.exc_grit_prev = 0.0;
        self.exc_peak = 0.0;
        self.air_rng = self.rng.rotate_left(11) ^ 0x1F12_3BB5;
        (self.hit_lp, self.hit_hp) = (0.0, 0.0);
        (self.rat_env, self.rat_lp, self.rat_hp) = (0.0, 0.0, 0.0);
        self.bow_phase = next_u01(&mut self.rng);
        self.bow_env = 0.0;
        self.dust_wait = 0;
        self.dust_amp = 0.0;

        let eff_hard = self.eff_hardness();
        let dur_s = match self.exciter {
            0 => {
                // Strike: mallet contact 3.8 ms (soft felt) .. 0.12 ms (hard metal), shorter on
                // stiffer bodies. The pulse is a lowpass near `1.5 / contact`, so its length alone
                // decides whether the material's overtones are heard at all; equal steps of
                // Hardness are equal ratios of contact time. Bounded relative to the fundamental
                // period so high marimba/bell notes stay full.
                let base = 0.0038 * (0.00012 / 0.0038_f32).powf(eff_hard) * material_lerp(self.s_mat, |i| CONTACT_TIME[i]);
                let pitch_cap = (0.75 / self.f0.max(40.0)).max(0.0009);
                base.min(pitch_cap) * (1.0 + 1.8 * self.s_sus * self.s_sus)
            }
            1 => {
                // Pluck: crisp plectrum/finger burst 4.5 ms (warm thumb) .. 0.9 ms (sharp pick)
                let base = 0.0045 + (0.0009 - 0.0045) * eff_hard.powf(0.7);
                base * (1.0 + 2.5 * self.s_sus * self.s_sus)
            }
            _ => 0.0,
        };
        self.exc_dur = (dur_s * self.sr).round().max(4.0) as u32;
        // only a hit has a contact: Bow and Dust keep touching the body and are heard through it
        self.hit_env = if self.exciter < 2 { 1.0 } else { 0.0 };
        self.tension = if self.exciter == 0 { TENSION_DEPTH * skin_amount(self.s_mat) * eff_hard * self.vel } else { 0.0 };

        // Motion LFO: staggered phase and subtle per-voice rate variation
        self.lfo_phase = next_u01(&mut self.rng);
        self.lfo_rate = 0.42 + 0.35 * next_u01(&mut self.rng);
        self.drift = 0.0;
        self.drift_target = next_noise(&mut self.rng) * 0.5;
        self.drift_cnt = 0;

        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.energy = 1.0;
        self.released = false;
        self.rel_gain = 1.0;
        self.steal_fading = false;
        self.last_y = 0.0;
        self.last_bend = 1.0;
        self.ctrl_cnt = 0;

        self.update_coefficients(1.0 + self.tension, p.motion_target);
        self.last_bend = 1.0 + self.tension;
    }

    /// Silences the waveguide's delay line, loop filters and pick comb (bounded, allocation-free).
    fn clear_waveguide(&mut self) {
        self.wg_buf.fill(0.0);
        self.wg_w = 0;
        self.wg_lp_prev = 0.0;
        self.wg_ap_x1 = 0.0;
        self.wg_ap_y1 = 0.0;
        self.comb_buf.fill(0.0);
        self.comb_w = 0;
        self.wg_stale = false;
    }

    /// Marks the note as released (key up / end of MIDI note).
    pub fn release(&mut self) {
        self.released = true;
    }

    /// Starts a fast click-free fade-out when this voice is stolen or retriggered.
    pub fn start_steal_fade(&mut self) {
        self.steal_fading = true;
    }

    #[inline]
    fn eff_hardness(&self) -> f32 {
        (self.s_hard + self.s_dyn * (self.vel - 0.65) * 0.65).clamp(0.0, 1.0)
    }

    #[inline]
    fn eff_brightness(&self, mod_val: f32, motion_target: u8) -> f32 {
        let m = if motion_target == 1 { mod_val * 0.35 * self.s_motion } else { 0.0 };
        (self.s_bright + self.s_dyn * (self.vel - 0.65) * 0.55 + m).clamp(0.0, 1.0)
    }

    /// Updates the 24 modal resonators, 3 beating doubles, and Karplus-Strong waveguide coefficients.
    fn update_coefficients(&mut self, bend: f32, motion_target: u8) {
        let sr = self.sr;
        let mod_val = (TAU * self.lfo_phase).sin() * 0.7 + self.drift * 0.3;
        let shimmer_cents = if motion_target == 2 { mod_val * 10.0 * self.s_motion } else { 0.0 };
        let shimmer_mul = 2.0_f32.powf(shimmer_cents / 1200.0);

        // The modal bank plays the real pitch, even below the waveguide's 18 Hz floor.
        let f0 = (self.f0 * self.detune_note * bend).clamp(1.0, 0.44 * sr);
        let wg_f0 = f0.max(WG_MIN_HZ);
        let eff_bright = self.eff_brightness(mod_val, motion_target);
        let pos_mod = if motion_target == 0 { mod_val * 0.18 * self.s_motion } else { 0.0 };
        let eff_pos = (self.s_pos + pos_mod).clamp(0.0, 1.0);
        let x = (strike_x(eff_pos) + self.pos_offset).clamp(0.04, 0.50);

        // Extra gentle damping for percussive notes after release so held chords ring full Decay
        // while released notes settle naturally without abruptly cutting off.
        let decay_eff = if self.released && self.exciter < 2 { (self.s_decay * 0.65).clamp(DECAY_S.0, 3.8) } else { self.s_decay };

        // Compute spectral energy norm across the 24 modes (independent of Position so moving
        // Position never rescales output) so bright dense materials (Metal/Glass) match warm
        // sparse materials (Wood/String) in loudness and never clip on chords.
        let mut energy_sq = 0.0f32;
        let mut energy_l1 = 0.0f32;
        let mut rw = [(1.0f32, 0.0f32); MODES];
        for (k, slot) in rw.iter_mut().enumerate() {
            let (ratio, weight) = mode_ratio_weight(k, self.s_mat, self.s_struct);
            *slot = (ratio, weight);
            let t = weight * spectral_tilt(ratio, eff_bright);
            energy_sq += t * t;
            energy_l1 += t;
        }
        // Blend L2 (steady RMS) and L1 (in-phase attack spike) so dense bright Metal/Glass
        // presets never spike harder than warm String/Wood presets on chords.
        let spec_norm = 1.0 / (0.55 * energy_sq.sqrt() + 0.45 * energy_l1).max(0.85);

        // 24 impulse-invariant modal resonators
        for k in 0..MODES {
            let (ratio, weight) = rw[k];
            let mode_shimmer = if k == 0 { 1.0 } else { shimmer_mul };
            let fk = f0 * ratio * mode_shimmer;
            let fade = nyquist_fade(fk, sr);
            let fk_clamped = fk.min(0.46 * sr);
            let w = TAU * fk_clamped / sr;
            let t60_k = mode_t60(f0, ratio, decay_eff, eff_bright, self.s_mat);
            let r = (-6.907_755_3 / (t60_k * sr)).exp();

            // Position coupling and spectral tilt are applied strictly to the INPUT gain b0!
            let g_in = position_gain(k, x) * weight * spectral_tilt(ratio, eff_bright) * spec_norm * fade;
            self.modes[k].a1 = 2.0 * r * w.cos();
            self.modes[k].a2 = -(r * r);
            self.modes[k].b0 = g_in * w.sin();
        }

        // 3 detuned beating doubles of modes 0, 1, 2 for Life (and Shimmer motion)
        let beat_amt = (self.s_life * 0.42 + if motion_target == 2 { self.s_motion * 0.25 } else { 0.0 }).min(0.60);
        for b in 0..BEAT_MODES {
            let (ratio, weight) = rw[b];
            let extra_cents =
                BEAT_CENTS[b] * (0.35 + 0.65 * self.s_life) + if motion_target == 2 { mod_val * 7.0 * self.s_motion } else { 0.0 };
            let fk = f0 * ratio * 2.0_f32.powf(extra_cents / 1200.0);
            let fade = nyquist_fade(fk, sr);
            let fk_clamped = fk.min(0.46 * sr);
            let w = TAU * fk_clamped / sr;
            let t60_k = mode_t60(f0, ratio, decay_eff, eff_bright, self.s_mat) * 0.92;
            let r = (-6.907_755_3 / (t60_k * sr)).exp();
            let g_in = position_gain(b, x) * weight * spectral_tilt(ratio, eff_bright) * spec_norm * fade * beat_amt;
            self.beat[b].a1 = 2.0 * r * w.cos();
            self.beat[b].a2 = -(r * r);
            self.beat[b].b0 = g_in * w.sin();
        }

        // Karplus-Strong waveguide tuning (exact phase-compensated 2-point LP + Thiran allpass)
        let period = sr / wg_f0;
        let w0 = TAU * wg_f0 / sr;
        // Loop damping LP weight g in [0.03, 0.46]
        let lp_g = (0.03 + 0.43 * (1.0 - eff_bright).powf(1.3)).clamp(0.02, 0.48);
        self.wg_lp_g = lp_g;
        // Exact phase delay of H_lp(z) = (1 - g) + g*z^-1 at w0
        let d_lp = (lp_g * w0.sin()).atan2((1.0 - lp_g) + lp_g * w0.cos()) / w0.max(1e-6);
        // Target delay L = period - d_lp, split into integer + fractional [0.5, 1.5) for allpass
        let total_d = (period - d_lp).clamp(2.5, (self.wg_buf.len() - 4) as f32);
        let d_int = (total_d - 0.5).floor().max(1.0);
        let delta = (total_d - d_int).clamp(0.45, 1.55);
        self.wg_d_int = d_int as usize;
        // Exact phase-matched 1st-order allpass coefficient at w0
        let num = (0.5 * (1.0 - delta) * w0).sin();
        let den = (0.5 * (1.0 + delta) * w0).sin();
        self.wg_ap_c = if den.abs() > 1e-6 { (num / den).clamp(-0.92, 0.92) } else { (1.0 - delta) / (1.0 + delta) };

        // Exact fundamental T60 loop gain compensated for |H_lp(e^{j w0})|
        let t60_0 = fundamental_t60(wg_f0, decay_eff);
        self.bow_t60_cached = fundamental_t60(self.f0, self.s_decay);
        let eff_hard = self.eff_hardness();
        let exc_cut = match self.exciter {
            1 => 800.0 * (14_000.0 / 800.0_f32).powf(eff_hard),
            2 => 900.0 * (9_000.0 / 900.0_f32).powf(eff_hard),
            _ => 1200.0 * (12_000.0 / 1200.0_f32).powf(eff_hard),
        };
        self.exc_lp_a = 1.0 - (-TAU * exc_cut.min(0.45 * sr) / sr).exp();
        let lp_mag = ((1.0 - lp_g) * (1.0 - lp_g) + lp_g * lp_g + 2.0 * lp_g * (1.0 - lp_g) * w0.cos()).sqrt().max(0.1);
        let rho_total = (-6.907_755_3 * period / (t60_0 * sr)).exp();
        self.wg_rho = (rho_total / lp_mag).clamp(0.0, 0.9997);

        self.grit_drive = 1.0 + self.s_grit * 4.5;
        self.grit_norm = 1.0 / soft_clip(self.grit_drive);

        // White noise has the same power at every rate, so a fixed band needs `sqrt(sr)` to stay
        // equally loud. Most notes have neither contact left nor anything to rattle: skip both.
        let pole = |hz: f32| 1.0 - (-TAU * hz.min(0.45 * sr) / sr).exp();
        let rate_comp = (sr / 48_000.0).sqrt();
        // Contact: a short band of noise, higher and tighter the harder the mallet.
        if self.hit_env > 1e-4 {
            let centre = material_lerp(self.s_mat, |i| CONTACT[i].1) * (0.45 + 0.75 * eff_hard);
            self.hit_lp_a = pole(centre * 1.8);
            self.hit_hp_a = pole(centre * 0.55);
            let hit_tau = if self.exciter == 1 { 0.0022 } else { 0.0055 - 0.0035 * eff_hard };
            self.hit_k = (-1.0 / (hit_tau * sr)).exp();
            self.hit_gain =
                material_lerp(self.s_mat, |i| CONTACT[i].0) * (0.25 + 4.5 * eff_hard * eff_hard) * (0.7 + 0.9 * self.s_grit) * rate_comp;
        }

        // Rattle: wires on a skin, sizzle on a plate. They keep going a little after the body does.
        self.rat_gain = rattle_amount(self.s_mat, self.s_grit) * 2.6 * rate_comp;
        if self.rat_gain > 1e-5 {
            let skin = skin_amount(self.s_mat);
            self.rat_lp_a = pole(12_000.0 - 3_500.0 * skin);
            self.rat_hp_a = pole(5_500.0 - 3_900.0 * skin);
            let rat_t60 = (0.10 + 0.9 * decay_eff).min(0.9);
            self.rat_rel = (-6.907_755_3 / (rat_t60 * sr)).exp();
        }
    }

    /// Generates one sample of the voice's exciter signal (with 2x-oversampled Grit).
    #[inline]
    fn tick_exciter(&mut self, eff_hard: f32) -> f32 {
        let sr = self.sr;
        let grit = self.s_grit;
        let raw = match self.exciter {
            // 0: Strike — raised-cosine mallet impulse + crisp high-hardness contact snap
            0 => {
                if self.exc_t < self.exc_dur {
                    let u = (self.exc_t as f32 + 0.5) / self.exc_dur as f32;
                    let pulse = 0.5 * (1.0 - (TAU * u).cos());
                    // Exact integral of raised cosine over `exc_dur` samples is `0.5 * exc_dur`,
                    // so `2.0 / exc_dur` yields a unit-area impulse independent of sample rate.
                    let area_norm = 2.0 / self.exc_dur as f32;
                    let mallet = pulse * area_norm * 1.48;
                    // Subtle contact click at high hardness
                    let click_noise = next_noise(&mut self.rng);
                    let click =
                        if self.exc_t < 16 { click_noise * eff_hard * eff_hard * (1.0 - self.exc_t as f32 / 16.0) * 0.028 } else { 0.0 };
                    // Optional grit texture during contact
                    let grit_n = next_noise(&mut self.rng) * grit * pulse * area_norm * 0.65;
                    self.exc_t += 1;
                    mallet + click + grit_n
                } else {
                    0.0
                }
            }
            // 1: Pluck — filtered noise burst + asymmetric plectrum release displacement
            1 => {
                if self.exc_t < self.exc_dur {
                    let u = self.exc_t as f32 / self.exc_dur as f32;
                    // Smooth ramp-up, quick snap-off envelope
                    let env = if u < 0.2 { u / 0.2 } else { (1.0 - u) / 0.8 };
                    let n = next_noise(&mut self.rng);
                    self.exc_lp += self.exc_lp_a * (n - self.exc_lp);
                    let area_norm = 1.0 / (self.exc_dur as f32).sqrt();
                    let snap = (1.0 - u).powi(2) * (0.45 + 0.45 * eff_hard) * (2.0 / self.exc_dur as f32);
                    self.exc_t += 1;
                    (self.exc_lp * 0.62 * area_norm + snap * 1.55) * env * 2.0
                } else {
                    0.0
                }
            }
            // 2: Bow — continuous pitch-coherent friction + rosin noise with ASR swell
            2 => {
                let atk_s = 0.025 + 0.875 * self.s_sus * self.s_sus;
                let rel_s = 0.045;
                if !self.released && !self.steal_fading {
                    self.bow_env = (self.bow_env + 1.0 / (atk_s * sr)).min(1.0);
                } else {
                    self.bow_env = (self.bow_env - 1.0 / (rel_s * sr)).max(0.0);
                }
                if self.bow_env <= 1e-6 {
                    0.0
                } else {
                    // Pitch-locked stick-slip friction waveform + band-shaped rosin noise
                    self.bow_phase += self.f0 * self.detune_note * self.last_bend / sr;
                    if self.bow_phase >= 1.0 {
                        self.bow_phase -= 1.0;
                    }
                    let ph = TAU * self.bow_phase;
                    // Soft sawtooth-like stick-slip pulse shaped by Hardness
                    let slip = ph.sin() + 0.45 * eff_hard * (2.0 * ph).sin() + 0.25 * eff_hard * eff_hard * (3.0 * ph).sin();
                    // Band-limited rosin hair noise
                    let n = next_noise(&mut self.rng);
                    self.exc_lp += self.exc_lp_a * (n - self.exc_lp);
                    let rosin = self.exc_lp * (0.30 + 0.90 * grit);
                    // Exact analytical normalization:
                    // - Coherent periodic stick-slip at f0 sees resonant pole gain ~ (T60 * sr) / 13.8
                    // - Broadband rosin noise sees RMS pole gain ~ sqrt(T60 * sr)
                    let ts = (self.bow_t60_cached * sr).max(1.0);
                    let slip_norm = 13.8 / ts;
                    let noise_norm = 1.8 / ts.sqrt();
                    let fb = (self.last_y * 1.5).tanh() * 0.10;
                    ((slip * 0.72 + fb) * slip_norm + rosin * noise_norm) * self.bow_env * 1.65
                }
            }
            // 3: Dust — stochastic sparse micro-impulses (rain / crystalline granular cloud)
            _ => {
                let atk_s = 0.020 + 0.45 * self.s_sus * self.s_sus;
                let rel_s = 0.045;
                if !self.released && !self.steal_fading {
                    self.bow_env = (self.bow_env + 1.0 / (atk_s * sr)).min(1.0);
                } else {
                    self.bow_env = (self.bow_env - 1.0 / (rel_s * sr)).max(0.0);
                }
                if self.bow_env <= 1e-6 && self.dust_amp.abs() < 1e-5 {
                    0.0
                } else {
                    if self.bow_env > 1e-4 {
                        if self.dust_wait == 0 {
                            // Spawn a new micro-droplet
                            let pol = if next_u01(&mut self.rng) < 0.5 { -1.0 } else { 1.0 };
                            self.dust_amp = pol * (0.35 + 0.65 * next_u01(&mut self.rng)) * self.bow_env;
                            // Density: ~12..140 grains/sec shaped by Sustain
                            let rate = 12.0 + 128.0 * self.s_sus * self.s_sus;
                            let mean_wait = (sr / rate).max(24.0);
                            // Exponential-like inter-arrival jitter
                            let u = next_u01(&mut self.rng).clamp(0.05, 0.99);
                            self.dust_wait = ((-u.ln() * mean_wait).clamp(16.0, sr * 0.35)) as u32;
                        } else {
                            self.dust_wait -= 1;
                        }
                    }
                    let grain = self.dust_amp;
                    // Micro-grain length shaped by Hardness (soft ~3 ms, crisp ~0.3 ms)
                    let grain_len = ((0.003 - 0.0027 * eff_hard) * sr).max(2.0);
                    self.dust_amp *= 1.0 - 1.0 / grain_len;
                    self.exc_lp += self.exc_lp_a * (grain - self.exc_lp);
                    let density_comp = 1.0 / ((1.0 + 2.5 * self.s_sus) * grain_len.sqrt() * self.bow_t60_cached.sqrt().max(0.4));
                    self.exc_lp * 0.58 * density_comp
                }
            }
        };

        // Grit: band-passed breath/nail noise + 2x-oversampled soft saturation in the exciter only
        if grit > 0.001 && raw.abs() > 1e-7 {
            let bp_n = next_noise(&mut self.rng);
            self.exc_hp += self.k_hp_grit * (bp_n - self.exc_hp);
            let grit_noise = (bp_n - self.exc_hp) * grit * 0.25 * raw.abs().min(1.0);
            let x = raw + grit_noise;
            self.exc_peak = x.abs().max(self.exc_peak * self.k_peak);
            grit_saturate_2x(x, &mut self.exc_grit_prev, self.grit_drive, self.grit_norm, self.exc_peak)
        } else {
            self.exc_grit_prev = raw;
            raw
        }
    }

    /// Renders one sample of this voice at pitch bend factor `bend`, smoothing `p` continuously.
    pub fn sample(&mut self, p: &Params, bend: f32) -> f32 {
        let sr = self.sr;
        // One-pole parameter smoothing (~15 ms time constant, precomputed)
        let k_sm = self.k_sm;
        self.s_hard += (p.hardness.clamp(0.0, 1.0) - self.s_hard) * k_sm;
        self.s_grit += (p.grit.clamp(0.0, 1.0) - self.s_grit) * k_sm;
        self.s_sus += (p.sustain.clamp(0.0, 1.0) - self.s_sus) * k_sm;
        self.s_mat += (p.material.clamp(0.0, 1.0) - self.s_mat) * k_sm;
        self.s_struct += (p.structure.clamp(0.0, 1.0) - self.s_struct) * k_sm;
        self.s_pos += (p.position.clamp(0.0, 1.0) - self.s_pos) * k_sm;
        self.s_bright += (p.brightness.clamp(0.0, 1.0) - self.s_bright) * k_sm;
        self.s_decay += (p.decay.clamp(DECAY_S.0, DECAY_S.1) - self.s_decay) * k_sm;
        self.s_dyn += (p.dynamics.clamp(0.0, 1.0) - self.s_dyn) * k_sm;
        self.s_motion += (p.motion.clamp(0.0, 1.0) - self.s_motion) * k_sm;
        self.s_life += (p.life.clamp(0.0, 1.0) - self.s_life) * k_sm;

        // Advance slow internal Motion modulator (sine + gentle random drift)
        self.lfo_phase += self.lfo_rate / sr;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
        }
        if self.drift_cnt == 0 {
            self.drift_target = next_noise(&mut self.rng);
            self.drift_cnt = (sr * 0.75) as u32;
        } else {
            self.drift_cnt -= 1;
        }
        self.drift += (self.drift_target - self.drift) * self.k_drift;

        // A struck skin starts sharp and settles; it rides on the bend, so it shares its update rate
        let bend = if self.tension > 1e-4 {
            self.tension *= self.tension_k;
            bend * (1.0 + self.tension)
        } else {
            bend
        };
        // Control-rate coefficient update: every 64 samples, and every 8 while the bend moves
        // (a glide changes it each sample; recomputing every mode per sample is too costly)
        if self.ctrl_cnt == 0 || (self.ctrl_cnt & 7 == 0 && (bend - self.last_bend).abs() > 1e-5) {
            self.last_bend = bend;
            self.update_coefficients(bend, p.motion_target);
            self.ctrl_cnt = 63;
        } else {
            self.ctrl_cnt -= 1;
        }

        // 1. Exciter
        let eff_hard = self.eff_hardness();
        let exc = self.tick_exciter(eff_hard);

        // 2. 24-mode impulse-invariant modal bank + 3 beating doubles
        let mut y_modal = 0.0f32;
        for m in &mut self.modes {
            y_modal += m.process(exc);
        }
        for b in &mut self.beat {
            y_modal += b.process(exc);
        }

        // 3. Karplus-Strong waveguide (active on the String end of Material)
        let wg_mix = string_wg_mix(self.s_mat);
        let y_wg = if wg_mix > 1e-4 {
            if self.wg_stale {
                self.clear_waveguide();
            }
            // Pick-position comb on the EXCITATION going into the waveguide (never on output!)
            let x_pos = (strike_x(self.s_pos) + self.pos_offset).clamp(0.04, 0.50);
            let comb_d = ((self.wg_d_int as f32) * x_pos).round().clamp(1.0, (self.comb_buf.len() - 2) as f32) as usize;
            let comb_r = (self.comb_w + self.comb_buf.len() - comb_d) & self.comb_mask;
            let exc_comb = exc - 0.85 * self.comb_buf[comb_r];
            self.comb_buf[self.comb_w] = exc;
            self.comb_w = (self.comb_w + 1) & self.comb_mask;

            // Read integer delay tap
            let r_idx = (self.wg_w + self.wg_buf.len() - self.wg_d_int) & self.wg_mask;
            let delayed = self.wg_buf[r_idx];
            // 1st-order Thiran allpass fractional delay
            let ap = flush(self.wg_ap_c * delayed + self.wg_ap_x1 - self.wg_ap_c * self.wg_ap_y1);
            self.wg_ap_x1 = delayed;
            self.wg_ap_y1 = ap;
            // 2-point loop lowpass filter
            let lp = flush((1.0 - self.wg_lp_g) * ap + self.wg_lp_g * self.wg_lp_prev);
            self.wg_lp_prev = ap;
            // Write loop feedback + combed excitation into waveguide
            let into = flush(lp * self.wg_rho + exc_comb * 1.45);
            // Soft safety limiter only at extreme levels (> 4.0) so continuous bow never blows up
            let safe_into = if into.abs() > 4.0 { into.signum() * (4.0 + (into.abs() - 4.0).tanh()) } else { into };
            self.wg_buf[self.wg_w] = safe_into;
            self.wg_w = (self.wg_w + 1) & self.wg_mask;
            ap
        } else {
            self.wg_stale = true;
            0.0
        };

        // Crossfade modal bank and waveguide
        let raw_y = y_modal * (1.0 - 0.65 * wg_mix) + y_wg * wg_mix;

        // 4. DC blocker (~12 Hz)
        let y_dc = flush(raw_y - self.dc_x1 + self.dc_r * self.dc_y1);
        self.dc_x1 = raw_y;
        self.dc_y1 = y_dc;
        self.last_y = y_dc;

        // 5. What the body does not radiate itself: the knock of the contact and loose parts
        let mut extra = 0.0f32;
        if self.hit_env > 1e-4 {
            let n = next_noise(&mut self.air_rng);
            self.hit_lp += self.hit_lp_a * (n - self.hit_lp);
            self.hit_hp += self.hit_hp_a * (self.hit_lp - self.hit_hp);
            extra += (self.hit_lp - self.hit_hp) * self.hit_env * self.hit_gain;
            self.hit_env *= self.hit_k;
        }
        if self.rat_gain > 1e-5 {
            let a = y_dc.abs();
            self.rat_env =
                if a > self.rat_env { self.rat_env + (a - self.rat_env) * self.rat_atk } else { flush(self.rat_env * self.rat_rel) };
            let n = next_noise(&mut self.air_rng);
            self.rat_lp += self.rat_lp_a * (n - self.rat_lp);
            self.rat_hp += self.rat_hp_a * (self.rat_lp - self.rat_hp);
            extra += (self.rat_lp - self.rat_hp) * self.rat_env * self.rat_gain;
        }

        // 6. Voice steal / release safety fade
        if self.steal_fading {
            self.rel_gain *= self.steal_fade_k;
        }
        let out = (y_dc + extra) * self.rel_gain;

        // Track output energy envelope for automatic voice completion (`spent`)
        let abs_y = out.abs();
        let env_k = if abs_y > self.energy { 0.25 } else { self.k_env };
        self.energy = flush(self.energy + (abs_y - self.energy) * env_k);

        // Dynamics velocity gain scaling: soft = quiet + dark, hard = loud + bright
        let dyn_gain = 0.65 + (self.vel_pow - 0.65) * self.s_dyn;
        out * dyn_gain
    }

    /// True once the exciter is finished and the resonator has decayed into silence.
    pub fn spent(&self) -> bool {
        if self.steal_fading && self.rel_gain < 1e-4 {
            return true;
        }
        let exc_done = match self.exciter {
            0 | 1 => self.exc_t >= self.exc_dur,
            2 => self.released && self.bow_env <= 1e-5,
            _ => self.released && self.bow_env <= 1e-5 && self.dust_amp.abs() < 1e-5,
        };
        exc_done && self.energy < 2e-5
    }
}

// ------------------------------------------------------------------ Per-channel Ensemble + Space

/// Power-of-two delay line with 4-point Hermite interpolation for the stereo BBD Ensemble.
struct HermiteLine {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl HermiteLine {
    fn new(min_len: usize) -> Self {
        let n = min_len.next_power_of_two().max(64);
        Self { buf: vec![0.0; n], mask: n - 1, w: 0 }
    }

    #[inline(always)]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & self.mask;
    }

    #[inline(always)]
    fn read(&self, d: f32) -> f32 {
        let len = self.buf.len() as f32;
        let pos = self.w as f32 - d + len;
        let i = pos as usize;
        let t = pos - i as f32;
        let y0 = self.buf[(i.wrapping_sub(1)) & self.mask];
        let y1 = self.buf[i & self.mask];
        let y2 = self.buf[(i + 1) & self.mask];
        let y3 = self.buf[(i + 2) & self.mask];
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.w = 0;
    }
}

/// 3-voice stereo BBD-style ensemble chorus (phases 120° apart, right offset 60°).
struct BbdEnsemble {
    l: HermiteLine,
    r: HermiteLine,
    ph_slow: f32,
    ph_fast: f32,
    mix_sm: f32,
    hp_l: f32,
    hp_r: f32,
    lp_l: f32,
    lp_r: f32,
}

const ENS_PHASES: [f32; 3] = [0.0, 1.0 / 3.0, 2.0 / 3.0];

impl BbdEnsemble {
    fn new(sr: f32) -> Self {
        let len = (sr * 0.03) as usize + 16;
        Self {
            l: HermiteLine::new(len),
            r: HermiteLine::new(len),
            ph_slow: 0.0,
            ph_fast: 0.0,
            mix_sm: 0.0,
            hp_l: 0.0,
            hp_r: 0.0,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    fn reset(&mut self) {
        self.l.clear();
        self.r.clear();
        self.hp_l = 0.0;
        self.hp_r = 0.0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.ph_slow = 0.0;
        self.ph_fast = 0.0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], mix_target: f32, sr: f32) {
        let ms = sr / 1000.0;
        let d_base = 7.5 * ms;
        let d_slow = 1.45 * ms;
        let d_fast = 0.14 * ms;
        let inc_s = 0.55 / sr;
        let inc_f = 5.6 / sr;
        let k_mix = 1.0 - (-1.0 / (0.015 * sr)).exp();
        let a_hp = 1.0 - (-TAU * 130.0 / sr).exp();
        let a_lp = 1.0 - (-TAU * 8_500.0 / sr).exp();

        for i in 0..l.len() {
            self.mix_sm += (mix_target - self.mix_sm) * k_mix;
            // Safe-bass highpass into BBD lines so sub-bass stays tight and mono-compatible
            self.hp_l = flush(self.hp_l + a_hp * (l[i] - self.hp_l));
            self.hp_r = flush(self.hp_r + a_hp * (r[i] - self.hp_r));
            self.l.push(l[i] - self.hp_l);
            self.r.push(r[i] - self.hp_r);

            if self.mix_sm > 1e-5 {
                let (mut wl, mut wr) = (0.0f32, 0.0f32);
                for &ph in &ENS_PHASES {
                    let sl = (TAU * (self.ph_slow + ph)).sin();
                    let fl = (TAU * (self.ph_fast + ph)).sin();
                    let sr_ = (TAU * (self.ph_slow + ph + 1.0 / 6.0)).sin();
                    let fr = (TAU * (self.ph_fast + ph + 1.0 / 6.0)).sin();
                    wl += self.l.read(d_base + d_slow * sl + d_fast * fl);
                    wr += self.r.read(d_base + d_slow * sr_ + d_fast * fr);
                }
                wl *= 1.0 / 3.0;
                wr *= 1.0 / 3.0;
                // Gentle BBD clock lowpass warmth
                self.lp_l = flush(self.lp_l + a_lp * (wl - self.lp_l));
                self.lp_r = flush(self.lp_r + a_lp * (wr - self.lp_r));
                let m = self.mix_sm;
                l[i] = l[i] * (1.0 - 0.30 * m) + self.lp_l * (0.72 * m);
                r[i] = r[i] * (1.0 - 0.30 * m) + self.lp_r * (0.72 * m);
            }
            self.ph_slow = (self.ph_slow + inc_s).fract();
            self.ph_fast = (self.ph_fast + inc_f).fract();
        }
    }
}

/// Shared per-channel Resonator effects: Ensemble (3-voice BBD chorus) → Space (`ReverbV2`).
/// The index routes the audio; the bus id prevents carrying an effect to a
/// different track or insert after a topology edit reuses that index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FxRoute {
    pub chan: Id,
    pub dest: crate::synth::Dest,
    pub bus_id: Id,
    /// A different instrument needs fresh delay lines. None is Resonator.
    pub instrument: Option<&'static str>,
}

/// The insert index of an unrouted channel's audition route: one effect serves every insert its
/// live and pattern-mode notes go to (the master, the armed track's, a pattern's home), and plays
/// out where the latest of those notes went. One per channel instead of one per channel and insert.
pub const AUDITION: usize = usize::MAX;

impl FxRoute {
    /// The unrouted channel's audition route (see [`AUDITION`]).
    pub fn audition(chan: Id) -> Self {
        Self { chan, dest: crate::synth::Dest::Insert(AUDITION), bus_id: 0, instrument: None }
    }

    /// Same channel, same kind of destination and the same bus: the running effect (and its
    /// tail) carries over even when an edit moved that bus to another index.
    pub fn same_bus(&self, other: &Self) -> bool {
        use crate::synth::Dest;
        let kind = |d: Dest| match d {
            Dest::Track(_) => 0u8,
            Dest::Insert(AUDITION) => 1,
            Dest::Insert(_) => 2,
            Dest::Click => 3,
        };
        self.instrument == other.instrument && self.chan == other.chan && self.bus_id == other.bus_id && kind(self.dest) == kind(other.dest)
    }
}

/// A replacement route table allocates processors only for newly added routes.
pub struct FxSlot {
    pub route: FxRoute,
    pub effect: Option<Box<ChannelFx>>,
    /// Where the effect plays out: the route's own destination, or for an [`AUDITION`] route the
    /// insert its latest note went to (set on the audio thread).
    pub out: crate::synth::Dest,
}

/// Preallocated off the audio thread (`ChannelFx::new`), zero allocations in `process`.
pub struct ChannelFx {
    sr: f32,
    ensemble: BbdEnsemble,
    reverb: ReverbV2,
    colour: Option<crate::keys_fx::Colour>,
    keys_space_active: bool,
    rv_vals: [f32; crate::processor::MAX_PARAMS],
    /// Preallocated stereo scratch buffer where this channel's voices sum before FX.
    pub buf_l: Vec<f32>,
    pub buf_r: Vec<f32>,
    /// Remaining tail samples to render after the last active voice finishes.
    tail_left: usize,
    written: bool,
    /// True if at least one voice wrote into `buf_l`/`buf_r` this block.
    pub dirty: bool,
}

impl ChannelFx {
    /// Preallocates all buffers for `sr` and blocks up to `max_block` samples.
    pub fn new(sr: f32, max_block: usize) -> Self {
        let cap = max_block.max(512);
        let mut reverb = ReverbV2::default();
        reverb.prepare(sr, cap);
        Self {
            sr,
            ensemble: BbdEnsemble::new(sr),
            reverb,
            colour: None,
            keys_space_active: false,
            rv_vals: [f32::NAN; crate::processor::MAX_PARAMS],
            buf_l: vec![0.0; cap],
            buf_r: vec![0.0; cap],
            tail_left: 0,
            written: false,
            dirty: false,
        }
    }

    pub fn reset(&mut self) {
        self.ensemble.reset();
        self.reverb.reset();
        self.keys_space_active = false;
        if let Some(c) = &mut self.colour {
            c.reset();
        }
        self.clear_input();
        self.tail_left = 0;
    }

    pub fn clear_input(&mut self) {
        if self.needs_clear() {
            self.buf_l.fill(0.0);
            self.buf_r.fill(0.0);
        }
        self.written = false;
        self.dirty = false;
    }

    pub fn needs_clear(&self) -> bool {
        self.written || self.dirty
    }

    /// True if this channel has either voice input this block or an active Space/Ensemble tail.
    #[inline]
    pub fn active(&self) -> bool {
        self.dirty || self.tail_left > 0
    }

    pub(crate) fn for_keys(sr: f32, block: usize) -> Self {
        Self { colour: Some(crate::keys_fx::Colour::new(sr)), ..Self::new(sr, block) }
    }

    pub(crate) fn process_keys(&mut self, n: usize, k: crate::rt::KeysKnobs, bpm: f64) {
        let Some(colour) = &mut self.colour else { return };
        self.written = true;
        let sr = self.sr;
        let (l, r) = (&mut self.buf_l[..n], &mut self.buf_r[..n]);
        colour.process(l, r, k);

        let mut v = [0.0; crate::processor::MAX_PARAMS];
        v[rv_idx::SPACE] = if k.hall { 2.0 } else { 1.0 };
        v[rv_idx::SIZE] = if k.hall { 2.1 } else { 0.82 };
        v[rv_idx::PRE] = if k.hall { 22.0 } else { 8.0 };
        v[rv_idx::EARLY] = if k.hall { 36.0 } else { 68.0 };
        v[rv_idx::LO] = 155.0;
        v[rv_idx::HI] = 7900.0;
        v[rv_idx::WIDTH] = 100.0;
        v[rv_idx::MIX] = k.space * 100.0;
        v[rv_idx::TONE] = -6.0;
        v[rv_idx::BASS] = 0.85;
        v[rv_idx::MOD] = 28.0;
        if self.rv_vals[rv_idx::SPACE] != v[rv_idx::SPACE] {
            self.rv_vals = v;
            self.reverb.set_params(&ParamBlock { values: v, ..Default::default() });
        } else {
            self.reverb.set_mix(v[rv_idx::MIX]);
        }
        self.tail_left = self.tail_left.saturating_sub(n);
        if self.dirty {
            let tail = if k.space > 0.0 { v[rv_idx::SIZE] * 1.8 } else { 0.15 };
            self.tail_left = self.tail_left.max((tail * sr) as usize);
        }
        // Keep processing during the wet fade, then clear the lines exactly once.
        // Body and Ensemble can keep receiving notes without feeding a hidden tail.
        if k.space > 0.0 || self.keys_space_active {
            self.reverb.process(l, r, &ProcessCtx { sample_rate: sr, bpm, beat: 0.0, playing: false });
            self.keys_space_active = self.tail_left > 0 && !self.reverb.wet_faded();
            if !self.keys_space_active {
                self.reverb.park();
            }
        }
        if self.tail_left == 0 {
            colour.reset();
        }
    }

    /// Processes `buf_l[..n]` and `buf_r[..n]` in place through Ensemble → Space (`ReverbV2`).
    pub fn process(&mut self, n: usize, p: &Params, bpm: f64) {
        let n = n.min(self.buf_l.len());
        self.written = true;
        let sr = self.sr;
        let ens = p.ensemble.clamp(0.0, 1.0);
        let space = p.space.clamp(0.0, 1.0);

        if self.dirty {
            // Estimate tail length from Space + Ensemble
            let tail_s = if space > 0.005 {
                let rv_size = 0.28 + 4.4 * space * space;
                (rv_size * 1.4).min(8.0)
            } else if ens > 0.005 {
                0.06
            } else {
                0.0
            };
            // A tail already ringing plays out even when Space was just turned down: skipping the
            // reverb now would park its delay lines, and raising Space later would replay them.
            self.tail_left = ((tail_s * sr) as usize).max(self.tail_left.saturating_sub(n));
        } else {
            self.tail_left = self.tail_left.saturating_sub(n);
        }

        // 1. Stereo BBD Ensemble
        self.ensemble.process(&mut self.buf_l[..n], &mut self.buf_r[..n], ens, sr);

        // 2. Acoustic Space via engine's existing ReverbV2:
        //    low Space  -> tight body / intimate early reflections (short decay, high EARLY)
        //    mid Space  -> warm diffuse room
        //    high Space -> lush ambient tail
        if space > 0.001 || self.tail_left > 0 {
            let mut v = [0f32; crate::processor::MAX_PARAMS];
            v[rv_idx::SIZE] = 0.25 + 4.5 * space * space;
            v[rv_idx::PRE] = 3.0 + 20.0 * space;
            v[rv_idx::LO] = 180.0;
            v[rv_idx::HI] = 8_200.0 - 2_600.0 * space;
            v[rv_idx::WIDTH] = 85.0 + 15.0 * space;
            v[rv_idx::MIX] = space * 58.0;
            v[rv_idx::TONE] = -6.0 - 8.0 * space;
            // Room/Hall character: keep SPACE fixed to Room(1) or Hall(2) — Hall(2) with
            // high EARLY at low Space morphs smoothly without tap discontinuity
            v[rv_idx::SPACE] = 1.0;
            v[rv_idx::DUCK] = 0.0;
            v[rv_idx::EARLY] = 82.0 - 46.0 * space;
            v[rv_idx::BASS] = 0.80;
            v[rv_idx::MOD] = 30.0 + 35.0 * space;
            if v != self.rv_vals {
                self.rv_vals = v;
                self.reverb.set_params(&ParamBlock { values: v, ..Default::default() });
            }
            self.reverb.process(
                &mut self.buf_l[..n],
                &mut self.buf_r[..n],
                &ProcessCtx { sample_rate: sr, bpm, beat: 0.0, playing: false },
            );
        }
    }
}

// ------------------------------------------------------------------ Starter presets (22)

/// A factory Resonator preset (values in model/UI units: percentages, seconds, enum indices).
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub genre: &'static str,
    pub exciter: u8,
    pub hardness: f32,
    pub grit: f32,
    pub sustain: f32,
    pub material: f32,
    pub structure: f32,
    pub position: f32,
    pub brightness: f32,
    pub decay: f32,
    pub dynamics: f32,
    pub motion: f32,
    pub motion_target: u8,
    pub life: f32,
    pub ensemble: f32,
    pub space: f32,
}

impl Preset {
    pub fn to_params(&self) -> Params {
        Params {
            exciter: self.exciter,
            hardness: self.hardness / 100.0,
            grit: self.grit / 100.0,
            sustain: self.sustain / 100.0,
            material: self.material / 100.0,
            structure: self.structure / 100.0,
            position: self.position / 100.0,
            brightness: self.brightness / 100.0,
            decay: self.decay,
            dynamics: self.dynamics / 100.0,
            motion: self.motion / 100.0,
            motion_target: self.motion_target,
            life: self.life / 100.0,
            ensemble: self.ensemble / 100.0,
            space: self.space / 100.0,
        }
    }

    pub fn to_state(&self) -> crate::model::ResonatorState {
        crate::model::ResonatorState {
            preset: Some(self.name.to_string()),
            exciter: self.exciter,
            hardness: self.hardness,
            grit: self.grit,
            sustain: self.sustain,
            material: self.material,
            structure: self.structure,
            position: self.position,
            brightness: self.brightness,
            decay: self.decay,
            dynamics: self.dynamics,
            motion: self.motion,
            motion_target: self.motion_target,
            life: self.life,
            ensemble: self.ensemble,
            space: self.space,
        }
    }
}

/// Look up a factory preset by name (case-insensitive).
pub fn preset(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

/// 22 mix-ready physical-modeling starter presets spanning all 4 exciters and 5 materials.
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Midnight Kalimba",
        genre: "Trap",
        exciter: 1, // Pluck
        hardness: 42.0,
        grit: 10.0,
        sustain: 12.0,
        material: 32.0, // Wood-Glass tine
        structure: 12.0,
        position: 28.0,
        brightness: 48.0,
        decay: 1.5,
        dynamics: 72.0,
        motion: 8.0,
        motion_target: 0,
        life: 32.0,
        ensemble: 12.0,
        space: 34.0,
    },
    Preset {
        name: "Drill Nylon Pluck",
        genre: "Drill",
        exciter: 1, // Pluck
        hardness: 58.0,
        grit: 14.0,
        sustain: 10.0,
        material: 0.0, // String (waveguide)
        structure: 8.0,
        position: 42.0,
        brightness: 54.0,
        decay: 1.15,
        dynamics: 75.0,
        motion: 5.0,
        motion_target: 0,
        life: 24.0,
        ensemble: 0.0,
        space: 24.0,
    },
    Preset {
        name: "Haunted Music Box Bell",
        genre: "Dark",
        exciter: 1, // Pluck
        hardness: 78.0,
        grit: 18.0,
        sustain: 8.0,
        material: 54.0, // Glass / Bell
        structure: 36.0,
        position: 55.0,
        brightness: 70.0,
        decay: 3.1,
        dynamics: 60.0,
        motion: 28.0,
        motion_target: 2, // Shimmer
        life: 58.0,
        ensemble: 22.0,
        space: 52.0,
    },
    Preset {
        name: "Temple Bell",
        genre: "Ambient",
        exciter: 0, // Strike
        hardness: 60.0,
        grit: 8.0,
        sustain: 16.0,
        material: 62.0, // Glass-Metal bell
        structure: 24.0,
        position: 38.0,
        brightness: 68.0,
        decay: 6.5,
        dynamics: 70.0,
        motion: 18.0,
        motion_target: 2, // Shimmer
        life: 45.0,
        ensemble: 10.0,
        space: 58.0,
    },
    Preset {
        name: "Dusty Toy Piano",
        genre: "Lo-Fi",
        exciter: 0, // Strike
        hardness: 64.0,
        grit: 28.0,
        sustain: 10.0,
        material: 38.0, // Wood-Glass chime bar
        structure: 28.0,
        position: 44.0,
        brightness: 52.0,
        decay: 1.4,
        dynamics: 78.0,
        motion: 22.0,
        motion_target: 2, // Shimmer
        life: 62.0,
        ensemble: 16.0,
        space: 28.0,
    },
    Preset {
        name: "Felt Tines",
        genre: "Neo-Soul",
        exciter: 0, // Strike
        hardness: 32.0,
        grit: 12.0,
        sustain: 20.0,
        material: 20.0, // String-Wood warm tine
        structure: 10.0,
        position: 26.0,
        brightness: 50.0,
        decay: 2.3,
        dynamics: 82.0,
        motion: 26.0,
        motion_target: 1, // Brightness
        life: 36.0,
        ensemble: 32.0,
        space: 30.0,
    },
    Preset {
        name: "Bedroom Harp",
        genre: "Lo-Fi",
        exciter: 1, // Pluck
        hardness: 30.0,
        grit: 12.0,
        sustain: 28.0,
        material: 4.0, // String
        structure: 6.0,
        position: 22.0,
        brightness: 46.0,
        decay: 2.8,
        dynamics: 76.0,
        motion: 15.0,
        motion_target: 0,
        life: 38.0,
        ensemble: 20.0,
        space: 44.0,
    },
    Preset {
        name: "Lagos Wood Marimba",
        genre: "Afrobeats",
        exciter: 0, // Strike
        hardness: 36.0,
        grit: 6.0,
        sustain: 12.0,
        material: 25.0, // Pure Wood bar
        structure: 14.0,
        position: 26.0,
        brightness: 56.0,
        decay: 0.72,
        dynamics: 80.0,
        motion: 6.0,
        motion_target: 0,
        life: 26.0,
        ensemble: 0.0,
        space: 20.0,
    },
    Preset {
        name: "Log Drum Bass",
        genre: "Amapiano",
        exciter: 0, // Strike
        hardness: 54.0,
        grit: 22.0,
        sustain: 8.0,
        material: 88.0, // Metal-Membrane hollow log punch
        structure: 8.0,
        position: 16.0,
        brightness: 36.0,
        decay: 0.36,
        dynamics: 72.0,
        motion: 0.0,
        motion_target: 0,
        life: 12.0,
        ensemble: 0.0,
        space: 10.0,
    },
    Preset {
        name: "Muted Guitar",
        genre: "Dancehall",
        exciter: 1, // Pluck
        hardness: 46.0,
        grit: 18.0,
        sustain: 8.0,
        material: 2.0, // String
        structure: 10.0,
        position: 56.0,
        brightness: 38.0,
        decay: 0.28,
        dynamics: 84.0,
        motion: 4.0,
        motion_target: 0,
        life: 20.0,
        ensemble: 8.0,
        space: 16.0,
    },
    Preset {
        name: "Bowed Glass Pad",
        genre: "Ambient",
        exciter: 2, // Bow
        hardness: 44.0,
        grit: 16.0,
        sustain: 68.0,
        material: 50.0, // Glass
        structure: 14.0,
        position: 34.0,
        brightness: 58.0,
        decay: 4.2,
        dynamics: 55.0,
        motion: 46.0,
        motion_target: 2, // Shimmer
        life: 48.0,
        ensemble: 46.0,
        space: 72.0,
    },
    Preset {
        name: "Deep House Mallet",
        genre: "House",
        exciter: 0, // Strike
        hardness: 56.0,
        grit: 8.0,
        sustain: 10.0,
        material: 28.0, // Wood-Glass club mallet
        structure: 16.0,
        position: 40.0,
        brightness: 66.0,
        decay: 0.55,
        dynamics: 74.0,
        motion: 10.0,
        motion_target: 1,
        life: 20.0,
        ensemble: 18.0,
        space: 32.0,
    },
    Preset {
        name: "Warehouse Pipe Stab",
        genre: "Techno",
        exciter: 0, // Strike
        hardness: 84.0,
        grit: 34.0,
        sustain: 12.0,
        material: 72.0, // Metal pipe
        structure: 42.0,
        position: 68.0,
        brightness: 74.0,
        decay: 0.65,
        dynamics: 65.0,
        motion: 12.0,
        motion_target: 0,
        life: 28.0,
        ensemble: 14.0,
        space: 42.0,
    },
    Preset {
        name: "Tom Bass",
        genre: "Melodic Techno",
        exciter: 0, // Strike
        hardness: 42.0,
        grit: 16.0,
        sustain: 10.0,
        material: 100.0, // Membrane
        structure: 4.0,
        position: 14.0,
        brightness: 32.0,
        decay: 0.44,
        dynamics: 76.0,
        motion: 0.0,
        motion_target: 0,
        life: 14.0,
        ensemble: 0.0,
        space: 14.0,
    },
    Preset {
        name: "Liquid Crystal Keys",
        genre: "DnB",
        exciter: 0, // Strike
        hardness: 58.0,
        grit: 10.0,
        sustain: 18.0,
        material: 46.0, // Glass-Wood keys
        structure: 12.0,
        position: 40.0,
        brightness: 68.0,
        decay: 2.1,
        dynamics: 74.0,
        motion: 28.0,
        motion_target: 1, // Brightness
        life: 34.0,
        ensemble: 36.0,
        space: 46.0,
    },
    Preset {
        name: "Candy Chime",
        genre: "Hyperpop",
        exciter: 1, // Pluck
        hardness: 88.0,
        grit: 14.0,
        sustain: 8.0,
        material: 56.0, // Glass bell
        structure: 22.0,
        position: 72.0,
        brightness: 88.0,
        decay: 1.3,
        dynamics: 52.0,
        motion: 32.0,
        motion_target: 2, // Shimmer
        life: 40.0,
        ensemble: 42.0,
        space: 36.0,
    },
    Preset {
        name: "Cello Horizon",
        genre: "Cinematic",
        exciter: 2, // Bow
        hardness: 46.0,
        grit: 28.0,
        sustain: 52.0,
        material: 6.0, // String
        structure: 10.0,
        position: 48.0,
        brightness: 56.0,
        decay: 1.8,
        dynamics: 70.0,
        motion: 24.0,
        motion_target: 0, // Position
        life: 44.0,
        ensemble: 38.0,
        space: 50.0,
    },
    Preset {
        name: "Singing Bowl",
        genre: "Ambient",
        exciter: 2, // Bow
        hardness: 28.0,
        grit: 10.0,
        sustain: 78.0,
        material: 66.0, // Glass-Metal bowl
        structure: 18.0,
        position: 28.0,
        brightness: 52.0,
        decay: 7.2,
        dynamics: 50.0,
        motion: 42.0,
        motion_target: 2, // Shimmer
        life: 64.0,
        ensemble: 24.0,
        space: 64.0,
    },
    Preset {
        name: "Rain on Glass",
        genre: "Ambient",
        exciter: 3, // Dust
        hardness: 62.0,
        grit: 10.0,
        sustain: 48.0,
        material: 50.0, // Glass
        structure: 16.0,
        position: 48.0,
        brightness: 72.0,
        decay: 2.6,
        dynamics: 60.0,
        motion: 52.0,
        motion_target: 0, // Position
        life: 56.0,
        ensemble: 34.0,
        space: 68.0,
    },
    Preset {
        name: "Subterranean Gong",
        genre: "Cinematic",
        exciter: 0, // Strike
        hardness: 48.0,
        grit: 26.0,
        sustain: 24.0,
        material: 76.0, // Metal plate
        structure: 48.0,
        position: 38.0,
        brightness: 66.0,
        decay: 9.2,
        dynamics: 78.0,
        motion: 34.0,
        motion_target: 1, // Brightness
        life: 68.0,
        ensemble: 28.0,
        space: 66.0,
    },
    Preset {
        name: "Koto Strings",
        genre: "World",
        exciter: 1, // Pluck
        hardness: 76.0,
        grit: 16.0,
        sustain: 10.0,
        material: 0.0, // String (waveguide)
        structure: 24.0,
        position: 74.0,
        brightness: 76.0,
        decay: 1.8,
        dynamics: 80.0,
        motion: 10.0,
        motion_target: 0,
        life: 30.0,
        ensemble: 0.0,
        space: 26.0,
    },
    Preset {
        name: "Velvet Vibraphone",
        genre: "Neo-Soul",
        exciter: 0, // Strike
        hardness: 26.0,
        grit: 6.0,
        sustain: 16.0,
        material: 34.0, // Wood-Glass bar
        structure: 10.0,
        position: 28.0,
        brightness: 50.0,
        decay: 3.4,
        dynamics: 82.0,
        motion: 44.0,
        motion_target: 1, // Brightness (motor fan shimmer)
        life: 40.0,
        ensemble: 24.0,
        space: 38.0,
    },
    Preset {
        name: "Wire Snare",
        genre: "Drums",
        exciter: 0, // Strike
        hardness: 92.0,
        grit: 75.0,
        sustain: 8.0,
        material: 100.0, // Membrane: Grit is the wires
        structure: 20.0,
        position: 70.0,
        brightness: 70.0,
        decay: 0.28,
        dynamics: 55.0,
        motion: 0.0,
        motion_target: 0,
        life: 20.0,
        ensemble: 0.0,
        space: 8.0,
    },
    Preset {
        name: "Tin Hat",
        genre: "Drums",
        exciter: 1, // Pluck
        hardness: 100.0,
        grit: 70.0,
        sustain: 4.0,
        material: 75.0, // Metal: Grit is the sizzle; play it high
        structure: 62.0,
        position: 92.0,
        brightness: 100.0,
        decay: 0.12,
        dynamics: 75.0,
        motion: 0.0,
        motion_target: 0,
        life: 30.0,
        ensemble: 0.0,
        space: 6.0,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A Material sweep moves every partial continuously: no jump where the nearest harmonic
    /// changes (a base ratio crossing x.5).
    #[test]
    fn a_material_sweep_moves_partials_without_jumps() {
        // the pull scales the material's own motion by at most 1 + 0.45 · 3: a rounded target
        // jumped by the full pull (0.45 at Structure 0) in one step
        let base = |k: usize, m: f32| mode_ratio_weight(k, m, 0.2).0; // no pull at 20 %
        for structure in [0.0, 0.1] {
            for k in 1..MODES {
                for i in 1..=10_000 {
                    let (m0, m1) = ((i - 1) as f32 / 10_000.0, i as f32 / 10_000.0);
                    let step = (mode_ratio_weight(k, m1, structure).0 - mode_ratio_weight(k, m0, structure).0).abs();
                    let moved = (base(k, m1) - base(k, m0)).abs();
                    assert!(step <= 3.0 * moved + 1e-3, "mode {k} at structure {structure}, material {m1}: step {step} vs {moved}");
                }
            }
        }
        // still a pull toward the harmonics
        assert!((soft_round(2.4) - 2.0).abs() < (2.4f32 - 2.0).abs() * 0.5);
        assert_eq!(soft_round(3.0), 3.0);
    }

    /// Material leaving String parks the waveguide; coming back must not replay the old strike.
    #[test]
    fn returning_to_string_does_not_replay_a_parked_waveguide() {
        let mut p = Params { exciter: 0, material: 0.0, life: 0.0, motion: 0.0, decay: 8.0, ..Params::default() };
        let mut v = ResVoice::new(48_000.0);
        v.note_on(48, 0.9, &p, 3);
        for _ in 0..4_800 {
            v.sample(&p, 1.0);
        }
        assert!(v.wg_buf.iter().any(|x| x.abs() > 1e-4), "the strike rings in the waveguide");
        p.material = 1.0;
        for _ in 0..9_600 {
            v.sample(&p, 1.0);
        }
        p.material = 0.0;
        // the smoothed Material walks back under 30 %: the first waveguide step starts clean
        let mut back = false;
        for _ in 0..48_000 {
            v.sample(&p, 1.0);
            if string_wg_mix(v.s_mat) > 1e-4 {
                back = true;
                break;
            }
        }
        assert!(back);
        let left = v.wg_buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(left < 1e-6, "the old strike is still in the delay line: {left}");
    }

    /// A Dust note retires after note-off whatever the polarity of its last grain.
    #[test]
    fn dust_voices_retire_after_note_off() {
        let p = Params { exciter: 3, decay: 0.08, life: 0.0, motion: 0.0, ..Params::default() };
        for seed in 0..40 {
            let mut v = ResVoice::new(48_000.0);
            v.note_on(60, 0.9, &p, seed);
            for _ in 0..9_600 {
                v.sample(&p, 1.0);
            }
            v.release();
            let done = (0..96_000).any(|_| {
                v.sample(&p, 1.0);
                v.spent()
            });
            assert!(done, "seed {seed}: the voice never retired (grain {})", v.dust_amp);
        }
    }

    /// Notes below the waveguide's 18 Hz floor keep their own pitch in the modal bank.
    #[test]
    fn very_low_notes_keep_their_pitch() {
        let p = Params { material: 0.25, life: 0.0, motion: 0.0, ..Params::default() };
        let coefficient = |key: u8| {
            let mut v = ResVoice::new(48_000.0);
            v.note_on(key, 0.9, &p, 1);
            v.modes[1].a1
        };
        assert_ne!(coefficient(10), coefficient(12), "keys 10 and 12 must not share a resonance");
    }

    #[test]
    fn keys_space_sleeps_after_fading_and_does_not_store_bypassed_audio() {
        for (sr, n) in [(44_100.0, 127), (96_000.0, 512)] {
            let mut fx = ChannelFx::for_keys(sr, n);
            let mut knobs = crate::rt::KeysKnobs { body: 0.3, ensemble: 0.2, ..Default::default() };
            let block = |fx: &mut ChannelFx, knobs, input| {
                fx.clear_input();
                fx.buf_l[..n].fill(input);
                fx.buf_r[..n].fill(input);
                fx.dirty = true;
                fx.process_keys(n, knobs, 120.0);
            };
            block(&mut fx, knobs, 0.2);
            assert!(!fx.keys_space_active);
            knobs.space = 0.6;
            for _ in 0..(sr as usize / n / 10) {
                block(&mut fx, knobs, 0.3);
            }
            knobs.space = 0.0;
            block(&mut fx, knobs, 0.0);
            assert!(fx.keys_space_active, "fade before bypassing");
            for _ in 0..(sr as usize / n / 2) {
                block(&mut fx, knobs, 0.0);
            }
            assert!(!fx.keys_space_active);
            block(&mut fx, knobs, 0.5);
            for _ in 0..(sr as usize / n / 12) {
                block(&mut fx, knobs, 0.0);
            }
            knobs.space = 0.5;
            for _ in 0..(sr as usize / n / 5) {
                block(&mut fx, knobs, 0.0);
                assert!(fx.buf_l[..n].iter().chain(&fx.buf_r[..n]).all(|s| s.abs() < 1e-6));
            }
        }
    }

    /// Space turned down while notes still feed the channel: the tail drains instead of parking
    /// in the reverb, so raising Space later does not replay it.
    #[test]
    fn space_turned_down_drains_its_tail() {
        let sr = 48_000.0;
        let n = 512;
        let mut fx = ChannelFx::new(sr, n);
        let mut p = Params { space: 1.0, ensemble: 0.0, ..Params::default() };
        // a loud burst into a big Space
        for b in 0..20 {
            fx.clear_input();
            for i in 0..n {
                fx.buf_l[i] = if b < 4 { ((i * 7919) % 97) as f32 / 48.0 - 1.0 } else { 0.0 };
                fx.buf_r[i] = fx.buf_l[i];
            }
            fx.dirty = true;
            fx.process(n, &p, 120.0);
        }
        // Space off while a (silent) note keeps feeding the channel for 10 s
        p.space = 0.0;
        for _ in 0..(10.0 * sr) as usize / n {
            fx.clear_input();
            fx.dirty = true;
            fx.process(n, &p, 120.0);
        }
        // Space back up with no new input: nothing of the old burst comes back
        p.space = 1.0;
        let mut peak = 0.0f32;
        for _ in 0..40 {
            fx.clear_input();
            fx.dirty = true;
            fx.process(n, &p, 120.0);
            peak = fx.buf_l[..n].iter().chain(&fx.buf_r[..n]).fold(peak, |m, x| m.max(x.abs()));
        }
        assert!(peak < 1e-3, "the parked tail replayed: peak {peak}");
    }

    #[test]
    fn ratios_are_sorted_and_anchored_at_fundamental() {
        for (m, table) in MATERIAL_RATIOS.iter().enumerate() {
            assert!((table[0] - 1.0).abs() < 1e-6, "material {m} must anchor mode 0 at 1.0");
            for k in 1..MODES {
                assert!(table[k] > table[k - 1], "material {m} mode {k} ({}) <= prev ({})", table[k], table[k - 1]);
            }
        }
    }

    #[test]
    fn higher_modes_decay_faster_than_lower_modes() {
        for mat in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for bright in [0.0, 0.5, 1.0] {
                let mut prev = f32::INFINITY;
                for k in 0..MODES {
                    let (r, _) = mode_ratio_weight(k, mat, 0.2);
                    let t60 = mode_t60(261.6256, r, 2.0, bright, mat);
                    assert!(t60 <= prev + 1e-6, "mat={mat} bright={bright} mode {k}: t60 {t60} > prev {prev}");
                    prev = t60;
                }
            }
        }
    }

    #[test]
    fn every_preset_passes_validation() {
        assert_eq!(PRESETS.len(), 24);
        for p in PRESETS {
            let res = check(
                p.exciter,
                p.hardness,
                p.grit,
                p.sustain,
                p.material,
                p.structure,
                p.position,
                p.brightness,
                p.decay,
                p.dynamics,
                p.motion,
                p.motion_target,
                p.life,
                p.ensemble,
                p.space,
            );
            assert!(res.is_ok(), "preset '{}' invalid: {res:?}", p.name);
        }
    }

    #[test]
    fn check_rejects_invalid_values() {
        assert!(check(4, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0, 1.0, 50.0, 0.0, 0, 0.0, 0.0, 0.0).is_err());
        assert!(check(0, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0, 1.0, 50.0, 0.0, 3, 0.0, 0.0, 0.0).is_err());
        assert!(check(0, 150.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0, 1.0, 50.0, 0.0, 0, 0.0, 0.0, 0.0).is_err());
        assert!(check(0, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0, 0.01, 50.0, 0.0, 0, 0.0, 0.0, 0.0).is_err());
        assert!(check(0, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0, f32::NAN, 50.0, 0.0, 0, 0.0, 0.0, 0.0).is_err());
    }
}
