//! The shared state-variable filter: one filter core for every device that sweeps a cutoff
//! (Build's Sweep today; the suite's filter engines later), so they all sound and move alike.

use std::f32::consts::PI;

use super::super::flush;

/// Coefficients of a [`Svf`] (zero-delay-feedback state-variable filter, A. Simper): stable
/// and click-free while the cutoff moves every sample.
#[derive(Clone, Copy, Debug)]
pub struct SvfCoefs {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoefs {
    pub fn new(fc: f32, q: f32, sr: f32) -> Self {
        let g = (PI * fc.clamp(5.0, 0.49 * sr) / sr).tan();
        let k = 1.0 / q.max(0.05);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        SvfCoefs { k, a1, a2, a3: g * a2 }
    }
}

impl Default for SvfCoefs {
    fn default() -> Self {
        SvfCoefs::new(1000.0, 0.707, 48_000.0)
    }
}

/// One channel of a state-variable filter; `tick` gives (low, band, high).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline]
    pub fn tick(&mut self, c: &SvfCoefs, v0: f32) -> (f32, f32, f32) {
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        (v2, v1, v0 - c.k * v1 - v2)
    }
    pub fn reset(&mut self) {
        *self = Svf::default();
    }
}
