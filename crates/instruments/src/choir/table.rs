//! The singers' voices as numbers: how strong each frequency leaves the mouth, per singer, vowel,
//! register and loudness, and how much air goes with it. `table.bin` holds the levels (dB) measured
//! on the sustained vowels and scales of VocalSet (Wilkins, Seetharaman, Wahl, Pardo; CC BY 4.0,
//! <https://zenodo.org/records/1442513>). No recording is in it: [`Shapes`] turns the levels into
//! the short response one closing of the vocal folds gets from that mouth.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;

static TABLE: &[u8] = include_bytes!("table.bin");

pub const BANDS: usize = 64;
/// Singers in the table: four sopranos, altos, tenors and basses, in this order.
pub const SINGERS: usize = 16;
/// Vowels as measured: a e i o u.
const VOWELS: usize = 5;
pub const REGS: usize = 4;
/// Quiet and loud, as measured.
const DYNS: usize = 2;
/// What a singer moves between: dark (a voice that has just begun, or lets go), quiet, loud.
pub const LAYERS: usize = 3;
const F_LOW: f32 = 60.0;
const F_HIGH: f32 = 16_000.0;

/// The vowels lie on a plane, as in phonetics: across, the tongue from back to front; down, the
/// mouth from nearly closed to open. The responses are made on this grid, and humming beside it.
pub const FRONT: usize = 5;
pub const OPEN: usize = 4;
pub const HUM: usize = FRONT * OPEN;
/// Beside it the other sounds of a shut mouth: the tongue behind the teeth (n), at the palate (as in
/// "agnus"), and letting the voice by at its sides (l).
pub const NN: usize = HUM + 1;
pub const NG: usize = HUM + 2;
pub const ELL: usize = HUM + 3;
pub const STEPS: usize = HUM + 4;
/// Where the measured vowels a e i o u lie on the plane (front, open).
pub const PLACES: [(f32, f32); VOWELS] = [(0.5, 1.0), (1.0, 0.4), (1.0, 0.0), (0.0, 0.45), (0.0, 0.0)];
/// First three resonances of a e i o u, women then men, Hz: they travel between the vowels.
const FORMANTS: [[[f32; 3]; VOWELS]; 2] = [
    [[850.0, 1300.0, 2900.0], [560.0, 2000.0, 2850.0], [350.0, 2500.0, 3200.0], [520.0, 950.0, 2850.0], [370.0, 850.0, 2800.0]],
    [[680.0, 1100.0, 2600.0], [470.0, 1750.0, 2550.0], [290.0, 2100.0, 2850.0], [450.0, 800.0, 2550.0], [320.0, 750.0, 2400.0]],
];
/// Level of the vowels against each other, dB: an open mouth carries further.
const CARRY: [f32; VOWELS] = [0.0, -0.5, -2.0, -1.0, -3.0];

/// How much of each measured vowel sounds at a place on the plane.
fn share(step: usize) -> [f32; VOWELS] {
    match step {
        HUM => return [0.0, 0.0, 0.0, 0.0, 1.0],
        NN => return [0.0, 0.35, 0.15, 0.1, 0.4],
        NG => return [0.0, 0.2, 0.65, 0.0, 0.15],
        ELL => return [0.1, 0.3, 0.3, 0.3, 0.0],
        _ => {}
    }
    let (x, y) = ((step % FRONT) as f32 / (FRONT - 1) as f32, (step / FRONT) as f32 / (OPEN - 1) as f32);
    let mut w = PLACES.map(|(a, b)| 1.0 / (((x - a).powi(2) + 1.4 * (y - b).powi(2)).powf(1.6) + 2e-3));
    let all: f32 = w.iter().sum();
    w.iter_mut().for_each(|w| *w /= all);
    // a closed ee is thin and pinched in a held note; singers open it towards eh
    let i = w[2] * 0.22;
    (w[2], w[1]) = (w[2] - i, w[1] + i);
    w
}

/// Middle key of each register, women then men.
pub const REG_KEYS: [[f32; REGS]; 2] = [[61.0, 66.0, 71.0, 76.0], [48.0, 53.0, 58.0, 64.0]];

