//! The saturator's curve and its antiderivative on both channels at once ([`super::saturator`]).
//!
//! The antialiasing divides differences of the antiderivative by steps as small as 1e-6, so it is
//! computed in double precision and to the last few bits of it.

use std::f64::consts::{LN_2, LOG2_E};

use wide::f64x2;

/// e^x for −700 ≤ x ≤ 0.
#[inline(always)]
fn exp_neg(x: f64x2) -> f64x2 {
    // x = k·ln 2 + r; adding 1.5·2⁵² rounds k to an integer and leaves it in the low bits
    const MAGIC: f64 = 6_755_399_441_055_744.0;
    const HI: f64 = 6.931_471_803_691_238e-1;
    const LO: f64 = 1.908_214_929_270_587_7e-10;
    let x = x.fast_max(f64x2::splat(-700.0));
    let t = x * LOG2_E + MAGIC;
    let k = t - MAGIC;
    let r = x - k * HI - k * LO;
    // Σ rⁿ/n! to n = 13, |r| ≤ ln 2 / 2, the even and odd powers apart (half the latency)
    let z = r * r;
    let e = z * (1.0 / 479_001_600.0) + 1.0 / 3_628_800.0;
    let e = e * z + 1.0 / 40_320.0;
    let e = e * z + 1.0 / 720.0;
    let e = e * z + 1.0 / 24.0;
    let e = e * z + 0.5;
    let e = e * z + 1.0;
    let o = z * (1.0 / 6_227_020_800.0) + 1.0 / 39_916_800.0;
    let o = o * z + 1.0 / 362_880.0;
    let o = o * z + 1.0 / 5_040.0;
    let o = o * z + 1.0 / 120.0;
    let o = o * z + 1.0 / 6.0;
    let o = o * z + 1.0;
    let scale = t.to_array().map(|t| f64::from_bits(t.to_bits().wrapping_add(1023) << 52));
    (o * r + e) * f64x2::from_array(scale)
}

/// ln(1 + t) for 0 ≤ t ≤ 1.
#[inline(always)]
fn ln_1p(t: f64x2) -> f64x2 {
    // 2·atanh(s), with 1 + t halved past √2 so that |s| ≤ 0.1716
    let far = t.simd_gt(f64x2::splat(std::f64::consts::SQRT_2 - 1.0));
    let s = far.select(t - 1.0, t) / far.select(t + 3.0, t + 2.0);
    let z = s * s;
    let w = z * z;
    let a = w * (1.0 / 21.0) + 1.0 / 17.0;
    let a = a * w + 1.0 / 13.0;
    let a = a * w + 1.0 / 9.0;
    let a = a * w + 1.0 / 5.0;
    let a = a * w + 1.0;
    let b = w * (1.0 / 19.0) + 1.0 / 15.0;
    let b = b * w + 1.0 / 11.0;
    let b = b * w + 1.0 / 7.0;
    let b = b * w + 1.0 / 3.0;
    2.0 * s * (b * z + a) + (far & f64x2::splat(LN_2))
}

/// ln cosh of a ≥ 0.
#[inline(always)]
fn lncosh(a: f64x2) -> f64x2 {
    a + ln_1p(exp_neg(-2.0 * a)) - LN_2
}

/// tanh of a ≥ 0.
#[inline(always)]
fn tanh(a: f64x2) -> f64x2 {
    let t = exp_neg(-2.0 * a);
    (1.0 - t) / (1.0 + t)
}

/// A blend of a symmetric tanh, one that is `k` times steeper on the negative half, and a cubic
/// clipper, at fixed weights.
#[derive(Clone, Copy, Default)]
pub struct Curve2 {
    /// Weight of tanh(u) on the positive and on the negative half, of the steep one on the
    /// negative half, and of the cubic.
    pos: f64,
    neg: f64,
    steep: f64,
    cubic: f64,
    k: f64,
}

impl Curve2 {
    pub fn new(wt: f64, wa: f64, wc: f64, k: f64) -> Self {
        let on = |w: f64| if w > 1e-4 { w } else { 0.0 };
        Self { pos: on(wt + wa), neg: on(wt), steep: on(wa), cubic: on(wc), k }
    }

    /// Σ weight · `g`, a function of |u|; `r`: 1/k to the power the steep half is scaled by.
    #[inline(always)]
    fn blend(&self, up: f64x2, a: f64x2, r: f64, g: impl Fn(f64x2) -> f64x2) -> f64x2 {
        let one = f64x2::splat;
        if self.steep == 0.0 {
            return up.select(one(self.pos), one(self.neg)) * g(a);
        }
        if self.neg == 0.0 {
            return up.select(one(self.pos), one(self.steep * r)) * g(up.select(a, a * self.k));
        }
        let y = up.select(one(self.pos), one(self.neg)) * g(a);
        if up.all() {
            y
        } else {
            y + (!up & (g(a * self.k) * (self.steep * r)))
        }
    }

    /// The curve.
    #[inline(always)]
    pub fn f(&self, u: f64x2) -> f64x2 {
        let up = u.simd_ge(f64x2::ZERO);
        let a = u.abs();
        let mut y = self.blend(up, a, 1.0 / self.k, tanh);
        if self.cubic > 0.0 {
            // cubic soft clipper, unity slope at 0, flat from |u| = 1.5
            let x = (a * (1.0 / 1.5)).fast_min(f64x2::ONE);
            y += self.cubic * 1.5 * (x - x * x * x * (1.0 / 3.0));
        }
        up.select(y, -y)
    }

    /// Its antiderivative, 0 at 0.
    #[inline(always)]
    pub fn big_f(&self, u: f64x2) -> f64x2 {
        let up = u.simd_ge(f64x2::ZERO);
        let a = u.abs();
        let mut y = self.blend(up, a, 1.0 / (self.k * self.k), lncosh);
        if self.cubic > 0.0 {
            let x = a * (1.0 / 1.5);
            let z = x * x;
            let near = 1.5 * (z * 0.5 - z * z * (1.0 / 12.0));
            y += self.cubic * 1.5 * x.simd_le(f64x2::ONE).select(near, x - 0.375);
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_functions_are_exact_to_the_last_bits() {
        for i in 0..=200_000 {
            let a = i as f64 * 1e-4;
            let v = f64x2::from_array([a, 0.3]);
            let want = a + (-2.0 * a).exp().ln_1p() - LN_2;
            let got = lncosh(v).to_array()[0];
            assert!((got - want).abs() < 1e-15 * a.max(1.0) * 4.0, "lncosh {a}: {got} vs {want}");
            let got = tanh(v).to_array()[0];
            assert!((got - a.tanh()).abs() < 1e-15, "tanh {a}: {got} vs {}", a.tanh());
        }
        assert_eq!(exp_neg(f64x2::splat(0.0)).to_array(), [1.0; 2]);
        assert!(exp_neg(f64x2::splat(-1e9)).to_array()[0] < 1e-300);
    }
}
