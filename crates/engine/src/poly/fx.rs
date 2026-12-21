//! The synth's global effects after the voice sum: drive → chorus → ping-pong delay → reverb.
//! Buffers are allocated in [`Fx::new`] (off the audio thread); processing never allocates.
//! The drive is the engine's character saturator (`dsp::saturator`, triode voicing, auto
//! gain) and the reverb is the engine's own `reverb_v2`.
//!
//! An effect whose mix is at 0 is skipped (a dry bass should not pay for a hall). When its mix
//! comes up on a held note it starts from silence and its input fades in, so nothing jumps. One
//! whose mix is automated never sleeps: its lines then already hold what was played.

use std::f32::consts::TAU;

use super::params::{ix, Patch, DELAY_BEATS};
use super::tables::{self, SINE};
use crate::dsp::flush;
use crate::dsp::reverb_v2::{idx, ReverbV2};
use crate::dsp::saturator::{self, Settings as SatSettings};
use crate::processor::{ParamBlock, ProcessCtx, Processor};

/// How long the input of an effect that wakes up takes to fade in (s).
const WAKE_S: f32 = 0.01;

/// Whether an effect may be skipped (see the module's notes).
#[derive(Default)]
struct Rest {
    /// Its mix is automated: never.
    automated: bool,
    asleep: bool,
    /// Its lines hold no signal.
    clean: bool,
    /// Input gain while it fades in, 0..1.
    fade: f32,
}

/// What an effect has to do for the next stretch.
#[derive(PartialEq)]
enum Turn {
    Skip,
    Run,
    /// Clear what is left from the last time, then run.
    WakeDirty,
}

impl Rest {
    /// `silent`: nothing of the effect can be heard at its mix.
    fn turn(&mut self, silent: bool) -> Turn {
        if silent && !self.automated {
            self.asleep = true;
            return Turn::Skip;
        }
        let woke = std::mem::take(&mut self.asleep);
        let dirty = woke && !self.clean;
        if woke {
            self.fade = 0.0;
        }
        self.clean = false;
        if dirty {
            Turn::WakeDirty
        } else {
            Turn::Run
        }
    }
    /// The effect was cleared; it plays from its first sample (a new note).
    fn reset(&mut self) {
        *self = Self { automated: self.automated, clean: true, asleep: false, fade: 1.0 };
    }
}

/// The next input gain of a fade-in.
#[inline(always)]
fn fade_in(g: &mut f32, step: f32) -> f32 {
    *g = (*g + step).min(1.0);
    *g
}