fn mel(f: f32) -> f32 {
    2595.0 * (1.0 + f / 700.0).log10()
}

/// Whether singer `s` is one of the men.
pub fn low_voice(s: usize) -> bool {
    s >= SINGERS / 2
}

fn row(s: usize, v: usize, kind: usize) -> &'static [u8] {
    let i = ((s * VOWELS + v) * (REGS * DYNS + 1) + kind) * BANDS;
    &TABLE[i..i + BANDS]
}

/// Level at `hz`, dB, read from one row.
fn level(row: &[u8], hz: f32) -> f32 {
    let x = (mel(hz.max(F_LOW)) - mel(F_LOW)) / (mel(F_HIGH) - mel(F_LOW)) * (BANDS - 1) as f32;
    let i = (x as usize).min(BANDS - 2);
    let t = (x - i as f32).min(1.6);
    let (a, b) = (row[i] as f32, row[i + 1] as f32);
    -0.4 * (a + (b - a) * t)
}

/// Where the frequency `hz` of a vowel between `a` and `b` sits in vowel `from`.
fn warp(hz: f32, now: &[f32; 3], from: &[f32; 3]) -> f32 {
    let (mut x0, mut y0) = (0.0, 0.0);
    for (x1, y1) in now.iter().zip(from).map(|(x, y)| (*x, *y)).chain([(5000.0, 5000.0)]) {
        if hz < x1 {
            return y0 + (hz - x0) * (y1 - y0) / (x1 - x0);
        }
        (x0, y0) = (x1, y1);
    }
    hz
}

/// Level (dB) of singer `s` at `step` of the vowels: the resonances of the vowels around move to
/// where they meet, then their levels blend.
fn blended(s: usize, step: usize, kind: usize, hz: f32) -> f32 {
    let (w, f) = (share(step), &FORMANTS[low_voice(s) as usize]);
    let now: [f32; 3] = std::array::from_fn(|k| (0..VOWELS).map(|v| w[v] * f[v][k].ln()).sum::<f32>().exp());
    let mut db: f32 = (0..VOWELS).filter(|&v| w[v] > 0.01).map(|v| w[v] * level(row(s, v, kind), warp(hz, &now, &f[v]))).sum();
    // mouth shut: the sound leaves by the nose, dull and with a gap that rises the further back the
    // tongue shuts it
    let gap = [1000.0, 1500.0, 2300.0];
    let bump = |mid: f32, k: f32| (-((hz / mid).log2() * k).powi(2)).exp();
    if let Some(gap) = step.checked_sub(HUM).and_then(|i| gap.get(i)) {
        db += -7.5 * (hz / 420.0).max(1.0).log2() - 9.0 * bump(*gap, 1.7) + 4.0 * bump(260.0, 1.6);
    } else if step == ELL {
        db += -3.0 * (hz / 500.0).max(1.0).log2() - 8.0 * bump(2000.0, 2.2);
    }
    // the reading of the third-of-an-octave levels and of the shifted pulses both lose a little top
    db + 1.5 * (hz / 4500.0).log2().clamp(0.0, 1.0)
}

/// What a soprano's top notes need over the table, dB. It ends at E5; from F#5 up the second partial
/// would fall into the valley above the first resonance and leave nearly a pure tone, hollow. Singers
/// open the mouth there instead: the second stays some 9 dB under the first on "a", 11 on "u" and 19
/// on "i" (medians of eight women of VocalSet at F#5 and G5).
fn top(s: usize, step: usize, place: usize) -> impl Fn(f32) -> f32 {
    let (reg, layer) = (place % REGS, place / REGS);
    let kind = layer.saturating_sub(1) * REGS + reg;
    let at = |f: f32| blended(s, step, kind, f);
    let open = (step / FRONT) as f32 / (OPEN - 1) as f32;
    let front = (step % FRONT) as f32 / (FRONT - 1) as f32;
    let want = at(840.0) - 9.0 - (1.0 - open) * (2.0 + 8.0 * front);
    let lack =
        if s >= 4 || step >= HUM || reg != REGS - 1 { 0.0 } else { (want - (at(1580.0) + at(1680.0) + at(1780.0)) / 3.0).clamp(0.0, 12.0) };
    move |hz| lack * (-((hz / 1720.0).log2() / 0.24).powi(2)).exp()
}

