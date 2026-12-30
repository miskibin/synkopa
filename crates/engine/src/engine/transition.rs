//! Clip endings that lead into the next section. All buffers and factory sounds belong to the
//! offline bounce, so nothing here runs in the audio callback.
//!
//! Every effect gets the selection rendered up to its boundary plus its natural tail, rewrites
//! the last beats, and may ring on over the next section (an echo, a wash, a crash).
use super::*;
use crate::{
    catalog,
    dsp::reverb_v2::{idx, ReverbV2},
    ProcessCtx,
};

mod drums;

type Frame = [f32; 2];

/// Longest ring-out over the next section, in seconds.
pub(super) const MAX_TAIL_S: f64 = 8.;
/// Below this a ring-out counts as finished (-80 dBFS).
const FLOOR: f32 = 1e-4;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TransitionKind {
    TapeStop,
    Spinback,
    Stutter,
    Gate,
    EchoOut,
    WashOut,
    ReverseReverb,
    FilterSweep,
    Riser,
    CymbalSwell,
    DropOut,
    DrumFill,
    SnareRoll,
}

/// The drummer that plays [`TransitionKind::DrumFill`].
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FillStyle {
    #[default]
    Toms,
    Breakbeat,
    Ballad,
    Electro,
    Trap,
    Latin,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum TransitionMode {
    Original,
    Preview,
    Apply,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub style: FillStyle,
    pub roll_channel: Option<Id>,
    pub beats: f64,
    pub amount: f32,
    pub mode: TransitionMode,
    pub revision: u64,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum TransitionResult {
    Preview { seconds: f64 },
    Applied(InPlace),
}

impl TransitionKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::TapeStop => "Tape Stop",
            Self::Spinback => "Spinback",
            Self::Stutter => "Stutter",
            Self::Gate => "Gate Chop",
            Self::EchoOut => "Echo Out",
            Self::WashOut => "Wash Out",
            Self::ReverseReverb => "Reverse Reverb",
            Self::FilterSweep => "Filter Sweep",
            Self::Riser => "Riser",
            Self::CymbalSwell => "Cymbal Swell",
            Self::DropOut => "Drop Out",
            Self::DrumFill => "Drum Fill",
            Self::SnareRoll => "Snare Roll",
        }
    }

    /// The fill replaces the beat: the selection's own drum channels rest while it plays.
    pub(super) fn rests_drums(self) -> bool {
        matches!(self, Self::DrumFill | Self::SnareRoll)
    }

    /// Built from the first chord of whatever plays after the selection.
    pub(super) fn wants_next(self) -> bool {
        matches!(self, Self::ReverseReverb | Self::Riser)
    }
}

/// Snare Roll as (beat, velocity, cents): the hits double in rate towards the boundary, swell, and
/// rise two semitones so that no two of them sound the same.
pub(super) fn roll_hits(beats: f64) -> Vec<(f64, f32, f32)> {
    let mut at = 0.;
    let mut hits = Vec::new();
    for len in accelerate(beats, 0.125) {
        let t = (at / beats) as f32;
        // The leading hand is stronger, as in a played roll.
        let accent = if (at * 2.).fract() < 1e-6 {
            1.
        } else if (at * 4.).fract() < 1e-6 {
            0.72
        } else {
            0.55
        };
        // The two hands never hit quite the same spot.
        let hand = if hits.len() % 2 == 0 { 12. } else { -12. };
        hits.push((at, (0.26 + 0.6 * t.powf(1.6)) * accent, 200. * t * t + hand));
        at += len;
    }
    // A breath before the downbeat lets the landing be the loudest thing.
    hits.pop();
    hits
}

/// Step lengths in beats that fill the window: half of it slow, a quarter at double speed and
/// the last quarter at double speed again. Never under `finest`: repeats faster than a
/// thirty-second stop being a rhythm and turn into a buzz.
fn accelerate(beats: f64, finest: f64) -> Vec<f64> {
    let slow = (beats / 4.).clamp(0.25, 1.).max(if beats >= 2. { 0.5 } else { 0.25 });
    let mut steps = Vec::new();
    for (share, len) in [(0.5, slow), (0.25, slow / 2.), (0.25, slow / 4.)] {
        let len = len.max(finest);
        steps.extend(std::iter::repeat_n(len, (beats * share / len).round() as usize));
    }
    steps
}

/// Beats of the window as frames from its start. Follows tempo changes, also past the boundary.
struct Clock<'a> {
    tempo: &'a tempo::TempoMap,
    start: f64,
    rate: f64,
}