/// A delay line with linear-interpolated reads (power-of-two ring).
struct Line {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Line {
    fn new(min_len: usize) -> Self {
        let n = min_len.next_power_of_two();
        Self { buf: vec![0.0; n], mask: n - 1, w: 0 }
    }
    #[inline(always)]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & self.mask;
    }
    /// `d` samples behind the newest (d ≥ 1).
    #[inline(always)]
    fn read(&self, d: f32) -> f32 {
        let pos = self.w as f32 - d + self.buf.len() as f32;
        let i = pos as usize;
        let fr = pos - i as f32;
        let a = self.buf[i & self.mask];
        let b = self.buf[(i + 1) & self.mask];
        a + (b - a) * fr
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Stereo chorus, three types (`params::CHORUSES`):
/// * **Classic**: two voices per side, quadrature modulation between the sides.
/// * **Juno**: one bucket-brigade-style voice per side, a triangle LFO (0.6 Hz) moving the two
///   sides in opposite directions around 3.5 ms: the wide, liquid chorus of the classic Roland
///   polysynths.
/// * **Ensemble**: three voices per side 120° apart, each moved by a slow (0.6 Hz) and a fast
///   (6.1 Hz) sine, the right side 60° on: the shimmering, multiplied sound of a string machine.
///
/// A type change crossfades the wet signal over 30 ms, so it never clicks on a held note.
struct Chorus {
    l: Line,
    r: Line,
    ph1: f32,
    ph2: f32,
    /// Juno / Ensemble slow LFO and Ensemble fast LFO.
    ph_s: f32,
    ph_f: f32,
    mode: u8,
    from: u8,
    /// Crossfade from `from` to `mode`, 0 → 1.
    xf: f32,
    sine: &'static tables::Table,
}

const ENS_PH: [f32; 3] = [0.0, 1.0 / 3.0, 2.0 / 3.0];

impl Chorus {
    fn new(len: usize) -> Self {
        Self {
            l: Line::new(len),
            r: Line::new(len),
            ph1: 0.0,
            ph2: 0.25,
            ph_s: 0.0,
            ph_f: 0.0,
            mode: 0,
            from: 0,
            xf: 1.0,
            sine: tables::bank().table(SINE, 0, 0),
        }
    }

    /// sin 2π`ph`, 0 ≤ `ph` < 2.
    #[inline(always)]
    fn sin(&self, ph: f32) -> f32 {
        tables::read(self.sine, if ph >= 1.0 { ph - 1.0 } else { ph })
    }

    /// The wet left/right of chorus type `mode` at the current phases.
    #[inline(always)]
    fn wet(&self, mode: u8, ms: f32) -> (f32, f32) {
        match mode {
            1 => {
                // triangle −1..1
                let tri = 1.0 - 4.0 * (self.ph_s - 0.5).abs();
                let (d, m) = (3.5 * ms, 1.8 * ms);
                (self.l.read(d + m * tri), self.r.read(d - m * tri))
            }
            2 => {
                let (d, ms_, mf) = (6.0 * ms, 1.3 * ms, 0.14 * ms);
                let (mut wl, mut wr) = (0.0, 0.0);
                for k in ENS_PH {
                    let sl = self.sin(self.ph_s + k);
                    let fl = self.sin(self.ph_f + k);
                    let sr_ = self.sin(self.ph_s + k + 1.0 / 6.0);
                    let fr = self.sin(self.ph_f + k + 1.0 / 6.0);
                    wl += self.l.read(d + ms_ * sl + mf * fl);
                    wr += self.r.read(d + ms_ * sr_ + mf * fr);
                }
                (wl * (1.0 / 3.0), wr * (1.0 / 3.0))
            }
            _ => {
                let (d1, m1, d2, m2) = (11.0 * ms, 2.2 * ms, 17.0 * ms, 3.1 * ms);
                let (a, b) = (self.sin(self.ph1), self.sin(self.ph2));
                let (ac, bc) = (self.sin(self.ph1 + 0.25), self.sin(self.ph2 + 0.25));
                (0.5 * (self.l.read(d1 + m1 * a) + self.l.read(d2 + m2 * b)), 0.5 * (self.r.read(d1 + m1 * ac) + self.r.read(d2 - m2 * bc)))
            }
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], mix: f32, mode: u8, sr: f32, fade: &mut f32) {
        let ms = sr / 1000.0;
        if mode != self.mode {
            // a change during a crossfade restarts it from the type that sounds most
            self.from = if self.xf < 0.5 { self.from } else { self.mode };
            self.mode = mode;
            self.xf = 0.0;
        }
        let xf_step = 1.0 / (0.03 * sr);
        let (s1, s2, ss, sf) = (0.43 / sr, 0.27 / sr, 0.6 / sr, 6.1 / sr);
        for i in 0..l.len() {
            let g = fade_in(fade, 1.0 / (WAKE_S * sr));
            self.l.push(l[i] * g);
            self.r.push(r[i] * g);
            let (mut wl, mut wr) = self.wet(self.mode, ms);
            if self.xf < 1.0 {
                let (ol, or) = self.wet(self.from, ms);
                wl = ol + (wl - ol) * self.xf;
                wr = or + (wr - or) * self.xf;
                self.xf = (self.xf + xf_step).min(1.0);
            }
            l[i] = l[i] * (1.0 - 0.35 * mix) + wl * mix;
            r[i] = r[i] * (1.0 - 0.35 * mix) + wr * mix;
            for (ph, step) in [(&mut self.ph1, s1), (&mut self.ph2, s2), (&mut self.ph_s, ss), (&mut self.ph_f, sf)] {
                *ph += step;
                if *ph >= 1.0 {
                    *ph -= 1.0;
                }
            }
        }
    }
}

/// Ping-pong delay: the mono input enters the left line, each line feeds the other, so the
/// repeats alternate sides. The feedback path is band-limited (dark, thin repeats).
struct PingPong {
    l: Line,
    r: Line,
    d: f32,
    lp: f32,
    hp: f32,
    /// Coefficients: the time's glide, the feedback's low-pass and high-pass.
    kd: f32,
    alp: f32,
    ahp: f32,
}

impl PingPong {
    fn new(sr: f32) -> Self {
        let len = (sr * 2.6) as usize + 8;
        Self {
            l: Line::new(len),
            r: Line::new(len),
            d: 0.0,
            lp: 0.0,
            hp: 0.0,
            kd: 1.0 - (-1.0 / (0.06 * sr)).exp(),
            alp: 1.0 - (-TAU * 5500.0 / sr).exp(),
            ahp: 1.0 - (-TAU * 140.0 / sr).exp(),
        }
    }

    fn clear(&mut self) {
        self.l.clear();
        self.r.clear();
        self.lp = 0.0;
        self.hp = 0.0;
    }

    #[allow(clippy::too_many_arguments)]
    fn process(&mut self, l: &mut [f32], r: &mut [f32], mix: f32, fb: f32, target: f32, sr: f32, fade: &mut f32) {
        let max = (self.l.buf.len() - 4) as f32;
        let target = target.clamp(1.0, max);
        let (kd, alp, ahp) = (self.kd, self.alp, self.ahp);
        for i in 0..l.len() {
            self.d += (target - self.d) * kd;
            let yl = self.l.read(self.d);
            let yr = self.r.read(self.d);
            let x = 0.5 * (l[i] + r[i]) * fade_in(fade, 1.0 / (WAKE_S * sr)) + yr * fb;
            self.lp = flush(self.lp + (x - self.lp) * alp);
            self.hp = flush(self.hp + (self.lp - self.hp) * ahp);
            self.l.push(self.lp - self.hp);
            self.r.push(flush(yl));
            l[i] += yl * mix;
            r[i] += yr * mix;
        }
    }
}

/// Stereo Dimension / micro-spread: 4 short decorrelated delay taps mixed with opposite stereo
/// polarity (classic hardware dimension expander). Widens a patch without chorus pitch wobble.
struct Dimension {
    l: Line,
    r: Line,
    lp_l: f32,
    lp_r: f32,
    alp: f32,
}

impl Dimension {
    fn new(sr: f32) -> Self {
        let len = (sr * 0.03) as usize + 8;
        Self { l: Line::new(len), r: Line::new(len), lp_l: 0.0, lp_r: 0.0, alp: 1.0 - (-TAU * 6500.0 / sr).exp() }
    }

    fn clear(&mut self) {
        self.l.clear();
        self.r.clear();
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], mix: f32, sr: f32) {
        let ms = sr / 1000.0;
        let (d1, d2, d3, d4) = (4.1 * ms, 7.3 * ms, 10.7 * ms, 14.9 * ms);
        let alp = self.alp;
        let g = mix * 0.28;
        for i in 0..l.len() {
            let m = 0.5 * (l[i] + r[i]);
            self.l.push(l[i]);
            self.r.push(r[i]);
            if mix > 1e-4 {
                let s1 = self.l.read(d1) - self.r.read(d2);
                let s2 = self.r.read(d3) - self.l.read(d4);
                let wl = 0.5 * (s1 + s2);
                let wr = -0.5 * (s1 - s2) + 0.15 * (self.r.read(d1) - m);
                self.lp_l = flush(self.lp_l + (wl - self.lp_l) * alp);
                self.lp_r = flush(self.lp_r + (wr - self.lp_r) * alp);
                l[i] += self.lp_l * g;
                r[i] += self.lp_r * g;
            }
        }
    }
}

/// First-order 6 kHz high-shelf EQ for output Air / dark velvet tone.
struct AirShelf {
    z1: [f32; 2],
    a: f32,
}

impl AirShelf {
    fn new(sr: f32) -> Self {
        let a = 1.0 - (-TAU * 6000.0 / sr).exp();
        Self { z1: [0.0; 2], a }
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], db: f32) {
        if db.abs() < 0.02 {
            return;
        }
        let g = 10f32.powf(db / 20.0) - 1.0;
        let a = self.a;
        for i in 0..l.len() {
            self.z1[0] = flush(self.z1[0] + (l[i] - self.z1[0]) * a);
            self.z1[1] = flush(self.z1[1] + (r[i] - self.z1[1]) * a);
            l[i] += (l[i] - self.z1[0]) * g;
            r[i] += (r[i] - self.z1[1]) * g;
        }
    }
}

