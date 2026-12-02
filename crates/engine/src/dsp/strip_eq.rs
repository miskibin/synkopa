//! A mixer insert's built-in EQ (FL's mixer-track EQ): a low shelf, a mid bell, a high shelf,
//! then a high-pass and a low-pass of 12, 24 or 48 dB/oct. Trapezoidal state-variable filters
//! (Simper), which stay clean while their frequency moves, so a filter sweep can be automated.
//!
//! No allocation: everything lives in fixed arrays inside the insert. Parameter changes glide
//! (≈20 ms, coefficients every [`SUB`] samples); switching the section, or one filter, on or off
//! crossfades with the dry signal (≈10 ms), and a new slope fades in over the old one (≈30 ms)
//! while the bands play on, so nothing clicks.

use std::f32::consts::PI;

use super::flush;
use crate::model::{FilterSlope, StripEq};

/// Samples between coefficient updates.
const SUB: usize = 32;
/// Time constant of the parameter glide, seconds.
const GLIDE_S: f32 = 0.02;
/// On / off and slope-change crossfade, seconds.
const FADE_S: f32 = 0.01;
/// Where the high-pass rests while out of the path (it keeps running there, warm).
const HP_REST: f32 = 10.0;
/// How long (seconds) the filters are taken to ring on after the input stops: well past the
/// ring-down of the steepest high-pass at its lowest corner.
const TAIL_S: f32 = 1.0;
/// Butterworth Q of each second-order section for 1, 2 and 4 sections (12/24/48 dB/oct).
const BUTTER: [[f32; 4]; 3] = [
    [std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0, 0.0],
    [0.541_196_1, 1.306_563, 0.0, 0.0],
    [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4],
];
/// A slope change with a filter in the path: the new slope's filters fade in over the old.
const SLOPE_FADE_S: f32 = 0.03;

/// `v` one step of `d` toward `goal`.
#[inline(always)]
fn step(v: f32, goal: f32, d: f32) -> f32 {
    if goal > v {
        (v + d).min(goal)
    } else {
        (v - d).max(goal)
    }
}

#[derive(Clone, Copy, Default)]
struct Coef {
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

#[derive(Clone, Copy)]
enum Kind {
    LowShelf,
    Bell,
    HighShelf,
    Highpass,
    Lowpass,
}

impl Coef {
    /// `f` in Hz (clamped below Nyquist), `q`, `db` (bands only).
    fn new(kind: Kind, sr: f32, f: f32, q: f32, db: f32) -> Self {
        let t = (PI * f.clamp(5.0, sr * 0.49) / sr).tan();
        let a = 10f32.powf(db / 40.0);
        let (g, k, m0, m1, m2) = match kind {
            Kind::LowShelf => {
                let k = 1.0 / q;
                (t / a.sqrt(), k, 1.0, k * (a - 1.0), a * a - 1.0)
            }
            Kind::HighShelf => {
                let k = 1.0 / q;
                (t * a.sqrt(), k, a * a, k * (1.0 - a) * a, 1.0 - a * a)
            }
            Kind::Bell => {
                let k = 1.0 / (q * a);
                (t, k, 1.0, k * (a * a - 1.0), 0.0)
            }
            Kind::Highpass => {
                let k = 1.0 / q;
                (t, k, 1.0, -k, -1.0)
            }
            Kind::Lowpass => (t, 1.0 / q, 0.0, 0.0, 1.0),
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2, m0, m1, m2 }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    ic1: f32,
    ic2: f32,
}

impl State {
    #[inline(always)]
    fn tick(&mut self, c: &Coef, v0: f32) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        c.m0 * v0 + c.m1 * v1 + c.m2 * v2
    }
}

/// One-pole glide of `cur` toward `to`; snaps when within `eps`.
#[inline]
fn glide(cur: &mut f32, to: f32, a: f32, eps: f32) -> bool {
    let d = to - *cur;
    if d.abs() <= eps {
        *cur = to;
        true
    } else {
        *cur += d * a;
        false
    }
}

/// The high-pass and low-pass sections of one slope: their coefficients and both channels' state.
#[derive(Clone, Copy)]
struct FilterBank {
    slope: FilterSlope,
    hp: [Coef; 4],
    lp: [Coef; 4],
    st: [[State; 8]; 2],
}

impl FilterBank {
    fn new(slope: FilterSlope) -> Self {
        Self { slope, hp: [Coef::default(); 4], lp: [Coef::default(); 4], st: [[State::default(); 8]; 2] }
    }

    fn tune(&mut self, sr: f32, fh: f32, fl: f32) {
        let qs = &BUTTER[match self.slope {
            FilterSlope::Gentle => 0,
            FilterSlope::Normal => 1,
            FilterSlope::Hard => 2,
        }];
        for s in 0..self.slope.stages() {
            self.hp[s] = Coef::new(Kind::Highpass, sr, fh, qs[s], 0.0);
            self.lp[s] = Coef::new(Kind::Lowpass, sr, fl, qs[s], 0.0);
        }
    }