impl Clock<'_> {
    fn at(&self, beat: f64) -> usize {
        ((self.tempo.seconds_at(self.start + beat) - self.tempo.seconds_at(self.start)) * self.rate).round().max(0.) as usize
    }
}

fn ramp(x: f32) -> f32 {
    let v = x.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn rms(x: &[Frame]) -> f32 {
    (x.iter().map(|v| v[0] * v[0] + v[1] * v[1]).sum::<f32>() / (2 * x.len()).max(1) as f32).sqrt()
}

/// How loud the music is while it plays: the 80th percentile of 100 ms blocks, so that the rests
/// of a sparse part do not make a fill timid. A part that mostly rests is judged by its loudest
/// block instead, so a single hit does not count as silence.
fn loudness(x: &[Frame], sr: f32) -> f32 {
    let mut blocks: Vec<f32> = x.chunks((sr * 0.1) as usize).map(rms).collect();
    blocks.sort_by(f32::total_cmp);
    let loudest = blocks.last().copied().unwrap_or(0.);
    let usual = blocks.get(blocks.len() * 4 / 5).copied().unwrap_or(0.);
    if usual < loudest * 0.05 {
        loudest
    } else {
        usual
    }
}

/// How loud the ending in `from..end` and the phrase before it are.
pub(super) fn heard(data: &[f32], from: usize, end: usize, rate: u32) -> f32 {
    let all = data.as_chunks::<2>().0;
    let end = end.min(all.len());
    loudness(&all[from.saturating_sub(end.saturating_sub(from)).min(end)..end], rate as f32)
}

/// Cubic read at a fractional frame; silent outside the audio.
fn read(x: &[Frame], pos: f64) -> Frame {
    if pos < 0. || pos >= x.len() as f64 {
        return [0.; 2];
    }
    let i = pos as usize;
    let f = (pos - i as f64) as f32;
    let get = |k: isize| x[(i as isize + k).clamp(0, x.len() as isize - 1) as usize];
    let (a, b, c, d) = (get(-1), get(0), get(1), get(2));
    std::array::from_fn(|ch| {
        let (p, q, r, s) = (a[ch], b[ch], c[ch], d[ch]);
        q + 0.5 * f * (r - p + f * (2. * p - 5. * q + 4. * r - s + f * (3. * (q - r) + s - p)))
    })
}

/// Zero-delay state-variable filter whose cutoff may move every sample.
#[derive(Clone, Copy, Default)]
struct Svf {
    s: [Frame; 2],
}

impl Svf {
    /// Low, band and high outputs. `q` 0.71 is flat.
    fn run(&mut self, x: Frame, hz: f32, q: f32, sr: f32) -> [Frame; 3] {
        let g = (std::f32::consts::PI * (hz / sr).min(0.45)).tan();
        let k = 1. / q;
        let mut out = [[0.; 2]; 3];
        for c in 0..2 {
            let hp = (x[c] - (k + g) * self.s[0][c] - self.s[1][c]) / (1. + g * (g + k));
            let bp = g * hp + self.s[0][c];
            let lp = g * bp + self.s[1][c];
            self.s[0][c] = g * hp + bp;
            self.s[1][c] = g * bp + lp;
            out[0][c] = lp;
            out[1][c] = bp;
            out[2][c] = hp;
        }
        out
    }
}

struct Room {
    seconds: f64,
    space: f64,
    lo: f64,
    hi: f64,
}

/// The wet return of the stock reverb, as long as its input.
fn reverb(x: &[Frame], sr: f32, room: Room) -> Vec<Frame> {
    let mut p = catalog::param_block(&catalog::new_fx(1, FxKind::Reverb, 120.));
    for (i, v) in
        [(idx::MIX, 100.), (idx::PRE, 0.), (idx::SPACE, room.space), (idx::SIZE, room.seconds), (idx::LO, room.lo), (idx::HI, room.hi)]
    {
        p.values[i] = v as _;
    }
    let mut fx = ReverbV2::default();
    fx.prepare(sr, 256);
    fx.set_params(&p);
    let ctx = ProcessCtx { sample_rate: sr, beat: 0., bpm: 120., playing: true };
    let (mut l, mut r): (Vec<f32>, Vec<f32>) = x.iter().map(|v| (v[0], v[1])).unzip();
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        fx.process(a, b, &ctx);
    }
    l.into_iter().zip(r).map(|(a, b)| [a, b]).collect()
}

