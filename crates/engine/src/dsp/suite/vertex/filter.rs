//! Vertex's voice filters: the **Clean** family (zero-delay-feedback state-variable filters,
//! low and high pass at 6–48 dB, band pass, notch, peak, all pass) and the **Analog** family
//! (Ladder, Cascade and Bite are the old synth's models from `poly::analog`, run unchanged;
//! Diode, Acid, State and Dirty are new). The analog models run at twice the sample rate.
//!
//! A [`FilterUnit`] holds two complete filter states: when its type, family, model or slope
//! changes, the new setting starts in the spare state and the output crossfades into it over
//! 20 ms, so a switch on a held note never clicks. Coefficients glide per sample between
//! control steps (no zipper noise under fast modulation). Every state is bounded (a guard
//! clamp) and flushed of denormals; the analog models' resonance loops run through soft
//! limiters.

use std::f32::consts::PI;

use crate::dsp::flush;
use crate::dsp::saturate_tanh;
use crate::dsp::shared::osc::{Halfband, Os2};
use crate::poly::analog::{self, Analog, Coef};

/// Largest state any model holds (a finite input never gets near it).
const GUARD: f32 = 64.0;

pub mod family {
    pub const CLEAN: u8 = 0;
    pub const ANALOG: u8 = 1;
}

pub mod ctype {
    pub const LP: u8 = 0;
    pub const HP: u8 = 1;
    pub const BP: u8 = 2;
    pub const NOTCH: u8 = 3;
    pub const PEAK: u8 = 4;
    pub const AP: u8 = 5;
}

pub mod model {
    pub const LADDER: u8 = 0;
    pub const CASCADE: u8 = 1;
    pub const BITE: u8 = 2;
    pub const DIODE: u8 = 3;
    pub const ACID: u8 = 4;
    pub const STATE: u8 = 5;
    pub const DIRTY: u8 = 6;
}

/// The analog modes, the same numbering as `poly::analog::mode`.
pub mod amode {
    pub const LP12: u8 = 0;
    pub const LP24: u8 = 1;
    pub const BP: u8 = 2;
    pub const HP: u8 = 3;
    pub const NOTCH: u8 = 4;
}

/// The discrete part of a filter's settings: a change crossfades.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FiltCfg {
    pub on: bool,
    pub family: u8,
    pub ctype: u8,
    /// 0..4 = 6, 12, 24, 36, 48 dB.
    pub slope: u8,
    pub model: u8,
    pub amode: u8,
    pub scream: bool,
}

/// The continuous part, one value per sample (glided by the voice).
#[derive(Clone, Copy, Debug, Default)]
pub struct FiltIn {
    /// tan(π·fc/fs) for the Clean family and tan(π·fc/(2·fs)) for the Analog family's 2×.
    pub g: f32,
    pub g2: f32,
    /// 0..1
    pub res: f32,
    /// 0..1
    pub drive: f32,
    /// Peak gain (linear) for the Peak type.
    pub peak: f32,
}

/// Butterworth damping (k = 1/Q) of each section for 12, 24, 36 and 48 dB.
const BUTTER: [[f32; 4]; 4] = [[1.414, 0.0, 0.0, 0.0], [1.848, 0.765, 0.0, 0.0], [1.932, 1.414, 0.518, 0.0], [1.962, 1.663, 1.111, 0.390]];

/// One state-variable section's state (trapezoidal integrators).
#[derive(Clone, Copy, Debug, Default)]
struct Sv {
    ic1: f32,
    ic2: f32,
}

impl Sv {
    /// (low, band, high) for `g`, damping `k`.
    #[inline]
    fn tick(&mut self, x: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - k * v1 - v2)
    }

    fn guard(&mut self) {
        for v in [&mut self.ic1, &mut self.ic2] {
            *v = if v.is_finite() { flush(v.clamp(-GUARD, GUARD)) } else { 0.0 };
        }
    }
}

/// A trapezoidal one-pole low pass with gain `gg = g/(1+g)`.
#[inline]
fn lp1(s: &mut f32, x: f32, gg: f32) -> f32 {
    let v = (x - *s) * gg;
    let y = v + *s;
    *s = y + v;
    y
}

/// The new analog models' state (one channel): four integrators, the last outputs, a high-pass
/// in the Acid feedback path.
#[derive(Clone, Copy, Debug, Default)]
struct Mine {
    s: [f32; 4],
    y: [f32; 4],
    u: f32,
    hp: f32,
    sv: [Sv; 2],
}

