//! Build: StinStudio's buildup device (stage 1 of the design in the project's
//! `stinstudio-build/design.md`, Horizon layout).
//!
//! One BUILD amount drives every module. In **Bars** mode it rises by itself over Length bars
//! that end on the drop (the beat the engine passes in [`params::idx::SONG_DROP`]); in **Hand**
//! mode it is the BUILD knob; **Wash** mode is the BUILD knob too, but only Sweep, Space and
//! Width move (Air, Roll and Hit stay off): the knob washes a part out into its space and
//! back. Each module has a main knob (how far it goes at the top), an Entry point (when it
//! starts moving) and its own curve. In Hand and Wash, turning BUILD back to 0 is the drop: with
//! Tails on Keep the space rings one more bar, on Cut it snaps back.
//!
//! Stage 1 holds Sweep, Space, Air, Roll and Width. The later modules (Pump, the flanger,
//! Motion, Stutter) are meant to run the suite's shared engines rather than copies: Pump on
//! Contour's pump engine, the flanger and Motion on Gyre's, Stutter on Contour's time engine.
//! The sound code that other plugins can reuse already lives in `dsp::shared` (noise, the
//! state-variable filter, the roll clock and the sweep filter).
//!
//! ```text
//! input ─┬─────────────────────────────────────────────────────────────────────┐
//! Air ───┤ (noise sweep + riser tone)                                           │
//! Roll ──┤ (synthesized hits that speed up)                                     │
//!        └─ Sweep ─┬─ dry × Gap ─────────────────────┬─ Width ─ + Hit ─ Headroom ─ Limiter ─ out
//!                  └─ Space: echo ─ reverb (wet) ────┘
//! ```
//!
//! - **Sweep**: an early low cut (below Low cut, default 120 Hz) fades in during the first
//!   quarter, then a 24 dB high-pass climbs from 20 Hz to 1.2 kHz with up to +6 dB of resonance.
//!   **Dip** closes a low-pass first (down to 600 Hz) and opens it again in the last bar while
//!   the high-pass climbs. The shared sweep filter (`dsp::shared::sweep`), retuned every 8 samples.
//! - **Space**: Delay (tempo-synced ping-pong, feedback 20 → 80 %) into Reverb v2 (Hall, decay
//!   1.5 → 6 s), both run 100 % wet on a bus so Build owns the dry/wet balance: wet 0 → 60 %
//!   (Wash: 100 %, the dry falls away) on the Reverb's own mix law.
//! - **Air**: band-passed noise (400 Hz → 10 kHz, −40 → −6 dB) that can peak early, plus a
//!   riser tone (Saw, Supersaw or an endless Shepard tone) climbing two octaves.
//! - **Roll**: a 909-style snare, clap, noise tick or rim, doubling 1/4 → 1/32 at the Steps
//!   points, getting louder (40 → 100 %), higher (up to +12 semitones) and longer.
//! - **Width**: Stereo at 100 → 180 %, mono below Mono below.
//! - **At the drop**: an optional Gap (dry and generators silent, reverb and echo ring on),
//!   Tails Cut (the wet stops within a few ms of the drop) or Keep (rings one more bar), and a
//!   Hit (Impact, Sub drop, a reversed kick that ends on the drop, or a Downlifter).
//! - **Level safety**: Headroom turns the build down by up to 6 dB at its top, and a true-peak
//!   limiter (Limiter v2, 1 ms look-ahead, −0.3 dBTP) is always last.
//!
//! Real-time: nothing allocates after `prepare`; the work runs in chunks of [`CHUNK`] frames
//! aligned to a frame counter, so the result does not depend on the host's block size; every
//! level, amount and gain is smoothed per sample; amounts are computed from the beat of each
//! sample, so the drop is exact to the sample. Latency: the limiter's look-ahead
//! ([`Build::latency_samples`]). Build makes sound of its own and follows the beat, so its
//! tail is unknown (`None`): the engine never skips it.
//!
//! Meters ([`Processor::meters`]): 0 BUILD (after the curve), 1 progress, 2 phase (0 idle,
//! 1 build, 2 gap, 3 tails), 3 Sweep, 4 Space, 5 Air, 6 Roll, 7 Width (each module's amount
//! 0..1), 8 headroom gain (dB), 9 beats to the drop (0 outside a build), 10 1 = Bars mode has
//! no drop to aim at, 11 limiter gain reduction (dB), 12 high-pass cutoff (Hz), 13 roll step
//! (beats, 0 = silent), 14 riser pitch (semitones from A3), 15 output peak of the last block.

pub mod driver;
pub mod params;
pub mod voices;

use super::shared::roll::{roll_step, RollClock, RollHit};
use super::shared::sweep::SweepFilter;
use driver::{module_curve, module_progress, shape, Phase, Timeline};
use params::idx;
use voices::{Hit, NoiseSweep, Riser, RollVoice, ROLL_VOICES};