pub struct Fx {
    sr: f32,
    sat: saturator::Core,
    sat_set: SatSettings,
    dim: Dimension,
    chorus: Chorus,
    delay: PingPong,
    reverb: ReverbV2,
    air: AirShelf,
    rv_vals: [f32; crate::processor::MAX_PARAMS],
    rest_chorus: Rest,
    rest_delay: Rest,
    rest_reverb: Rest,
}

impl Fx {
    /// Allocates for `sr` and chunks of at most `max_chunk` samples.
    pub fn new(sr: f32, max_chunk: usize) -> Self {
        let mut reverb = ReverbV2::default();
        reverb.prepare(sr, max_chunk);
        let sat_set = SatSettings { style: saturator::TRIODE, drive: 0.0, auto: true, mix: 0.0, ..Default::default() };
        let mut sat = saturator::Core::default();
        sat.set(&sat_set);
        sat.prepare(sr, 2);
        Self {
            sr,
            sat,
            sat_set,
            dim: Dimension::new(sr),
            chorus: Chorus::new((sr * 0.03) as usize + 8),
            delay: PingPong::new(sr),
            reverb,
            air: AirShelf::new(sr),
            rv_vals: [f32::NAN; crate::processor::MAX_PARAMS],
            rest_chorus: Rest { clean: true, fade: 1.0, ..Rest::default() },
            rest_delay: Rest { clean: true, fade: 1.0, ..Rest::default() },
            rest_reverb: Rest { clean: true, fade: 1.0, ..Rest::default() },
        }
    }

