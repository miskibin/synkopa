//! What the hands do between two notes: a finger lifts, the arm shifts, a fingertip lands on the
//! string it is about to pluck. Heard one by one these sounds are next to nothing, but without
//! them, or with them at random times, a guitar sounds like a machine. So every gap takes the
//! behaviour of a real player in the gap most like it (how long it is, how far the hand has to
//! go, what comes next), lined up with the note it prepares. The table holds only how loud each
//! band is over time; the sound itself is made anew from noise. See `docs/guitar.md`.

use std::f32::consts::PI;
use std::sync::OnceLock;

use wide::f32x4;

use super::noise::Rng;
use super::CHUNK;

const BANDS: usize = 24;
const Q: usize = BANDS / 4;
const LOW: f32 = 100.0;
const HIGH: f32 = 16_000.0;
/// Seconds between two columns of the table.
const STEP: f32 = 0.008;
/// The gap leaves room for the end of one attack and the start of the next, seconds.
const AFTER: f32 = 0.070;
const BEFORE: f32 = 0.028;
/// How far ahead the coming notes should be told, seconds.
pub const AHEAD: f32 = 0.7;
/// The table was made with the performance at this level.
const LEVEL: f32 = 1.8;

/// One attack as the hands see it.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Attack {
    pub at: u64,
    pub high: u8,
    pub low: u8,
    pub notes: u8,
}

struct Gap {
    secs: f32,
    high: f32,
    low: f32,
    next: Attack,
    /// Columns of [`BANDS`] amplitudes.
    bands: Vec<[f32x4; Q]>,
}

fn gaps() -> &'static [Gap] {
    static GAPS: OnceLock<Vec<Gap>> = OnceLock::new();
    GAPS.get_or_init(|| {
        let mut out = Vec::new();
        let mut b: &[u8] = include_bytes!("hands.bin");
        while let [ms0, ms1, high, low, notes, nh, nl, len, rest @ ..] = b {
            let n = *len as usize;
            let col = |c: &[u8]| std::array::from_fn(|q| f32x4::from_array(std::array::from_fn(|j| amp(c[q * 4 + j]))));
            out.push(Gap {
                secs: u16::from_le_bytes([*ms0, *ms1]) as f32 * 1e-3,
                high: *high as i8 as f32,
                low: *low as i8 as f32,
                next: Attack { at: 0, high: *nh, low: *nl, notes: *notes },
                bands: rest[..n * BANDS].chunks_exact(BANDS).map(col).collect(),
            });
            b = &rest[n * BANDS..];
        }
        out
    })
}

/// The nail or fingertip on the string as it is plucked: it rubs for some milliseconds before the
/// string goes, and that rub is half of what makes a pluck sound like a finger.
struct Stroke {
    high: f32,
    low: f32,
    notes: f32,
    bands: Vec<[f32x4; Q]>,
}

/// The first band a stroke has anything in, seconds between its columns, and where the string goes.
const NAIL: usize = 10;
const TICK: f32 = 0.002;
const RUB: f32 = 0.012;

fn strokes() -> &'static [Stroke] {
    static STROKES: OnceLock<Vec<Stroke>> = OnceLock::new();
    STROKES.get_or_init(|| {
        let mut out = Vec::new();
        let mut b: &[u8] = include_bytes!("nails.bin");
        const W: usize = BANDS - NAIL;
        while let [high, low, notes, len, rest @ ..] = b {
            let n = *len as usize;
            let col = |c: &[u8]| {
                std::array::from_fn(|q| {
                    f32x4::from_array(std::array::from_fn(|j| if q * 4 + j < NAIL { 0.0 } else { amp(c[q * 4 + j - NAIL]) }))
                })
            };
            out.push(Stroke {
                high: *high as f32,
                low: *low as f32,
                notes: *notes as f32,
                bands: rest[..n * W].chunks_exact(W).map(col).collect(),
            });
            b = &rest[n * W..];
        }
        // one player's strokes are more alike than the measured ones, which hold other sounds too
        let len = out.iter().map(|s: &Stroke| s.bands.len()).min().unwrap_or(0);
        let mean: Vec<[f32x4; Q]> = (0..len)
            .map(|c| std::array::from_fn(|q| {
                    let r = out.iter().fold(f32x4::ZERO, |a, s| a + s.bands[c][q].sqrt()) * f32x4::splat(1.0 / out.len() as f32);
                    r * r
                }))
            .collect();
        let own = 0.25;
        for s in &mut out {
            s.bands.truncate(len);
            for (b, m) in s.bands.iter_mut().zip(&mean) {
                *b = std::array::from_fn(|q| m[q] * (1.0 - own) + b[q] * own);
            }
        }
        out
    })
}