use super::delay::Delay;
use super::limiter_v2::LimiterV2;
use super::reverb_v2::ReverbV2;
use super::stereo::Stereo;
use super::{db_to_gain, delay, limiter_v2, reverb_v2, stereo};
use crate::model::FxKind;
use crate::processor::{NoDenormals, ParamBlock, ProcessCtx, Processor, MAX_PARAMS, METERS};

/// Beats are snapped to 1/BEAT_Q of a beat before any timing decision.
const BEAT_Q: f64 = (1u64 << 20) as f64;
/// Frames per inner step: inner effects get their settings once per chunk.
pub const CHUNK: usize = 32;
/// Filter and oscillator coefficients are refreshed every this many frames.
const CTRL: usize = 8;
pub const LIMIT_LOOK_MS: f32 = 1.0;
pub const CEILING_DBTP: f32 = -0.3;
/// The safety limiter's release (ms).
pub const LIMIT_REL_MS: f32 = 80.0;
pub use super::shared::sweep::{DIP_LOW_HZ, SWEEP_TOP_HZ};
/// Pitch the riser tone is centred on (A3).
const RISER_BASE_HZ: f32 = 220.0;

fn catalog_defaults(kind: FxKind) -> ParamBlock {
    let mut pb = ParamBlock::default();
    for (i, d) in crate::catalog::params(kind).iter().enumerate().take(MAX_PARAMS) {
        pb.values[i] = d.def as f32;
    }
    pb
}

/// A one-pole smoothing coefficient for time constant `tau` (s).
fn coef(tau: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (tau * sr)).exp()
}

#[inline]
fn choice(v: f32, n: usize) -> usize {
    if v.is_finite() {
        (v.round().max(0.0) as usize).min(n - 1)
    } else {
        0
    }
}

/// Build's settings, read once per `set_params`.
#[derive(Clone, Copy, Debug)]
struct Settings {
    /// Hand or Wash: the BUILD knob drives it
    hand: bool,
    /// Wash mode: Sweep, Space and Width only
    wash_mode: bool,
    build: f32,
    len_bars: f64,
    curve: usize,
    down: bool,
    gap_bars: f64,
    keep: bool,
    hit: usize,
    headroom: f32,
    sweep: f32,
    sweep_in: f32,
    sweep_curve: usize,
    dip: bool,
    lowcut: f32,
    space: f32,
    space_in: f32,
    space_curve: usize,
    echo_beats: f32,
    wash: bool,
    duck: f32,
    air: f32,
    air_in: f32,
    air_curve: usize,
    pink: bool,
    peak: f32,
    tone: usize,
    tone_lvl: f32,
    roll: f32,
    roll_in: f32,
    roll_curve: usize,
    roll_hit: usize,
    steps: usize,
    fill: f32,
    swing: f32,
    width: f32,
    width_in: f32,
    width_curve: usize,
    mono_hz: f32,
    /// beat of the drop (None: not known)
    drop: Option<f64>,
    bar: f64,
}

impl Settings {
    fn read(v: &[f32; MAX_PARAMS]) -> Self {
        let pct = |i: usize| v[i] / 100.0;
        let curve = choice(v[idx::CURVE], 4);
        let mc = |i: usize| module_curve(choice(v[i], 5), curve);
        let drop = v[idx::SONG_DROP];
        let bar = v[idx::SONG_BAR];
        Settings {
            hand: choice(v[idx::MODE], 3) >= 1,
            wash_mode: choice(v[idx::MODE], 3) == 2,
            build: pct(idx::BUILD),
            len_bars: params::LENGTH_BARS[choice(v[idx::LENGTH], 6)],
            curve,
            down: choice(v[idx::DIR], 2) == 1,
            gap_bars: params::GAP_BARS[choice(v[idx::GAP], 4)],
            keep: choice(v[idx::TAILS], 2) == 1,
            hit: choice(v[idx::HIT], 5),
            headroom: v[idx::HEADROOM],
            sweep: pct(idx::SWEEP),
            sweep_in: pct(idx::SWEEP_IN),
            sweep_curve: mc(idx::SWEEP_CURVE),
            dip: choice(v[idx::DIP], 2) == 1,
            lowcut: v[idx::LOWCUT],
            space: pct(idx::SPACE),
            space_in: pct(idx::SPACE_IN),
            space_curve: mc(idx::SPACE_CURVE),
            echo_beats: params::ECHO_BEATS[choice(v[idx::ECHO], 4)],
            wash: choice(v[idx::WASH], 2) == 1,
            duck: v[idx::SDUCK],
            air: pct(idx::AIR),
            air_in: pct(idx::AIR_IN),
            air_curve: mc(idx::AIR_CURVE),
            pink: choice(v[idx::COLOR], 2) == 1,
            peak: pct(idx::PEAK),
            tone: choice(v[idx::TONE], 3),
            tone_lvl: pct(idx::TONE_LVL),
            roll: pct(idx::ROLL),
            roll_in: pct(idx::ROLL_IN),
            roll_curve: mc(idx::ROLL_CURVE),
            roll_hit: choice(v[idx::RHIT], 4),
            steps: choice(v[idx::STEPS], 3),
            fill: pct(idx::FILL),
            swing: pct(idx::SWING),
            width: pct(idx::WIDTH),
            width_in: pct(idx::WIDTH_IN),
            width_curve: mc(idx::WIDTH_CURVE),
            mono_hz: v[idx::MONO_HZ],
            drop: (drop.is_finite() && drop >= 1.0).then_some(drop as f64 - 1.0),
            bar: if bar.is_finite() && bar >= 1.0 { bar.min(32.0) as f64 } else { 4.0 },
        }
    }

