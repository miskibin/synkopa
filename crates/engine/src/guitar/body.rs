//! The guitar's body: what the strings' pull on the bridge becomes at a pair of microphones. 192
//! damped modes of the box, fitted to the notes of a concert classical guitar in an anechoic
//! room; the two big ones are the air in the box (106 Hz) and the top (225 Hz).

use std::f32::consts::{PI, TAU};

use wide::f32x4;

use super::CHUNK;

const N: usize = 192;
const Q: usize = N / 4;
static TABLE: &[u8; N * 6 * 4] = include_bytes!("body.bin");

fn at(i: usize, k: usize) -> f32 {
    let o = (i * 6 + k) * 4;
    f32::from_le_bytes([TABLE[o], TABLE[o + 1], TABLE[o + 2], TABLE[o + 3]])
}

/// Pitch and sharpness of every mode.
pub fn modes() -> impl Iterator<Item = (f32, f32)> {
    (0..N).map(|i| (at(i, 0), at(i, 1))).filter(|m| m.0 > 0.0)
}

pub struct Body {
    re: [f32x4; Q],
    im: [f32x4; Q],
    cr: [f32x4; Q],
    ci: [f32x4; Q],
    /// Output of each mode, left then right (real, imaginary).
    c: [[f32x4; Q]; 4],
}

impl Body {
    pub fn new(sr: f32) -> Self {
        let mut b =
            Self { re: [f32x4::ZERO; Q], im: [f32x4::ZERO; Q], cr: [f32x4::ZERO; Q], ci: [f32x4::ZERO; Q], c: [[f32x4::ZERO; Q]; 4] };
        for q in 0..Q {
            let lane = |f: &dyn Fn(usize) -> f32| f32x4::from_array(std::array::from_fn(|j| f(q * 4 + j)));
            let pole = |i: usize| {
                let (hz, qf) = (at(i, 0), at(i, 1));
                if hz <= 0.0 || hz > sr * 0.45 {
                    (0.0, 0.0, false)
                } else {
                    ((-PI * hz / qf / sr).exp(), TAU * hz / sr, true)
                }
            };
            b.cr[q] = lane(&|i| pole(i).0 * pole(i).1.cos());
            b.ci[q] = lane(&|i| pole(i).0 * pole(i).1.sin());
            for k in 0..4 {
                // the table is made at 48 kHz: a mode's level goes with the time step
                b.c[k][q] = lane(&|i| if pole(i).2 { at(i, k + 2) * 48_000.0 / sr } else { 0.0 });
            }
        }
        b
    }

    pub fn reset(&mut self) {
        (self.re, self.im) = ([f32x4::ZERO; Q], [f32x4::ZERO; Q]);
    }

    /// How loudly the microphones hear a unit of noisy force between two pitches.
    pub fn gain(&self, lo: f32, hi: f32, sr: f32) -> f32 {
        const STEPS: usize = 24;
        let mut sum = 0.0;
        for n in 0..STEPS {
            let (s, c) = (TAU * (lo + (hi - lo) * (n as f32 + 0.5) / STEPS as f32) / sr).sin_cos();
            // each mode is half of a rotation: H = sum of (c / (1 - p z) + conj) / 2
            let mut h = [[0f32; 2]; 2];
            for q in 0..Q {
                let (pr, pi) = (self.cr[q].to_array(), self.ci[q].to_array());
                let k: [[f32; 4]; 4] = std::array::from_fn(|k| self.c[k][q].to_array());
                for j in 0..4 {
                    for (sign, z) in [(1.0f32, s), (-1.0, s)] {
                        let (a, b) = (1.0 - (pr[j] * c + sign * pi[j] * z), -(sign * pi[j] * c - pr[j] * z));
                        let d = 0.5 / (a * a + b * b);
                        for ch in 0..2 {
                            let (x, y) = (k[ch * 2][j], sign * k[ch * 2 + 1][j]);
                            h[ch][0] += (x * a + y * b) * d;
                            h[ch][1] += (y * a - x * b) * d;
                        }
                    }
                }
            }
            sum += h.iter().flatten().map(|v| v * v).sum::<f32>() * 0.5;
        }
        (sum / STEPS as f32).sqrt()
    }

    /// The same wood rocked from side to side instead of pressed: what one microphone gains the
    /// other loses, and every mode has its own way round.
    pub fn rocking(sr: f32) -> Self {
        let mut b = Self::new(sr);
        let mut rng = super::noise::Rng(0x2C1B_3C6D);
        for q in 0..Q {
            let [lr, li, rr, ri]: [[f32; 4]; 4] = std::array::from_fn(|k| b.c[k][q].to_array());
            let mut out = [[0f32; 4]; 4];
            for j in 0..4 {
                let size = ((lr[j] * lr[j] + li[j] * li[j] + rr[j] * rr[j] + ri[j] * ri[j]) * 0.5).sqrt();
                // long waves rock the whole top, short ones only a patch of it
                let hz = at(q * 4 + j, 0);
                let size = size * (0.4 + 0.9 / (1.0 + (hz / 550.0).powi(2)));
                let (s, c) = (PI * rng.next()).sin_cos();
                (out[0][j], out[1][j], out[2][j], out[3][j]) = (size * c, size * s, -size * c, -size * s);
            }
            for k in 0..4 {
                b.c[k][q] = f32x4::from_array(out[k]);
            }
        }
        b
    }

    /// Adds what the microphones hear of the force `x`; returns how strongly the body still moves.
    pub fn run(&mut self, x: &[f32], l: &mut [f32; CHUNK], r: &mut [f32; CHUNK]) -> f32 {
        let (mut a, mut b) = ([f32x4::ZERO; CHUNK], [f32x4::ZERO; CHUNK]);
        let mut e = f32x4::ZERO;
        for q in 0..Q {
            let (mut re, mut im, cr, ci) = (self.re[q], self.im[q], self.cr[q], self.ci[q]);
            let [lr, li, rr, ri] = [self.c[0][q], self.c[1][q], self.c[2][q], self.c[3][q]];
            for (i, x) in x.iter().enumerate() {
                (re, im) = (re * cr - im * ci + *x, re * ci + im * cr);
                a[i] += re * lr - im * li;
                b[i] += re * rr - im * ri;
            }
            (self.re[q], self.im[q]) = (re, im);
            e += re * re + im * im;
        }
        for i in 0..x.len() {
            l[i] += a[i].reduce_add();
            r[i] += b[i].reduce_add();
        }
        e.reduce_add().sqrt()
    }
}