    /// Parameter `idx` is automated.
    pub fn automated(&mut self, idx: usize) {
        match idx {
            ix::FX_CHORUS => self.rest_chorus.automated = true,
            ix::FX_DELAY => self.rest_delay.automated = true,
            ix::FX_REVERB => self.rest_reverb.automated = true,
            ix::HY_SPACE => (self.rest_delay.automated, self.rest_reverb.automated) = (true, true),
            _ => {}
        }
    }

    /// Longest time the effects can keep sounding after silence comes in, in samples.
    pub fn tail(&self, p: &Patch, bpm: f64) -> usize {
        let mut t = 0.05f32;
        if p[ix::FX_DELAY] > 0.0 {
            let d = Self::delay_secs(p, bpm);
            let fb = (p[ix::FX_DFB] * 0.01).max(0.01);
            t = t.max(d * (1.0 + (-6.9 / fb.ln()).min(40.0)));
        }
        if p[ix::FX_REVERB] > 0.0 {
            t = t.max(p[ix::FX_RSIZE] * 1.5);
        }
        (t * self.sr) as usize
    }

    fn delay_secs(p: &Patch, bpm: f64) -> f32 {
        let beats = DELAY_BEATS[(p[ix::FX_DTIME] as usize).min(DELAY_BEATS.len() - 1)];
        (beats * 60.0 / bpm.max(20.0) as f32).min(2.5)
    }