/// Every mouth of the choir as a response in time, for one sample rate.
pub struct Shapes {
    pub sr: u32,
    /// Samples of one response, with three zeros in front for the shift by a fraction.
    pub len: usize,
    ir: Vec<f32>,
    pub noise_len: usize,
    noise: Vec<f32>,
    rush: Vec<f32>,
}

/// Air forced through a narrow place of the mouth, or let out when a shut one opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rush {
    S,
    Sh,
    F,
    /// Bursts, by where the mouth was shut.
    Lips,
    Teeth,
    Palate,
}

impl Rush {
    const ALL: [Self; 6] = [Self::S, Self::Sh, Self::F, Self::Lips, Self::Teeth, Self::Palate];

    /// Level at `hz`, dB; `up`: how much higher it lies (women's mouths are smaller).
    fn level(self, hz: f32, up: f32) -> f32 {
        let hill = |mid: f32, oct: f32, db: f32| db - 6.0 * ((hz / (mid * up)).log2() / oct).powi(2);
        let of = match self {
            Self::S => hill(6000.0, 0.42, 0.0).max(hill(9000.0, 0.5, -5.0)),
            Self::Sh => hill(3300.0, 0.40, 0.0).max(hill(5600.0, 0.55, -7.0)),
            Self::F => hill(3500.0, 1.8, 0.0),
            Self::Lips => hill(900.0, 1.3, 0.0),
            Self::Teeth => hill(4000.0, 0.9, 0.0).max(hill(1800.0, 0.6, -8.0)),
            Self::Palate => hill(1900.0, 0.45, 0.0).max(hill(4200.0, 0.7, -10.0)),
        };
        of.max(-45.0)
    }
}

static CACHE: Mutex<Vec<Arc<Shapes>>> = Mutex::new(Vec::new());

/// The shapes for `sr`, computed on first use (some 0.1 s; off the audio thread).
pub fn shapes(sr: f32) -> Arc<Shapes> {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = c.iter().find(|x| x.sr == sr as u32) {
        return x.clone();
    }
    let made = Arc::new(Shapes::new(sr));
    if c.len() >= 3 {
        c.remove(0);
    }
    c.push(made.clone());
    made
}

/// The same without waiting: `None` while a thread computes them (ask again later).
pub fn ready(sr: f32) -> Option<Arc<Shapes>> {
    static WORKING: AtomicBool = AtomicBool::new(false);
    // the lock is held for as long as the shapes take
    if let Some(x) = CACHE.try_lock().ok().and_then(|c| c.iter().find(|x| x.sr == sr as u32).cloned()) {
        return Some(x);
    }
    if !WORKING.swap(true, Ordering::AcqRel) {
        let work = move || {
            shapes(sr);
            WORKING.store(false, Ordering::Release);
        };
        if std::thread::Builder::new().name("choir-shapes".into()).spawn(work).is_err() {
            WORKING.store(false, Ordering::Release);
        }
    }
    None
}

/// Loudness weight of a frequency, amplitude (close to the K weighting).
fn weight(hz: f32) -> f32 {
    let hp = hz * hz / (hz * hz + 60.0 * 60.0);
    hp * 10f32.powf(0.2 * (1.0 - 1.0 / (1.0 + (hz / 1600.0).powi(2))))
}

// Keep the usual FFT sizes, but always fit the full 32 ms response, including
// when a host oversamples a 192 kHz session to 768 kHz.
fn response_sizes(sr: f32) -> (usize, usize) {
    let len = ((sr * 0.032) as usize).next_multiple_of(8);
    let n: usize = if sr > 100_000.0 {
        16_384
    } else if sr > 50_000.0 {
        8192
    } else {
        4096
    };
    (len, n.max(len.next_power_of_two()))
}