    /// Both filters on `y` of channel `ch`, each blended with what it was given by its own
    /// weight. Both always run (resting corners when out), so their state is warm whenever
    /// one fades in, and a filter leaves by a crossfade, never in one sample.
    #[inline(always)]
    fn tick(&mut self, ch: usize, y: f32, hp_w: f32, lp_w: f32) -> f32 {
        let n = self.slope.stages();
        let st = &mut self.st[ch];
        let mut h = y;
        for s in 0..n {
            h = st[s].tick(&self.hp[s], h);
        }
        let y = y + (h - y) * hp_w;
        let mut l = y;
        for s in 0..n {
            l = st[4 + s].tick(&self.lp[s], l);
        }
        y + (l - y) * lp_w
    }
}

/// The running strip EQ of one insert.
#[derive(Clone)]
pub struct StripEqRt {
    /// What the project (or an automation) asks for.
    target: StripEq,
    /// Smoothed band gains (dB) and corners (log2 Hz).
    gain: [f32; 3],
    freq: [f32; 3],
    /// Smoothed filter corners (log2 Hz) and how far each filter is in the path, 0..1.
    hp: f32,
    lp: f32,
    hp_w: f32,
    lp_w: f32,
    /// The filters in use, and the bank of a new slope fading in over them (`xf` 0..1).
    bank: [FilterBank; 2],
    cur: usize,
    switching: bool,
    xf: f32,
    /// Crossfade of the whole section with the dry signal, 0..1.
    wet: f32,
    coef: [Coef; 3],
    st: [[State; 3]; 2],
    /// The sample rate of the last block (for [`Self::tail_samples`]).
    sr: f32,
}

impl Default for StripEqRt {
    fn default() -> Self {
        Self::new(StripEq::default())
    }
}

impl StripEqRt {
    pub fn new(p: StripEq) -> Self {
        let p = p.sanitized();
        let mut s = Self {
            target: p,
            gain: [0.0; 3],
            freq: [0.0; 3],
            hp: HP_REST.log2(),
            lp: 0.0,
            hp_w: 0.0,
            lp_w: 0.0,
            bank: [FilterBank::new(p.slope); 2],
            cur: 0,
            switching: false,
            xf: 0.0,
            wet: 0.0,
            coef: [Coef::default(); 3],
            st: [[State::default(); 3]; 2],
            sr: 48_000.0,
        };
        s.snap(48_000.0);
        // a section built on starts on, so a rebuilt graph does not fade the EQ back in
        if s.wants_on() {
            s.wet = 1.0;
        }
        s
    }

    /// New settings (from the project or an automation); they glide in.
    pub fn set(&mut self, p: StripEq) {
        self.target = p.sanitized();
    }

    /// One parameter (`StripEq::PARAMS` index), in its own unit.
    pub fn set_param(&mut self, idx: usize, x: f32) {
        let mut t = self.target;
        t.set(idx, x);
        self.target = t.sanitized();
    }

    pub fn target(&self) -> &StripEq {
        &self.target
    }

    fn wants_on(&self) -> bool {
        !self.target.is_flat()
    }

    /// Nothing to do this block: off (or flat) and fully faded out.
    pub fn idle(&self) -> bool {
        self.wet == 0.0 && !self.wants_on()
    }

    /// The low-pass's resting corner when out: just under Nyquist.
    fn lp_rest(sr: f32) -> f32 {
        (sr * 0.49).min(30_000.0).log2()
    }

    /// Jumps the smoothed values to the target and clears the filters (while faded out).
    fn snap(&mut self, sr: f32) {
        let t = self.target;
        self.gain = [t.lo, t.mid, t.hi];
        self.freq = [t.lo_f.log2(), t.mid_f.log2(), t.hi_f.log2()];
        let (hp_on, lp_on) = (t.hp > StripEq::HP_OFF, t.lp < StripEq::LP_OFF);
        self.hp = if hp_on { t.hp.log2() } else { HP_REST.log2() };
        self.lp = if lp_on { t.lp.log2() } else { Self::lp_rest(sr) };
        self.hp_w = if hp_on { 1.0 } else { 0.0 };
        self.lp_w = if lp_on { 1.0 } else { 0.0 };
        self.bank = [FilterBank::new(t.slope); 2];
        self.cur = 0;
        self.switching = false;
        self.xf = 0.0;
        self.st = [[State::default(); 3]; 2];
    }

