//! Single source, five coupled resonances. No doubled oscillator, recorded
//! waveform or pitch-shifted sample. The input is the time derivative of flow
//! at the glottis, so it already includes first-order radiation at the lips.
use super::{ix, random, vowel, Col, Patch};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Default)]
struct Cavity {
    band: f32,
    low: f32,
}

struct Pole {
    g: f32,
    a: f32,
}

impl Pole {
    fn new(hz: f32, width: f32, sr: f32) -> Self {
        let f = hz.min(sr * 0.39);
        let g = (PI * f / sr).tan();
        let k = width / f;
        Self { g, a: 1. / (1. + g * (g + k)) }
    }

    #[inline(always)]
    fn tick(&self, state: &mut Cavity, input: f32) -> f32 {
        let band = (state.band + self.g * (input - state.low)) * self.a;
        let low = state.low + self.g * band;
        state.band = 2. * band - state.band;
        state.low = 2. * low - state.low;
        low
    }
}

// Smooth drift at different time scales. Pick targets at audio-time intervals,
// never once per host buffer.
#[derive(Clone, Default)]
struct Motion {
    phase: f32,
    start: f32,
    end: f32,
}

impl Motion {
    fn next(&mut self, step: f32, seed: &mut u32) -> f32 {
        self.phase += step;
        if self.phase >= 1. {
            self.phase -= 1.;
            self.start = self.end;
            self.end = random(seed);
        }
        let t = self.phase;
        self.start + (self.end - self.start) * t * t * (3. - 2. * t)
    }
}

#[derive(Clone, Default)]
pub(super) struct Solo {
    seed: u32,
    elapsed: u64,
    release: f32,
    phase: f32,
    vibrato: f32,
    scoop: f32,
    jitter: f32,
    shimmer: f32,
    open: f32,
    pressure: Motion,
    drift: Motion,
    jaw: Motion,
    shape: [f32; 5],
    tract: [Cavity; 5],
    flow: f32,
    tilt: f32,
    dark: f32,
    bright: f32,
    ring: Cavity,
    hiss: Cavity,
    air: f32,
    gain: f32,
}

impl Solo {
    pub fn new(seed: u32) -> Self {
        let mut seed = seed | 1;
        Self { vibrato: random(&mut seed) * PI, scoop: 74. + 44. * random(&mut seed), seed, ..Default::default() }
    }