impl Transition {
    /// Rewrites `data` (interleaved stereo) from frame `from`. The boundary is frame `end`; what
    /// comes after it is the natural tail, and is as long as the effect rings when this returns.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn process(
        &self,
        data: &mut Vec<f32>,
        from: usize,
        end: usize,
        rate: u32,
        tempo: &tempo::TempoMap,
        start_beat: f64,
        around: Around,
    ) -> Result<(), EngineError> {
        let next = around.next;
        let sr = rate as f32;
        let clock = Clock { tempo, start: start_beat, rate: f64::from(rate) };
        let mut all: Vec<Frame> = data.as_chunks::<2>().0.to_vec();
        let end = end.min(all.len());
        let n = end.saturating_sub(from);
        // Judge the level on the phrase before the ending too: a last held note may already be fading.
        let mut level = heard(data, from, end, rate);
        // Little or nothing is left without the drums: play as loud as they did.
        if level < around.level * 0.3 {
            level = around.level;
        }
        if n < 128 || !level.is_finite() || level < 1e-6 {
            return Err(EngineError::Msg("Choose an ending with audible material".into()));
        }
        all.resize(all.len().max(end + (MAX_TAIL_S * f64::from(rate)) as usize), [0.; 2]);
        let mut out = all[from..].to_vec();
        let job = Job { all: &all, from, n, sr, level, amount: self.amount, beats: self.beats, clock };
        match self.kind {
            TransitionKind::TapeStop => job.tape_stop(&mut out),
            TransitionKind::Spinback => job.spinback(&mut out),
            TransitionKind::Stutter => job.stutter(&mut out),
            TransitionKind::Gate => job.gate(&mut out),
            TransitionKind::EchoOut => job.echo_out(&mut out),
            TransitionKind::WashOut => job.wash_out(&mut out),
            TransitionKind::ReverseReverb => job.reverse_reverb(&mut out, next),
            TransitionKind::FilterSweep => job.filter_sweep(&mut out),
            TransitionKind::Riser => job.riser(&mut out, next),
            TransitionKind::CymbalSwell => job.cymbal_swell(&mut out)?,
            TransitionKind::DropOut => job.drop_out(&mut out)?,
            TransitionKind::DrumFill => job.drum_fill(&mut out, self.style, around.kick)?,
            // The hits already played through the project sampler and its inserts.
            TransitionKind::SnareRoll => job.roll_landing(&mut out)?,
        }
        // Hold peaks at full scale (or at the music's own peak) with a soft knee.
        let ceiling = all[..end].iter().flatten().fold(0.98f32, |a, b| a.max(b.abs()));
        let knee = ceiling * 0.8;
        for v in out.iter_mut().flatten() {
            if v.abs() > knee {
                *v = v.signum() * (knee + (ceiling - knee) * ((v.abs() - knee) / (ceiling - knee)).tanh());
            }
        }
        let last = out.iter().rposition(|v| v[0].abs().max(v[1].abs()) > FLOOR).map_or(0, |i| i + 1).max(n);
        out.truncate(last);
        if last > n {
            let fade = (sr * 0.02) as usize;
            for (i, v) in out[n..].iter_mut().rev().take(fade).enumerate() {
                *v = v.map(|s| s * i as f32 / fade as f32);
            }
        }
        data.truncate(from * 2);
        data.extend(out.iter().flatten());
        Ok(())
    }
}

/// What the ending should know about the song around it.
#[derive(Clone, Copy, Default)]
pub(super) struct Around<'a> {
    /// The start of the following section, without its drums.
    pub next: Option<&'a [f32]>,
    /// The selection's own kick plays on under a fill.
    pub kick: bool,
    /// How loud the selection is with its drums, which may already rest in the audio.
    pub level: f32,
}

/// One ending being written.
struct Job<'a> {
    /// The selection with its tail; the window is `from..from + n`.
    all: &'a [Frame],
    from: usize,
    n: usize,
    sr: f32,
    level: f32,
    amount: f32,
    beats: f64,
    clock: Clock<'a>,
}