    /// Glides one sub-block's worth and computes the coefficients. Returns the weight each
    /// filter is heading for.
    fn update(&mut self, sr: f32, len: usize) -> (f32, f32) {
        let t = self.target;
        let a = 1.0 - (-(len as f32) / (GLIDE_S * sr)).exp();
        let gt = [t.lo, t.mid, t.hi];
        let ft = [t.lo_f.log2(), t.mid_f.log2(), t.hi_f.log2()];
        for b in 0..3 {
            glide(&mut self.gain[b], gt[b], a, 0.005);
            glide(&mut self.freq[b], ft[b], a, 0.001);
        }
        // a filter fades in from its resting corner and sweeps to its own; one going out fades
        // to dry where it is, then rests (its state stays warm: both always run)
        let hp_want = t.hp > StripEq::HP_OFF;
        if hp_want {
            glide(&mut self.hp, t.hp.log2(), a, 0.001);
        } else if self.hp_w == 0.0 {
            self.hp = HP_REST.log2();
        }
        let lp_want = t.lp < StripEq::LP_OFF;
        if lp_want {
            glide(&mut self.lp, t.lp.log2(), a, 0.001);
        } else if self.lp_w == 0.0 {
            self.lp = Self::lp_rest(sr);
        }
        // a new slope: with no filter in the path it just takes over; otherwise a second bank
        // with the new slope fades in over the old one, and the bands are left alone
        if !self.switching && t.slope != self.bank[self.cur].slope {
            let quiet = !hp_want && !lp_want && self.hp_w == 0.0 && self.lp_w == 0.0;
            if quiet {
                self.bank[self.cur] = FilterBank::new(t.slope);
            } else {
                self.bank[1 - self.cur] = FilterBank::new(t.slope);
                self.switching = true;
                self.xf = 0.0;
            }
        }
        let kinds = [Kind::LowShelf, Kind::Bell, Kind::HighShelf];
        let qs = [StripEq::SHELF_Q, StripEq::MID_Q, StripEq::SHELF_Q];
        for b in 0..3 {
            self.coef[b] = Coef::new(kinds[b], sr, self.freq[b].exp2(), qs[b], self.gain[b]);
        }
        let (fh, fl) = (self.hp.exp2(), self.lp.exp2());
        self.bank[self.cur].tune(sr, fh, fl);
        if self.switching {
            self.bank[1 - self.cur].tune(sr, fh, fl);
        }
        (if hp_want { 1.0 } else { 0.0 }, if lp_want { 1.0 } else { 0.0 })
    }

    /// Filters `l`/`r[..n]` in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, sr: f32) {
        self.sr = sr;
        if self.idle() {
            return;
        }
        let fade = 1.0 / (FADE_S * sr).max(1.0);
        let xfade = 1.0 / (SLOPE_FADE_S * sr).max(1.0);
        let mut i = 0;
        while i < n {
            let len = SUB.min(n - i);
            let goal = if self.wants_on() { 1.0 } else { 0.0 };
            let (mut hp_goal, mut lp_goal) = (self.hp_w, self.lp_w);
            if self.wet == 0.0 {
                if goal == 0.0 {
                    // faded out: what follows passes dry; settle so the next start is clean
                    self.snap(sr);
                    return;
                }
                // starting from silence of the section: no glide
                self.snap(sr);
                (hp_goal, lp_goal) = self.update(sr, len);
            } else if goal == 1.0 {
                (hp_goal, lp_goal) = self.update(sr, len);
            }
            // fading out (switched off or gone flat): the filters stay as they are while the dry
            // signal takes over, so nothing sweeps on the way out
            for j in i..i + len {
                self.wet = step(self.wet, goal, fade);
                self.hp_w = step(self.hp_w, hp_goal, fade);
                self.lp_w = step(self.lp_w, lp_goal, fade);
                if self.switching {
                    self.xf = (self.xf + xfade).min(1.0);
                }
                let (w, hw, lw, xf) = (self.wet, self.hp_w, self.lp_w, self.xf);
                for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                    let x = buf[j];
                    let st = &mut self.st[ch];
                    // every band runs, flat or not (a flat band passes its input exactly), so
                    // one leaving 0 dB starts from warm state
                    let mut y = x;
                    for b in 0..3 {
                        y = st[b].tick(&self.coef[b], y);
                    }
                    let mut z = self.bank[self.cur].tick(ch, y, hw, lw);
                    if self.switching {
                        let zn = self.bank[1 - self.cur].tick(ch, y, hw, lw);
                        z += (zn - z) * xf;
                    }
                    buf[j] = x + (z - x) * w;
                }
                if self.switching && self.xf >= 1.0 {
                    self.cur = 1 - self.cur;
                    self.switching = false;
                    self.xf = 0.0;
                }
            }
            i += len;
        }
    }

    /// Takes over a running EQ's filters, glide and crossfade (a rebuilt graph), keeping the
    /// settings this one was built with as its target.
    pub fn carry(&mut self, old: &Self) {
        let t = self.target;
        *self = old.clone();
        self.target = t;
    }

    /// Samples of silent input after which the section puts out silence too (0 while it is
    /// out of the path): the insert's silence skipping must run it that long.
    pub fn tail_samples(&self) -> usize {
        if self.idle() {
            0
        } else {
            (TAIL_S * self.sr) as usize
        }
    }

    /// Clears the filters' memory (an insert parked on silence: it wakes up from rest).
    pub fn reset(&mut self) {
        self.st = [[State::default(); 3]; 2];
        for b in &mut self.bank {
            b.st = [[State::default(); 8]; 2];
        }
    }
}

#[cfg(test)]
#[path = "strip_eq_tests.rs"]
mod tests;