#[test]
fn response_fits_the_transform_at_high_rates() {
    assert_eq!(response_sizes(48_000.0), (1536, 4096));
    assert_eq!(response_sizes(96_000.0), (3072, 8192));
    assert_eq!(response_sizes(192_000.0), (6144, 16_384));
    assert_eq!(response_sizes(768_000.0), (24_576, 32_768));
}

impl Shapes {
    fn new(sr: f32) -> Self {
        let (len, n) = response_sizes(sr);
        let mut plan = RealFftPlanner::<f32>::new();
        let (fwd, inv) = (plan.plan_fft_forward(n), plan.plan_fft_inverse(n));
        let hz = |i: usize| i as f32 * sr / n as f32;
        // the whole band fades out before the converter's edge
        let edge = |f: f32| {
            let top = (sr * 0.46).min(17_000.0);
            (-60.0 * ((f - 0.82 * top) / (0.18 * top)).clamp(0.0, 1.4)) - 24.0 * ((70.0 - f) / 70.0).max(0.0)
        };
        // what the walls right around a singer do to the sound: a thin spray of echoes, each singer's
        // own. Partials sweep through its ripples with the vibrato, which is half of its beauty.
        let near: Vec<Vec<Complex32>> = (0..SINGERS * REGS * DYNS)
            .map(|s| {
                let mut r = super::singer::Rng((s as u32 + 1).wrapping_mul(0x9E37_79B9) | 1);
                let mut t = fwd.make_input_vec();
                let from = (0.0012 * sr) as usize;
                for (i, x) in t.iter_mut().enumerate().take(len).skip(from) {
                    *x = r.normal() * (-(i as f32) / (0.0045 * sr)).exp();
                }
                let e: f32 = t.iter().map(|x| x * x).sum();
                t.iter_mut().for_each(|x| *x /= e.sqrt());
                let mut z = fwd.make_output_vec();
                let _ = fwd.process(&mut t, &mut z);
                for (i, z) in z.iter_mut().enumerate() {
                    *z = Complex32::new(1.0, 0.0) + *z * (0.8 * (hz(i) / (hz(i) + 800.0)));
                }
                z
            })
            .collect();
        let mut ir = Vec::with_capacity(SINGERS * STEPS * REGS * LAYERS * (len + 3));
        for s in 0..SINGERS {
            for step in 0..STEPS {
                for place in 0..REGS * LAYERS {
                    let (reg, layer) = (place % REGS, place / REGS);
                    let kind = layer.saturating_sub(1) * REGS + reg;
                    // the upper partials join a new note late and leave it early
                    let dark = |f: f32| if layer == 0 { -5.0 * (f / 600.0).max(1.0).log2().min(3.2) } else { 0.0 };
                    let rise = top(s, step, place);
                    let shape = |f: f32| blended(s, step, kind, f) + rise(f) + edge(f) + dark(f);
                    let db: Vec<f32> = (0..=n / 2).map(|i| shape(hz(i))).collect();
                    // the same loudness for every mouth, at the middle of its register
                    let f0 = 440.0 * 2f32.powf((REG_KEYS[low_voice(s) as usize][reg] - 69.0) / 12.0);
                    let e: f32 = (1..=(12_000.0 / f0) as usize)
                        .map(|k| {
                            let f = k as f32 * f0;
                            (10f32.powf((blended(s, step, kind, f) + rise(f) + edge(f)) / 20.0) * weight(f)).powi(2)
                        })
                        .sum();
                    let open = if step >= HUM { -7.0 } else { share(step).iter().zip(CARRY).map(|(w, c)| w * c).sum() };
                    let g = 10f32.powf(open / 20.0) / e.sqrt().max(1e-9);
                    // minimum phase: the folded cepstrum of the log level
                    let mut spec = inv.make_input_vec();
                    for (z, d) in spec.iter_mut().zip(&db) {
                        *z = Complex32::new(d * std::f32::consts::LN_10 / 20.0 / n as f32, 0.0);
                    }
                    let mut t = inv.make_output_vec();
                    let _ = inv.process(&mut spec, &mut t);
                    for x in &mut t[1..n / 2] {
                        *x *= 2.0;
                    }
                    t[n / 2 + 1..].fill(0.0);
                    let mut z = fwd.make_output_vec();
                    let _ = fwd.process(&mut t, &mut z);
                    for (x, w) in z.iter_mut().zip(&near[s * REGS * DYNS + kind]) {
                        *x = Complex32::from_polar(x.re.exp() * g / n as f32, x.im) * w;
                    }
                    z[0].im = 0.0;
                    z[n / 2].im = 0.0;
                    let _ = inv.process(&mut z, &mut t);
                    ir.extend([0.0; 3]);
                    let fade = len / 4;
                    ir.extend(t[..len].iter().enumerate().map(|(i, x)| x * ((len - i) as f32 / fade as f32).min(1.0)));
                }
            }
        }
        // the air: noise with the colour the mouth gives it, a loop per vowel for women and men
        let nn = 16_384usize;
        let ninv = plan.plan_fft_inverse(nn);
        let mut noise = Vec::with_capacity(2 * STEPS * (nn + 8));
        let mut seed = 0x1234_5677u32;
        for sex in 0..2 {
            for step in 0..STEPS {
                let mut spec = ninv.make_input_vec();
                let last = spec.len() - 1;
                for (i, z) in spec.iter_mut().enumerate().take(last).skip(1) {
                    let f = i as f32 * sr / nn as f32;
                    let first = sex * SINGERS / 2;
                    let db = (first..first + SINGERS / 2).map(|s| blended(s, step, REGS * DYNS, f)).sum::<f32>() / (SINGERS / 2) as f32;
                    let a = 10f32.powf((db + edge(f)) / 20.0);
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    *z = Complex32::from_polar(a, seed as f32 / u32::MAX as f32 * std::f32::consts::TAU);
                }
                let mut t = ninv.make_output_vec();
                let _ = ninv.process(&mut spec, &mut t);
                // `a` is the level in a band one harmonic of 200 Hz wide
                let g = (sr / nn as f32 / 200.0).sqrt();
                noise.extend(t.iter().chain(&t[..8]).map(|x| x * g));
            }
        }
        // consonants: as loud as a sung "a" at the same strength
        let mut rush = Vec::with_capacity(2 * Rush::ALL.len() * nn);
        for up in [1.12, 1.0] {
            for kind in Rush::ALL {
                let mut spec = ninv.make_input_vec();
                let last = spec.len() - 1;
                let mut loud = 0f32;
                for (i, z) in spec.iter_mut().enumerate().take(last).skip(1) {
                    let f = i as f32 * sr / nn as f32;
                    let a = 10f32.powf((kind.level(f, up) + edge(f)) / 20.0);
                    loud += 2.0 * (a * weight(f)).powi(2);
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    *z = Complex32::from_polar(a, seed as f32 / u32::MAX as f32 * std::f32::consts::TAU);
                }
                let mut t = ninv.make_output_vec();
                let _ = ninv.process(&mut spec, &mut t);
                let g = std::f32::consts::FRAC_1_SQRT_2 / loud.sqrt().max(1e-9);
                rush.extend(t.iter().map(|x| x * g));
            }
        }
        Self { sr: sr as u32, len, ir, noise_len: nn, noise, rush }
    }

    pub fn ir(&self, singer: usize, step: usize, reg: usize, layer: usize) -> &[f32] {
        let w = self.len + 3;
        let i = ((singer * STEPS + step) * LAYERS + layer) * REGS + reg;
        &self.ir[i * w..(i + 1) * w]
    }

    /// A loop of [`Self::noise_len`] samples.
    pub fn rush(&self, low: bool, kind: Rush) -> &[f32] {
        let i = low as usize * Rush::ALL.len() + kind as usize;
        &self.rush[i * self.noise_len..(i + 1) * self.noise_len]
    }

    pub fn noise(&self, low: bool, step: usize) -> &[f32] {
        let w = self.noise_len + 8;
        let i = low as usize * STEPS + step;
        &self.noise[i * w..(i + 1) * w]
    }
}