    /// Wash mode leaves out Air, Roll and the hit.
    fn washed(mut self) -> Self {
        if self.wash_mode {
            self.air = 0.0;
            self.roll = 0.0;
            self.hit = voices::HIT_NONE;
        }
        self
    }

    fn timeline(&self) -> Option<Timeline> {
        let drop = self.drop?;
        if self.hand {
            return None;
        }
        Some(Timeline { drop, len: self.len_bars * self.bar, bar: self.bar, gap: if self.down { 0.0 } else { self.gap_bars * self.bar } })
    }
}

/// Sanitises a raw parameter set: every user parameter clamped to its range (NaN → default).
fn sanitize(raw: &[f32; MAX_PARAMS]) -> [f32; MAX_PARAMS] {
    let mut v = *raw;
    for (i, d) in params::PARAMS.iter().enumerate() {
        v[i] = if raw[i].is_finite() { raw[i].clamp(d.min as f32, d.max as f32) } else { d.def as f32 };
    }
    v
}

/// The per-sample targets one frame of the driver gives.
#[derive(Clone, Copy, Debug, Default)]
struct Targets {
    phase_code: f32,
    progress: f32,
    global: f32,
    sweep_hp: f32,
    sweep_lp: f32,
    space: f32,
    noise: f32,
    tone: f32,
    roll_m: f32,
    roll: f32,
    width: f32,
}

pub struct Build {
    sr: f32,
    v: [f32; MAX_PARAMS],
    s: Settings,
    frames: u64,
    prev_beat: Option<f64>,

    // smoothed per-sample values
    k1: f32,
    k20: f32,
    hand: f32,
    hp_amt: f32,
    lp_amt: f32,
    noise_g: f32,
    tone_g: f32,
    g_gap: f32,
    g_sin: f32,
    g_dry: f32,
    g_wet: f32,
    g_send: f32,
    g_head: f32,
    space_hold: f32,
    /// Hand and Wash: frames the space still rings after BUILD went back to 0
    ring_left: u64,
    ring_pending: bool,

    // Sweep
    sweep: SweepFilter,

    // generators
    noise: NoiseSweep,
    riser: Riser,
    roll: [RollVoice; ROLL_VOICES],
    roll_seed: u32,
    hit: Hit,

    // Space bus
    delay: Delay,
    reverb: ReverbV2,
    pb_delay: ParamBlock,
    pb_reverb: ParamBlock,
    space_applied: f32,
    space_awake: bool,

    // Width
    stereo: Stereo,
    pb_stereo: ParamBlock,
    width_applied: f32,
    width_awake: bool,
    width_quiet: u32,

    limiter: LimiterV2,
    latency: usize,

    // scratch, one chunk long
    xl: [f32; CHUNK],
    xr: [f32; CHUNK],
    dl: [f32; CHUNK],
    dr: [f32; CHUNK],
    rl: [f32; CHUNK],
    rr: [f32; CHUNK],
    gd: [f32; CHUNK],
    gw: [f32; CHUNK],
    gs: [f32; CHUNK],
    gh: [f32; CHUNK],
    hl: [f32; CHUNK],
    hr: [f32; CHUNK],

    meters: [f32; METERS],
}

