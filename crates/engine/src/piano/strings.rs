//! The strings nobody struck: every undamped string is a small bank of resonators fed by what
//! the bridge carries, so octaves, fifths and twelfths of the played notes ring along, and with
//! the pedal down the whole harp answers.

use wide::f32x4;

use super::table;
use super::{CHUNK, HIGHEST_DAMPED, KEYS, LOW};

/// Partials of each string that listen (8 fill two vectors).
const P: usize = 8;
const Q: usize = P / 4;
const ZERO: f32x4 = f32x4::ZERO;
/// A string quieter than this (squared) stops being computed: 120 dB under full scale.
const STILL: f32 = 1e-12;

#[derive(Clone, Copy)]
struct Str {
    re: [f32x4; Q],
    im: [f32x4; Q],
    cr: [f32x4; Q],
    ci: [f32x4; Q],
    /// Input gain of each partial.
    g: [f32x4; Q],
    pan: (f32, f32),
    /// Damper on the string, 0..1 (gliding), and its rate when fully down, 1/s.
    damp: f32,
    sd: f32,
    /// Its own hammer's note is sounding: the voice is this string, so it does not also listen.
    struck: bool,
    awake: bool,
    energy: f32,
}

impl Str {
    /// Its resonators fed by `x`; adds their sum to `out`, returns their energy.
    fn run(&mut self, d: f32, feed: f32, x: &[f32], out: &mut [f32; CHUNK]) -> f32 {
        #[cfg(target_arch = "x86_64")]
        if super::simd::available() {
            // SAFETY: the processor has AVX2 and FMA
            return unsafe { super::simd::string(&mut self.re, &mut self.im, [&self.cr, &self.ci], &self.g, d, feed, x, out) };
        }
        let mut e = 0.0;
        for q in 0..Q {
            let (mut re, mut im) = (self.re[q] * d, self.im[q] * d);
            let (cr, ci, g) = (self.cr[q], self.ci[q], self.g[q] * feed);
            for (o, x) in out.iter_mut().zip(x) {
                (re, im) = (re * cr - im * ci + g * *x, re * ci + im * cr);
                *o += re.reduce_add();
            }
            (self.re[q], self.im[q]) = (re, im);
            e += (re * re + im * im).reduce_add();
        }
        e
    }
}

pub struct Strings {
    s: Vec<Str>,
    hp: [f32; 2],
}

impl Strings {
    pub fn new(sr: f32, f0: &[f32; KEYS]) -> Self {
        let keys = table::keys();
        let s = (0..KEYS)
            .map(|i| {
                let key = i as u8 + LOW;
                let mut z = Str {
                    re: [ZERO; Q],
                    im: [ZERO; Q],
                    cr: [ZERO; Q],
                    ci: [ZERO; Q],
                    g: [ZERO; Q],
                    pan: (0.7, 0.7),
                    damp: 1.0,
                    sd: 6.9078 / (0.5 - 0.35 * i as f32 / 88.0),
                    struck: false,
                    awake: false,
                    energy: 0.0,
                };
                let Some(k) = super::voice::nearest(keys, key) else { return z };
                let mut lanes = [[0f32; P]; 3];
                let (mut el, mut er) = (1e-12f32, 1e-12f32);
                for p in 0..P {
                    // the partial's long-ringing mode is the one that answers
                    let Some(m) = k.modes.iter().filter(|m| m.partial as usize == p + 1).min_by(|a, b| a.sigma.total_cmp(&b.sigma)) else {
                        continue;
                    };
                    let hz = f0[i] * m.ratio;
                    if hz > (sr * 0.4).min(6000.0) {
                        continue;
                    }
                    el += m.l[0] * m.l[0] + m.l[1] * m.l[1];
                    er += m.r[0] * m.r[0] + m.r[1] * m.r[1];
                    let sigma = m.sigma.max(0.35);
                    let (w, r) = (std::f32::consts::TAU * hz / sr, (-sigma / sr).exp());
                    lanes[0][p] = r * w.cos();
                    lanes[1][p] = r * w.sin();
                    // answers a long steady tone alike at any pitch, but builds up at its own pace
                    lanes[2][p] = (sigma + 1.2) / sr / (1.0 + p as f32 * 0.25);
                }
                for q in 0..Q {
                    let at = |a: &[f32; P]| f32x4::from_array([a[q * 4], a[q * 4 + 1], a[q * 4 + 2], a[q * 4 + 3]]);
                    (z.cr[q], z.ci[q], z.g[q]) = (at(&lanes[0]), at(&lanes[1]), at(&lanes[2]));
                }
                let n = (el + er).sqrt();
                z.pan = (el.sqrt() / n, er.sqrt() / n);
                z
            })
            .collect();
        Self { s, hp: [0.0; 2] }
    }

    pub fn reset(&mut self) {
        for s in &mut self.s {
            (s.re, s.im, s.awake, s.energy, s.damp) = ([ZERO; Q], [ZERO; Q], false, 0.0, 1.0);
        }
        self.hp = [0.0; 2];
    }

    /// Feeds `x[..m]` to every string whose damper is off and adds what they give back.
    /// `lift` says per string how far its damper is up (0..1), `struck` which sound by themselves.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        x: &[f32; CHUNK],
        lift: &[f32; KEYS],
        struck: u128,
        gain: f32,
        l: &mut [f32; CHUNK],
        r: &mut [f32; CHUNK],
        m: usize,
        sr: f32,
    ) {
        let loud = x[..m].iter().fold(0f32, |a, b| a.max(b.abs()));
        for (i, s) in self.s.iter_mut().enumerate() {
            let key = i as u8 + LOW;
            let up = if key > HIGHEST_DAMPED { 1.0 } else { lift[i] };
            s.struck = struck >> i & 1 == 1;
            let open = up > 0.02 && !s.struck && loud > 1e-6;
            if !s.awake && !open {
                s.damp = 1.0 - up;
                continue;
            }
            s.awake = true;
            s.damp += ((1.0 - up) - s.damp) * 0.12;
            let d = (-s.damp * s.sd * m as f32 / sr).exp();
            let feed = if open { 1.0 - s.damp } else { 0.0 };
            let mut a = [0f32; CHUNK];
            let b = s.run(d, feed, &x[..m], &mut a);
            s.energy = b;
            for k in 0..m {
                l[k] += a[k] * gain * s.pan.0;
                r[k] += a[k] * gain * s.pan.1;
            }
            if b < STILL {
                (s.re, s.im) = ([ZERO; Q], [ZERO; Q]);
                s.awake = false;
                s.energy = 0.0;
            }
        }
    }

    /// How strongly string `i` rings along now (linear).
    pub fn level(&self, i: usize) -> f32 {
        self.s[i].energy.sqrt()
    }

    pub fn quiet(&self) -> bool {
        self.s.iter().all(|s| !s.awake)
    }
}
