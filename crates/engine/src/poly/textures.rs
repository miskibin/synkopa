//! The Hybrid's built-in textures: sounds that are not instruments (bowed metal and glass,
//! choir vowels, breath, wind, rain, vinyl dust, resampled pads, struck and knocked attacks),
//! rendered by the engine itself when a channel first needs one. Nothing to download and no
//! third-party recordings: every texture is a few seconds of modal, formant, additive or noise
//! synthesis with a fixed seed, so it renders the same everywhere.
//!
//! Pitched textures sound C4 (the sample layer plays them chromatically from there). A held
//! texture is a seamless loop (its last part crossfaded into its start), so a long note or a
//! frozen grain cloud never hears a seam; an attack is a one-shot. Every texture is levelled to
//! the same RMS, so switching one for another keeps the patch's level.

use std::f32::consts::{PI, TAU};

use serde::Serialize;

use crate::sources::Audio;

/// Sample rate the textures are rendered at.
pub const SR: u32 = 44_100;
/// Pitch of the pitched textures: C4.
const F0: f32 = 261.625_58;
/// RMS every texture is levelled to (−18 dBFS), its peak kept under −1 dBFS.
const RMS: f32 = 0.126;
/// Unpitched beds (wind, rain, vinyl, hiss) sit 10 dB lower: a bed under a patch, not its body.
const BED_GAIN: f32 = 0.316;
const PEAK: f32 = 0.891;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct TextureInfo {
    /// Stored as `tex:<id>` in a Hybrid's `instrument`.
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Loops while the key is held (a pad or bed); false for an attack (a one-shot).
    pub held: bool,
    /// Has a pitch (C4). A bed without one (rain, vinyl) still follows the key like a tape
    /// played faster or slower.
    pub pitched: bool,
}

pub const GROUPS: &[&str] = &["Metal & Glass", "Voices", "Air", "Pads", "Beds", "Attacks"];

const fn t(id: &'static str, name: &'static str, group: &'static str, held: bool, pitched: bool) -> TextureInfo {
    TextureInfo { id, name, group, held, pitched }
}

pub const TEXTURES: &[TextureInfo] = &[
    t("glass-rim", "Glass Rim", "Metal & Glass", true, true),
    t("bowed-bowl", "Bowed Bowl", "Metal & Glass", true, true),
    t("bowed-metal", "Bowed Metal", "Metal & Glass", true, true),
    t("gong-wash", "Gong Wash", "Metal & Glass", true, true),
    t("crystal", "Crystal Dust", "Metal & Glass", true, true),
    t("choir-oo", "Choir Oo", "Voices", true, true),
    t("choir-ah", "Choir Ah", "Voices", true, true),
    t("hum", "Hum", "Voices", true, true),
    t("breath-flute", "Breath Flute", "Air", true, true),
    t("wind", "Wind", "Air", true, false),
    t("hollow-air", "Hollow Air", "Air", true, true),
    t("warm-pad", "Warm Pad", "Pads", true, true),
    t("tape-pad", "Tape Pad", "Pads", true, true),
    t("fm-glass", "FM Glass", "Pads", true, true),
    t("bowed-strings", "Bowed Strings", "Pads", true, true),
    t("dark-drone", "Dark Drone", "Pads", true, true),
    t("vinyl", "Vinyl Dust", "Beds", true, false),
    t("felt", "Felt Thump", "Attacks", false, true),
    t("wood", "Wood Knock", "Attacks", false, true),
    t("glass-tap", "Glass Tap", "Attacks", false, true),
    t("metal-ping", "Metal Ping", "Attacks", false, true),
    t("breath-puff", "Breath Puff", "Attacks", false, true),
    t("pluck", "String Pluck", "Attacks", false, true),
    t("tine", "Tine", "Attacks", false, true),
];

/// Catalog id prefix of a texture in a Hybrid's `instrument`.
pub const PREFIX: &str = "tex:";

pub fn info(id: &str) -> Option<&'static TextureInfo> {
    TEXTURES.iter().find(|t| t.id == id)
}

/// The texture a Hybrid `instrument` names (`tex:<id>`), if it names one.
pub fn from_instrument(instrument: &str) -> Option<&'static TextureInfo> {
    instrument.strip_prefix(PREFIX).and_then(info)
}