fn bed() -> &'static [f32x4; Q] {
    static IT: OnceLock<[f32x4; Q]> = OnceLock::new();
    IT.get_or_init(|| std::array::from_fn(|q| f32x4::from_array(std::array::from_fn(|j| 10f32.powf(BED[q * 4 + j] / 20.0)))))
}

/// Half decibels in the tables, 0 for nothing.
fn amp(v: u8) -> f32 {
    if v == 0 {
        0.0
    } else {
        10f32.powf((v as f32 * 0.5 - 130.0) / 20.0)
    }
}

/// The air in and around the box while strings ring, per band, dB against how loud the guitar
/// has been lately. It never stops, so nothing the hands do stands alone in silence.
const BED: [f32; BANDS] = [-32.4, -32.1, -34.7, -34.6, -34.5, -36.9, -41.2, -40.2, -45.3, -51.0, -51.3, -49.4, -49.9, -52.4, -53.8, -55.0, -56.1, -59.5, -58.3, -59.0, -60.7, -62.4, -63.4, -67.4];

/// Groups of four bands (up to 4.5 kHz) that go through the box.
const WOOD: usize = 4;

#[derive(Clone, Copy)]
struct Play {
    gap: usize,
    from: u64,
    to: u64,
    gain: f32,
}

pub struct Between {
    sr: f32,
    last: Option<(Attack, f32)>,
    next: Option<Attack>,
    /// Played from a keyboard: nobody knows what comes next.
    live: bool,
    play: Option<Play>,
    done: bool,
    used: [usize; 3],
    /// The stroke under way: which, the moment the string goes, how strong.
    nail: Option<(usize, u64, f32)>,
    before: [usize; 4],
    f: [f32x4; Q],
    k: [f32x4; Q],
    unit: [f32x4; Q],
    /// Two filters in a row, left and right.
    s: [[[f32x4; 2]; Q]; 4],
    now: [f32x4; Q],
    /// What the wood does to each band, undone: the hands are heard through the box.
    through: [f32x4; WOOD],
    /// How loud the guitar has been lately (power).
    recent: f32,
    /// Its own dice: turning the hands down changes nothing in the notes.
    rng: Rng,
}

impl Between {
    pub fn new(sr: f32) -> Self {
        let _ = (gaps(), strokes(), bed());
        let hz = |i: usize| LOW * (HIGH / LOW).powf((i as f32 + 0.5) / BANDS as f32);
        let lane = |f: &dyn Fn(usize) -> f32| std::array::from_fn(|q| f32x4::from_array(std::array::from_fn(|j| f(q * 4 + j))));
        // a little wider than the bands are apart: two in a row are narrower than one
        let sharp = 1.0 / (1.35 * ((HIGH / LOW).powf(0.5 / BANDS as f32) - (HIGH / LOW).powf(-0.5 / BANDS as f32)));
        let open = |i: usize| hz(i) < 0.42 * sr;
        Self {
            sr,
            last: None,
            next: None,
            live: false,
            play: None,
            done: true,
            used: [usize::MAX; 3],
            nail: None,
            before: [usize::MAX; 4],
            f: lane(&|i| (PI * hz(i).min(0.42 * sr) / sr).tan()),
            k: lane(&|_| 1.0 / sharp),
            // noise from -1 to 1 comes out of the pair at this level: brought to one
            unit: lane(&|i| if open(i) { (sr / (hz(i) / sharp) * 6.0 / PI).sqrt() } else { 0.0 }),
            s: [[[f32x4::ZERO; 2]; Q]; 4],
            now: [f32x4::ZERO; Q],
            through: [f32x4::ONE; WOOD],
            recent: 0.0,
            rng: Rng(0x6D2B_79F5),
        }
    }

    pub fn reset(&mut self) {
        (self.last, self.next, self.play, self.done, self.nail) = (None, None, None, true, None);
        self.recent = 0.0;
        self.s = [[[f32x4::ZERO; 2]; Q]; 4];
        self.now = [f32x4::ZERO; Q];
    }

    /// Notes just struck, `loud` in 0..1.
    pub fn struck(&mut self, a: Attack, loud: f32, live: bool) {
        self.live = live;
        match &mut self.last {
            // the notes of one chord are one attack
            Some((b, l)) if a.at < b.at + (0.06 * self.sr) as u64 => {
                (b.high, b.low, b.notes) = (b.high.max(a.high), b.low.min(a.low), b.notes + a.notes);
                *l = l.max(loud);
            }
            _ => {
                self.last = Some((a, loud));
                let g = (loud / 0.67).powf(0.8);
                match &mut self.nail {
                    // it was seen coming, and has been rubbing the string already
                    Some((_, at, gain)) if a.at.abs_diff(*at) < (0.01 * self.sr) as u64 => (*at, *gain) = (a.at, g),
                    _ => self.stroke(a, g),
                }
                (self.play, self.done) = (None, false);
            }
        }
        if self.next.is_some_and(|n| n.at <= a.at) {
            self.next = None;
        }
    }