impl Default for Build {
    fn default() -> Self {
        let v = params::defaults();
        let mut pb_delay = catalog_defaults(FxKind::Delay);
        {
            use delay::idx as d;
            let p = &mut pb_delay.values;
            p[d::SYNC] = 0.0;
            p[d::MODEL] = delay::PINGPONG as f32;
            p[d::PAN] = -60.0;
            p[d::DRY] = 0.0;
            p[d::MIX] = 100.0;
            p[d::FTYPE] = 1.0;
            p[d::CUTOFF] = 7000.0;
        }
        let mut pb_reverb = catalog_defaults(FxKind::Reverb);
        {
            use reverb_v2::idx as r;
            let p = &mut pb_reverb.values;
            p[r::MIX] = 100.0;
            p[r::SPACE] = 2.0;
            p[r::PRE] = 20.0;
            p[r::LO] = 250.0;
            p[r::HI] = 9000.0;
        }
        let mut pb_stereo = catalog_defaults(FxKind::Stereo);
        pb_stereo.values[stereo::idx::BASS] = 0.0;
        let mut limiter = LimiterV2::default();
        let mut pb_lim = catalog_defaults(FxKind::Limit);
        {
            use limiter_v2::idx as l;
            let p = &mut pb_lim.values;
            p[l::CEIL] = CEILING_DBTP;
            p[l::LOOK] = LIMIT_LOOK_MS;
            p[l::GAIN] = 0.0;
            p[l::OUT] = 0.0;
            // a fixed release: the auto release is worked out once per block, which would make
            // the result depend on the host's block size
            p[l::AUTO] = 0.0;
            p[l::REL] = LIMIT_REL_MS;
        }
        limiter.set_params(&pb_lim);
        Build {
            sr: 0.0,
            v,
            s: Settings::read(&v).washed(),
            frames: 0,
            prev_beat: None,
            k1: 0.0,
            k20: 0.0,
            hand: 0.0,
            hp_amt: 0.0,
            lp_amt: 0.0,
            noise_g: 0.0,
            tone_g: 0.0,
            g_gap: 1.0,
            g_sin: 1.0,
            g_dry: 1.0,
            g_wet: 0.0,
            g_send: 0.0,
            g_head: 1.0,
            space_hold: 0.0,
            ring_left: 0,
            ring_pending: false,
            sweep: SweepFilter::default(),
            noise: NoiseSweep::default(),
            riser: Riser::default(),
            roll: [RollVoice::default(); ROLL_VOICES],
            roll_seed: 0x2545_F491,
            hit: Hit::default(),
            delay: Delay::default(),
            reverb: ReverbV2::default(),
            pb_delay,
            pb_reverb,
            space_applied: -1.0,
            space_awake: false,
            stereo: Stereo::default(),
            pb_stereo,
            width_applied: -1.0,
            width_awake: false,
            width_quiet: 0,
            limiter,
            latency: 0,
            xl: [0.0; CHUNK],
            xr: [0.0; CHUNK],
            dl: [0.0; CHUNK],
            dr: [0.0; CHUNK],
            rl: [0.0; CHUNK],
            rr: [0.0; CHUNK],
            gd: [0.0; CHUNK],
            gw: [0.0; CHUNK],
            gs: [0.0; CHUNK],
            gh: [0.0; CHUNK],
            hl: [0.0; CHUNK],
            hr: [0.0; CHUNK],
            meters: [0.0; METERS],
        }
    }
}

impl Build {
    /// Samples by which Build delays its input (the limiter's look-ahead).
    pub fn latency_samples_at(sr: f32) -> usize {
        limiter_v2::latency_samples(LIMIT_LOOK_MS, sr)
    }

    /// What the driver asks for at `beat` (one frame). `tl` is the Bars-mode timeline, if any.
    fn targets(&self, beat: f64, tl: Option<&Timeline>, playing: bool) -> Targets {
        let s = &self.s;
        let (phase, progress) = if s.hand {
            (Phase::Build, self.hand)
        } else {
            match tl {
                Some(t) if playing => {
                    let p = t.place(beat, s.down);
                    (p.phase, p.progress)
                }
                _ => (Phase::Idle, 0.0),
            }
        };
        let mut t = Targets { phase_code: 0.0, progress, ..Targets::default() };
        t.phase_code = match phase {
            Phase::Idle => 0.0,
            Phase::Build => 1.0,
            Phase::Gap => 2.0,
            Phase::Tails => 3.0,
        };
        if !matches!(phase, Phase::Build | Phase::Gap) {
            return t;
        }
        t.global = shape(s.curve, progress);
        // Sweep (Dip: the low-pass closes until the last bar, then opens as the high-pass climbs)
        if s.sweep > 0.0 {
            if s.dip {
                let last = match tl {
                    Some(tl) if !s.hand => (tl.bar / tl.len).min(1.0) as f32,
                    _ => 0.25,
                };
                let head = 1.0 - last;
                let into_last = if progress >= head { (progress - head) / last.max(1e-6) } else { 0.0 };
                let close = module_progress(progress.min(head) / head.max(1e-6), s.sweep_in, s.sweep_curve);
                t.sweep_lp = s.sweep * close * (1.0 - into_last);
                t.sweep_hp = s.sweep * shape(s.sweep_curve, into_last);
            } else {
                t.sweep_hp = s.sweep * module_progress(progress, s.sweep_in, s.sweep_curve);
            }
        }
        if s.space > 0.0 {
            t.space = s.space * module_progress(progress, s.space_in, s.space_curve);
        }
        if s.air > 0.0 {
            let entry = s.air_in.clamp(0.0, 0.9);
            let m = ((progress - entry) / (1.0 - entry)).clamp(0.0, 1.0);
            t.tone = s.air * shape(s.air_curve, m);
            // the noise reaches its top `peak` early, then holds while the tone climbs on
            t.noise = s.air * shape(s.air_curve, (m / (1.0 - s.peak.clamp(0.0, 0.5))).min(1.0));
        }
        if s.roll > 0.0 && progress > s.roll_in.min(0.9) - 1e-6 {
            let entry = s.roll_in.clamp(0.0, 0.9);
            t.roll_m = ((progress - entry) / (1.0 - entry)).clamp(0.0, 1.0);
            t.roll = s.roll * shape(s.roll_curve, t.roll_m);
        }
        if s.width > 0.0 {
            t.width = s.width * module_progress(progress, s.width_in, s.width_curve);
        }
        t
    }

