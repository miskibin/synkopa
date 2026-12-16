//! The shared sweep filter: an optional low cut, a 24 dB high-pass that climbs from 20 Hz to
//! [`SWEEP_TOP_HZ`] with rising resonance, and a 24 dB low-pass that closes down to
//! [`DIP_LOW_HZ`]. Each stage blends in from fully bypassed, so at 0 it is an exact
//! pass-through. Build's Sweep runs it today; the suite's filter engines can share it.

use super::svf::{Svf, SvfCoefs};

/// Highest high-pass cutoff (Hz), at amount 1.
pub const SWEEP_TOP_HZ: f32 = 1200.0;
/// Lowest low-pass cutoff (Hz), at amount 1.
pub const DIP_LOW_HZ: f32 = 600.0;

/// A stereo sweep filter. Set the cutoffs at control rate with [`SweepFilter::set`]; run every
/// sample with [`SweepFilter::tick`], passing the per-sample (smoothed) amounts for the blends.
#[derive(Clone, Copy, Debug, Default)]
pub struct SweepFilter {
    lc: [Svf; 2],
    hp: [[Svf; 2]; 2],
    lp: [[Svf; 2]; 2],
    c_lc: SvfCoefs,
    c_hp: [SvfCoefs; 2],
    c_lp: [SvfCoefs; 2],
}

impl SweepFilter {
    /// The high-pass cutoff (Hz) at amount `hp` (0..1).
    pub fn hp_hz(hp: f32) -> f32 {
        20.0 * (SWEEP_TOP_HZ / 20.0).powf(hp.clamp(0.0, 1.0))
    }

    /// The low-pass cutoff (Hz) at amount `lp` (0..1).
    pub fn lp_hz(lp: f32) -> f32 {
        20_000.0 * (DIP_LOW_HZ / 20_000.0).powf(lp.clamp(0.0, 1.0))
    }

    /// Cutoffs for the next samples: high-pass amount `hp`, low-pass amount `lp` (0..1) and the
    /// low cut (Hz). Control rate.
    pub fn set(&mut self, hp: f32, lp: f32, lowcut: f32, sr: f32) {
        let fc = Self::hp_hz(hp);
        self.c_hp = [SvfCoefs::new(fc, 0.541, sr), SvfCoefs::new(fc, 1.307 + 1.3 * hp, sr)];
        let fl = Self::lp_hz(lp);
        self.c_lp = [SvfCoefs::new(fl, 0.541, sr), SvfCoefs::new(fl, 1.307, sr)];
        self.c_lc = SvfCoefs::new(lowcut, 0.707, sr);
    }

    /// One stereo frame. The low cut comes in over the first quarter of either amount, each
    /// filter over its first 5 %.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], hp: f32, lp: f32) -> [f32; 2] {
        let lcw = (hp.max(lp) * 4.0).min(1.0);
        let hpw = (hp * 20.0).min(1.0);
        let lpw = (lp * 20.0).min(1.0);
        let mut out = x;
        for (c, xc) in out.iter_mut().enumerate() {
            let a = self.lc[c].tick(&self.c_lc, *xc).2;
            let y = *xc + (a - *xc) * lcw;
            let h1 = self.hp[0][c].tick(&self.c_hp[0], y).2;
            let h2 = self.hp[1][c].tick(&self.c_hp[1], h1).2;
            let y = y + (h2 - y) * hpw;
            let l1 = self.lp[0][c].tick(&self.c_lp[0], y).0;
            let l2 = self.lp[1][c].tick(&self.c_lp[1], l1).0;
            *xc = y + (l2 - y) * lpw;
        }
        out
    }

    /// Clears the filters' memory (the cutoffs stay).
    pub fn reset(&mut self) {
        self.lc = [Svf::default(); 2];
        self.hp = [[Svf::default(); 2]; 2];
        self.lp = [[Svf::default(); 2]; 2];
    }
}
