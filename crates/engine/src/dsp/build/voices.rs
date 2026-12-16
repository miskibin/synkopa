//! Build's own sound generators: the noise sweep, the riser tone, the roll hits and the drop
//! hits. All synthesized (no samples, so nothing to license), all allocation-free after
//! `prepare`, all sample-rate independent (times are in seconds, pitches in Hz).

use std::f32::consts::{PI, TAU};

use super::super::flush;
pub use crate::dsp::shared::noise::{Pink, Rng};
pub use crate::dsp::shared::svf::{Svf, SvfCoefs};

// ---------------------------------------------------------------- building blocks

/// A per-sample decay factor that falls 60 dB in `t60` seconds.
#[inline]
pub fn decay_k(t60: f32, sr: f32) -> f32 {
    (-6.907_755 / (t60.max(1e-4) * sr)).exp()
}

/// PolyBLEP residual for a saw with phase `t` (0..1) and increment `dt`.
#[inline]
fn blep(t: f32, dt: f32) -> f32 {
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

// ---------------------------------------------------------------- noise sweep

/// Air's noise: white or pink, stereo (independent per side), through a band-pass whose
/// centre climbs with the build.
pub struct NoiseSweep {
    rng: [Rng; 2],
    pink: [Pink; 2],
    bp: [Svf; 2],
    c: SvfCoefs,
}

impl Default for NoiseSweep {
    fn default() -> Self {
        NoiseSweep {
            rng: [Rng::new(0x1234_5678), Rng::new(0x9E37_79B9)],
            pink: [Pink::default(); 2],
            bp: [Svf::default(); 2],
            c: SvfCoefs::default(),
        }
    }
}

impl NoiseSweep {
    /// Centre frequency (Hz) for the next samples; call at control rate.
    pub fn set(&mut self, fc: f32, sr: f32) {
        self.c = SvfCoefs::new(fc, 0.9, sr);
    }
    #[inline]
    pub fn tick(&mut self, pink: bool) -> (f32, f32) {
        let mut out = [0.0; 2];
        for (ch, o) in out.iter_mut().enumerate() {
            let w = self.rng[ch].white();
            let n = if pink { self.pink[ch].next(w) * 2.0 } else { w };
            // the band-pass at Q 0.9 keeps about a third of white noise's level: make up for it
            *o = self.bp[ch].tick(&self.c, n).1 * 1.6;
        }
        (out[0], out[1])
    }
    pub fn reset(&mut self) {
        *self = NoiseSweep::default();
    }
}

// ---------------------------------------------------------------- riser tone

pub const SAW: usize = 0;
pub const SUPERSAW: usize = 1;
pub const SHEPARD: usize = 2;

const SUPER_CENTS: [f32; 5] = [-18.0, -7.0, 0.0, 7.0, 18.0];
const SUPER_PAN: [f32; 5] = [-0.8, -0.4, 0.0, 0.4, 0.8];
/// Lowest Shepard voice (Hz); six octave-spaced voices span up to 64× this.
const SHEPARD_LOW: f32 = 55.0;
const SHEPARD_VOICES: usize = 6;

/// Air's riser tone: one saw, five detuned saws spread in stereo, or a Shepard tone (six
/// octave-spaced sines that fade in at the bottom and out at the top, so the rise never ends).
pub struct Riser {
    phase: [f32; 6],
    dt: [f32; 6],
    gain: [f32; 6],
    lp: [f32; 2],
    k_lp: f32,
    mode: usize,
}

impl Default for Riser {
    fn default() -> Self {
        // spread start phases so the stacked saws don't start as one spike
        Riser { phase: [0.0, 0.31, 0.67, 0.13, 0.89, 0.47], dt: [0.0; 6], gain: [0.0; 6], lp: [0.0; 2], k_lp: 0.5, mode: SUPERSAW }
    }
}

impl Riser {
    pub fn prepare(&mut self, sr: f32) {
        // a gentle low-pass takes the fizz off the saws
        self.k_lp = 1.0 - (-TAU * 7000f32.min(0.45 * sr) / sr).exp();
    }

    /// Pitch for the next samples: `base_hz` is the saw's pitch; for the Shepard tone,
    /// `climb_oct` is how far the endless rise has gone, in octaves. Control rate.
    pub fn set(&mut self, mode: usize, base_hz: f32, climb_oct: f32, sr: f32) {
        self.mode = mode;
        let nyq = 0.45 * sr;
        match mode {
            SAW => {
                self.dt[0] = base_hz.min(nyq) / sr;
                self.gain[0] = 1.0;
            }
            SUPERSAW => {
                for (dt, cents) in self.dt.iter_mut().zip(SUPER_CENTS) {
                    *dt = (base_hz * 2f32.powf(cents / 1200.0)).min(nyq) / sr;
                }
            }
            _ => {
                let mut sum = 0.0;
                for v in 0..SHEPARD_VOICES {
                    let pos = (v as f32 + climb_oct).rem_euclid(SHEPARD_VOICES as f32);
                    self.dt[v] = (SHEPARD_LOW * 2f32.powf(pos)).min(nyq) / sr;
                    let w = (PI * pos / SHEPARD_VOICES as f32).sin();
                    self.gain[v] = w * w;
                    sum += self.gain[v];
                }
                // keep the level steady as voices hand over
                let n = if sum > 0.0 { 1.6 / sum } else { 0.0 };
                for g in self.gain.iter_mut().take(SHEPARD_VOICES) {
                    *g *= n;
                }
            }
        }
    }

    #[inline]
    pub fn tick(&mut self) -> (f32, f32) {
        let (mut l, mut r) = (0.0, 0.0);
        match self.mode {
            SAW => {
                let s = self.saw(0);
                l = s;
                r = s;
            }
            SUPERSAW => {
                for (v, pan) in SUPER_PAN.into_iter().enumerate() {
                    let s = self.saw(v) * 0.45;
                    l += s * (0.5 * (1.0 - pan)).sqrt();
                    r += s * (0.5 * (1.0 + pan)).sqrt();
                }
            }
            _ => {
                for v in 0..SHEPARD_VOICES {
                    let s = (TAU * self.phase[v]).sin() * self.gain[v];
                    self.phase[v] = (self.phase[v] + self.dt[v]).fract();
                    l += s * 0.5;
                    r += s * 0.5;
                }
            }
        }
        self.lp[0] = flush(self.lp[0] + (l - self.lp[0]) * self.k_lp);
        self.lp[1] = flush(self.lp[1] + (r - self.lp[1]) * self.k_lp);
        (self.lp[0], self.lp[1])
    }

    #[inline]
    fn saw(&mut self, v: usize) -> f32 {
        let t = self.phase[v];
        let dt = self.dt[v];
        let s = 2.0 * t - 1.0 - blep(t, dt);
        self.phase[v] = (t + dt).fract();
        s
    }

    pub fn reset(&mut self) {
        let k_lp = self.k_lp;
        *self = Riser { k_lp, ..Riser::default() };
    }
}

// ---------------------------------------------------------------- roll hits

pub const SNARE: usize = 0;
pub const CLAP: usize = 1;
pub const TICK: usize = 2;
pub const RIM: usize = 3;

/// Simultaneous roll hits. A hit is never cut: its length is held under `ROLL_VOICES` steps
/// (see [`RollVoice::start`]), so the voice a new hit takes has already died away.
pub const ROLL_VOICES: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct RollVoice {
    on: bool,
    kind: usize,
    t: u32,
    vel: f32,
    // tonal body: two sines with a quick pitch drop
    f: [f32; 2],
    ph: [f32; 2],
    env_b: f32,
    k_b: f32,
    // noise part
    env_n: f32,
    k_n: f32,
    flt: Svf,
    c: SvfCoefs,
    rng: Rng,
    /// samples after which the voice is silent (-60 dB) and frees itself
    life: u32,
}

impl Default for RollVoice {
    fn default() -> Self {
        RollVoice {
            on: false,
            kind: SNARE,
            t: 0,
            vel: 0.0,
            f: [0.0; 2],
            ph: [0.0; 2],
            env_b: 0.0,
            k_b: 0.0,
            env_n: 0.0,
            k_n: 0.0,
            flt: Svf::default(),
            c: SvfCoefs::default(),
            rng: Rng::new(0xA5A5_1234),
            life: 0,
        }
    }
}

impl RollVoice {
    /// Starts a hit: `vel` 0..1, `ratio` the pitch factor, `decay` its noise decay (s, -60 dB),
    /// which the caller keeps below the time until this voice is needed again.
    pub fn start(&mut self, kind: usize, vel: f32, ratio: f32, decay: f32, seed: u32, sr: f32) {
        self.on = true;
        self.kind = kind;
        self.t = 0;
        self.vel = vel;
        self.ph = [0.0; 2];
        self.flt.reset();
        self.rng = Rng::new(seed);
        let (body, noise) = match kind {
            SNARE => {
                self.f = [185.0 * ratio, 330.0 * ratio];
                self.c = SvfCoefs::new(1800.0 * ratio, 0.6, sr);
                (decay.min(0.12), decay)
            }
            CLAP => {
                self.f = [0.0; 2];
                self.c = SvfCoefs::new(1150.0 * ratio, 1.4, sr);
                (0.0, decay)
            }
            TICK => {
                self.f = [0.0; 2];
                self.c = SvfCoefs::new(7000.0 * ratio, 0.7, sr);
                (0.0, (decay * 0.25).max(0.012))
            }
            _ => {
                self.f = [1700.0 * ratio, 0.0];
                self.c = SvfCoefs::new(2500.0 * ratio, 2.0, sr);
                (0.05, 0.03)
            }
        };
        self.env_b = if body > 0.0 { 1.0 } else { 0.0 };
        self.k_b = decay_k(body.max(1e-3), sr);
        self.env_n = 1.0;
        self.k_n = decay_k(noise, sr);
        self.life = ((body.max(noise) + 0.03) * sr) as u32;
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn age(&self) -> u32 {
        self.t
    }

    #[inline]
    pub fn tick(&mut self, sr: f32) -> f32 {
        if !self.on {
            return 0.0;
        }
        let t_s = self.t as f32 / sr;
        let w = self.rng.white();
        let (_, bp, hp) = self.flt.tick(&self.c, w);
        let out = match self.kind {
            SNARE => {
                let drop = 1.0 + 0.6 * (-t_s / 0.006).exp();
                let mut body = 0.0;
                for (i, g) in [0.55f32, 0.3].iter().enumerate() {
                    body += (TAU * self.ph[i]).sin() * g;
                    self.ph[i] = (self.ph[i] + self.f[i] * drop / sr).fract();
                }
                body * self.env_b + hp * self.env_n * 0.7
            }
            CLAP => {
                // three quick bursts 9 ms apart, then the tail
                let burst = if t_s < 0.027 { (-(t_s % 0.009) / 0.0025).exp() } else { 0.0 };
                let tail = if t_s >= 0.018 { self.env_n } else { 0.0 };
                bp * 1.8 * (burst + tail)
            }
            TICK => hp * self.env_n,
            _ => {
                let s = (TAU * self.ph[0]).sin();
                self.ph[0] = (self.ph[0] + self.f[0] / sr).fract();
                s * self.env_b * 0.6 + bp * self.env_n * 1.2
            }
        };
        self.env_b = flush(self.env_b * self.k_b);
        if self.kind != CLAP || t_s >= 0.018 {
            self.env_n = flush(self.env_n * self.k_n);
        }
        self.t += 1;
        if self.t >= self.life {
            self.on = false;
        }
        out * self.vel * 0.5
    }

    pub fn stop(&mut self) {
        self.on = false;
    }
}

// ---------------------------------------------------------------- drop hits

pub const HIT_NONE: usize = 0;
pub const IMPACT: usize = 1;
pub const SUB_DROP: usize = 2;
pub const REVERSE_KICK: usize = 3;
pub const DOWNLIFTER: usize = 4;

/// Longest reverse kick (s): half a beat down to 60 BPM.
pub const REVERSE_MAX_S: f32 = 0.5;

/// The drop hits: one voice, played at most once per build.
pub struct Hit {
    kind: usize,
    on: bool,
    t: u32,
    len: u32,
    ph: f32,
    rng: [Rng; 2],
    flt: [Svf; 2],
    c: SvfCoefs,
    env: f32,
    env2: f32,
    k: f32,
    k2: f32,
    /// seconds the sub drop and downlifter take to fall (one bar / two beats)
    fall_s: f32,
    /// a forward kick, rendered once in `prepare`, played backwards for the reverse kick
    kick: Vec<f32>,
}

impl Default for Hit {
    fn default() -> Self {
        Hit {
            kind: HIT_NONE,
            on: false,
            t: 0,
            len: 0,
            ph: 0.0,
            rng: [Rng::new(0x5151_2021), Rng::new(0x7F4A_7C15)],
            flt: [Svf::default(); 2],
            c: SvfCoefs::default(),
            env: 0.0,
            env2: 0.0,
            k: 0.0,
            k2: 0.0,
            fall_s: 1.0,
            kick: Vec::new(),
        }
    }
}

fn kick_sample(t: f32) -> f32 {
    // 48 Hz body that starts around 160 Hz; phase is the integral of the frequency
    let ph = 48.0 * t + 110.0 * 0.03 * (1.0 - (-t / 0.03).exp());
    (TAU * ph).sin() * (-t / 0.12).exp()
}

impl Hit {
    pub fn prepare(&mut self, sr: f32) {
        let n = (REVERSE_MAX_S * sr) as usize + 1;
        self.kick = (0..n).map(|i| kick_sample(i as f32 / sr)).collect();
    }

    /// Starts `kind`. `len` (samples) is the reverse kick's length, which must end on the
    /// drop; `fall_s` how long a falling hit takes.
    pub fn start(&mut self, kind: usize, len: u32, fall_s: f32, sr: f32) {
        self.kind = kind;
        self.on = kind != HIT_NONE;
        self.t = 0;
        self.ph = 0.0;
        self.flt = [Svf::default(); 2];
        self.fall_s = fall_s.max(0.05);
        self.env = 1.0;
        self.env2 = 1.0;
        match kind {
            IMPACT => {
                self.k = decay_k(3.0, sr);
                self.k2 = decay_k(2.0, sr);
                self.c = SvfCoefs::new(3000.0, 0.7, sr);
                self.len = (3.2 * sr) as u32;
            }
            SUB_DROP => {
                self.k = decay_k(self.fall_s * 1.5, sr);
                self.len = (self.fall_s * 1.6 * sr) as u32;
            }
            REVERSE_KICK => {
                self.len = len.min(self.kick.len().saturating_sub(1) as u32);
            }
            DOWNLIFTER => {
                self.k = decay_k(self.fall_s * 1.5, sr);
                self.len = (self.fall_s * sr) as u32;
            }
            _ => self.on = false,
        }
    }

    pub fn stop(&mut self) {
        self.on = false;
    }

    #[inline]
    pub fn tick(&mut self, sr: f32) -> (f32, f32) {
        if !self.on {
            return (0.0, 0.0);
        }
        let t_s = self.t as f32 / sr;
        // 2 ms fade-in, except the reverse kick which fades itself
        let att = (t_s / 0.002).min(1.0);
        let out = match self.kind {
            IMPACT => {
                let f = 35.0 + 25.0 * (-t_s / 0.15).exp();
                let sub = (TAU * self.ph).sin() * self.env * 0.55;
                self.ph = (self.ph + f / sr).fract();
                let mut o = [sub; 2];
                for (ch, x) in o.iter_mut().enumerate() {
                    let w = self.rng[ch].white();
                    *x += self.flt[ch].tick(&self.c, w).2 * self.env2 * 0.3;
                }
                self.env = flush(self.env * self.k);
                self.env2 = flush(self.env2 * self.k2);
                (o[0] * att, o[1] * att)
            }
            SUB_DROP => {
                let x = (t_s / self.fall_s).min(1.0);
                let f = 70.0 * (28.0f32 / 70.0).powf(x);
                let s = (TAU * self.ph).sin() * self.env * 0.55 * att;
                self.ph = (self.ph + f / sr).fract();
                self.env = flush(self.env * self.k);
                (s, s)
            }
            REVERSE_KICK => {
                let i = (self.len - 1).saturating_sub(self.t) as usize;
                // fade in over 5 ms: the kick is still sounding where the reversed copy starts
                let fade = (t_s / 0.005).min(1.0);
                let s = self.kick.get(i).copied().unwrap_or(0.0) * 0.6 * fade;
                (s, s)
            }
            _ => {
                let x = (t_s / self.fall_s).min(1.0);
                self.c = SvfCoefs::new(8000.0 * (300.0f32 / 8000.0).powf(x), 1.2, sr);
                let mut o = [0.0; 2];
                for (ch, v) in o.iter_mut().enumerate() {
                    let w = self.rng[ch].white();
                    *v = self.flt[ch].tick(&self.c, w).1 * self.env * 0.5 * att;
                }
                self.env = flush(self.env * self.k);
                // fade the last 10 % so the end is never a cut
                let end = ((1.0 - x) / 0.1).min(1.0);
                (o[0] * end, o[1] * end)
            }
        };
        self.t += 1;
        if self.t >= self.len {
            self.on = false;
        }
        out
    }
}