    /// Updates filter and oscillator coefficients from the smoothed amounts.
    fn refresh_coefs(&mut self, tone_amt: f32, noise_amt: f32) {
        let sr = self.sr;
        let hp = self.hp_amt;
        let lp = self.lp_amt;
        if self.s.sweep > 0.0 {
            self.sweep.set(hp, lp, self.s.lowcut, sr);
        }
        if self.s.air > 0.0 {
            self.noise.set(400.0 * 25f32.powf(noise_amt), sr);
            let semis = -12.0 + 24.0 * tone_amt;
            self.riser.set(self.s.tone, RISER_BASE_HZ * 2f32.powf(semis / 12.0), 2.0 * tone_amt, sr);
            self.meters[14] = semis;
        }
        self.meters[12] = if self.s.sweep > 0.0 { SweepFilter::hp_hz(hp) } else { 0.0 };
    }

    fn start_roll_hit(&mut self, vel: f32, amt: f32, step_s: f32) {
        // the voice a new hit takes was started ROLL_VOICES - 1 hits ago at the latest: keep
        // every hit shorter than that, so nothing is ever cut off
        let decay = (0.08 + 0.22 * amt).min(0.9 * (ROLL_VOICES - 1) as f32 * step_s);
        let i = self.roll.iter().position(|v| !v.is_on()).unwrap_or_else(|| {
            let mut oldest = 0;
            for (k, v) in self.roll.iter().enumerate() {
                if v.age() > self.roll[oldest].age() {
                    oldest = k;
                }
            }
            oldest
        });
        self.roll_seed = self.roll_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let ratio = 2f32.powf(amt);
        self.roll[i].start(self.s.roll_hit, vel, ratio, decay, self.roll_seed, self.sr);
    }

    /// Roll and hit events between the previous frame's beat and `b`.
    fn events(&mut self, prev: f64, b: f64, dbeat: f64, bpm: f64, tl: Option<&Timeline>, t: &Targets) {
        let s = self.s;
        // the roll: on a grid that ends on the drop (Hand mode: on the bar grid)
        if t.roll > 0.0 && t.phase_code == 1.0 {
            let anchor = tl.map_or(0.0, |tl| tl.drop);
            let fastest = if s.roll < 0.34 {
                1
            } else if s.roll < 0.67 {
                2
            } else {
                3
            };
            let clock =
                RollClock { anchor, plan: s.steps, fastest, swing: s.swing as f64, fill: s.fill, fill_from: tl.map(|tl| tl.drop - tl.bar) };
            let step_s = (clock.step(t.roll_m) * 60.0 / bpm.max(1.0)) as f32;
            let vel = 0.4 + 0.6 * t.roll;
            match clock.hit(t.roll_m, prev, b) {
                Some(RollHit::Step) => self.start_roll_hit(vel, t.roll, step_s),
                Some(RollHit::Fill) => self.start_roll_hit(vel * 0.7, t.roll, step_s * 0.5),
                None => {}
            }
        }
        // the hit, at the build's peak; the reverse kick ends exactly there
        if let (Some(tl), true) = (tl, s.hit != voices::HIT_NONE) {
            let peak = tl.peak(s.down);
            let spb = 60.0 / bpm.max(1.0);
            if s.hit == voices::REVERSE_KICK {
                let len_beats = 0.5f64.min(voices::REVERSE_MAX_S as f64 / spb);
                let at = peak - len_beats;
                if prev < at && at <= b {
                    let len = ((peak - b) / dbeat).round().max(1.0) as u32;
                    self.hit.start(voices::REVERSE_KICK, len, 0.0, self.sr);
                }
            } else if prev < peak && peak <= b {
                let fall_s = match s.hit {
                    voices::SUB_DROP => (tl.bar * spb) as f32,
                    _ => (2.0 * spb) as f32,
                };
                self.hit.start(s.hit, 0, fall_s, self.sr);
            }
        }
    }

