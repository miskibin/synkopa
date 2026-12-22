//! Four-lane building blocks of the voice: the few functions it needs per sample (powers of two,
//! logarithm, tangent), wavetable reads, and the analog filter models of [`super::analog`] on
//! two stereo voices at once. Every lane computes the same whatever its neighbours hold, so how
//! voices are paired never changes the sound.

use std::f32::consts::LN_2;

use wide::{f32x4, i32x4};

use super::analog::{mode, model, Analog, Coef, BITE_ASYM, BITE_IN, BITE_V, CASCADE_FB, CASCADE_V, GUARD, LADDER_V};
use super::tables::{Table, SIZE};
use super::CHUNK;

/// One value per sample of a chunk.
pub type Col = [f32; CHUNK];
/// Vectors in a [`Col`].
pub const VECS: usize = CHUNK / 4;

#[inline(always)]
pub fn load(c: &Col, v: usize) -> f32x4 {
    f32x4::from_array(c[v * 4..v * 4 + 4].try_into().unwrap())
}

#[inline(always)]
pub fn store(c: &mut Col, v: usize, x: f32x4) {
    c[v * 4..v * 4 + 4].copy_from_slice(&x.to_array());
}

/// `f` of every value.
#[inline(always)]
pub fn map(c: &mut Col, f: impl Fn(f32x4) -> f32x4) {
    for v in 0..VECS {
        store(c, v, f(load(c, v)));
    }
}

/// Whether the first `n` values are all the same.
#[inline(always)]
pub fn flat(c: &Col, n: usize) -> bool {
    c[1..n].iter().all(|x| *x == c[0])
}

/// 2^x for |x| ≤ 126, within 2e-7.
#[inline(always)]
pub fn exp2(x: f32x4) -> f32x4 {
    let x = x.fast_max(f32x4::splat(-126.0)).fast_min(f32x4::splat(126.0));
    let i = x.fast_round_int();
    let f = (x - f32x4::from_i32x4(i)) * LN_2;
    // e^f, |f| ≤ ln 2 / 2: the Taylor series is short enough
    let p = f * (1.0 / 5040.0) + 1.0 / 720.0;
    let p = p * f + 1.0 / 120.0;
    let p = p * f + 1.0 / 24.0;
    let p = p * f + 1.0 / 6.0;
    let p = p * f + 0.5;
    let p = p * f + 1.0;
    let p = p * f + 1.0;
    let e: i32x4 = (i + 127) << 23;
    p * bits(e)
}

#[inline(always)]
fn bits(x: i32x4) -> f32x4 {
    f32x4::from_array(x.to_array().map(|b| f32::from_bits(b as u32)))
}

/// log2 of positive normal numbers, within 3e-7.
#[inline(always)]
pub fn log2(x: f32x4) -> f32x4 {
    // x = 2^e · m, m within √½ … √2
    const HALF_SQRT: i32 = 0x3f35_04f3;
    let b = i32x4::from_array(x.to_array().map(|v| v.to_bits() as i32));
    let e: i32x4 = (b - HALF_SQRT) >> 23;
    let m = bits(b - (e << 23));
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let p = z * (1.0 / 9.0) + 1.0 / 7.0;
    let p = p * z + 1.0 / 5.0;
    let p = p * z + 1.0 / 3.0;
    let p = p * z + 1.0;
    p * s * (2.0 / LN_2) + f32x4::from_i32x4(e)
}

/// tan(x) for 0 ≤ x < 1.45 (cutoffs up to 0.46 of the sample rate), within 1e-6.
#[inline(always)]
pub fn tan(x: f32x4) -> f32x4 {
    // sine and cosine of the half angle, then tan 2y = 2sc / (c² − s²)
    let y = x * 0.5;
    let z = y * y;
    let s = z * (1.0 / 362_880.0) - 1.0 / 5040.0;
    let s = s * z + 1.0 / 120.0;
    let s = s * z - 1.0 / 6.0;
    let s = (s * z + 1.0) * y;
    let c = z * (1.0 / 40_320.0) - 1.0 / 720.0;
    let c = c * z + 1.0 / 24.0;
    let c = c * z - 0.5;
    let c = c * z + 1.0;
    2.0 * s * c / (c * c - s * s)
}

/// x − floor(x), for |x| < 2³¹.
#[inline(always)]
pub fn fract(x: f32x4) -> f32x4 {
    let t = f32x4::from_i32x4(x.fast_trunc_int());
    x - (t - (t.simd_gt(x) & f32x4::ONE))
}