// ---------------------------------------------------------------- tools

struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    /// −1..1.
    fn bi(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    /// 0..1.
    fn uni(&mut self) -> f32 {
        self.bi() * 0.5 + 0.5
    }
}

/// A two-pole resonator ringing at `hz` for `t60` seconds; driven by noise it is a bowed or
/// blown mode, by an impulse a struck one. Output gain is normalized so a mode's level does not
/// depend on its Q.
#[derive(Clone, Copy)]
struct Reso {
    a1: f32,
    a2: f32,
    g: f32,
    y1: f32,
    y2: f32,
}

impl Reso {
    fn new(hz: f32, t60: f32) -> Self {
        let w = TAU * hz / SR as f32;
        let r = (-6.91 / (t60.max(1e-3) * SR as f32)).exp();
        Self { a1: 2.0 * r * w.cos(), a2: -r * r, g: (1.0 - r * r) * 0.5, y1: 0.0, y2: 0.0 }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.g * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// One-pole low pass.
#[derive(Clone, Copy, Default)]
struct Lp(f32);

impl Lp {
    #[inline]
    fn tick(&mut self, x: f32, a: f32) -> f32 {
        self.0 += (x - self.0) * a;
        self.0
    }
}

fn lp_coef(hz: f32) -> f32 {
    1.0 - (-TAU * hz / SR as f32).exp()
}

/// A slow random wander in −1..1 (a new target every `period` seconds, smoothly approached).
struct Wander {
    v: f32,
    to: f32,
    left: u32,
    period: u32,
    a: f32,
    rng: Rng,
}

impl Wander {
    fn new(seed: u32, period_s: f32) -> Self {
        let period = (period_s * SR as f32) as u32;
        Self { v: 0.0, to: 0.0, left: 0, period: period.max(1), a: lp_coef(1.0 / period_s.max(0.01)), rng: Rng::new(seed) }
    }
    #[inline]
    fn tick(&mut self) -> f32 {
        if self.left == 0 {
            self.to = self.rng.bi();
            self.left = self.period;
        }
        self.left -= 1;
        self.v += (self.to - self.v) * self.a;
        self.v
    }
}

/// One cycle of a waveform from its harmonic amplitudes (`amp(n, hz)`), band-limited for a
/// fundamental up to `top_hz`.
fn cycle(len: usize, f0: f32, top_hz: f32, amp: impl Fn(usize, f32) -> f32) -> Vec<f32> {
    let n_max = ((SR as f32 * 0.45) / top_hz).floor().max(1.0) as usize;
    let mut t = vec![0f32; len + 1];
    for n in 1..=n_max {
        let a = amp(n, f0 * n as f32);
        if a.abs() < 1e-5 {
            continue;
        }
        for (i, s) in t.iter_mut().enumerate().take(len) {
            *s += a * (TAU * n as f32 * i as f32 / len as f32).sin();
        }
    }
    t[len] = t[0];
    let pk = t.iter().fold(0f32, |m, &x| m.max(x.abs())).max(1e-9);
    t.iter_mut().for_each(|x| *x /= pk);
    t
}

#[inline]
fn read(t: &[f32], ph: f32) -> f32 {
    let len = t.len() - 1;
    let x = ph * len as f32;
    let i = (x as usize).min(len - 1);
    let f = x - i as f32;
    t[i] + (t[i + 1] - t[i]) * f
}

/// Spectral envelope of a vowel: Lorentzian formants (centre Hz, bandwidth Hz, level).
fn formant_env(f: f32, fm: &[(f32, f32, f32)]) -> f32 {
    fm.iter().map(|&(c, b, a)| a / (1.0 + ((f - c) / (b * 0.5)).powi(2))).sum()
}

/// `n` frames of stereo silence.
fn stereo(n: usize) -> (Vec<f32>, Vec<f32>) {
    (vec![0.0; n], vec![0.0; n])
}

/// Turns `held` seconds plus a crossfade tail into a seamless loop of `held` seconds: the tail
/// fades out over the start while the start fades in (equal power).
fn seamless(mut l: Vec<f32>, mut r: Vec<f32>, n: usize) -> (Vec<f32>, Vec<f32>) {
    let xf = l.len() - n;
    for i in 0..xf {
        let x = (i as f32 + 0.5) / xf as f32;
        let (gi, go) = ((x * PI * 0.5).sin(), (x * PI * 0.5).cos());
        l[i] = l[i] * gi + l[n + i] * go;
        r[i] = r[i] * gi + r[n + i] * go;
    }
    l.truncate(n);
    r.truncate(n);
    (l, r)
}

/// Levels a texture to [`RMS`] with its peak under [`PEAK`], and fades a one-shot's end.
fn level(l: &mut [f32], r: &mut [f32], one_shot: bool, gain: f32) {
    // a one-shot is levelled on its first second (its attack and body, not its tail)
    let m = if one_shot { l.len().min(SR as usize) } else { l.len() };
    let e: f64 = l[..m].iter().chain(r[..m].iter()).map(|&x| (x as f64) * (x as f64)).sum::<f64>() / (2 * m.max(1)) as f64;
    let rms = (e.sqrt() as f32).max(1e-9);
    let pk = l.iter().chain(r.iter()).fold(0f32, |a, &x| a.max(x.abs())).max(1e-9);
    let g = (RMS * gain / rms).min(PEAK / pk);
    l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= g);
    if one_shot {
        let f = (0.05 * SR as f32) as usize;
        let n = l.len();
        for i in 0..f.min(n) {
            let g = i as f32 / f as f32;
            l[n - 1 - i] *= g;
            r[n - 1 - i] *= g;
        }
    }
}

// ---------------------------------------------------------------- renderers

/// Modes driven by bowing noise (each mode its own band of the noise, so it sings rather than
/// rings) plus a pure partial set for the stable tone; `beat` splits each pure partial in two
/// that beat (a singing bowl's wobble).
fn bowed(n: usize, seed: u32, ratios: &[f32], t60: f32, tone: f32, beat: f32, bow: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = stereo(n);
    let mut rng = Rng::new(seed);
    for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
        let mut nr = Rng::new(seed.wrapping_mul(31).wrapping_add(side as u32 * 7919 + 1));
        let mut modes: Vec<(Reso, f32)> = ratios
            .iter()
            .enumerate()
            .map(|(k, &q)| (Reso::new(F0 * q, t60 / (1.0 + k as f32 * 0.35)), 1.0 / (1.0 + k as f32 * 0.6)))
            .collect();
        let mut press = Wander::new(seed ^ (side as u32 + 3), 0.7);
        let mut lp = Lp::default();
        let a = lp_coef(5000.0);
        let ph0: Vec<f32> = ratios.iter().map(|_| rng.uni()).collect();
        for (i, o) in out.iter_mut().enumerate() {
            let p = 0.75 + 0.25 * press.tick();
            let x = lp.tick(nr.bi(), a) * p;
            let mut s = 0.0;
            for (m, g) in modes.iter_mut() {
                s += m.tick(x) * *g;
            }
            let tt = i as f32 / SR as f32;
            let mut pure = 0.0;
            for (k, &q) in ratios.iter().enumerate() {
                let f = F0 * q;
                let g = tone / (1.0 + k as f32 * 1.2);
                let d = if side == 0 { -beat } else { beat } * (1.0 + k as f32 * 0.4);
                pure += g * ((TAU * (f + d * 0.5) * tt + ph0[k] * TAU).sin() + (TAU * (f - d * 0.5) * tt).sin()) * 0.5;
            }
            *o = s * bow * 40.0 + pure;
        }
    }
    (l, r)
}