    fn stroke(&mut self, a: Attack, gain: f32) {
        let mut rng = self.rng;
        let miss = |(i, s): (usize, &Stroke)| {
            let far = 0.05 * ((s.high - a.high as f32).abs() + (s.low - a.low as f32).abs()) + 0.5 * (s.notes - a.notes as f32).abs();
            far + 1.2 * rng.next().abs() + if self.before.contains(&i) { 2.0 } else { 0.0 }
        };
        let mut best = (f32::MAX, 0);
        let mut miss = miss;
        for (i, s) in strokes().iter().enumerate() {
            let m = miss((i, s));
            if m < best.0 {
                best = (m, i);
            }
        }
        self.rng = rng;
        self.before = [best.1, self.before[0], self.before[1], self.before[2]];
        self.nail = Some((best.1, a.at, gain));
    }

    /// The next attack, as soon as the sequencer knows it.
    pub fn coming(&mut self, a: Attack) {
        self.next = Some(a);
    }

    fn plan(&mut self, now: u64, rng: &mut Rng) {
        let Some((last, loud)) = self.last else { return };
        let begin = last.at + (AFTER * self.sr) as u64;
        if self.done || now < begin {
            return;
        }
        let next = self.next.filter(|n| n.at > last.at);
        if next.is_none() && !self.live {
            return;
        }
        self.done = true;
        let secs = next.map_or(0.32 + 0.08 * rng.next(), |n| (n.at - last.at) as f32 / self.sr);
        let n = next.unwrap_or(last);
        let miss = |g: &Gap, i: usize| {
            let used = if self.used.contains(&i) { 0.6 } else { 0.0 };
            4.0 * (g.secs - secs).abs().min(0.4)
                + 0.12 * (g.high - (n.high as f32 - last.high as f32)).abs()
                + 0.12 * (g.low - (n.low as f32 - last.low as f32)).abs()
                + 0.6 * (g.next.notes as f32 - n.notes as f32).abs()
                + 0.04 * ((g.next.high as f32 - n.high as f32).abs() + (g.next.low as f32 - n.low as f32).abs())
                + used
        };
        let best = gaps().iter().enumerate().map(|(i, g)| (miss(g, i), i)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, gap)) = best else { return };
        self.used = [gap, self.used[0], self.used[1]];
        let len = (gaps()[gap].bands.len() as f32 * STEP * self.sr) as u64;
        // a player at rest is quiet: a long gap is filled only near its end
        let to = next.map_or(now + len, |n| n.at.saturating_sub((BEFORE * self.sr) as u64));
        let from = now.max(to.saturating_sub(len + (0.1 * self.sr) as u64));
        if to > from + (0.012 * self.sr) as u64 {
            // what a hand that stays does is hardly heard; one that moves is
            let far = (n.high as f32 - last.high as f32).abs().max((n.low as f32 - last.low as f32).abs());
            let far = ((far - 4.0) / 5.0).clamp(0.0, 1.0);
            let stay = super::noise::env("G_HB", 0.05);
            let gain = (stay + (super::noise::env("G_HM", 0.4) - stay) * far) * LEVEL * (loud / 0.67).powf(0.8) * if next.is_some() { 1.0 } else { 0.6 }
                // over a silence the same sounds would stand alone and be heard as noise
                * (2.0 - secs / 0.8).clamp(0.0, 1.0);
            self.play = Some(Play { gap, from, to, gain });
        }
    }

    /// Learns the box the hands knock on.
    pub fn sit_in(&mut self, body: &super::body::Body) {
        let edge = |b: usize| 100.0 * 160f32.powf(b as f32 / BANDS as f32);
        let g: [f32; WOOD * 4] = std::array::from_fn(|b| body.gain(edge(b), edge(b + 1), self.sr).max(1e-6));
        self.through = std::array::from_fn(|q| f32x4::from_array(std::array::from_fn(|j| 1.0 / g[q * 4 + j])));
    }

    /// What came out of the box in the end.
    pub fn heard(&mut self, m: usize, l: &[f32; CHUNK], r: &[f32; CHUNK]) {
        let power = l[..m].iter().zip(&r[..m]).map(|(a, b)| a * a + b * b).sum::<f32>() * 0.5 / m as f32;
        let lag = if power > self.recent { 0.03 } else { 0.7 };
        self.recent += (power - self.recent) * (1.0 - (-(m as f32) / (lag * self.sr)).exp());
    }

    /// Adds `m` samples from `now` on: to the force on the box, and what flies past it to both channels.
    pub fn run(&mut self, now: u64, m: usize, level: f32, force: &mut [f32; CHUNK], l: &mut [f32; CHUNK], r: &mut [f32; CHUNK]) {
        let mut rng = self.rng;
        self.plan(now, &mut rng);
        self.rng = rng;
        if let Some(n) = self.next.filter(|n| now + (RUB * self.sr) as u64 >= n.at) {
            if !self.nail.is_some_and(|x| x.1 == n.at) {
                let g = self.last.map_or(0.8, |l| (l.1 / 0.67).powf(0.8));
                self.stroke(n, 0.8 * g);
            }
        }
        rng = self.rng;
        let quiet = self.recent < 1e-11 && self.now.iter().all(|x| x.reduce_add() < 1e-7);
        let mut goal = [f32x4::ZERO; Q];
        if let Some(p) = self.play {
            let t = now + m as u64;
            if t >= p.to {
                self.play = None;
            } else if t >= p.from && level > 0.0 {
                let g = &gaps()[p.gap].bands;
                // lined up with the end; what is missing before it holds the first column
                let x = (g.len() as f32 - 0.5 - (p.to - t) as f32 / self.sr / STEP).max(0.0);
                let (i, u) = ((x as usize).min(g.len() - 1), x.fract());
                let j = (i + 1).min(g.len() - 1);
                let edge = |a: u64, b: u64| ((b - a) as f32 / (0.008 * self.sr)).min(1.0);
                let e = edge(p.from, t).min(edge(t, p.to)) * p.gain * level;
                goal = std::array::from_fn(|q| (g[i][q] * (1.0 - u) + g[j][q] * u) * e);
            }
        } else if quiet && self.nail.is_none() {
            self.rng = rng;
            return;
        }
        if let Some((i, at, gain)) = self.nail {
            let b = &strokes()[i].bands;
            let x = ((now + m as u64) as f64 - at as f64) as f32 / self.sr;
            let x = (x + RUB) / TICK;
            if x >= b.len() as f32 - 1.0 {
                self.nail = None;
            } else if x >= 0.0 && level > 0.0 {
                let (i, u, g) = (x as usize, x.fract(), gain * level * super::noise::env("G_NAIL", 6.0));
                for (q, o) in goal.iter_mut().enumerate() {
                    let hang = (x * TICK - RUB - 0.006).max(0.0);
                    let v = (b[i][q] * (1.0 - u) + b[i + 1][q] * u) * g * (-hang * (q as f32 + 1.0) * super::noise::env("G_HG", 12.0)).exp();
                    *o = (*o * *o + v * v).sqrt();
                }
            }
        }
        let air = self.recent.sqrt() * level * super::noise::env("G_BD", 1.0);
        for (o, b) in goal.iter_mut().zip(bed()) {
            let v = *b * air;
            *o = (*o * *o + v * v).sqrt();
        }
        let inv = 1.0 / m as f32;
        let (from, step): ([f32x4; Q], [f32x4; Q]) = (self.now, std::array::from_fn(|q| (goal[q] - self.now[q]) * inv));
        let one = f32x4::ONE;
        for i in 0..m {
            let c = rng.next();
            // two microphones hear mostly the same thing
            let x = [0.97 * c + 0.243 * rng.next(), 0.97 * c + 0.243 * rng.next()];
            let mut y = [f32x4::ZERO; 2];
            let mut push = 0.0;
            for q in 0..Q {
                let (f, k) = (self.f[q], self.k[q]);
                let d = one / (one + f * (f + k));
                let g = (from[q] + step[q] * i as f32) * self.unit[q];
                for ch in 0..2 {
                    let mut v = f32x4::splat(x[ch]) * g;
                    for s in &mut self.s[ch * 2..ch * 2 + 2] {
                        let s = &mut s[q];
                        let hp = (v - s[0] * (f + k) - s[1]) * d;
                        let bp = f * hp + s[0];
                        let lp = f * bp + s[1];
                        s[0] = f * hp + bp;
                        s[1] = f * bp + lp;
                        v = bp * k;
                    }
                    if q >= WOOD {
                        y[ch] += v;
                    } else if ch == 0 {
                        push += (v * self.through[q]).reduce_add();
                    }
                }
            }
            force[i] += push;
            l[i] += y[0].reduce_add();
            r[i] += y[1].reduce_add();
        }
        (self.now, self.rng) = (goal, rng);
        if self.play.is_none() && goal.iter().all(|g| g.reduce_add() == 0.0) {
            self.s = [[[f32x4::ZERO; 2]; Q]; 4];
        }
    }
}
