//! The room the piano stands in, worked out from its walls: the first 90 ms are the mirror
//! images of the piano in a shoebox hall as a spaced pair of microphones hears them, the rest is
//! a diffuse field whose every octave decays as measured in concert halls (longer lows, shorter
//! highs). [`Ir`] is that response, computed off the audio thread; [`Hall`] convolves with it.
//!
//! The convolution adds no latency to the piano: the floor's reflection arrives 4 ms after the
//! direct sound, and the first block of [`HOP`] samples hides in front of it. Two partition
//! sizes keep the work even: short ones for the first [`HEAD`] samples, long ones after, the long
//! ones' products spread over the time until they are due.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub const HOP: usize = 128;
const BIG: usize = 2048;
/// Samples of the response the short partitions cover: twice the long block.
const HEAD: usize = BIG * 2;
const SLICES: usize = BIG / HOP;

/// Decay time of each octave relative to the middle, from the halls of the reference recordings.
const OCTAVES: [(f32, f32); 8] =
    [(125.0, 1.08), (250.0, 1.04), (500.0, 1.0), (1000.0, 0.96), (2000.0, 0.89), (4000.0, 0.72), (8000.0, 0.46), (16000.0, 0.26)];

/// Decay of the middle, seconds, for Room 0..1: a studio, a chamber hall, a concert hall (0.8), a church.
pub fn decay_seconds(room: f32) -> f32 {
    0.4 * 8.9f32.powf(room.clamp(0.0, 1.0))
}

/// One room's response, ready to convolve with.
pub struct Ir {
    /// Spectra per channel: short partitions of [`HOP`], long ones of [`BIG`].
    head: [Vec<Complex32>; 2],
    tail: [Vec<Complex32>; 2],
    nhead: usize,
    ntail: usize,
    key: (u32, u16),
}

type Cache = Mutex<Vec<Arc<Ir>>>;
static CACHE: Cache = Mutex::new(Vec::new());
const CACHED: usize = 6;

/// The response of a room at `sr`, from the cache when it was made before (room in steps of
/// 1/200). Off the audio thread only.
pub fn ir(sr: f32, room: f32) -> Arc<Ir> {
    let key = key(sr, room);
    let lock = || CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = lock().iter().find(|x| x.key == key) {
        return x.clone();
    }
    let made = Arc::new(Ir::new(key));
    let mut c = lock();
    if c.len() >= CACHED {
        c.remove(0);
    }
    c.push(made.clone());
    made
}

/// The same without waiting: `None` while a thread works it out (ask again later).
pub fn ready(sr: f32, room: f32) -> Option<Arc<Ir>> {
    static WORKING: AtomicBool = AtomicBool::new(false);
    let key = key(sr, room);
    if let Some(x) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|x| x.key == key) {
        return Some(x.clone());
    }
    // one at a time: while a knob turns, the rooms it passes by are skipped
    if !WORKING.swap(true, Ordering::AcqRel) {
        let work = move || {
            ir(sr, room);
            WORKING.store(false, Ordering::Release);
        };
        if std::thread::Builder::new().name("piano-room".into()).spawn(work).is_err() {
            WORKING.store(false, Ordering::Release);
        }
    }
    None
}

/// Which response a room is (two rooms with one key sound the same).
pub fn key(sr: f32, room: f32) -> (u32, u16) {
    (sr as u32, (room.clamp(0.0, 1.0) * 200.0).round() as u16)
}

impl Ir {
    /// No room at all: what a new piano has until its room is worked out.
    pub fn none() -> Arc<Self> {
        let zero = || vec![Complex32::default(); (HEAD / HOP - 1) * (HOP + 1)];
        Arc::new(Self { head: [zero(), zero()], tail: [Vec::new(), Vec::new()], nhead: HEAD / HOP - 1, ntail: 0, key: (0, 0) })
    }