/// A vowel sung by an ensemble: each voice reads one formant-shaped cycle (the formants are
/// fixed in Hz, like a throat) with its own detune, vibrato, drift and breath.
fn choir(n: usize, seed: u32, fm: &[(f32, f32, f32)], voices: usize, tilt: f32, breath: f32) -> (Vec<f32>, Vec<f32>) {
    let table = cycle(4096, F0, F0 * 1.06, |k, hz| formant_env(hz, fm) / (k as f32).powf(tilt));
    let (mut l, mut r) = stereo(n);
    let mut rng = Rng::new(seed);
    for v in 0..voices {
        let det = rng.bi() * 0.10; // semitones
        let vib_hz = 4.4 + rng.uni() * 1.6;
        let vib_d = 0.03 + rng.uni() * 0.05;
        let vib_ph = rng.uni() * TAU;
        let pan = (v as f32 / (voices - 1).max(1) as f32) * 2.0 - 1.0;
        let (gl, gr) = (((pan * 0.7 + 1.0) * PI * 0.25).cos(), ((pan * 0.7 + 1.0) * PI * 0.25).sin());
        let mut drift = Wander::new(seed.wrapping_add(v as u32 * 101), 0.9);
        let mut swell = Wander::new(seed.wrapping_add(v as u32 * 211 + 5), 1.6);
        let mut ph = rng.uni();
        for i in 0..n {
            let tt = i as f32 / SR as f32;
            let st = det + vib_d * (TAU * vib_hz * tt + vib_ph).sin() + 0.06 * drift.tick();
            ph += F0 * (st / 12.0).exp2() / SR as f32;
            ph -= ph.floor();
            let s = read(&table, ph) * (0.8 + 0.2 * swell.tick());
            l[i] += s * gl;
            r[i] += s * gr;
        }
    }
    if breath > 0.0 {
        for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
            let mut nr = Rng::new(seed ^ (0xBEEF + side as u32));
            let mut rs: Vec<Reso> = fm.iter().map(|&(c, b, _)| Reso::new(c, 1.5 / b.max(1.0))).collect();
            for o in out.iter_mut() {
                let x = nr.bi();
                let s: f32 = rs.iter_mut().zip(fm.iter()).map(|(f, &(_, _, a))| f.tick(x) * a).sum();
                *o += s * breath;
            }
        }
    }
    (l, r)
}