    fn apply_space(&mut self, e: f32) {
        {
            use delay::idx as d;
            let p = &mut self.pb_delay.values;
            p[d::BEATS] = self.s.echo_beats;
            p[d::FB] = 20.0 + 60.0 * e;
            p[d::DUCK] = self.s.duck;
        }
        {
            use reverb_v2::idx as r;
            let p = &mut self.pb_reverb.values;
            p[r::SIZE] = 1.5 + 4.5 * e;
            p[r::DUCK] = self.s.duck;
        }
        self.delay.set_params(&self.pb_delay);
        self.reverb.set_params(&self.pb_reverb);
        self.space_applied = e;
    }

    fn apply_width(&mut self, e: f32, on: bool) {
        use stereo::idx as st;
        let p = &mut self.pb_stereo.values;
        p[st::WIDTH] = 100.0 + 80.0 * e;
        p[st::BASS] = if on { 1.0 } else { 0.0 };
        p[st::BASS_HZ] = self.s.mono_hz;
        self.stereo.set_params(&self.pb_stereo);
        self.width_applied = if on { e } else { -2.0 };
    }

    fn chunk(&mut self, l: &mut [f32], r: &mut [f32], beat0: f64, dbeat: f64, ctx: &ProcessCtx) {
        let n = l.len();
        let s = self.s;
        let sr = self.sr;
        let tl = s.timeline();
        let tl = tl.as_ref();
        let (k1, k20) = (self.k1, self.k20);
        let mut last = Targets::default();
        let mut first = Targets::default();
        let mut peak_out = 0f32;
        // inner effects change settings only at chunk boundaries, so the host's block size
        // never changes the result
        let aligned = self.frames.is_multiple_of(CHUNK as u64);
        let (wet0, send0) = (self.g_wet, self.g_send);
        // Hand and Wash with Tails on Keep: BUILD back to 0 lets the space ring one more bar
        if self.ring_pending {
            let secs = if ctx.bpm.is_finite() && ctx.bpm > 0.0 { s.bar * 60.0 / ctx.bpm } else { 2.0 };
            self.ring_left = (secs * sr as f64).round() as u64;
            self.ring_pending = false;
        }
        let ringing0 = self.ring_left > 0;

        for j in 0..n {
            // on a fine fixed grid (2^-20 beat): every grid point a hit or a phase can sit on is
            // exact there, so rounding never moves one by a sample, whatever the host's blocks
            let b = ((beat0 + j as f64 * dbeat) * BEAT_Q).round() / BEAT_Q;
            self.hand += (s.build - self.hand) * k20;
            let t = self.targets(b, tl, ctx.playing);
            // events need a continuous playhead: a jump starts over without firing anything
            if ctx.playing {
                if let Some(prev) = self.prev_beat {
                    let d = b - prev;
                    if d > 0.0 && d < 0.01 {
                        self.events(prev, b, dbeat, ctx.bpm, tl, &t);
                    }
                }
                self.prev_beat = Some(b);
            } else {
                self.prev_beat = None;
            }

            // smoothed amounts (about 1 ms: the drop resets within a few ms)
            self.hp_amt += (t.sweep_hp - self.hp_amt) * k1;
            self.lp_amt += (t.sweep_lp - self.lp_amt) * k1;
            let ng = if t.noise > 0.0 { db_to_gain(-40.0 + 34.0 * t.noise) * (t.noise * 20.0).min(1.0) } else { 0.0 };
            let tg = if t.tone > 0.0 && s.tone_lvl > 0.0 {
                s.tone_lvl * db_to_gain(-30.0 + 24.0 * t.tone) * (t.tone * 20.0).min(1.0)
            } else {
                0.0
            };
            self.noise_g += (ng - self.noise_g) * k1;
            self.tone_g += (tg - self.tone_g) * k1;
            if (self.frames + j as u64).is_multiple_of(CTRL as u64) {
                self.refresh_coefs(t.tone, t.noise);
            }

            // generators
            let (mut gl, mut gr) = (0.0, 0.0);
            if self.noise_g > 1e-6 {
                let (a, c) = self.noise.tick(s.pink);
                gl += a * self.noise_g;
                gr += c * self.noise_g;
            }
            if self.tone_g > 1e-6 {
                let (a, c) = self.riser.tick();
                gl += a * self.tone_g;
                gr += c * self.tone_g;
            }
            for v in self.roll.iter_mut() {
                if v.is_on() {
                    let x = v.tick(sr);
                    gl += x;
                    gr += x;
                }
            }
            let mut x = [l[j] + gl, r[j] + gr];

            // Sweep
            if s.sweep > 0.0 {
                x = self.sweep.tick(x, self.hp_amt, self.lp_amt);
            }
            self.xl[j] = x[0];
            self.xr[j] = x[1];

            // gains: gap, space send and return, dry, headroom
            let in_gap = t.phase_code == 2.0;
            let ringing = self.ring_left > 0;
            self.ring_left = self.ring_left.saturating_sub(1);
            let tails = t.phase_code == 3.0 || ringing;
            if matches!(t.phase_code as u8, 1 | 2) && !ringing {
                self.space_hold = t.space;
            }
            let e_wet = if tails && s.keep { self.space_hold } else { t.space };
            let m = e_wet * if s.wash { 1.0 } else { 0.6 };
            let dry_t = if tails { 1.0 } else { (2.0 * (1.0 - m)).min(1.0) };
            let wet_t = (2.0 * m).min(1.0);
            let send_t = 0.5 * e_wet;
            let sin_t = if !ringing && (s.hand || t.phase_code == 1.0) { 1.0 } else { 0.0 };
            let kw = if s.keep { k20 } else { k1 };
            self.g_gap += ((if in_gap { 0.0 } else { 1.0 }) - self.g_gap) * k1;
            self.g_sin += (sin_t - self.g_sin) * k1;
            self.g_dry += (dry_t - self.g_dry) * k1;
            self.g_wet += (wet_t - self.g_wet) * kw;
            self.g_send += (send_t - self.g_send) * kw;
            let head_t = db_to_gain(-s.headroom * t.global);
            self.g_head += (head_t - self.g_head) * k1;
            self.dl[j] = x[0] * self.g_sin;
            self.dr[j] = x[1] * self.g_sin;
            self.gd[j] = self.g_dry * self.g_gap;
            self.gw[j] = self.g_wet;
            self.gs[j] = self.g_send;
            self.gh[j] = self.g_head;
            // the hit starts on its own sample (it is mixed in after Width)
            let (a, c) = self.hit.tick(sr);
            self.hl[j] = a;
            self.hr[j] = c;
            if j == 0 {
                first = t;
            }
            last = t;
        }

        let sub = ProcessCtx { sample_rate: sr, bpm: ctx.bpm, beat: beat0, playing: ctx.playing };

        // Space bus: echo, then reverb on the dry plus the echoes, both 100 % wet
        if aligned {
            let e = if (first.phase_code == 3.0 || ringing0) && s.keep { self.space_hold } else { first.space };
            let wanted = s.space > 0.0 && (e > 0.0 || wet0 > 1e-5 || send0 > 1e-5);
            if wanted && (!self.space_awake || (e - self.space_applied).abs() > 0.002) {
                self.apply_space(e);
            }
            if !wanted && self.space_awake {
                self.delay.reset();
                self.reverb.reset();
            }
            self.space_awake = wanted;
        }
        if self.space_awake {
            // keep the dry as sent: the reverb hears it plus the echoes
            self.rl[..n].copy_from_slice(&self.dl[..n]);
            self.rr[..n].copy_from_slice(&self.dr[..n]);
            self.delay.process(&mut self.dl[..n], &mut self.dr[..n], &sub);
            for j in 0..n {
                self.rl[j] += self.dl[j] * self.gs[j];
                self.rr[j] += self.dr[j] * self.gs[j];
            }
            self.reverb.process(&mut self.rl[..n], &mut self.rr[..n], &sub);
            for j in 0..n {
                let echo_l = self.dl[j] * self.gs[j];
                let echo_r = self.dr[j] * self.gs[j];
                l[j] = self.xl[j] * self.gd[j] + echo_l + self.rl[j] * self.gw[j];
                r[j] = self.xr[j] * self.gd[j] + echo_r + self.rr[j] * self.gw[j];
            }
        } else {
            for j in 0..n {
                l[j] = self.xl[j] * self.gd[j];
                r[j] = self.xr[j] * self.gd[j];
            }
        }

        // Width
        if aligned {
            let e_w = first.width;
            if s.width > 0.0 && e_w > 0.0 {
                self.width_quiet = 0;
                if !self.width_awake || (e_w - self.width_applied).abs() > 0.002 {
                    self.apply_width(e_w, true);
                }
                self.width_awake = true;
            } else if self.width_awake {
                if self.width_applied > -1.0 {
                    self.apply_width(0.0, false);
                }
                self.width_quiet += CHUNK as u32;
                // the bass-mono crossover fades out over 10 ms and the width glides back: let both finish
                if self.width_quiet as f32 > 0.05 * sr {
                    self.stereo.reset();
                    self.width_awake = false;
                }
            }
        }
        if self.width_awake {
            self.stereo.process(&mut l[..n], &mut r[..n], &sub);
        }

        // Hit, headroom
        for j in 0..n {
            l[j] = (l[j] + self.hl[j]) * self.gh[j];
            r[j] = (r[j] + self.hr[j]) * self.gh[j];
        }

        self.limiter.process(&mut l[..n], &mut r[..n], &sub);
        for j in 0..n {
            peak_out = peak_out.max(l[j].abs()).max(r[j].abs());
        }

        // meters
        let m = &mut self.meters;
        m[0] = last.global;
        m[1] = last.progress;
        m[2] = last.phase_code;
        m[3] = (last.sweep_hp).max(last.sweep_lp);
        m[4] = last.space;
        m[5] = last.noise.max(last.tone);
        m[6] = last.roll;
        m[7] = last.width;
        m[8] = crate::dsp::gain_to_db(self.g_head);
        m[9] = match (tl, last.phase_code as u8) {
            (Some(tl), 1 | 2) => (tl.drop - (beat0 + n as f64 * dbeat)).max(0.0) as f32,
            _ => 0.0,
        };
        m[10] = if !s.hand && s.drop.is_none() { 1.0 } else { 0.0 };
        m[11] = self.limiter.gain_reduction_db();
        m[13] = if last.roll > 0.0 { roll_step(last.roll_m, s.steps, 3) as f32 } else { 0.0 };
        m[15] = m[15].max(peak_out);
    }
}