impl Mine {
    fn guard(&mut self) {
        for v in self.s.iter_mut().chain(self.y.iter_mut()).chain([&mut self.u, &mut self.hp]) {
            *v = if v.is_finite() { flush(v.clamp(-GUARD, GUARD)) } else { 0.0 };
        }
        self.sv.iter_mut().for_each(Sv::guard);
    }

    #[inline]
    fn taps(&self, mode: u8, u: f32) -> f32 {
        let [y1, y2, y3, y4] = self.y;
        match mode {
            amode::LP12 => y2,
            amode::BP => 4.0 * (y2 - 2.0 * y3 + y4),
            amode::HP => u - 2.0 * y1 + y2,
            amode::NOTCH => u - 2.0 * y1 + 2.0 * y2,
            _ => y4,
        }
    }

    /// Four one-pole stages fed `u`; stage outputs into `self.y`.
    #[inline]
    fn stages(&mut self, u: f32, gg: f32, sat: bool) {
        let mut x = u;
        for i in 0..4 {
            let inp = if sat { saturate_tanh(x) } else { x };
            x = lp1(&mut self.s[i], inp, gg);
            self.y[i] = x;
        }
        for v in self.s.iter_mut() {
            *v = v.clamp(-GUARD, GUARD);
        }
    }

    /// A diode ladder: the feedback runs through an asymmetric diode pair; resonance thins the
    /// bass (no compensation), like the classic diode-ladder monosynths.
    #[inline]
    fn diode(&mut self, x: f32, g: f32, res: f32, mode: u8) -> f32 {
        let gg = g / (1.0 + g);
        let k = 4.3 * res;
        let fb = self.y[3];
        let d = if fb >= 0.0 { saturate_tanh(fb) } else { saturate_tanh(1.4 * fb) / 1.4 };
        let u = saturate_tanh(x * 0.8 - k * d);
        self.stages(u, gg, false);
        self.u = u;
        self.taps(mode, u) * 1.25
    }

    /// The acid filter: a diode-style four-pole whose feedback is high-passed (the bass falls
    /// away as resonance rises) and capped just under self-oscillation (Squelch); Scream lets
    /// the loop gain go past it, through the soft limiter.
    #[inline]
    fn acid(&mut self, x: f32, g: f32, res: f32, mode: u8, scream: bool) -> f32 {
        let gg = g / (1.0 + g);
        let k = if scream { 5.2 * res } else { 3.3 * res };
        // feedback high pass at about a tenth of the cutoff
        let hg = (0.1 * g) / (1.0 + 0.1 * g);
        let fb = self.y[3];
        let low = lp1(&mut self.hp, fb, hg);
        let fbh = fb - low;
        let u = saturate_tanh(x * 0.9 - k * saturate_tanh(fbh));
        self.stages(u, gg, false);
        self.u = u;
        self.taps(mode, u) * (1.0 + 0.25 * k)
    }

    /// A state-variable filter whose band integrator saturates (a soft, singing 12 dB);
    /// LP 24 adds a clean second section.
    #[inline]
    fn state(&mut self, x: f32, g: f32, res: f32, mode: u8) -> f32 {
        let k = 2.0 - 1.985 * res;
        let (lo, bp, hp) = self.sv[0].tick(x, g, k);
        self.sv[0].ic1 = saturate_tanh(self.sv[0].ic1 * 0.5) * 2.0;
        match mode {
            amode::LP24 => self.sv[1].tick(lo, g, 1.414).0,
            amode::BP => bp * k.max(0.3),
            amode::HP => hp,
            amode::NOTCH => lo + hp,
            _ => lo,
        }
    }

    /// A ladder driven hard into saturating stages, with an asymmetric clip in the loop.
    #[inline]
    fn dirty(&mut self, x: f32, g: f32, res: f32, mode: u8) -> f32 {
        let gg = g / (1.0 + g);
        let k = 4.4 * res;
        let fb = self.y[3];
        let c = saturate_tanh(fb + 0.15) - saturate_tanh(0.15);
        let u = saturate_tanh(2.5 * x - k * c);
        self.stages(u, gg, true);
        self.u = u;
        self.taps(mode, u) * 0.7
    }
}

/// One complete filter state (both channels, every family), used as one side of a unit.
#[derive(Clone, Copy, Default)]
struct Side {
    cfg: FiltCfg,
    sv: [[Sv; 4]; 2],
    op: [f32; 2],
    an: [Analog; 2],
    mine: [Mine; 2],
    os: [Os2; 2],
}

impl Side {
    fn reset(&mut self) {
        let cfg = self.cfg;
        *self = Side::default();
        self.cfg = cfg;
    }

