//! Source/filter choir. Each lane is a singer with an independent glottal pulse,
//! aspiration, tuning, vibrato and vocal tract. Parameters come from the synth's
//! smoothed patch. The source is latched at note-on like the oscillator waves.
use super::{ix, simd::Col, Patch};
use std::f32::consts::{PI, TAU};
use wide::f32x4 as V;

// Vowel space, front → back, closed → open. Coordinates match the panel.
// F1..F3 in Hz, relative F2 and upper formant strength. Interpolate the tract,
// not the filtered outputs (a sweep should move a resonance, not double it).
const VOWELS: [[f32; 7]; 11] = [
    [0., 0., 285., 2280., 2990., 0.32, 0.32],    // ee
    [36., 0., 320., 1720., 2350., 0.25, 0.20],   // ü
    [100., 0., 320., 805., 2240., 0.18, 0.09],   // oo
    [16., 28., 410., 2010., 2630., 0.34, 0.30],  // ih
    [76., 24., 420., 1040., 2240., 0.27, 0.16],  // ʊ
    [0., 55., 510., 1910., 2510., 0.48, 0.33],   // eh
    [49., 49., 515., 1440., 2450., 0.36, 0.26],  // ə
    [100., 52., 490., 865., 2410., 0.39, 0.14],  // oh
    [10., 91., 710., 1680., 2510., 0.54, 0.37],  // æ
    [50., 100., 760., 1170., 2500., 0.59, 0.32], // ah
    [91., 91., 625., 950., 2410., 0.49, 0.21],   // aw
];

fn vowel(x: f32, y: f32) -> [f32; 5] {
    interpolate(x, y, |_, [_, _, f1, f2, f3, g2, g3]| [f1, f2, f3, g2, g3])
}

fn interpolate<const N: usize>(x: f32, y: f32, row: impl Fn(usize, [f32; 7]) -> [f32; N]) -> [f32; N] {
    let mut out = [0.; N];
    let mut sum = 0.;
    for (i, anchor) in VOWELS.into_iter().enumerate() {
        let [a, b, ..] = anchor;
        let d = (x - a).powi(2) + (y - b).powi(2) + 1.;
        let weight = 1. / (d * d);
        sum += weight;
        for (v, f) in out.iter_mut().zip(row(i, anchor)) {
            *v += weight * f;
        }
    }
    out.map(|v| v / sum)
}

#[derive(Clone, Copy, Default)]
struct Resonance {
    band: V,
    low: V,
}

struct Coef {
    a: V,
    b: V,
    c: V,
    gain: V,
}

impl Coef {
    fn new(hz: V, bw: f32, gain: f32, sr: f32) -> Self {
        let f = hz.min(V::splat(0.42 * sr));
        let g = (f * (PI / sr)).tan();
        let k = V::splat(bw) / f;
        let a = V::ONE / (V::ONE + g * (g + k));
        Self { a, b: g * a, c: g * g * a, gain: k * gain }
    }
}

impl Resonance {
    #[inline(always)]
    fn tick(&mut self, x: V, coef: &Coef) -> V {
        let v = x - self.low;
        let bp = coef.a * self.band + coef.b * v;
        let lp = self.low + coef.b * self.band + coef.c * v;
        self.band = bp * 2. - self.band;
        self.low = lp * 2. - self.low;
        bp * coef.gain
    }
}

#[derive(Clone)]
struct Section {
    phase: V,
    tract: V,
    offset: V,
    vibrato: V,
    rate: V,
    drift: V,
    speed: V,
    delay: V,
    pan: V,
    formants: [Resonance; 5],
    noise: u32,
    air: V,
    shimmer: V,
}

fn random(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as i32 as f32 * (1. / 2147483648.)
}

impl Section {
    fn new(seed: &mut u32, side: f32) -> Self {
        let mut rand = || V::from_array(std::array::from_fn(|_| random(seed)));
        Self {
            phase: rand() * 0.5 + 0.5,
            tract: rand() * 0.063 + 1.,
            offset: V::from_array([-7., 3., -2., 8.]) * side + rand() * 2.,
            vibrato: rand() * PI,
            rate: (rand() * 0.78 + 5.25) * TAU,
            drift: rand() * PI,
            speed: (rand() * 0.25 + 0.48) * TAU,
            delay: (rand() + 1.) * 0.022,
            pan: V::from_array([-0.95, -0.29, 0.12, 0.71]) * side,
            formants: Default::default(),
            noise: *seed,
            air: V::ZERO,
            shimmer: V::ZERO,
        }
    }
}

#[derive(Clone)]
pub(super) struct Choir {
    sound: Sound,
}

// Bounded, inline state. The audio thread creates a voice on every note-on.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
enum Sound {
    Ensemble(Ensemble),
    Solo(solo::Solo),
}

mod solo;

impl Choir {
    pub fn new(seed: u32, source: f32, previous: Option<&Self>) -> Self {
        let sound = if source > 1.5 {
            let mut voice = solo::Solo::new(seed, source > 2.5);
            if let Some(Sound::Solo(prev)) = previous.map(|c| &c.sound) {
                voice.continue_phrase(prev);
            }
            Sound::Solo(voice)
        } else {
            Sound::Ensemble(Ensemble::new(seed))
        };
        Self { sound }
    }

    pub fn velocity_gain(&self) -> Option<&Col> {
        match &self.sound {
            Sound::Solo(s) => Some(&s.velocity_gain),
            Sound::Ensemble(_) => None,
        }
    }

    pub fn legato(&mut self, velocity: f32) {
        if let Sound::Solo(s) = &mut self.sound {
            s.target_velocity = Some(velocity);
        }
    }