impl Job<'_> {
    /// Frames from the window start, with the tail after the boundary.
    fn window(&self) -> &[Frame] {
        &self.all[self.from..]
    }

    /// Position in the window, 0..1, held at 1 after the boundary.
    fn t(&self, i: usize) -> f32 {
        (i as f32 / self.n as f32).min(1.)
    }

    /// 1 until the boundary, then down to 0 over `beats`, for returns that ring over the next section.
    fn leave(&self, i: usize, beats: f64) -> f32 {
        if i < self.n {
            return 1.;
        }
        let t = (i - self.n) as f32 / (self.clock.at(self.beats + beats) - self.n).max(1) as f32;
        (1. - t).max(0.).powf(1.4)
    }

    /// Fades out just before the boundary: the source itself ends there.
    fn cut(&self, i: usize, ms: f32) -> f32 {
        if i >= self.n {
            0.
        } else {
            ramp((self.n - i) as f32 / (self.sr * ms * 0.001))
        }
    }

    /// The platter brakes: speed falls to nothing on the boundary and the top end goes with it.
    fn tape_stop(&self, out: &mut [Frame]) {
        let x = self.window();
        let start = (self.n as f64 * (1. - f64::from(self.amount))) as usize;
        let mut pos = start as f64;
        let mut lp = Svf::default();
        for i in start..out.len() {
            let t = ((i - start) as f64 / (self.n - start) as f64).min(1.);
            let speed = (1. - t).powf(0.75);
            let v = lp.run(read(x, pos), 300. + 19000. * speed as f32, 0.71, self.sr)[0];
            // The dry signal passes unfiltered into the first milliseconds of the brake.
            let on = ramp((i - start) as f32 / (self.sr * 0.01));
            let gain = ramp((1. - t as f32) * 14.) * self.cut(i, 4.);
            for c in 0..2 {
                out[i][c] = mix(x[i][c], v[c], on) * gain;
            }
            pos += speed;
        }
    }

    /// A hand on the record: a short brake, then a fast rewind that runs out before the boundary.
    fn spinback(&self, out: &mut [Frame]) {
        let start = (self.n as f64 * (1. - f64::from(self.amount))) as usize;
        let len = (self.n - start) as f64;
        let mut pos = (self.from + start) as f64;
        let mut lp = Svf::default();
        for i in start..out.len() {
            let t = ((i - start) as f64 / len).min(1.);
            let speed = if t < 0.12 {
                1. - t / 0.12
            } else {
                let u = (t - 0.12) / 0.88;
                -2.4 * ramp(u as f32 * 5.) as f64 * (1. - 0.8 * u)
            };
            // Average the skipped frames: a plain fast read would alias.
            let taps = (speed.abs().ceil() as usize * 2).max(1);
            let mut v = [0.; 2];
            for k in 0..taps {
                let s = read(self.all, pos + speed * k as f64 / taps as f64);
                v[0] += s[0] / taps as f32;
                v[1] += s[1] / taps as f32;
            }
            let v = lp.run(v, 600. + 4600. * (speed.abs() as f32 / 2.).min(1.), 0.71, self.sr)[0];
            let on = ramp((i - start) as f32 / (self.sr * 0.006));
            let gain = mix(1., 0.75, ramp(t as f32 * 6.)) * ramp((1. - t as f32) * 14.) * self.cut(i, 4.);
            for c in 0..2 {
                out[i][c] = mix(self.all[self.from + i][c], v[c], on) * gain;
            }
            pos += speed;
        }
    }

    /// Repeats the attack at the head of the window ever faster while the low end drains away.
    fn stutter(&self, out: &mut [Frame]) {
        let x = self.window();
        let steps = accelerate(self.beats, 0.125);
        // Catch the strongest attack among the first sixteenths, not a rest.
        let probe = self.clock.at(0.125).max(1);
        let energy = |s: usize| rms(&x[s.min(self.n)..(s + probe).min(self.n)]);
        let mut seed = 0;
        for k in 1..(self.beats * 2.) as usize {
            let s = self.clock.at(k as f64 * 0.25);
            if energy(seed) < self.level * 0.4 && energy(s) > energy(seed) {
                seed = s;
            }
        }
        let gain = (self.level * 1.6 / energy(seed).max(1e-6)).min(1.);
        let mut hp = [Svf::default(); 2];
        let mut beat = 0.;
        for (k, len) in steps.iter().enumerate() {
            let (a, b) = (self.clock.at(beat), self.clock.at(beat + len).min(self.n));
            beat += len;
            let edge = (self.sr * 0.005).min((b - a) as f32 * 0.2);
            let side = if k % 2 == 0 { 0.18 } else { -0.18 } * self.t(a);
            for i in a..b {
                let j = i - a;
                let shape = ramp(j as f32 / edge) * ramp((b - i) as f32 / edge);
                let hz = 20. * 16f32.powf(self.t(i).powi(2));
                let mut v = x.get(seed + j).copied().unwrap_or_default();
                for f in &mut hp {
                    v = f.run(v, hz, 0.71, self.sr)[2];
                }
                for c in 0..2 {
                    let pan = if c == 0 { 1. - side } else { 1. + side };
                    out[i][c] = mix(x[i][c], v[c] * gain * pan * shape, self.amount);
                }
            }
        }
        self.end_dry(out);
        self.glue(out, 0.3);
    }

    /// A short room over what was cut up, so that its edges do not sit in a vacuum.
    fn glue(&self, out: &mut [Frame], wet: f32) {
        let send: Vec<Frame> = out.iter().enumerate().map(|(i, v)| v.map(|s| s * ramp(self.t(i) * 3.) * self.cut(i, 5.))).collect();
        let room = reverb(&send, self.sr, Room { seconds: 0.9, space: 0., lo: 220., hi: 6000. });
        for (i, (v, r)) in out.iter_mut().zip(room).enumerate() {
            let g = wet * self.amount * self.leave(i, 1.5);
            v[0] += r[0] * g;
            v[1] += r[1] * g;
        }
    }

    /// Chops the sound that is there into pulses that double twice on the way to the boundary.
    fn gate(&self, out: &mut [Frame]) {
        let mut lows = Svf::default();
        let mut beat = 0.;
        for len in accelerate(self.beats, 0.25) {
            let (a, b) = (self.clock.at(beat), self.clock.at(beat + len).min(self.n));
            beat += len;
            let shut = mix(0.35, 0.1, self.t(a));
            let open = (b - a) as f32 * mix(0.74, 0.5, self.t(a));
            for (j, v) in out[a..b].iter_mut().enumerate() {
                let (up, down) = (self.sr * 0.004, open * 0.45);
                let g = mix(1., mix(shut, 1., ramp(j as f32 / up) * ramp((open - j as f32) / down)), self.amount);
                // The kick and bass hold the floor while the rest is chopped.
                let low = lows.run(*v, 130., 0.71, self.sr)[0];
                *v = std::array::from_fn(|c| low[c] + (v[c] - low[c]) * g);
            }
        }
        self.end_dry(out);
        self.glue(out, 0.25);
    }

    /// Stops the source on the boundary, for effects that end tight.
    fn end_dry(&self, out: &mut [Frame]) {
        for (i, v) in out.iter_mut().enumerate().skip(self.n.saturating_sub((self.sr * 0.01) as usize)) {
            *v = v.map(|s| s * self.cut(i, 5.));
        }
    }

    /// Throws one phrase into a dotted ping-pong delay. The source steps aside after the throw, and
    /// the repeats carry on alone, darker each time, into the next section.
    fn echo_out(&self, out: &mut [Frame]) {
        let x = self.window();
        let time = self.clock.at(if self.beats < 2. { 0.375 } else { 0.75 }).max(1);
        let mut line = vec![[0f32; 2]; time];
        let (mut lp, mut hp) = (Svf::default(), Svf::default());
        let (mut fast, mut slow) = (0f32, self.level * 0.5);
        let mut wet = vec![[0f32; 2]; out.len()];
        for (i, w) in wet.iter_mut().enumerate() {
            let t = self.t(i);
            let send = ramp((t - 0.1) * 5.) * ramp((0.6 - t) * 12.);
            *w = hp.run(lp.run(line[i % time], 3400., 0.71, self.sr)[0], 240., 0.71, self.sr)[2];
            // The throw enters on the left and crosses sides on every repeat.
            let mono = 0.5 * (x[i][0] + x[i][1]);
            // Hold back attacks: repeated drum hits would knock instead of sing.
            fast += (mono.abs() - fast) * if mono.abs() > fast { 0.02 } else { 0.0006 };
            slow += (mono.abs() - slow) * 0.0001;
            let input = mono * send * (slow * 2.2 / fast.max(1e-6)).min(1.);
            line[i % time] = [input + w[1] * 0.68, w[0] * 0.68];
        }
        let gain = self.amount * (self.level * 1.15 / loudness(&wet[self.n / 2..self.n], self.sr).max(1e-6)).min(5.);
        for (i, w) in wet.iter().enumerate() {
            let t = self.t(i);
            let dry = 1. - ramp((t - 0.45) * 5.) * self.amount;
            let duck = mix(1., 0.65, ramp(i.saturating_sub(self.n) as f32 / (self.sr * 0.05)));
            for c in 0..2 {
                out[i][c] = x[i][c] * dry + w[c] * gain * ramp(t * 2.5) * duck * self.leave(i, 6.);
            }
        }
    }

    /// The phrase dissolves into a hall that thins out and clears early in the next section.
    fn wash_out(&self, out: &mut [Frame]) {
        let x = self.window();
        let send: Vec<Frame> = (0..out.len()).map(|i| x[i].map(|s| s * ramp(self.t(i) * 2.) * self.cut(i, 40.))).collect();
        let mut wet = reverb(&send, self.sr, Room { seconds: 4.5, space: 2., lo: 240., hi: 7500. });
        let gain = self.amount * (self.level * 0.95 / loudness(&wet[..self.n], self.sr).max(1e-6)).min(8.);
        let mut hp = Svf::default();
        for (i, w) in wet.iter_mut().enumerate() {
            let t = self.t(i);
            let v = hp.run(*w, 60. * 6f32.powf(t), 0.71, self.sr)[2];
            let dry = (1. - ramp((t - 0.25) * 1.5) * self.amount) * if i < self.n { 1. } else { 1. - self.amount };
            let duck = mix(1., 0.85, ramp(i.saturating_sub(self.n) as f32 / (self.sr * 0.25)));
            for c in 0..2 {
                out[i][c] = x[i][c] * dry + v[c] * gain * ramp(t * 1.6) * self.leave(i, 4.) * duck;
            }
        }
    }

    /// A swell that breathes in towards the first chord of the next section.
    fn reverse_reverb(&self, out: &mut [Frame], next: Option<&[f32]>) {
        let next = next.map(|d| d.as_chunks::<2>().0).filter(|d| loudness(d, self.sr) > self.level * 0.05);
        let size = (self.clock.at(self.beats + 1.) - self.n).min((self.sr * 0.8) as usize);
        let mut feed = vec![[0.; 2]; self.n + (self.sr * 0.03) as usize];
        let source = next.unwrap_or_else(|| {
            // Nothing follows: swell from the last thing heard.
            let x = &self.window()[..self.n];
            let last = x.iter().rposition(|v| v[0].abs().max(v[1].abs()) > self.level * 0.25).map_or(self.n, |i| i + 1);
            &x[last.saturating_sub(size)..last]
        });
        let len = size.min(source.len()).min(feed.len());
        for (k, v) in source[..len].iter().enumerate() {
            // Turned around, so that turning the return back leaves the chord the right way up.
            let edge = ramp(k as f32 / (self.sr * 0.01)) * ramp((len - k) as f32 / (self.sr * 0.05));
            feed[len - 1 - k] = v.map(|s| s * edge);
        }
        let mut wet =
            reverb(&feed, self.sr, Room { seconds: 1.2 + self.n as f64 / f64::from(self.sr) * 0.9, space: 2., lo: 170., hi: 6500. });
        // Skip the first reflections: the swell peaks on the boundary, not before it.
        wet.drain(..(self.sr * 0.03) as usize);
        wet.reverse();
        let peak = loudness(&wet[self.n - self.n / 4..], self.sr).max(1e-6);
        let gain = self.amount * (self.level * 1.4 / peak).min(24.);
        for (i, w) in wet.iter().enumerate().take(self.n) {
            let t = self.t(i);
            // The old harmony steps back while the new one comes in.
            let dry = 1. - 0.6 * self.amount * ramp((t - 0.55) * 2.2);
            for c in 0..2 {
                out[i][c] = out[i][c] * dry + w[c] * gain * t.powi(2) * self.cut(i, 6.);
            }
        }
    }

    /// A resonant high-pass climbs through the phrase; a little room keeps the thin end alive.
    fn filter_sweep(&self, out: &mut [Frame]) {
        let x = self.window();
        let mut hp = [Svf::default(); 2];
        let mut swept = vec![[0.; 2]; out.len()];
        for (i, v) in swept.iter_mut().enumerate() {
            let t = self.t(i);
            let hz = 25. * (1000f32 / 25.).powf(t.powf(0.85) * self.amount);
            let a = hp[0].run(x[i], hz, 0.71 + 1.1 * t * self.amount, self.sr)[2];
            *v = hp[1].run(a, hz * 0.8, 0.71, self.sr)[2].map(|s| s * self.cut(i, 8.));
        }
        let send: Vec<Frame> = swept.iter().enumerate().map(|(i, v)| v.map(|s| s * self.t(i).powi(2))).collect();
        let wet = reverb(&send, self.sr, Room { seconds: 1.8, space: 0., lo: 300., hi: 9000. });
        for i in 0..out.len() {
            let start = ramp(i as f32 / (self.sr * 0.01));
            for c in 0..2 {
                let v = swept[i][c] + wet[i][c] * 0.55 * self.amount * self.leave(i, 2.);
                out[i][c] = mix(x[i][c], v, start);
            }
        }
    }

    /// Air that opens up around the strongest note of the next section. The note holds still and
    /// brightens by an octave: a glide would cross every chord on the way.
    fn riser(&self, out: &mut [Frame], next: Option<&[f32]>) {
        let next = next.map(|d| d.as_chunks::<2>().0).filter(|d| loudness(d, self.sr) > self.level * 0.05);
        let hz = strongest_note(next.unwrap_or(&self.window()[..self.n]), self.sr);
        let mut layer = vec![[0f32; 2]; out.len()];
        let mut noise = 0x2545_f491u32;
        let mut rand = || {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise as f32 / u32::MAX as f32 * 2. - 1.
        };
        let (mut air, mut top, mut tone) = (Svf::default(), Svf::default(), Svf::default());
        const DETUNE: [f32; 8] = [-0.07, 0.06, -0.02, 0.03, 11.94, 12.05, 12.02, 11.97];
        let mut phase = [0f32, 0.31, 0.57, 0.13, 0.79, 0.43, 0.22, 0.91];
        for (i, v) in layer.iter_mut().enumerate().take(self.n) {
            let t = self.t(i);
            let n = [rand(), rand()];
            let sweep = 300. * 18f32.powf(t);
            let band = air.run(n, sweep, 1.1, self.sr)[1];
            let bright = top.run(n, 6000., 0.71, self.sr)[2];
            let mut saw = [0f32; 2];
            for (k, ph) in phase.iter_mut().enumerate() {
                let step = hz * 2f32.powf(DETUNE[k] / 12.) / self.sr;
                *ph = (*ph + step).fract();
                let share = if k < 4 { 1. - 0.6 * t } else { ramp(t * 1.4 - 0.4) * 0.6 };
                saw[k % 2] += (2. * *ph - 1. - blep(*ph, step)) * share * 0.4;
            }
            let saw = tone.run(saw, 250. + 2600. * t * t, 0.71, self.sr)[0];
            let shape = t.powf(1.7) * self.cut(i, 25.);
            for c in 0..2 {
                v[c] = (band[c] * 0.6 + bright[c] * 0.05 * t * t + saw[c] * 0.2) * shape;
            }
        }
        let wet = reverb(&layer, self.sr, Room { seconds: 2.2, space: 2., lo: 250., hi: 9000. });
        let peak = rms(&layer[self.n - self.n / 8..self.n]).max(1e-6);
        let gain = self.amount * self.level * 0.42 / peak;
        let mut hp = Svf::default();
        for i in 0..out.len() {
            // The music thins out underneath, so the next downbeat brings the weight back.
            let t = self.t(i);
            let thin = hp.run(out[i], 20. + 260. * self.amount * ramp((t - 0.4) * 1.7), 0.71, self.sr)[2];
            for c in 0..2 {
                let dry = if i < self.n { mix(out[i][c], thin[c], ramp(t * 8.)) } else { out[i][c] };
                out[i][c] = dry + (layer[i][c] + wet[i][c] * 0.9 * self.leave(i, 3.)) * gain;
            }
        }
    }
}