    fn guard(&mut self) {
        for ch in 0..2 {
            self.sv[ch].iter_mut().for_each(Sv::guard);
            self.op[ch] = if self.op[ch].is_finite() { flush(self.op[ch].clamp(-GUARD, GUARD)) } else { 0.0 };
            self.an[ch].flush();
            self.mine[ch].guard();
        }
    }

    #[inline]
    fn clean(&mut self, ch: usize, x: f32, p: &FiltIn) -> f32 {
        let c = self.cfg;
        let g = p.g;
        let res = p.res.clamp(0.0, 1.0);
        let sv = &mut self.sv[ch];
        match c.ctype {
            ctype::LP | ctype::HP => {
                if c.slope == 0 {
                    let gg = g / (1.0 + g);
                    let lo = lp1(&mut self.op[ch], x, gg);
                    return if c.ctype == ctype::LP { lo } else { x - lo };
                }
                let n = c.slope as usize; // sections: 1..4
                let ks = &BUTTER[n - 1];
                let mut y = x;
                for (i, s) in sv.iter_mut().enumerate().take(n) {
                    let mut k = ks[i];
                    if i == n - 1 {
                        // resonance narrows the last section down to near self-oscillation
                        k *= 1.0 - 0.985 * res;
                    }
                    let (lo, _, hi) = s.tick(y, g, k);
                    y = if c.ctype == ctype::LP { lo } else { hi };
                }
                y
            }
            _ => {
                let k = 1.414 * (1.0 - 0.985 * res) + 0.005;
                let n = if c.slope >= 2 { 2 } else { 1 };
                let mut y = x;
                for s in sv.iter_mut().take(n) {
                    let (_, bp, _) = s.tick(y, g, k);
                    y = match c.ctype {
                        ctype::BP => bp * k,
                        ctype::NOTCH => y - k * bp,
                        ctype::PEAK => y + (p.peak - 1.0) * k * bp,
                        _ => y - 2.0 * k * bp,
                    };
                }
                y
            }
        }
    }

    #[inline]
    fn analog(&mut self, ch: usize, x: f32, p: &FiltIn, hb: &Halfband) -> f32 {
        let c = self.cfg;
        let g2 = p.g2;
        let res = p.res.clamp(0.0, 1.0);
        let (an, mine) = (&mut self.an[ch], &mut self.mine[ch]);
        match c.model {
            model::LADDER | model::CASCADE | model::BITE => {
                let m = match c.model {
                    model::LADDER => analog::model::LADDER,
                    model::CASCADE => analog::model::CASCADE,
                    _ => analog::model::BITE,
                };
                let coef = Coef::new(m, c.amode, g2, res);
                self.os[ch].process(x, hb, |s| an.tick(s, &coef, m, c.amode))
            }
            model::DIODE => self.os[ch].process(x, hb, |s| mine.diode(s, g2, res, c.amode)),
            model::ACID => self.os[ch].process(x, hb, |s| mine.acid(s, g2, res, c.amode, c.scream)),
            model::STATE => self.os[ch].process(x, hb, |s| mine.state(s, g2, res, c.amode)),
            _ => self.os[ch].process(x, hb, |s| mine.dirty(s, g2, res, c.amode)),
        }
    }

    /// One stereo sample through this side.
    #[inline]
    fn tick(&mut self, l: f32, r: f32, p: &FiltIn, hb: &Halfband) -> (f32, f32) {
        if !self.cfg.on {
            return (l, r);
        }
        // drive: up to +24 dB into the filter; Clean saturates before it, the analog models
        // saturate inside their own loops
        let dg = 1.0 + 15.0 * p.drive * p.drive;
        if self.cfg.family == family::CLEAN {
            let pre = |x: f32| if p.drive > 0.0 { saturate_tanh(x * dg) / dg.sqrt() } else { x };
            (self.clean(0, pre(l), p), self.clean(1, pre(r), p))
        } else {
            let post = 1.0 / dg.sqrt();
            (self.analog(0, l * dg, p, hb) * post, self.analog(1, r * dg, p, hb) * post)
        }
    }
}

/// Crossfade time between two filter settings.
const XFADE_S: f32 = 0.02;

/// One voice filter: two sides for click-free switches.
#[derive(Clone, Copy, Default)]
pub struct FilterUnit {
    sides: [Side; 2],
    cur: usize,
    /// Crossfade progress towards `cur` (1 = done).
    xf: f32,
}

impl FilterUnit {
    /// A fresh unit set to `cfg` (a new voice).
    pub fn start(&mut self, cfg: FiltCfg) {
        *self = FilterUnit::default();
        self.sides[0].cfg = cfg;
        self.xf = 1.0;
    }