/// Band-limited saws (or any harmonic recipe) in an ensemble, through a slowly moving low pass.
#[allow(clippy::too_many_arguments)]
fn ensemble(
    n: usize,
    seed: u32,
    voices: usize,
    detune: f32,
    amp: impl Fn(usize) -> f32,
    cutoff: f32,
    sweep: f32,
    vibrato: f32,
) -> (Vec<f32>, Vec<f32>) {
    let table = cycle(4096, F0, F0 * 1.08, |k, _| amp(k));
    let (mut l, mut r) = stereo(n);
    let mut rng = Rng::new(seed);
    for v in 0..voices {
        let off = if voices == 1 { 0.0 } else { (v as f32 / (voices - 1) as f32) * 2.0 - 1.0 };
        let det = off * detune + rng.bi() * detune * 0.15;
        let pan = off * 0.8;
        let (gl, gr) = (((pan + 1.0) * PI * 0.25).cos(), ((pan + 1.0) * PI * 0.25).sin());
        let vib_hz = 4.5 + rng.uni();
        let vib_ph = rng.uni() * TAU;
        let mut ph = rng.uni();
        for i in 0..n {
            let tt = i as f32 / SR as f32;
            let st = det + vibrato * (TAU * vib_hz * tt + vib_ph).sin();
            ph += F0 * (st / 12.0).exp2() / SR as f32;
            ph -= ph.floor();
            let s = read(&table, ph);
            l[i] += s * gl;
            r[i] += s * gr;
        }
    }
    let mut sw = Wander::new(seed ^ 0x55, 1.8);
    let (mut fl, mut fr) = ([Lp::default(); 2], [Lp::default(); 2]);
    for i in 0..n {
        let a = lp_coef(cutoff * (sweep * sw.tick()).exp2());
        let (x, y) = (fl[0].tick(l[i], a), fr[0].tick(r[i], a));
        l[i] = fl[1].tick(x, a);
        r[i] = fr[1].tick(y, a);
    }
    (l, r)
}

/// Struck modes: an impulse into resonators of the given ratios (ratio, decay s, level).
fn struck(n: usize, seed: u32, modes: &[(f32, f32, f32)], click: f32, click_hz: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = stereo(n);
    for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
        let mut rs: Vec<(Reso, f32)> =
            modes.iter().map(|&(q, t60, a)| (Reso::new(F0 * q * (1.0 + 0.0007 * side as f32), t60), a)).collect();
        let mut nr = Rng::new(seed + side as u32);
        let mut lp = Lp::default();
        let a = lp_coef(click_hz);
        let hit = (0.004 * SR as f32) as usize;
        for (i, o) in out.iter_mut().enumerate() {
            let ex = if i < hit { (1.0 - i as f32 / hit as f32).powi(2) * (0.6 + 0.4 * nr.bi()) } else { 0.0 };
            let mut s = 0.0;
            for (m, g) in rs.iter_mut() {
                s += m.tick(ex) * *g;
            }
            let c = if i < hit * 3 { lp.tick(nr.bi(), a) * (1.0 - i as f32 / (hit * 3) as f32) * click } else { 0.0 };
            *o = s * 60.0 + c;
        }
    }
    (l, r)
}