    pub fn render(&mut self, p: &Patch, sr: f32, dt: &[f32], velocity: f32, released: bool, out: &mut [Col; 2]) {
        match &mut self.sound {
            Sound::Solo(s) => s.render(p, sr, dt, velocity, released, out),
            Sound::Ensemble(e) => e.render(p, sr, dt, velocity, out),
        }
    }
}

#[derive(Clone)]
struct Ensemble {
    groups: [Section; 2],
    age: u64,
    vowel: [f32; 5],
}

impl Ensemble {
    pub fn new(seed: u32) -> Self {
        let mut s = seed | 1;
        Self { groups: [Section::new(&mut s, 1.), Section::new(&mut s, -1.)], age: 0, vowel: [0.; 5] }
    }

    pub fn render(&mut self, p: &Patch, sr: f32, dt: &[f32], velocity: f32, out: &mut [Col; 2]) {
        let time = self.age as f32 / sr;
        self.age += dt.len() as u64;
        let seconds = dt.len() as f32 / sr;
        let f0 = dt[0] * sr;
        let register = ((f0 - 145.) / 300.).clamp(0., 1.);
        let colour = p[ix::CH_TONE] * 0.01;
        let scatter = p[ix::CH_SPREAD] * 0.01;
        // Mouth motion is slower than the synth's general smoothing.
        let ease = if self.vowel[0] == 0. { 1. } else { 1. - (-seconds * 21.).exp() };
        for (f, target) in self.vowel.iter_mut().zip(vowel(p[ix::VOWEL_X], p[ix::VOWEL_Y])) {
            *f += ease * (target - *f);
        }
        let [f1, f2, f3, g2, g3] = self.vowel;
        let brightness = (0.62 + 0.48 * velocity + 0.26 * colour) * (0.78 + 0.22 * (time * 5.).min(1.));
        let breath = p[ix::CH_BREATH] * 0.01 * (1.35 + 5.2 * (-time * 10.).exp());
        let vibrato = p[ix::CH_VIB] * 0.52 * (time * 2.5).min(1.);
        let scoop = (-time * 17.).exp();
        let opening = (-time * 9.).exp();
        let air_rate = 1. - (-TAU * 4100. / sr).exp();
        let shimmer_rate = 1. - (-TAU * 23. / sr).exp();
        let loudness = 0.091 * (f0 / 220.).clamp(0.35, 1.4).powf(0.24);
        let width = p[ix::UNI_WIDTH] * 0.01;
        let bw = f0.min(700.) * 0.31;
        out.fill([0.; super::CHUNK]);

        for group in &mut self.groups {
            let drift = group.drift.sin();
            let vibr = group.vibrato.sin();
            group.drift += group.speed * seconds;
            group.drift -= (group.drift * (1. / TAU)).floor() * TAU;
            group.vibrato += group.rate * seconds * (drift * 0.055 + 1.);
            group.vibrato -= (group.vibrato * (1. / TAU)).floor() * TAU;
            let cents = (group.offset + drift * 5.) * (scatter * 1.65) + vibr * (drift * 0.18 + 1.) * vibrato - (drift * 12. + 22.) * scoop;
            let tuning = V::ONE + cents * (std::f32::consts::LN_2 / 1200.);
            let tract = group.tract * (0.98 + 0.21 * register + 0.105 * colour) * (drift * 0.016 + 1.);
            let first = (tract * (f1 + (355. - f1) * opening * 0.72)).max(V::splat(f0.min(1050.) * 1.025));
            let coefs = [
                Coef::new(first, 78. + bw, 1., sr),
                Coef::new(tract * (f2 + (1000. - f2) * opening * 0.5), 99. + bw, g2 * brightness, sr),
                Coef::new(tract * f3, 145. + bw, g3 * 1.35 * brightness, sr),
                Coef::new(tract * 3230., 205. + bw, g3 * 1.06 * brightness, sr),
                Coef::new(tract * 3820., 265. + bw, g3 * 0.52 * brightness, sr),
            ];
            // Let each singer swell from their own entrance, then follow
            // their independent breath drift instead of a shared tremolo.
            let age = (V::splat(time) - group.delay * scatter * 1.6).max(V::ZERO);
            let entrance = (age * 35.).min(V::ONE);
            let shade = (age * 2.).min(V::ONE) * 0.15 + 0.85;
            let gain = entrance * (drift * 0.12 + vibr * 0.04 + 1.) * (shade * loudness);
            let left = gain * (V::ONE - group.pan * width).sqrt();
            let right = gain * (V::ONE + group.pan * width).sqrt();
            // Periodic, smooth glottal-flow derivative. Pulse width in seconds
            // sets the spectral tilt independently from the sung fundamental.
            let a = (f0 / (PI * (650. + brightness * 640.))).clamp(0.006, 0.5);
            for (i, &step) in dt.iter().enumerate() {
                let x = group.phase * 2. - 1.;
                group.phase += (tuning + group.shimmer * (0.08 * scatter)) * step.min(0.45);
                group.phase -= group.phase.floor();
                let x2 = x * x;
                let noise = V::from_array(std::array::from_fn(|_| random(&mut group.noise)));
                group.shimmer += (noise - group.shimmer) * shimmer_rate;
                group.air += (noise - group.air) * air_rate;
                let source = (V::ONE - x2) * (x / (x2 + a * a) * 0.29 + noise * breath);
                let mut y = V::ZERO;
                for (band, c) in group.formants.iter_mut().zip(&coefs) {
                    y += band.tick(source, c);
                }
                // A separate soft fundamental keeps the vowel voiced when F1 falls between harmonics.
                y += x * (V::ONE - x2) * 0.98;
                y = y * (group.shimmer * 2.1 + 1.) + group.air * (breath * 0.12);
                out[0][i] += (left * y).reduce_add();
                out[1][i] += (right * y).reduce_add();
            }
        }
    }
}