/// `x` where the mask is set, else `y`.
#[inline(always)]
pub fn pick(mask: f32x4, x: f32x4, y: f32x4) -> f32x4 {
    mask.select(x, y)
}

/// Where four phases ∈ [0, 1] fall in a wavetable.
#[derive(Clone, Copy)]
pub struct Spot {
    i: [usize; 4],
    fr: f32x4,
}

impl Spot {
    #[inline(always)]
    pub fn new(ph: f32x4) -> Self {
        let x = ph * SIZE as f32;
        // a phase of exactly 1 reads the last segment's end
        let i = x.fast_min(f32x4::splat(SIZE as f32 - 1.0)).fast_trunc_int();
        Self { i: i.to_array().map(|i| i as usize & (SIZE - 1)), fr: x - f32x4::from_i32x4(i) }
    }

    /// Linear-interpolated read.
    #[inline(always)]
    pub fn read(&self, t: &Table) -> f32x4 {
        let a = f32x4::from_array(self.i.map(|i| t[i]));
        let b = f32x4::from_array(self.i.map(|i| t[i + 1]));
        a + (b - a) * self.fr
    }
}

/// Four columns (a channel each) as one vector per sample.
#[inline(always)]
pub fn to_lanes(c: [&Col; 4], out: &mut [f32x4; CHUNK]) {
    for v in 0..VECS {
        let t = f32x4::transpose([load(c[0], v), load(c[1], v), load(c[2], v), load(c[3], v)]);
        out[v * 4..v * 4 + 4].copy_from_slice(&t);
    }
}

/// The inverse of [`to_lanes`].
#[inline(always)]
pub fn from_lanes(x: &[f32x4; CHUNK], c: &mut [Col; 4]) {
    for v in 0..VECS {
        let t = f32x4::transpose([x[v * 4], x[v * 4 + 1], x[v * 4 + 2], x[v * 4 + 3]]);
        for (c, t) in c.iter_mut().zip(t) {
            store(c, v, t);
        }
    }
}

/// tanh(x)/x as numerator and denominator (see [`super::analog::tanh_ratio`]): ratios of these
/// then cost one division instead of three.
#[inline(always)]
fn tanh_parts(x: f32x4) -> (f32x4, f32x4) {
    let x2 = x * x;
    let near = x2.simd_lt(f32x4::splat(13.2987));
    let n = (x2 + 105.0) * x2 + 945.0;
    let d = (x2 * 15.0 + 420.0) * x2 + 945.0;
    (pick(near, n, f32x4::ONE), pick(near, d, x.abs()))
}

/// [`Analog`] of four channels.
pub struct Analog4 {
    s: [f32x4; 4],
    y: [f32x4; 4],
    u: f32x4,
    z: [f32x4; 2],
}

/// [`Coef`] of four channels, and 1 / (1 + g).
#[derive(Clone, Copy)]
pub struct Coef4 {
    g: f32x4,
    d: f32x4,
    k: f32x4,
    comp: f32x4,
}

impl Coef4 {
    #[inline(always)]
    pub fn new(g: f32x4, k: f32x4, comp: f32x4) -> Self {
        Self { g, d: 1.0 / (g + 1.0), k, comp }
    }
}

/// The factor `Coef` puts on `g`, its loop gain and its input gain.
#[inline(always)]
pub fn coef_parts(model: u8, mode: u8, res: f32) -> (f32, f32, f32) {
    let c = Coef::new(model, mode, 1.0, res);
    (c.g, c.k, c.comp)
}

impl Analog4 {
    pub fn load(a: [&Analog; 4]) -> Self {
        let f = |g: &dyn Fn(&Analog) -> f32| f32x4::from_array(a.map(g));
        Self {
            s: std::array::from_fn(|i| f(&|a| a.s[i])),
            y: std::array::from_fn(|i| f(&|a| a.y[i])),
            u: f(&|a| a.u),
            z: std::array::from_fn(|i| f(&|a| a.z[i])),
        }
    }

    /// Channel `ch`'s state back.
    pub fn save(&self, ch: usize, a: &mut Analog) {
        a.s = self.s.map(|v| v.as_array()[ch]);
        a.y = self.y.map(|v| v.as_array()[ch]);
        a.u = self.u.as_array()[ch];
        a.z = self.z.map(|v| v.as_array()[ch]);
    }