/// Noise through slowly moving band passes (wind, whisper).
fn noise_bands(n: usize, seed: u32, bands: &[(f32, f32, f32)], sweep: f32, period: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = stereo(n);
    for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
        let mut nr = Rng::new(seed.wrapping_mul(7) + side as u32 * 13 + 1);
        let mut w = Wander::new(seed + side as u32 * 3 + 9, period);
        let mut gust = Wander::new(seed + side as u32 * 5 + 11, period * 1.7);
        let mut rs: Vec<Reso> = bands.iter().map(|&(c, q, _)| Reso::new(c, q)).collect();
        for (i, o) in out.iter_mut().enumerate() {
            if i % 64 == 0 {
                let m = (sweep * w.tick()).exp2();
                for (k, &(c, q, _)) in bands.iter().enumerate() {
                    let mut nrz = Reso::new(c * m, q);
                    nrz.y1 = rs[k].y1;
                    nrz.y2 = rs[k].y2;
                    rs[k] = nrz;
                }
            }
            let x = nr.bi();
            let g = 0.7 + 0.3 * gust.tick();
            *o = rs.iter_mut().zip(bands.iter()).map(|(f, &(_, _, a))| f.tick(x) * a).sum::<f32>() * g;
        }
    }
    (l, r)
}

fn render_raw(id: &str, n: usize, seed: u32) -> Option<(Vec<f32>, Vec<f32>)> {
    Some(match id {
        "glass-rim" => bowed(n, seed, &[1.0, 2.32, 4.25, 6.63, 9.38], 2.5, 0.55, 0.35, 1.0),
        "bowed-bowl" => bowed(n, seed, &[1.0, 2.76, 5.40, 8.93], 3.5, 0.7, 1.6, 0.7),
        "bowed-metal" => bowed(n, seed, &[1.0, 1.59, 2.14, 2.30, 2.65, 2.92, 3.16, 3.50, 4.15, 5.06], 1.6, 0.18, 0.9, 1.4),
        "gong-wash" => {
            let mut rng = Rng::new(seed);
            let ratios: Vec<f32> = (0..18).map(|k| 0.5 + k as f32 * 0.61 + rng.uni() * 0.4).collect();
            let (mut l, mut r) = bowed(n, seed, &ratios, 2.2, 0.0, 0.0, 1.6);
            // the wash breathes: a slow swell over the whole
            let mut w = Wander::new(seed ^ 77, 1.3);
            for i in 0..n {
                let g = 0.75 + 0.25 * w.tick();
                l[i] *= g;
                r[i] *= g;
            }
            (l, r)
        }
        "crystal" => {
            // high harmonic partials (octaves and fifths) that twinkle in and out
            let (mut l, mut r) = stereo(n);
            let mut rng = Rng::new(seed);
            for k in 0..14 {
                let q = [2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0][k % 7] * if k >= 7 { 1.0015 } else { 1.0 };
                let pan = rng.bi();
                let (gl, gr) = (((pan + 1.0) * PI * 0.25).cos(), ((pan + 1.0) * PI * 0.25).sin());
                let mut tw = Wander::new(seed + k as u32 * 17, 0.35 + rng.uni() * 0.5);
                let ph = rng.uni() * TAU;
                let a = 1.0 / (1.0 + k as f32 * 0.25);
                for i in 0..n {
                    let e = tw.tick().max(0.0).powi(2);
                    let s = (TAU * F0 * q * i as f32 / SR as f32 + ph).sin() * e * a;
                    l[i] += s * gl;
                    r[i] += s * gr;
                }
            }
            (l, r)
        }
        "choir-oo" => choir(n, seed, &[(300.0, 70.0, 1.0), (870.0, 90.0, 0.30), (2240.0, 130.0, 0.07)], 8, 0.9, 0.0025),
        "choir-ah" => {
            choir(n, seed, &[(750.0, 90.0, 1.0), (1180.0, 110.0, 0.55), (2600.0, 160.0, 0.22), (3300.0, 200.0, 0.1)], 8, 0.9, 0.0025)
        }
        "hum" => choir(n, seed, &[(250.0, 60.0, 1.0), (1100.0, 120.0, 0.05), (2300.0, 200.0, 0.015)], 5, 1.3, 0.0),
        "breath-flute" => {
            // a soft flute: a near-sine tone with blown noise in its harmonics and some air on top
            let (mut l, mut r) =
                ensemble(n, seed, 1, 0.0, |k| [1.0, 0.18, 0.07, 0.03][(k - 1).min(3)] * (k <= 4) as u8 as f32, 6000.0, 0.0, 0.05);
            for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
                let mut nr = Rng::new(seed ^ (side as u32 + 40));
                let mut h1 = Reso::new(F0, 0.12);
                let mut h2 = Reso::new(F0 * 2.0, 0.08);
                let mut air = Lp::default();
                let mut prev = 0.0;
                let a = lp_coef(7000.0);
                let mut br = Wander::new(seed + 3 + side as u32, 0.8);
                for o in out.iter_mut() {
                    let x = nr.bi();
                    let hp = air.tick(x, a);
                    let hiss = hp - prev;
                    prev = hp;
                    let g = 0.8 + 0.2 * br.tick();
                    *o += (h1.tick(x) * 25.0 + h2.tick(x) * 12.0) * g + hiss * 0.05 * g;
                }
            }
            (l, r)
        }
        "wind" => noise_bands(n, seed, &[(420.0, 0.012, 1.0), (900.0, 0.009, 0.6), (1900.0, 0.006, 0.3)], 1.1, 1.4),
        "hollow-air" => {
            // pitched air: noise through the harmonics of C4, like blowing across a bottle
            let bands: Vec<(f32, f32, f32)> = (1..=6).map(|k| (F0 * k as f32, 0.25, 1.0 / k as f32)).collect();
            noise_bands(n, seed, &bands, 0.0, 1.0)
        }
        "warm-pad" => ensemble(n, seed, 7, 0.18, |k| 1.0 / k as f32, 1600.0, 0.6, 0.03),
        "tape-pad" => {
            let (mut l, mut r) = ensemble(n, seed, 3, 0.08, |k| if k % 2 == 1 { 1.0 / k as f32 } else { 0.5 / k as f32 }, 1100.0, 0.4, 0.0);
            // wow (0.5 Hz, three cycles a loop, ±0.25 % in pitch), soft tape saturation and hiss
            let mut nr = Rng::new(seed ^ 9);
            let mut hl = Lp::default();
            let a = lp_coef(4500.0);
            const WOW_HZ: f32 = 0.5;
            let depth = 0.0025 * SR as f32 / (TAU * WOW_HZ);
            let wow = |i: usize| i as f32 + depth * (TAU * WOW_HZ * i as f32 / SR as f32).sin();
            let src_l = l.clone();
            let src_r = r.clone();
            for i in 0..n {
                let p = wow(i).clamp(0.0, (n - 2) as f32);
                let j = p as usize;
                let f = p - j as f32;
                let (a0, b0) = (src_l[j] + (src_l[j + 1] - src_l[j]) * f, src_r[j] + (src_r[j + 1] - src_r[j]) * f);
                let h = hl.tick(nr.bi(), a) * 0.02;
                l[i] = (a0 * 1.6).tanh() + h;
                r[i] = (b0 * 1.6).tanh() + h;
            }
            (l, r)
        }
        "fm-glass" => {
            let (mut l, mut r) = stereo(n);
            let mut idx = Wander::new(seed, 1.2);
            for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
                let d = if side == 0 { 0.9997 } else { 1.0003 };
                let mut pc = 0f32;
                let mut pm = 0f32;
                for o in out.iter_mut() {
                    let ix = 1.3 + 1.0 * idx.tick();
                    pm += F0 * 3.5 * d / SR as f32;
                    pm -= pm.floor();
                    pc += F0 * d / SR as f32;
                    pc -= pc.floor();
                    *o = (TAU * pc + ix * (TAU * pm).sin()).sin();
                }
            }
            (l, r)
        }
        "bowed-strings" => {
            let (mut l, mut r) = ensemble(n, seed, 9, 0.12, |k| 1.0 / k as f32, 3200.0, 0.25, 0.12);
            // body resonances of a string section
            for out in [&mut l, &mut r] {
                let mut b: Vec<Reso> = [(290.0, 0.03), (550.0, 0.02), (2900.0, 0.01)].iter().map(|&(f, q)| Reso::new(f, q)).collect();
                for o in out.iter_mut() {
                    let x = *o;
                    *o = x * 0.6 + b.iter_mut().map(|f| f.tick(x)).sum::<f32>() * 25.0;
                }
            }
            (l, r)
        }
        "dark-drone" => {
            let (mut l, mut r) = ensemble(n, seed, 4, 0.06, |k| if k <= 3 { 1.0 / k as f32 } else { 0.0 }, 900.0, 0.3, 0.0);
            // a sub an octave down and a rumble
            let mut nr = Rng::new(seed ^ 3);
            let mut rb = Reso::new(F0 * 0.5, 0.06);
            for i in 0..n {
                let s = (TAU * F0 * 0.5 * i as f32 / SR as f32).sin() * 0.5 + rb.tick(nr.bi()) * 20.0;
                l[i] += s;
                r[i] += s;
            }
            (l, r)
        }
        "vinyl" => {
            let (mut l, mut r) = stereo(n);
            let mut nr = Rng::new(seed);
            let (mut hl, mut hr) = (Lp::default(), Lp::default());
            let a = lp_coef(2500.0);
            let mut rum = Lp::default();
            for i in 0..n {
                let pop = if nr.uni() > 0.99955 { nr.bi() * 0.9 } else { 0.0 };
                let tick = if nr.uni() > 0.996 { nr.bi() * 0.25 } else { 0.0 };
                let rumble = rum.tick(nr.bi(), lp_coef(40.0)) * 3.0;
                l[i] = hl.tick(nr.bi(), a) * 0.05 + pop + tick + rumble;
                r[i] = hr.tick(nr.bi(), a) * 0.05 + pop * 0.8 + tick + rumble;
            }
            (l, r)
        }
        "felt" => {
            // a felt hammer: a low thump that drops in pitch into the note, soft noise on top
            let (mut l, mut r) = struck(n, seed, &[(1.0, 0.45, 1.0), (2.0, 0.25, 0.35), (3.0, 0.15, 0.12)], 0.06, 900.0);
            let mut ph = 0f32;
            for i in 0..n {
                let tt = i as f32 / SR as f32;
                let f = F0 * 0.5 * (1.0 + 1.5 * (-tt * 40.0).exp());
                ph += f / SR as f32;
                let s = (TAU * ph).sin() * (-tt * 14.0).exp() * 0.5;
                l[i] += s;
                r[i] += s;
            }
            (l, r)
        }
        "wood" => struck(n, seed, &[(1.0, 0.35, 1.0), (3.92, 0.12, 0.45), (9.2, 0.05, 0.2)], 0.25, 3000.0),
        "glass-tap" => struck(n, seed, &[(1.0, 1.6, 1.0), (2.32, 1.1, 0.6), (4.25, 0.7, 0.35), (6.63, 0.4, 0.2)], 0.1, 6000.0),
        "metal-ping" => {
            struck(n, seed, &[(1.0, 2.6, 1.0), (2.756, 1.8, 0.55), (5.404, 1.1, 0.35), (8.933, 0.7, 0.2), (13.34, 0.4, 0.1)], 0.08, 5000.0)
        }
        "tine" => struck(n, seed, &[(1.0, 2.2, 1.0), (5.92, 0.25, 0.4), (14.6, 0.06, 0.15)], 0.03, 4000.0),
        "breath-puff" => {
            let (mut l, mut r) = stereo(n);
            for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
                let mut nr = Rng::new(seed + side as u32);
                let mut h1 = Reso::new(F0, 0.2);
                let mut h2 = Reso::new(F0 * 2.0, 0.12);
                let mut hp = Lp::default();
                for (i, o) in out.iter_mut().enumerate() {
                    let tt = i as f32 / SR as f32;
                    let env = (tt / 0.03).min(1.0) * (-(tt - 0.03).max(0.0) * 6.0).exp();
                    let x = nr.bi() * env;
                    let air = x - hp.tick(x, lp_coef(2000.0));
                    *o = h1.tick(x) * 30.0 + h2.tick(x) * 15.0 + air * 0.3;
                }
            }
            (l, r)
        }
        "pluck" => {
            // Karplus-Strong at C4 with a soft pick
            let (mut l, mut r) = stereo(n);
            for (side, out) in [&mut l, &mut r].into_iter().enumerate() {
                let p = SR as f32 / (F0 * (1.0 + side as f32 * 0.0008));
                let len = p.floor() as usize;
                let frac = p - len as f32;
                let mut nr = Rng::new(seed + side as u32);
                let mut buf: Vec<f32> = (0..len + 1).map(|_| nr.bi()).collect();
                let mut lp = Lp::default();
                for (k, b) in buf.iter_mut().enumerate() {
                    *b = lp.tick(*b, 0.5) * (k as f32 / len as f32 * PI).sin();
                }
                let mut prev = 0f32;
                for (w, o) in out.iter_mut().enumerate() {
                    let a = buf[w % (len + 1)];
                    let b = buf[(w + 1) % (len + 1)];
                    let s = a + (b - a) * frac;
                    let y = 0.4985 * (s + prev);
                    prev = s;
                    buf[w % (len + 1)] = y;
                    *o = y;
                }
            }
            (l, r)
        }
        _ => return None,
    })
}