impl Processor for Build {
    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        let sr = sample_rate.max(1.0);
        self.sr = sr;
        self.k1 = coef(0.001, sr);
        self.k20 = coef(0.02, sr);
        self.delay.prepare(sr, CHUNK);
        self.reverb.prepare(sr, CHUNK);
        self.stereo.prepare(sr, CHUNK);
        self.limiter.prepare(sr, CHUNK);
        self.riser.prepare(sr);
        self.hit.prepare(sr);
        self.latency = Self::latency_samples_at(sr);
        self.apply_space(0.0);
        self.apply_width(0.0, false);
        self.reset();
    }

    fn set_params(&mut self, p: &ParamBlock) {
        let old = self.s;
        self.v = sanitize(&p.values);
        self.s = Settings::read(&self.v).washed();
        // Hand and Wash: BUILD back to 0 is the drop; with Tails on Keep the space rings a bar
        if self.s.build > 0.0 || !self.s.hand {
            self.ring_pending = false;
            self.ring_left = 0;
        } else if self.s.keep && old.hand && old.build > 0.0 {
            self.ring_pending = true;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &ProcessCtx) {
        if self.sr <= 0.0 {
            return;
        }
        let _ftz = NoDenormals::new();
        let n = l.len().min(r.len());
        let dbeat = if ctx.bpm.is_finite() && ctx.bpm > 0.0 { ctx.bpm / (60.0 * self.sr as f64) } else { 0.0 };
        self.meters[15] = 0.0;
        let mut i = 0;
        while i < n {
            let pos = (self.frames % CHUNK as u64) as usize;
            let len = (CHUNK - pos).min(n - i);
            let beat = ctx.beat + i as f64 * dbeat;
            let (cl, cr) = (&mut l[i..i + len], &mut r[i..i + len]);
            self.chunk(cl, cr, beat, dbeat, ctx);
            i += len;
            self.frames += len as u64;
        }
    }

    fn reset(&mut self) {
        self.frames = 0;
        self.prev_beat = None;
        self.hand = self.s.build;
        self.hp_amt = 0.0;
        self.lp_amt = 0.0;
        self.noise_g = 0.0;
        self.tone_g = 0.0;
        self.g_gap = 1.0;
        self.g_sin = 1.0;
        self.g_dry = 1.0;
        self.g_wet = 0.0;
        self.g_send = 0.0;
        self.g_head = 1.0;
        self.space_hold = 0.0;
        self.ring_left = 0;
        self.ring_pending = false;
        self.sweep.reset();
        self.noise.reset();
        self.riser.reset();
        for v in self.roll.iter_mut() {
            v.stop();
        }
        self.hit.stop();
        self.roll_seed = 0x2545_F491;
        self.apply_space(0.0);
        self.delay.reset();
        self.reverb.reset();
        self.space_awake = false;
        if self.width_applied > -1.0 {
            self.apply_width(0.0, false);
        }
        self.stereo.reset();
        self.width_awake = false;
        self.width_quiet = 0;
        self.limiter.reset();
        self.meters = [0.0; METERS];
    }

    fn latency_samples(&self) -> usize {
        self.latency
    }

    fn tail_samples(&self) -> Option<usize> {
        // it makes sound of its own and follows the beat: never skip it
        None
    }

    fn gain_reduction_db(&self) -> f32 {
        self.limiter.gain_reduction_db()
    }

    fn meters(&self, out: &mut [f32; METERS]) {
        *out = self.meters;
    }
}

#[cfg(test)]
mod tests;