    #[inline(always)]
    pub fn tick<const MODEL: u8, const MODE: u8>(&mut self, x: f32x4, c: &Coef4) -> f32x4 {
        match MODEL {
            model::CASCADE => self.ota::<MODE>(x, c),
            model::BITE => self.bite::<MODE>(x, c),
            _ => self.ladder::<MODE>(x, c),
        }
    }

    /// See `Analog::solve`.
    #[inline(always)]
    fn solve<const MODE: u8>(&mut self, x: f32x4, c: &Coef4, gs: [f32x4; 4], ss: [f32x4; 4]) -> f32x4 {
        let gt = gs[0] * gs[1] * gs[2] * gs[3];
        let st = ((ss[0] * gs[1] + ss[1]) * gs[2] + ss[2]) * gs[3] + ss[3];
        let y4 = (gt * c.comp * x + st) / (c.k * gt + 1.0);
        let u = c.comp * x - c.k * y4;
        let y1 = gs[0] * u + ss[0];
        let y2 = gs[1] * y1 + ss[1];
        let y3 = gs[2] * y2 + ss[2];
        let ys = [y1, y2, y3, y4];
        for i in 0..4 {
            self.s[i] = guard(2.0 * ys[i] - self.s[i]);
        }
        self.y = ys;
        self.u = u;
        match MODE {
            mode::LP12 => y2,
            mode::BP => 4.0 * (y2 - 2.0 * y3 + y4),
            mode::HP => u - 2.0 * y1 + y2,
            mode::NOTCH => u - 2.0 * y1 + 2.0 * y2,
            _ => y4,
        }
    }

    /// See `Analog::ladder` (its divisions folded into four).
    #[inline(always)]
    fn ladder<const MODE: u8>(&mut self, x: f32x4, c: &Coef4) -> f32x4 {
        let gd = c.g * c.d;
        let (mut n0, mut d0) = tanh_parts(self.u);
        let mut gs = [f32x4::ZERO; 4];
        let mut ss = [f32x4::ZERO; 4];
        for i in 0..4 {
            let (n1, d1) = tanh_parts(self.y[i]);
            // T(in) / max(T(y), 0.6)
            let deep = n1.simd_lt(d1 * 0.6);
            let (nb, db) = (pick(deep, f32x4::splat(0.6), n1), pick(deep, f32x4::ONE, d1));
            gs[i] = gd * ((n0 * db) / (d0 * nb));
            ss[i] = self.s[i] * c.d;
            (n0, d0) = (n1, d1);
        }
        self.solve::<MODE>(x * LADDER_V, c, gs, ss) * (1.0 / LADDER_V)
    }

    /// See `Analog::ota`.
    #[inline(always)]
    fn ota<const MODE: u8>(&mut self, x: f32x4, c: &Coef4) -> f32x4 {
        let (n, d) = tanh_parts(self.y[3] * CASCADE_FB);
        let c = &Coef4 { k: c.k * (n / d), ..*c };
        let ss = self.s.map(|s| s * c.d);
        self.solve::<MODE>(x * CASCADE_V, c, [c.g * c.d; 4], ss) * (1.0 / CASCADE_V)
    }

    /// See `Analog::bite`.
    #[inline(always)]
    fn bite<const MODE: u8>(&mut self, x: f32x4, c: &Coef4) -> f32x4 {
        let x = x * BITE_IN;
        let gg = c.g * c.d;
        let (s1, s2) = (self.s[0] * c.d, self.s[1] * c.d);
        let a = gg * (1.0 - gg);
        let b = s1 - gg * s1 - s2;
        // u = (x + k·T(z)·b) / (1 − k·T(z)·a), T = n / d
        let pass = |z: f32x4| {
            let ze = z * BITE_V;
            let (n, d) = tanh_parts(pick(ze.simd_ge(f32x4::ZERO), ze, ze * BITE_ASYM));
            let kn = c.k * n;
            (x * d + kn * b) / (d - kn * a)
        };
        let u0 = pass(self.u);
        let u = pass(a * u0 + b);
        let y1 = gg * u + s1;
        let y2 = gg * y1 + s2;
        self.s[0] = guard(2.0 * y1 - self.s[0]);
        self.s[1] = guard(2.0 * y2 - self.s[1]);
        self.u = y1 - y2;
        let out = match MODE {
            mode::BP => 2.0 * (y1 - y2),
            mode::HP => u - 2.0 * y1 + y2,
            mode::NOTCH => u - 2.0 * y1 + 2.0 * y2,
            mode::LP24 => {
                let k2 = 1.0 / 0.5412;
                let b1 = 1.0 / (c.g * (c.g + k2) + 1.0);
                let b2 = c.g * b1;
                let b3 = c.g * b2;
                let (z1, z2) = (self.z[0], self.z[1]);
                let w3 = y2 - z2;
                let w1 = b1 * z1 + b2 * w3;
                let w2 = z2 + b2 * z1 + b3 * w3;
                self.z[0] = 2.0 * w1 - z1;
                self.z[1] = 2.0 * w2 - z2;
                w2
            }
            _ => y2,
        };
        out * (1.0 / BITE_IN)
    }
}