/// Correction that takes the aliasing step out of a sawtooth.
fn blep(ph: f32, step: f32) -> f32 {
    if ph < step {
        let t = ph / step;
        2. * t - t * t - 1.
    } else if ph > 1. - step {
        let t = (ph - 1.) / step;
        t * t + 2. * t + 1.
    } else {
        0.
    }
}

/// Frequency (A3..G#4) of the pitch class with the most energy between A2 and G#5.
fn strongest_note(x: &[Frame], sr: f32) -> f32 {
    let x = &x[..x.len().min((sr * 1.5) as usize)];
    let power = |hz: f32| {
        let w = std::f32::consts::TAU * hz / sr;
        let (mut a, mut b) = (0f32, 0f32);
        for (i, v) in x.iter().enumerate() {
            let hann = (std::f32::consts::PI * i as f32 / x.len() as f32).sin();
            let s = 0.5 * (v[0] + v[1]) * hann + 2. * w.cos() * a - b;
            b = a;
            a = s;
        }
        (a * a + b * b - 2. * w.cos() * a * b).max(0.).sqrt()
    };
    let class = (0..12)
        .map(|k| (k, (0..3).map(|octave| power(110. * 2f32.powf(octave as f32 + k as f32 / 12.))).sum::<f32>()))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |v| v.0);
    220. * 2f32.powf(class as f32 / 12.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(kind: TransitionKind, beats: f64) -> Transition {
        Transition { roll_channel: None, style: FillStyle::Toms, kind, beats, amount: 1., mode: TransitionMode::Preview, revision: 0 }
    }

    #[test]
    fn steps_speed_up_and_fill_the_window() {
        for beats in [1., 2., 4., 8.] {
            let steps = accelerate(beats, 0.125);
            assert!((steps.iter().sum::<f64>() - beats).abs() < 1e-9);
            assert!(steps[0] >= 2. * steps[steps.len() - 1] && steps.iter().all(|s| *s >= 0.125));
            let hits = roll_hits(beats);
            assert!(hits.last().unwrap().1 > hits[0].1 && hits.iter().all(|h| h.0 < beats && h.1 <= 1.));
        }
    }

    #[test]
    fn one_short_hit_is_not_silence() {
        let map = tempo::TempoMap::compile(&[], 120.);
        for kind in [TransitionKind::EchoOut, TransitionKind::DrumFill, TransitionKind::Gate] {
            let mut audio = vec![0.; 2 * 48000];
            audio[..2 * 4000].fill(0.25);
            job(kind, 2.).process(&mut audio, 0, 48000, 48000, &map, 0., Around::default()).unwrap();
            let mut silence = vec![0.; 2 * 48000];
            assert!(job(kind, 2.).process(&mut silence, 0, 48000, 48000, &map, 0., Around::default()).is_err());
        }
    }

    #[test]
    fn stutter_follows_tempo_changes_within_the_window() {
        let map = tempo::TempoMap::compile(&[TempoPoint { beat: 5., bpm: 60., ramp: false }], 120.);
        let mut audio = vec![0.25; 2 * 72000];
        job(TransitionKind::Stutter, 2.).process(&mut audio, 0, 72000, 48000, &map, 4., Around::default()).unwrap();
        // One beat takes 24k frames, then 48k: two half-beat repeats, two quarters, four eighths.
        for frame in [12000, 24000, 36000, 48000, 54000, 60000, 66000] {
            let dip = audio[2 * (frame - 40)..2 * (frame + 40)].iter().fold(1f32, |a, b| a.min(b.abs()));
            assert!(dip < 0.1, "no gap at {frame}: {dip}");
        }
    }

    #[test]
    fn a_riser_lands_on_the_strongest_note() {
        let tone =
            |hz: f32| -> Vec<Frame> { (0..48000).map(|i| [(std::f32::consts::TAU * hz * i as f32 / 48000.).sin() * 0.3; 2]).collect() };
        for (hz, want) in [(261.63, 261.63), (523.25, 261.63), (440., 220.), (185., 369.99)] {
            let got = strongest_note(&tone(hz), 48000.);
            assert!((got / want - 1.).abs() < 0.005, "{hz}: {got}");
        }
    }

    #[test]
    fn every_effect_stays_finite_bounded_and_leaves_the_lead_in_alone() {
        use TransitionKind::*;
        let map = tempo::TempoMap::compile(&[], 100.);
        let sr = 48000;
        let end = (sr as f64 * 0.6 * 8.) as usize;
        let dry: Vec<f32> = (0..end * 2).map(|i| ((i / 2) as f32 * 0.03).sin() * 0.3).collect();
        for kind in [TapeStop, Spinback, Stutter, Gate, EchoOut, WashOut, ReverseReverb, FilterSweep, Riser, CymbalSwell, DropOut, DrumFill]
        {
            for beats in [1., 2., 4.] {
                let from = end - (sr as f64 * 0.6 * beats) as usize;
                let mut x = dry.clone();
                job(kind, beats)
                    .process(&mut x, from, end, sr, &map, 8. - beats, Around { next: Some(&dry[..96000]), ..Around::default() })
                    .unwrap();
                assert_eq!(x[..from * 2], dry[..from * 2], "{kind:?}");
                assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.), "{kind:?}");
                let changed: f32 = x[from * 2..end * 2].iter().zip(&dry[from * 2..]).map(|(a, b)| (a - b).abs()).sum();
                assert!(changed > 50., "{kind:?} {beats}: {changed}");
                let rings = x.len() > end * 2;
                let tight = matches!(kind, TapeStop | Spinback);
                assert_eq!(rings, !tight && kind != ReverseReverb, "{kind:?}");
            }
        }
    }
}