    pub fn cfg(&self) -> FiltCfg {
        self.sides[self.cur].cfg
    }

    /// New discrete settings: from now the output crossfades into them.
    pub fn set_cfg(&mut self, cfg: FiltCfg) {
        if cfg == self.sides[self.cur].cfg {
            return;
        }
        let next = 1 - self.cur;
        self.sides[next].reset();
        self.sides[next].cfg = cfg;
        self.cur = next;
        self.xf = 0.0;
    }

    pub fn guard(&mut self) {
        self.sides.iter_mut().for_each(Side::guard);
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, p: &FiltIn, hb: &Halfband, sr: f32) -> (f32, f32) {
        let (a, b) = self.sides[self.cur].tick(l, r, p, hb);
        if self.xf >= 1.0 {
            return (a, b);
        }
        let (c, d) = self.sides[1 - self.cur].tick(l, r, p, hb);
        self.xf = (self.xf + 1.0 / (XFADE_S * sr)).min(1.0);
        let w = self.xf;
        (c + (a - c) * w, d + (b - d) * w)
    }
}

/// tan(π·fc/fs) with the cutoff kept below Nyquist.
#[inline]
pub fn g_of(fc: f32, fs: f32) -> f32 {
    (PI * fc.clamp(5.0, 0.49 * fs) / fs).tan()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(cfg: FiltCfg, fc: f32, res: f32, f: f32) -> f32 {
        let sr = 48_000.0;
        let hb = Halfband::new();
        let mut u = FilterUnit::default();
        u.start(cfg);
        let p = FiltIn { g: g_of(fc, sr), g2: g_of(fc, 2.0 * sr), res, drive: 0.0, peak: 2.0 };
        let mut pk = 0f32;
        for i in 0..24_000 {
            let x = 0.01 * (std::f64::consts::TAU * (f as f64 * i as f64 / sr as f64).fract()).sin() as f32;
            let (y, _) = u.tick(x, x, &p, &hb, sr);
            if i > 12_000 {
                pk = pk.max(y.abs());
            }
        }
        pk / 0.01
    }

    fn clean(ct: u8, slope: u8) -> FiltCfg {
        FiltCfg { on: true, family: family::CLEAN, ctype: ct, slope, ..Default::default() }
    }

    #[test]
    fn clean_slopes_fall_at_their_rate() {
        for (slope, db_oct) in [(0u8, 6.0f32), (1, 12.0), (2, 24.0), (3, 36.0), (4, 48.0)] {
            // one and two octaves above a 1 kHz cutoff: steep enough to show the slope, high
            // enough above f32's floor for 48 dB/oct (−96 dB at the second point)
            let a = gain(clean(ctype::LP, slope), 1000.0, 0.0, 2000.0);
            let b = gain(clean(ctype::LP, slope), 1000.0, 0.0, 4000.0);
            let fall = 20.0 * (a / b).log10();
            assert!((fall - db_oct).abs() < db_oct * 0.25 + 1.0, "slope {slope}: {fall} dB/oct");
            let pass = gain(clean(ctype::LP, slope), 2000.0, 0.0, 100.0);
            assert!((pass - 1.0).abs() < 0.05, "slope {slope} passband {pass}");
        }
    }

    #[test]
    fn analog_models_are_low_passes_that_stay_bounded() {
        for m in 0..7u8 {
            let cfg = FiltCfg { on: true, family: family::ANALOG, model: m, amode: amode::LP24, ..Default::default() };
            let lo = gain(cfg, 1000.0, 0.2, 100.0);
            let hi = gain(cfg, 1000.0, 0.2, 8000.0);
            assert!(hi < lo * 0.2, "model {m}: {lo} vs {hi}");
        }
    }

    #[test]
    fn squelch_does_not_self_oscillate() {
        let sr = 48_000.0;
        let hb = Halfband::new();
        for fc in [200.0, 1000.0, 5000.0] {
            let mut u = FilterUnit::default();
            u.start(FiltCfg { on: true, family: family::ANALOG, model: model::ACID, amode: amode::LP24, ..Default::default() });
            let p = FiltIn { g: g_of(fc, sr), g2: g_of(fc, 2.0 * sr), res: 1.0, drive: 0.0, peak: 1.0 };
            let mut tail = 0f32;
            for i in 0..96_000 {
                let x = if i < 10 { 0.5 } else { 0.0 };
                let (y, _) = u.tick(x, x, &p, &hb, sr);
                if i > 72_000 {
                    tail = tail.max(y.abs());
                }
            }
            assert!(tail < 1e-4, "squelch rings on at {fc} Hz: {tail}");
        }
    }
}