#[inline(always)]
fn guard(x: f32x4) -> f32x4 {
    // `x` second: SSE then keeps a NaN (as NEON does), and `Analog::flush` can clear it
    f32x4::splat(GUARD).fast_min(f32x4::splat(-GUARD).fast_max(x))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn each(lo: f32, hi: f32, f: impl Fn(f32)) {
        for i in 0..=40_000 {
            f(lo + (hi - lo) * i as f32 / 40_000.0);
        }
    }

    #[test]
    fn fast_functions_match_the_exact_ones() {
        let one = |f: fn(f32x4) -> f32x4, x: f32| f(f32x4::splat(x)).to_array()[2] as f64;
        each(-20.0, 20.0, |x| {
            let want = (x as f64).exp2();
            assert!((one(exp2, x) / want - 1.0).abs() < 3e-7, "2^{x}");
        });
        each(1e-9, 4.0, |x| {
            let want = (x as f64).log2();
            assert!((one(log2, x) - want).abs() < 3e-7 * want.abs().max(1.0), "log2 {x}");
        });
        each(0.0, 1.45, |x| {
            let want = (x as f64).tan();
            assert!((one(tan, x) - want).abs() <= 1.5e-6 * want, "tan {x}: {} {want}", one(tan, x));
        });
        each(-3.0, 3.0, |x| assert_eq!(one(fract, x) as f32, x - x.floor(), "fract {x}"));
    }

    /// A NaN must reach `Analog::flush`, which clears it; a clamped one would thump.
    #[test]
    fn guard_keeps_nan_and_clamps_the_rest() {
        let y = guard(f32x4::from_array([f32::NAN, 1e9, -1e9, 0.5])).to_array();
        assert!(y[0].is_nan());
        assert_eq!(y[1..], [GUARD, -GUARD, 0.5]);
    }

    /// The four-lane models are the scalar ones, in every mode, driven hard and swept.
    #[test]
    fn four_lanes_match_the_scalar_models() {
        fn run<const M: u8, const T: u8>() {
            let mut one = [Analog::default(); 4];
            let mut four = Analog4::load([&one[0], &one[1], &one[2], &one[3]]);
            let mut rng = 0x1234_5678u32;
            let mut rnd = || {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                rng as f32 / u32::MAX as f32 * 2.0 - 1.0
            };
            for i in 0..4000 {
                let g = 0.02 + 0.6 * (i as f32 * 0.002).sin().abs();
                let res = 0.7 * (i as f32 * 0.0007).sin().abs();
                let c = Coef::new(M, T, g, res);
                let (f, k, comp) = coef_parts(M, T, res);
                let c4 = Coef4::new(f32x4::splat(g * f), f32x4::splat(k), f32x4::splat(comp));
                let x: [f32; 4] = std::array::from_fn(|_| rnd() * 3.0);
                let y = four.tick::<M, T>(f32x4::from_array(x), &c4).to_array();
                for ch in 0..4 {
                    let want = one[ch].tick(x[ch], &c, M, T);
                    assert!((y[ch] - want).abs() < 2e-3, "model {M} mode {T} sample {i}: {} vs {want}", y[ch]);
                }
            }
        }
        macro_rules! modes {
            ($m:expr) => {
                run::<{ $m }, 0>();
                run::<{ $m }, 1>();
                run::<{ $m }, 2>();
                run::<{ $m }, 3>();
                run::<{ $m }, 4>();
            };
        }
        modes!(model::LADDER);
        modes!(model::CASCADE);
        modes!(model::BITE);
    }
}