    pub fn reset(&mut self) {
        self.sat.reset();
        self.dim.clear();
        self.chorus.l.clear();
        self.chorus.r.clear();
        self.delay.clear();
        self.reverb.reset();
        self.air.reset();
        self.rest_chorus.reset();
        self.rest_delay.reset();
        self.rest_reverb.reset();
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &Patch, bpm: f64) {
        let sr = self.sr;
        // drive: the saturator always runs (its latency stays put when the knob leaves 0);
        // the first 5 % of the knob blends it in, so leaving 0 is continuous
        let dr = (p[ix::FX_DRIVE] * 0.01).clamp(0.0, 1.0);
        let want = SatSettings { drive: dr, mix: (dr * 20.0).min(1.0), ..self.sat_set };
        if want != self.sat_set {
            self.sat_set = want;
            self.sat.set(&want);
        }
        self.sat.process(l, Some(r));
        self.dim.process(l, r, (p[ix::FX_DIM] * 0.01).clamp(0.0, 1.0), sr);
        let ch = p[ix::FX_CHORUS] * 0.01;
        let turn = self.rest_chorus.turn(ch < 1e-5);
        if turn == Turn::WakeDirty {
            self.chorus.l.clear();
            self.chorus.r.clear();
        }
        if turn != Turn::Skip {
            self.chorus.process(l, r, ch, p[ix::FX_CMODE] as u8, sr, &mut self.rest_chorus.fade);
        }
        let dm = p[ix::FX_DELAY] * 0.01;
        let turn = self.rest_delay.turn(dm < 1e-5);
        if turn == Turn::WakeDirty {
            self.delay.clear();
        }
        if turn == Turn::Skip {
            self.delay.d = 0.0;
        } else {
            let dsec = Self::delay_secs(p, bpm);
            if self.delay.d == 0.0 {
                self.delay.d = dsec * sr;
            }
            self.delay.process(l, r, dm, (p[ix::FX_DFB] * 0.01).min(0.9), dsec * sr, sr, &mut self.rest_delay.fade);
        }
        let rm = p[ix::FX_REVERB];
        let rt = (p[ix::FX_RTONE] * 0.01).clamp(-1.0, 1.0);
        let hi = (7500.0 * 2f32.powf(rt * 1.1)).clamp(2000.0, 16000.0);
        let tone = -10.0 + rt * 35.0;
        {
            let mut v = [0f32; crate::processor::MAX_PARAMS];
            v[idx::SIZE] = p[ix::FX_RSIZE];
            v[idx::PRE] = 12.0;
            v[idx::LO] = 220.0;
            v[idx::HI] = hi;
            v[idx::WIDTH] = 100.0;
            v[idx::MIX] = rm;
            v[idx::TONE] = tone;
            v[idx::SPACE] = 2.0;
            v[idx::DUCK] = 0.0;
            v[idx::EARLY] = 40.0;
            v[idx::BASS] = 0.85;
            v[idx::MOD] = 60.0;
            if v != self.rv_vals {
                self.rv_vals = v;
                self.reverb.set_params(&ParamBlock { values: v, ..Default::default() });
            }
            let turn = self.rest_reverb.turn(rm < 1e-3 && self.reverb.wet_faded());
            if turn == Turn::WakeDirty {
                self.reverb.reset();
            }
            if turn != Turn::Skip {
                if self.rest_reverb.fade < 1.0 {
                    self.reverb.fade_in(WAKE_S);
                    self.rest_reverb.fade = 1.0;
                }
                self.reverb.process(l, r, &ProcessCtx { sample_rate: sr, bpm, beat: 0.0, playing: false });
            }
        }
        self.air.process(l, r, p[ix::FX_AIR]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A held tone; chorus, delay and reverb come up from 0 after 0.5 s (over 20 ms, as the
    /// synth smooths a knob) and go back to 0 at 1.5 s, twice.
    fn ride(automated: bool, top: f32) -> Vec<f32> {
        let mut fx = Fx::new(SR, 32);
        let mut p = super::super::presets::all()[0].patch;
        (p[ix::FX_DRIVE], p[ix::FX_DIM], p[ix::FX_AIR]) = (0.0, 0.0, 0.0);
        if automated {
            for i in [ix::FX_CHORUS, ix::FX_DELAY, ix::FX_REVERB] {
                fx.automated(i);
            }
        }
        let (mut out, mut mix) = (vec![], 0.0f32);
        for k in 0..(4 * 48_000 / 32) {
            let t = (k * 32) as f32 / SR;
            let goal = if t % 2.0 >= 0.5 && t % 2.0 < 1.5 { top } else { 0.0 };
            mix += (goal - mix).clamp(-top / 30.0, top / 30.0);
            (p[ix::FX_CHORUS], p[ix::FX_DELAY], p[ix::FX_REVERB]) = (mix, mix, mix);
            let mut l: [f32; 32] = std::array::from_fn(|i| 0.3 * (TAU * 220.0 * ((k * 32 + i) % 48_000) as f32 / SR).sin());
            let mut r = l;
            fx.process(&mut l, &mut r, &p, 120.0);
            out.extend(l);
        }
        out
    }

    #[test]
    fn effects_at_mix_zero_sleep_without_a_trace() {
        let (asleep, awake) = (ride(false, 0.0), ride(true, 0.0));
        let worst = asleep.iter().zip(&awake).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-5, "differs by {worst}");
    }

    #[test]
    fn effects_wake_under_a_held_note_without_a_click() {
        // the largest bend of the waveform: a click stands far above a tone's own
        let bend = |y: &[f32]| y.windows(3).skip(2000).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        let (asleep, awake) = (bend(&ride(false, 50.0)), bend(&ride(true, 50.0)));
        assert!(asleep < 1.5 * awake, "{asleep} vs {awake}");
    }
}