    fn new(key: (u32, u16)) -> Self {
        let (sr, room) = (key.0 as f32, key.1 as f32 / 200.0);
        let y = response(sr, room);
        let mut fft = RealFftPlanner::<f32>::new();
        let mut split = |x: &[f32], b: usize| -> Vec<Complex32> {
            let f = fft.plan_fft_forward(b * 2);
            let mut out = Vec::new();
            for p in x.chunks(b) {
                let mut t = f.make_input_vec();
                t[..p.len()].copy_from_slice(p);
                let mut s = f.make_output_vec();
                if f.process(&mut t, &mut s).is_ok() {
                    // the inverse transform is not normalised
                    out.extend(s.iter().map(|c| c * (0.5 / b as f32)));
                }
            }
            out
        };
        // a hop is answered one hop late, a long block one long block after it is full
        let head = [0, 1].map(|c| split(&y[c][HOP..HEAD], HOP));
        let tail = [0, 1].map(|c| split(&y[c][HEAD..], BIG));
        Self { nhead: HEAD / HOP - 1, ntail: tail[0].len() / (BIG + 1), head, tail, key }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn normal(&mut self) -> f32 {
        (-2.0 * self.next().max(1e-7).ln()).sqrt() * (std::f32::consts::TAU * self.next()).cos()
    }
}

/// Both microphones' response without the direct sound.
fn response(sr: f32, room: f32) -> [Vec<f32>; 2] {
    let rt = decay_seconds(room);
    let len = (((rt * 1.35 * sr) as usize).max(HEAD + BIG)).next_multiple_of(BIG);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    // a concert hall of 38 × 21 × 15 m at 2.3 s; smaller rooms shrink with their decay
    let k = (rt / 2.3).powf(0.62).clamp(0.3, 1.5);
    let dim = [38.0 * k, 21.0 * k, 15.0 * k.max(0.24)];
    let near = k.min(1.0);
    let src = [5.0 * k, 10.0 * k, 1.3];
    let mic = [src[0] + 3.6 * near.max(0.45), src[1] + 0.5 * near, (1.3 + 1.3 * near).min(dim[2] * 0.8)];
    let dist = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let d0 = dist(mic, src);
    const ORDERS: usize = 12;
    let early = (0.095 * sr) as usize;
    let mut bucket = vec![vec![[0f32; 2]; early + 8]; ORDERS];
    for ix in -3i32..=3 {
        for iy in -4i32..=4 {
            for iz in -4i32..=4 {
                for m in 0..8 {
                    let q = [m & 1, m >> 1 & 1, m >> 2 & 1];
                    let i = [ix, iy, iz];
                    let order: i32 = (0..3).map(|a| (2 * i[a] - q[a]).abs()).sum();
                    if order == 0 || order as usize >= ORDERS {
                        continue;
                    }
                    let p: [f32; 3] = std::array::from_fn(|a| (1 - 2 * q[a]) as f32 * src[a] + 2.0 * i[a] as f32 * dim[a]);
                    let flip = if order > 1 && rng.next() < 0.33 { -1.0 } else { 1.0 };
                    for c in 0..2 {
                        let at = [mic[0], mic[1] + if c == 0 { -0.275 } else { 0.275 }, mic[2]];
                        let d = dist(p, at);
                        let t = (d - d0) / 343.0;
                        if !(0.0..0.09).contains(&t) {
                            continue;
                        }
                        // the microphones look at the stage
                        let facing = 0.62 - 0.38 * (p[0] - at[0]) / d;
                        let a = d0 / d * facing * 0.86f32.powi(order) * ((0.09 - t) / 0.05).clamp(0.0, 1.0) * flip;
                        let x = t * sr + rng.normal() * sr * 2e-5;
                        let x = x.max(1.0);
                        let (n, f) = (x as usize, x.fract());
                        // cubic Lagrange keeps the top of the reflection
                        let w = [
                            -f * (f - 1.0) * (f - 2.0) / 6.0,
                            (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0,
                            -(f + 1.0) * f * (f - 2.0) / 2.0,
                            (f + 1.0) * f * (f - 1.0) / 6.0,
                        ];
                        for (j, g) in w.iter().enumerate() {
                            if let Some(o) = bucket[order as usize].get_mut((n + j).saturating_sub(1)) {
                                o[c] += a * g;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = [vec![0f32; len], vec![0f32; len]];
    for (order, b) in bucket.iter().enumerate().skip(1) {
        // every bounce takes a little more off the top
        let a = 1.0 - (-std::f32::consts::TAU * (9000.0 / order as f32) / sr).exp();
        for (c, o) in out.iter_mut().enumerate() {
            let mut z = 0.0;
            for (y, x) in o.iter_mut().zip(b) {
                z += (x[c] - z) * a;
                *y += z * EARLY;
            }
        }
    }
    // the diffuse field: noise, each octave under its own decay, alike in both channels only in the lows
    let n = len.next_power_of_two();
    let mut plan = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (plan.plan_fft_forward(n), plan.plan_fft_inverse(n));
    let mut spec: Vec<Vec<Complex32>> = Vec::new();
    for _ in 0..2 {
        let mut x: Vec<f32> = (0..n).map(|i| if i < len { rng.normal() } else { 0.0 }).collect();
        let mut s = fwd.make_output_vec();
        if fwd.process(&mut x, &mut s).is_err() {
            return out;
        }
        spec.push(s);
    }
    let mut late = [vec![0f32; len], vec![0f32; len]];
    for (b, (fc, r)) in OCTAVES.iter().enumerate() {
        let (lo, hi) = (fc * std::f32::consts::FRAC_1_SQRT_2, fc * std::f32::consts::SQRT_2);
        let step = 10f32.powf(-3.0 / (r * rt * sr));
        for c in 0..2 {
            let mut s = inv.make_input_vec();
            for (i, x) in s.iter_mut().enumerate().skip(1) {
                let hz = i as f32 * sr / n as f32;
                let edge = |at: f32| ((hz / at).log2() * 4.0 + 0.5).clamp(0.0, 1.0);
                let up = if b == 0 { edge(45.0) } else { edge(lo) };
                let g = (up * (1.0 - edge(hi))).sqrt();
                if g > 0.0 {
                    let co = (1.0 - hz / 700.0).clamp(0.0, 1.0).sqrt() * 0.8;
                    let mid = (spec[0][i] + spec[1][i]) * std::f32::consts::FRAC_1_SQRT_2;
                    *x = (spec[c][i] * (1.0 - co * co).sqrt() + mid * co) * g;
                }
            }
            let last = s.len() - 1;
            s[last] = Complex32::default();
            let mut y = inv.make_output_vec();
            if inv.process(&mut s, &mut y).is_err() {
                continue;
            }
            let mut e = 1.0;
            for (o, x) in late[c].iter_mut().zip(&y) {
                *o += x * e;
                e *= step;
            }
        }
    }
    let rise = 0.07 * near;
    for (i, _) in (0..len).enumerate() {
        let g = ((i as f32 / sr - 0.012 * near) / rise).clamp(0.0, 1.0);
        late[0][i] *= g;
        late[1][i] *= g;
    }
    let e: f32 = late.iter().flatten().map(|x| x * x).sum::<f32>() * 0.5;
    let g = LATE / e.sqrt().max(1e-9);
    // the end of the response fades instead of stopping
    let fade = len / 8;
    for (o, l) in out.iter_mut().zip(&late) {
        for (i, (y, x)) in o.iter_mut().zip(l).enumerate() {
            *y = (*y + x * g) * ((len - i) as f32 / fade as f32).min(1.0);
        }
        // nothing may sit in front of the first hop
        o[..HOP].fill(0.0);
    }
    out
}

/// Level of the reflections and energy of the diffuse field at Space 100 %, against the direct sound.
const EARLY: f32 = 1.0;
const LATE: f32 = 1.0;

/// The convolver of one piano (fixed size: responses of any room up to `cap` fit).
pub struct Hall {
    ir: Arc<Ir>,
    next: Option<Arc<Ir>>,
    /// Keeps a replaced response until the engine takes it back: it is never freed here.
    old: Option<Arc<Ir>>,
    f1: Arc<dyn RealToComplex<f32>>,
    b1: Arc<dyn ComplexToReal<f32>>,
    f2: Arc<dyn RealToComplex<f32>>,
    b2: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex32>,
    time: Vec<f32>,
    acc: Vec<Complex32>,
    ch: [Chan; 2],
    /// Position in the hop, hops into the long block, newest slot of the two delay lines.
    at: usize,
    slice: usize,
    h: usize,
    t: usize,
    /// Long blocks heard since the last reset; `big` holds older ones, which no longer sound.
    heard: usize,
    gate: f32,
    hold: usize,
}

struct Chan {
    /// The last long block and the one filling.
    x: Vec<f32>,
    fdl: Vec<Complex32>,
    big: Vec<Complex32>,
    sum: Vec<Complex32>,
    /// What the long partitions put out this long block, and the next.
    now: Vec<f32>,
    out: [f32; HOP],
}

/// Long partitions the biggest room has at `sr`.
fn cap(sr: f32) -> usize {
    ((decay_seconds(1.0) * 1.35 * sr) as usize).div_ceil(BIG) + 2
}

impl Hall {
    pub fn new(sr: f32, ir: Arc<Ir>) -> Self {
        let mut p = RealFftPlanner::<f32>::new();
        let (f1, b1) = (p.plan_fft_forward(HOP * 2), p.plan_fft_inverse(HOP * 2));
        let (f2, b2) = (p.plan_fft_forward(BIG * 2), p.plan_fft_inverse(BIG * 2));
        let scratch = [f1.get_scratch_len(), b1.get_scratch_len(), f2.get_scratch_len(), b2.get_scratch_len()].into_iter().max();
        let zero = Complex32::default();
        let ch = [0, 1].map(|_| Chan {
            x: vec![0.0; BIG * 2],
            fdl: vec![zero; (HEAD / HOP) * (HOP + 1)],
            big: vec![zero; cap(sr) * (BIG + 1)],
            sum: vec![zero; BIG + 1],
            now: vec![0.0; BIG],
            out: [0.0; HOP],
        });
        Self {
            ir,
            next: None,
            old: None,
            f1,
            b1,
            f2,
            b2,
            scratch: vec![zero; scratch.unwrap_or(0)],
            time: vec![0.0; BIG * 2],
            acc: vec![zero; BIG + 1],
            ch,
            at: 0,
            slice: 0,
            h: 0,
            t: 0,
            heard: 0,
            gate: 1.0,
            hold: 0,
        }
    }

    /// Another room: the wet sound dips for a moment and comes back in it, or, when nothing sounds
    /// (`still`, after a reset), it is there at once. Returns the responses
    /// no longer needed, to be dropped off the audio thread.
    pub fn set(&mut self, ir: Arc<Ir>, still: bool) -> [Option<Arc<Ir>>; 2] {
        if ir.key == self.ir.key {
            return [self.next.take(), Some(ir)];
        }
        if ir.ntail > self.ch[0].big.len() / (BIG + 1) {
            return [Some(ir), None];
        }
        if still {
            (self.gate, self.hold) = (1.0, 0);
            let was = std::mem::replace(&mut self.ir, ir);
            return [self.next.take(), self.old.replace(was)];
        }
        [self.next.replace(ir), self.old.take()]
    }

    /// Forgets the sound. Runs on the audio thread, so the long delay line (megabytes) is not cleared.
    pub fn reset(&mut self) {
        let zero = Complex32::default();
        for c in &mut self.ch {
            c.x.fill(0.0);
            c.fdl.fill(zero);
            c.sum.fill(zero);
            c.now.fill(0.0);
            c.out = [0.0; HOP];
        }
        (self.at, self.slice, self.h, self.t, self.heard) = (0, 0, 0, 0, 0);
        // nothing of the old room is left to fade
        if self.old.is_none() {
            if let Some(x) = self.next.take() {
                self.old = Some(std::mem::replace(&mut self.ir, x));
            }
        }
        if self.next.is_none() {
            (self.gate, self.hold) = (1.0, 0);
        }
    }

    /// Replaces the input by what the room gives back.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut i = 0;
        while i < n {
            let m = (HOP - self.at).min(n - i);
            let base = BIG + self.slice * HOP + self.at;
            for (c, x) in self.ch.iter_mut().zip([&mut *l, &mut *r]) {
                for (k, x) in x[i..i + m].iter_mut().enumerate() {
                    c.x[base + k] = *x;
                    *x = c.out[self.at + k];
                }
            }
            if self.next.is_some() || self.gate < 1.0 {
                for k in i..i + m {
                    let to = if self.next.is_some() || self.hold > 0 { -0.0015 } else { 0.0015 };
                    self.hold = self.hold.saturating_sub(1);
                    self.gate = (self.gate + to).clamp(0.0, 1.0);
                    l[k] *= self.gate;
                    r[k] *= self.gate;
                }
                if self.gate <= 0.0 && self.old.is_none() {
                    if let Some(x) = self.next.take() {
                        self.old = Some(std::mem::replace(&mut self.ir, x));
                        // both long blocks under way still hold the old room
                        self.hold = BIG * 2;
                    }
                }
            }
            (self.at, i) = (self.at + m, i + m);
            if self.at == HOP {
                self.at = 0;
                self.hop();
            }
        }
    }

    fn hop(&mut self) {
        let ir = &*self.ir;
        let (w1, w2) = (HOP + 1, BIG + 1);
        self.h = (self.h + 1) % ir.nhead;
        let end = BIG + (self.slice + 1) * HOP;
        let cap = self.ch[0].big.len() / w2;
        let filled = self.slice + 1 == SLICES;
        for (k, c) in self.ch.iter_mut().enumerate() {
            // short partitions: this hop and the one before it
            self.time[..HOP * 2].copy_from_slice(&c.x[end - HOP * 2..end]);
            let slot = &mut c.fdl[self.h * w1..][..w1];
            let _ = self.f1.process_with_scratch(&mut self.time[..HOP * 2], slot, &mut self.scratch[..self.f1.get_scratch_len()]);
            let acc = &mut self.acc[..w1];
            acc.fill(Complex32::default());
            for p in 0..ir.nhead {
                let q = (self.h + ir.nhead - p) % ir.nhead;
                mac(acc, &c.fdl[q * w1..][..w1], &ir.head[k][p * w1..][..w1]);
            }
            // the ends of a real signal's spectrum are real
            (acc[0].im, acc[HOP].im) = (0.0, 0.0);
            let _ = self.b1.process_with_scratch(acc, &mut self.time[..HOP * 2], &mut self.scratch[..self.b1.get_scratch_len()]);
            // the long partitions' share for the same samples
            let next = if filled { 0 } else { self.slice + 1 };
            if filled {
                // their products are complete: they sound during the block that starts now
                c.sum[0].im = 0.0;
                c.sum[BIG].im = 0.0;
                let mut y = std::mem::take(&mut c.now);
                let (head, _) = self.time.split_at(HOP * 2);
                c.out.copy_from_slice(&head[HOP..]);
                let _ = self.b2.process_with_scratch(&mut c.sum, &mut self.time, &mut self.scratch[..self.b2.get_scratch_len()]);
                y.copy_from_slice(&self.time[BIG..]);
                c.now = y;
                c.sum.fill(Complex32::default());
            } else {
                c.out.copy_from_slice(&self.time[HOP..HOP * 2]);
            }
            for (o, x) in c.out.iter_mut().zip(&c.now[next * HOP..]) {
                *o += x;
            }
        }
        if filled {
            self.t = (self.t + 1) % cap;
            self.heard = (self.heard + 1).min(cap);
            for c in &mut self.ch {
                self.time.copy_from_slice(&c.x);
                let slot = &mut c.big[self.t * w2..][..w2];
                let _ = self.f2.process_with_scratch(&mut self.time, slot, &mut self.scratch[..self.f2.get_scratch_len()]);
                c.x.copy_within(BIG.., 0);
            }
        }
        self.slice = if filled { 0 } else { self.slice + 1 };
        // a sixteenth of the long products each hop, done one hop before they are due
        let s = self.slice;
        let (a, b) = (ir.ntail * s / SLICES, ir.ntail * (s + 1) / SLICES);
        for (k, c) in self.ch.iter_mut().enumerate() {
            for p in a..b.min(self.heard) {
                let q = (self.t + cap - p) % cap;
                mac(&mut c.sum, &c.big[q * w2..][..w2], &ir.tail[k][p * w2..][..w2]);
            }
        }
    }
}

#[inline]
fn mac(acc: &mut [Complex32], a: &[Complex32], b: &[Complex32]) {
    for ((o, x), y) in acc.iter_mut().zip(a).zip(b) {
        o.re += x.re * y.re - x.im * y.im;
        o.im += x.re * y.im + x.im * y.re;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The partitioned convolution equals the plain one, whatever the block sizes.
    #[test]
    fn convolves_exactly_with_no_added_delay() {
        let sr = 48_000.0;
        let ir = ir(sr, 0.1);
        let y = response(sr, 0.1);
        let mut h = Hall::new(sr, ir);
        let n = y[0].len() + 9000;
        let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
        for (at, a) in [(0usize, 1.0f32), (777, -0.5), (5000, 0.25)] {
            l[at] = a;
            r[at + 3] = a;
        }
        let mut at = 0;
        for b in [1usize, 17, 128, 300, 64, 2048, 33].into_iter().cycle() {
            let b = b.min(n - at);
            if b == 0 {
                break;
            }
            h.process(&mut l[at..at + b], &mut r[at..at + b]);
            at += b;
        }
        let want = |c: usize, i: usize| -> f32 {
            [(0usize, 1.0f32), (777, -0.5), (5000, 0.25)]
                .iter()
                .map(|(t, a)| i.checked_sub(t + 3 * c).and_then(|k| y[c].get(k)).map_or(0.0, |x| x * a))
                .sum()
        };
        for i in 0..n {
            assert!((l[i] - want(0, i)).abs() < 2e-5, "L {i}: {} vs {}", l[i], want(0, i));
            assert!((r[i] - want(1, i)).abs() < 2e-5, "R {i}: {} vs {}", r[i], want(1, i));
        }
    }

    /// After a reset nothing of the earlier sound comes back.
    #[test]
    fn a_reset_forgets_everything() {
        let sr = 48_000.0;
        let play = |h: &mut Hall| {
            let (mut l, mut r) = (vec![0f32; 60_000], vec![0f32; 60_000]);
            (l[0], r[40]) = (1.0, 0.5);
            h.process(&mut l, &mut r);
            (l, r)
        };
        let mut used = Hall::new(sr, ir(sr, 0.1));
        let (mut l, mut r) = (vec![0.7f32; 700_000], vec![-0.7f32; 700_000]);
        used.process(&mut l, &mut r);
        used.reset();
        assert!(play(&mut used) == play(&mut Hall::new(sr, ir(sr, 0.1))));
    }

    /// A room that arrives while nothing sounds is there for the first note.
    #[test]
    fn a_room_set_in_silence_answers_at_once() {
        let sr = 48_000.0;
        let y = response(sr, 0.1);
        let mut h = Hall::new(sr, Ir::none());
        h.set(ir(sr, 0.1), true);
        let (mut l, mut r) = (vec![0f32; 4000], vec![0f32; 4000]);
        l[0] = 1.0;
        h.process(&mut l, &mut r);
        for (i, (a, b)) in l.iter().zip(&y[0]).enumerate() {
            assert!((a - b).abs() < 2e-5, "{i}: {a} vs {b}");
        }
    }
}