    pub fn render(&mut self, p: &Patch, sr: f32, dt: &[f32], velocity: f32, released: bool, out: &mut [Col; 2]) {
        let t = self.elapsed as f32 / sr;
        let seconds = dt.len() as f32 / sr;
        self.elapsed += dt.len() as u64;
        if released {
            self.release = (self.release + seconds * 7.).min(1.);
        }
        let pressure = self.pressure.next(seconds * 3.2, &mut self.seed);
        let drift = self.drift.next(seconds * 8.6, &mut self.seed);
        let jaw = self.jaw.next(seconds * 4.7, &mut self.seed);
        let onset = (-t * 15.).exp();
        let vitality = ((t - 0.12) * 2.4).clamp(0., 1.);
        let vibr = self.vibrato.sin();
        self.vibrato = (self.vibrato + TAU * seconds * (5.38 + 0.68 * pressure + 0.28 * drift)) % TAU;
        let cents = vibr * p[ix::CH_VIB] * 0.74 * (0.13 + 0.87 * vitality) * (1. + 0.38 * jaw) + 16. * drift + 8. * pressure
            - self.scoop * onset
            + 15. * (-((t - 0.16) * 15.).powi(2)).exp()
            - 89. * self.release.powi(2);
        let tuning = (cents / 1200.).exp2();
        let f0 = (dt[0] * sr * tuning).clamp(30., 1350.);
        let register = ((f0 - 140.) / 220.).clamp(0., 1.);
        let high = ((f0 - 325.) / 190.).clamp(0., 1.);
        let colour = p[ix::CH_TONE] * 0.01;
        let breath = p[ix::CH_BREATH] * 0.01;
        let ease = if self.shape[0] == 0. { 1. } else { 1. - (-seconds * 30.).exp() };
        for (f, target) in self.shape.iter_mut().zip(vowel(p[ix::VOWEL_X], p[ix::VOWEL_Y])) {
            *f += ease * (target - *f);
        }
        let [f1, f2, f3, _, ring] = self.shape;
        // The jaw opens on attack and for the upper register. Tuning the
        // lowest resonance up to the note prevents the high voice thinning out.
        let opening = 1. - 0.20 * onset - self.release * 0.13;
        let size = (1. + 0.16 * high + 0.12 * colour) * (1. + 0.009 * pressure + 0.006 * drift);
        let first = ((f1 * 0.82 + 65. * register + 28. * jaw) * opening * size).max(f0 * 1.04);
        let second = (f2 * 0.9 + (1100. - f2 * 0.9) * (1. - opening) + 32. * jaw) * size;
        let freq = [first, second.max(first + 130.), (f3 + 60.) * size, 2950. * size, 3500. * size];
        let width = [87. + 25. * register, 115., 162., 205., 280.];
        let poles: [Pole; 5] = std::array::from_fn(|i| Pole::new(freq[i], width[i], sr));

        // Estimate the cascade gain at the lower harmonics. Partial correction
        // leaves the natural changes in intensity as a harmonic crosses a peak.
        let mut power = 0.;
        for n in 1..=16 {
            let hz = f0 * n as f32;
            if hz > 4200. {
                break;
            }
            let mut mag = 1. / (n * n) as f32;
            for (&f, bw) in freq.iter().zip(width) {
                let r = hz / f;
                mag /= (1. - r * r).powi(2) + (bw * r / f).powi(2);
            }
            power += mag;
        }
        // Grow through the first breath, independently of the amplitude envelope.
        let support = 1.10 - 0.53 * (-t * 2.7).exp() - 0.08 * (t * 2.1 + pressure).cos();
        let strength = 0.97 + 0.13 * pressure + 0.068 * vibr * vitality + 0.043 * drift;
        let target = 0.428 * support * strength / (power + 0.5).powf(0.43);
        if self.gain == 0. {
            self.gain = target;
        }
        let smooth = 1. - (-85. / sr).exp();
        let tension =
            (velocity + colour * 0.26 + pressure * 0.16 + 0.35 * (support - 1.) - onset * 0.45 - self.release * 0.6).clamp(0., 1.3);
        let cutoff = 1100. + tension * 3200.;
        let tilt = 1. - (-TAU * cutoff / sr).exp();
        let shelf = 1. - (-TAU * 1800. / sr).exp();
        let presence = (0.6 + 1.9 * ring) * tension * (1. - 0.65 * high);
        let open = 0.76 - 0.19 * tension + 0.06 * breath;
        if self.open == 0. {
            self.open = open;
        }
        let ring_pole = Pole::new(3050. * size, 630., sr);
        let edge = Pole::new(4390. * size, 1050., sr);
        let edge_gain = presence * (0.52 + ring * 1.6) * (220. / f0.max(110.)).powf(0.65);
        let air = breath * (0.14 + 2.6 * onset + 0.79 * self.release) * (sr / 48000.).sqrt();
        let voicing = (1. - (-t * 14.).exp()) * (1. - self.release * 0.35);
        out.fill([0.; crate::poly::CHUNK]);
        for (i, &step) in dt.iter().enumerate() {
            let inc = (step * tuning * (1. + self.jitter)).clamp(0.00001, 0.42);
            self.phase += inc;
            if self.phase >= 1. {
                self.phase -= 1.;
                self.open = open;
                self.jitter = random(&mut self.seed) * (0.0026 + 0.012 * onset);
                self.shimmer = random(&mut self.seed) * 0.043;
            }
            // Smooth opening and rapid closure. Difference the continuous
            // volume pulse over one sample to integrate the closure edge.
            let x = (self.phase / self.open).min(1.);
            let flow = x * x * (1. - x) * (1. + self.shimmer);
            let pulse = (flow - self.flow) * self.open / inc * voicing;
            self.flow = flow;
            let noise = random(&mut self.seed);
            let aspiration = noise * air * (0.24 + flow * 5.);
            self.tilt += tilt * (pulse + aspiration - self.tilt);
            let mut y = self.tilt;
            self.bright += shelf * (y - self.bright);
            let edge_signal = y - self.bright;
            ring_pole.tick(&mut self.ring, edge_signal);
            edge.tick(&mut self.hiss, edge_signal);
            for (pole, state) in poles.iter().zip(&mut self.tract) {
                y = pole.tick(state, y);
            }
            self.dark += shelf * (y - self.dark);
            self.air += shelf * (aspiration - self.air);
            self.gain += smooth * (target - self.gain);

            let sample = (y + presence * (y - self.dark)) * self.gain
                + edge_gain * (self.ring.band * 0.078 + self.hiss.band * 0.009)
                + self.air * 0.082;
            // A harmonic can briefly align with two moving poles during a
            // large vowel jump. Leave ordinary phonation entirely linear.
            let excess = (sample.abs() - 0.51).max(0.);
            let sample = sample - (excess * excess / (0.16 + excess)).copysign(sample);
            out[0][i] = sample;
            out[1][i] = sample;
        }
    }
}