/// Seconds of each held texture's loop and of each attack.
const HELD_S: f32 = 6.0;
const XFADE_S: f32 = 1.0;
const ATTACK_S: f32 = 3.0;

/// Renders texture `id` (without the `tex:` prefix): stereo at [`SR`], levelled, looping
/// seamlessly when it is held. Takes some tens of milliseconds; call it off the audio thread.
pub fn render(id: &str) -> Option<Audio> {
    let info = info(id)?;
    let seed = id.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let (mut l, mut r) = if info.held {
        let n = (HELD_S * SR as f32) as usize;
        let (l, r) = render_raw(id, n + (XFADE_S * SR as f32) as usize, seed)?;
        seamless(l, r, n)
    } else {
        render_raw(id, (ATTACK_S * SR as f32) as usize, seed)?
    };
    level(&mut l, &mut r, !info.held, if info.held && !info.pitched { BED_GAIN } else { 1.0 });
    let data: Vec<f32> = l.iter().zip(r.iter()).flat_map(|(&a, &b)| [a, b]).collect();
    Some(Audio::from_stereo(data, SR, 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn every_texture_renders_levelled_and_finite() {
        let mut ids: Vec<&str> = TEXTURES.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), TEXTURES.len(), "duplicate texture ids");
        for t in TEXTURES {
            assert!(GROUPS.contains(&t.group), "{}: group {}", t.id, t.group);
            let a = render(t.id).unwrap_or_else(|| panic!("{} does not render", t.id));
            let d = a.content();
            assert!(d.iter().all(|x| x.is_finite()), "{}: not finite", t.id);
            let pk = d.iter().fold(0f32, |m, &x| m.max(x.abs()));
            assert!(pk <= PEAK + 1e-3, "{}: peak {pk}", t.id);
            let m = if t.held { d.len() } else { (SR as usize * 2).min(d.len()) };
            let level = rms(&d[..m]);
            let floor = if t.held && !t.pitched { 0.03 * BED_GAIN } else { 0.03 };
            assert!(level > floor, "{}: too quiet ({level})", t.id);
        }
    }

    #[test]
    fn held_textures_loop_without_a_seam() {
        for t in TEXTURES.iter().filter(|t| t.held) {
            let a = render(t.id).unwrap();
            let d = a.content();
            let n = d.len() / 2;
            // the jump from the last frame to the first is no bigger than the signal's own steps
            let step = |i: usize, j: usize| (d[i * 2] - d[j * 2]).abs();
            let wrap = step(n - 1, 0);
            let typical = (1..n).map(|i| step(i - 1, i)).fold(0f32, f32::max);
            assert!(wrap <= typical * 1.05 + 1e-4, "{}: seam {wrap} vs largest step {typical}", t.id);
        }
    }

    #[test]
    fn renders_are_deterministic() {
        let a = render("choir-oo").unwrap();
        let b = render("choir-oo").unwrap();
        assert_eq!(a.content(), b.content());
    }
}
