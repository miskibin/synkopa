//! Build's Crush module: drive, sample-rate reduction and bit reduction rising together.
//!
//! At its top (amount 1) the sound is driven 18 dB into the voicing, held down to a 4 kHz sample
//! rate (from 48 kHz) and cut to 6 bits (from 24). An automatic gain stage keeps Crush about
//! as loud as the sound going in, so it adds dirt, not level. It fades in over the first quarter
//! of its amount, so 0 is an exact pass-through. Optional: crush only above 250 Hz, and a tone
//! tilt before the drive.
//!
//! Everything runs per sample and never allocates. The voicings are Build's own small set;
//! at plug-in time they can move to the shared saturator engine the suite builds (Forge).

use crate::dsp::{db_to_gain, flush};

pub const WARM: usize = 0;
pub const HARD: usize = 1;
pub const TUBE: usize = 2;
pub const FOLD: usize = 3;

/// Drive at the top of the module, dB.
pub const DRIVE_DB: f32 = 18.0;
/// Sample rate at the top of the module (from 48 kHz), Hz.
pub const LOW_RATE_HZ: f32 = 4000.0;
/// Bits at the top of the module (from 24).
pub const LOW_BITS: f32 = 6.0;
/// Below this, "Crush only the highs" leaves the sound alone.
pub const SPLIT_HZ: f32 = 250.0;

const TUBE_BIAS: f32 = 0.3;

#[derive(Clone, Copy, Debug, Default)]
struct Chan {
    lo: f32,
    tilt_lp: f32,
    u1: f32,
    dc_x: f32,
    dc_y: f32,
    hold: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Crush {
    sr: f32,
    voice: usize,
    tilt: f32,
    highs: bool,
    k_split: f32,
    k_tilt: f32,
    k_env: f32,
    r_dc: f32,
    ch: [Chan; 2],
    acc: f32,
    env_in: f32,
    env_out: f32,
    idle: bool,
}

/// ln(cosh(x)) without overflow.
#[inline]
fn lncosh(x: f32) -> f32 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - std::f32::consts::LN_2
}

impl Crush {
    pub fn prepare(&mut self, sr: f32) {
        let sr = sr.max(1.0);
        self.sr = sr;
        let one_pole = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / sr).exp();
        self.k_split = one_pole(SPLIT_HZ);
        self.k_tilt = one_pole(800.0);
        self.k_env = 1.0 - (-1.0 / (0.05 * sr)).exp();
        self.r_dc = (-std::f32::consts::TAU * 10.0 / sr).exp();
        self.reset();
    }

    /// Voicing ([`WARM`]..[`FOLD`]), tone tilt -1..1, and whether only the highs are crushed.
    pub fn set(&mut self, voice: usize, tilt: f32, highs: bool) {
        self.voice = voice.min(FOLD);
        self.tilt = tilt.clamp(-1.0, 1.0);
        self.highs = highs;
    }

    pub fn reset(&mut self) {
        self.ch = [Chan::default(); 2];
        self.acc = 1.0;
        self.env_in = 0.0;
        self.env_out = 0.0;
        self.idle = true;
    }

    #[inline]
    fn shape(voice: usize, u: f32, u1: &mut f32) -> f32 {
        let y = match voice {
            HARD => u / (1.0 + u * u * u * u).sqrt().sqrt(),
            TUBE => (u + TUBE_BIAS).tanh() - TUBE_BIAS.tanh(),
            FOLD => u.sin(),
            // warm: tanh with first-order antiderivative antialiasing
            _ => {
                let d = u - *u1;
                if d.abs() > 1e-4 {
                    (lncosh(u) - lncosh(*u1)) / d
                } else {
                    (0.5 * (u + *u1)).tanh()
                }
            }
        };
        *u1 = u;
        y
    }

    /// One stereo frame at module amount `a` (0..1).
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], a: f32) -> [f32; 2] {
        if a <= 0.0 {
            if !self.idle {
                self.reset();
            }
            return x;
        }
        self.idle = false;
        let a = a.min(1.0);
        let mix = (4.0 * a).min(1.0);
        let g = db_to_gain(DRIVE_DB * a);
        // one hold decision per frame, so both sides step together
        let ratio = 48_000.0 * (LOW_RATE_HZ / 48_000.0).powf(a) / self.sr;
        let latch = if ratio >= 1.0 {
            true
        } else {
            self.acc += ratio;
            if self.acc >= 1.0 {
                self.acc -= 1.0;
                true
            } else {
                false
            }
        };
        let q = 2f32.powf(24.0 - (24.0 - LOW_BITS) * a - 1.0);
        let mut lo = [0.0; 2];
        let mut hi = [0.0; 2];
        let mut wet = [0.0; 2];
        let (mut e_in, mut e_out) = (0.0, 0.0);
        for c in 0..2 {
            let ch = &mut self.ch[c];
            if self.highs {
                ch.lo += (x[c] - ch.lo) * self.k_split;
                lo[c] = ch.lo;
            }
            hi[c] = x[c] - lo[c];
            ch.tilt_lp += (hi[c] - ch.tilt_lp) * self.k_tilt;
            let top = hi[c] - ch.tilt_lp;
            let tilted = ch.tilt_lp * (1.0 - 0.5 * self.tilt) + top * (1.0 + 0.5 * self.tilt);
            let mut y = Self::shape(self.voice, tilted * g, &mut ch.u1);
            if self.voice == TUBE {
                // the bias leaves a DC offset: block it
                let d = y - ch.dc_x + self.r_dc * ch.dc_y;
                ch.dc_x = y;
                ch.dc_y = flush(d);
                y = d;
            }
            if latch {
                ch.hold = y;
            }
            let y = (ch.hold * q).round() / q;
            wet[c] = y;
            e_in += hi[c] * hi[c];
            e_out += y * y;
            ch.lo = flush(ch.lo);
            ch.tilt_lp = flush(ch.tilt_lp);
        }
        self.env_in = flush(self.env_in + (e_in - self.env_in) * self.k_env);
        self.env_out = flush(self.env_out + (e_out - self.env_out) * self.k_env);
        // level-matched, never louder than what came in, at most 24 dB down
        let comp = if self.env_out > 1e-12 { (self.env_in / self.env_out).sqrt().clamp(1.0 / 16.0, 1.0) } else { 1.0 };
        let mut out = [0.0; 2];
        for c in 0..2 {
            out[c] = flush(lo[c] + hi[c] + (wet[c] * comp - hi[c]) * mix);
        }
        out
    }
}
