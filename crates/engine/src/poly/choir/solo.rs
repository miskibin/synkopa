//! One glottal source. Sample the tract's complex response only at voiced
//! harmonics. Interpolating both quadratures keeps phase continuous through
//! vowel and register changes. Aspiration has a separate, unpitched path.
use super::{ix, random, vowel, Col, Patch};
use std::f32::consts::{PI, TAU};

const PARTIALS: usize = 32;
const INTERVAL: usize = 32;

#[derive(Clone, Copy, Default)]
struct Cavity {
    band: f32,
    low: f32,
}

#[derive(Clone, Copy, Default)]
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
    fn tick(&self, state: &mut Cavity, input: f32) {
        let band = (state.band + self.g * (input - state.low)) * self.a;
        let low = state.low + self.g * band;
        state.band = 2. * band - state.band;
        state.low = 2. * low - state.low;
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

#[derive(Clone, Copy, Default)]
struct Partial {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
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
    instability: f32,
    shimmer: f32,
    pressure: Motion,
    drift: Motion,
    jaw: Motion,
    lips: Motion,
    focus: Motion,
    shape: [f32; 5],
    harmonics: [Partial; PARTIALS],
    pitch_memory: f32,
    tuning: f32,
    slope: f32,
    noise: [Cavity; 3],
    air: f32,
    air_poles: [Pole; 3],
}

impl Solo {
    pub fn new(seed: u32) -> Self {
        let mut seed = seed | 1;
        Self { vibrato: random(&mut seed) * PI, scoop: 112. + 55. * random(&mut seed), seed, ..Default::default() }
    }

    fn update(&mut self, p: &Patch, sr: f32, pitch: f32, velocity: f32, released: bool) {
        let t = self.elapsed as f32 / sr;
        let seconds = INTERVAL as f32 / sr;
        if released {
            self.release = (self.release + seconds * 14.).min(1.);
        }
        // A pitch change briefly interrupts support. Compare against a
        // short pitch history so that a slur doesn't retrigger the attack.
        if self.elapsed == 0 {
            self.pitch_memory = pitch;
        }
        let movement = (12. * (pitch / self.pitch_memory.max(1.) - 1.)).abs().min(1.);
        self.pitch_memory += (pitch - self.pitch_memory) * (1. - (-seconds * 30.).exp());
        let pressure = self.pressure.next(seconds * 3.1, &mut self.seed);
        let jaw = self.jaw.next(seconds * 4.3, &mut self.seed);
        let drift = self.drift.next(seconds * 11.6, &mut self.seed);
        let lips = self.lips.next(seconds * 5.1, &mut self.seed);
        let focus = self.focus.next(seconds * 13., &mut self.seed);
        let colour = p[ix::CH_TONE] * 0.01;
        let ease = if self.elapsed == 0 { 1. } else { 1. - (-seconds * 27.).exp() };
        for (f, target) in self.shape.iter_mut().zip(vowel(p[ix::VOWEL_X], p[ix::VOWEL_Y])) {
            *f += ease * (target - *f);
        }
        // Infer opening and rounding from the same interpolated vowel used
        // by the ensemble. Closed front vowels settle from above the note.
        let [f1, f2, f3, _, ring] = self.shape;
        let back = ((1250. - f2) / 440.).clamp(0., 1.);
        let front = ((f2 - 1400.) / 740.).clamp(0., 1.);
        let mouth = ((f1 - 280.) / 480.).clamp(0., 1.);
        let onset = (-t * (18. - 9. * mouth)).exp();
        let entering = (-((t - 0.14) * 12.).powi(2)).exp() * mouth.powi(2);
        let covered = back * (1. - mouth * 1.6).max(0.);
        let settle = (-((t - 0.17) * 14.).powi(2)).exp() * (1. - mouth);
        let vibr = self.vibrato.sin();
        self.vibrato = (self.vibrato + TAU * seconds * (5.1 + 0.9 * pressure + 0.35 * drift)) % TAU;
        let depth = (0.18 + 0.82 * ((t - 0.18) * 2.).clamp(0., 1.)) * (1. + 0.46 * pressure + 0.23 * lips);
        let cents = vibr * p[ix::CH_VIB] * 0.245 * depth + 14. * drift + 8. * pressure + 5. * jaw + 4. * focus
            - (105. + 70. * front) * entering
            - self.scoop * onset * (1. - 2.1 * front * (1. - mouth).powi(2) - 1.60 * mouth.powi(3))
            + (34. + 23. * back) * settle
            - 34. * back * (-((t - 0.31) * 12.).powi(2)).exp()
            - (122. - 154. * front - 103. * mouth.powi(2)) * self.release;
        let tune = (cents / 1200.).exp2();
        if self.elapsed == 0 {
            self.tuning = tune;
        }
        self.slope = (tune - self.tuning) / INTERVAL as f32;
        let f0 = (pitch * tune).clamp(15., sr * 0.49);
        let reg = ((f0 - 145.) / 225.).clamp(0., 1.);
        let high = ((f0 - 330.) / 186.).clamp(0., 1.);
        let support = (1.
            - 0.80 * (-(t * 4.25).powi(3)).exp() * mouth.powi(2)
            - 0.24 * (-t * 2.7).exp() * mouth * (1. - mouth)
            - 0.22 * (-t * 11.).exp() * (1. - mouth))
            * (1. + 0.139 * pressure + 0.064 * drift + 0.034 * focus - 0.22 * movement + 0.025 * vibr * depth);
        let effort = (velocity - 0.82) * 0.63 + 0.26 * colour + 0.14 * pressure + 0.080 * focus
            - 0.15 * movement
            - 0.09 * high
            - 0.27 * onset
            - 0.14 * entering
            - 0.52 * self.release;
        // Open the tract as the pitch rises. F1 follows the fundamental
        // when a closed vowel would otherwise put the note above it.
        let length = (1. + 0.12 * colour + 0.205 * high) * (1. + 0.008 * pressure + 0.006 * focus);
        let first = ((f1 * (0.955 - 0.237 * mouth)
            + front * mouth * 303.
            + reg * 24.
            + high * mouth * 106.
            + jaw * 16.
            + 33. * covered
            + back * (43. * settle + 85. * onset))
            * length
            * (1. - onset * 0.16 * mouth - 0.12 * entering - 0.12 * self.release))
            .max(f0 * 1.04);
        let second =
            ((f2 * 0.897 + back * 36. - front * (187. + 618. * mouth) + lips * 23. - back * 38. * onset) * length).max(first + 155.);
        let third = (f3 * 0.96 + back * (194. - 108. * mouth) - front * (386. - mouth * 110.) + focus * 19. + pressure * 23.) * length;
        let freq = [first, second, third, (2880. + (110. - mouth * 540.) * front) * length, (3580. + 65. * back) * length];
        let width = [78. + reg * 10., 56. + reg * 10., 190. + 105. * back, 247., 297.];
        let mut power = 0.;
        let limit = (sr * 0.46).min(8400.);
        let mut target = [(0., 0.); PARTIALS];
        for (i, pair) in target.iter_mut().enumerate() {
            let n = (i + 1) as f32;
            let h = n * f0;
            let fade = ((limit - h) / (limit * 0.24)).clamp(0., 1.);
            if fade <= 0. {
                break;
            }
            // Approximate -6 dB/octave roll-off of differentiated glottal
            // flow. As the folds close more firmly, higher harmonics grow.
            let hf = (h / 2400.).min(2.);
            let mut mag = fade / n * (1. + hf * hf) * (1. + 0.42 * hf * hf) * (effort * (n.log2() + 0.3 * hf) - high * hf * 1.8).exp2();
            if i == 0 {
                mag *= (onset * (3.25 - 2.9 * back) + entering * 1.87 + 0.25 * pressure - 1.79 * mouth
                    + 1.23 * high
                    + 0.73 * (1. - reg * 1.7).max(0.) * mouth
                    + 1.37 * back
                    - 0.89 * covered
                    + (2.6 + 1.7 * mouth) * self.release)
                    .exp2();
            }
            // The broad singer’s formant and the valley below it travel
            // with vocal tract length, independently of oscillator pitch.
            let centre = h / length;
            let peak = 1. / (1. + ((centre - 2360.) / 490.).powi(2));
            let notch = 1. / (1. + ((centre - 1350.) / 170.).powi(2));
            // Lip rounding increases the low-mid shoulder. Front vowels
            // have a deeper valley between the first two formants.
            let shoulder = 1. / (1. + ((centre - 1150.) / 310.).powi(2));
            let roll = ((centre - 2380.) / 560.).clamp(0., 1.);
            mag *= (peak * (1.63 + back * (4.44 - 3.03 * mouth) - 0.98 * front) + (-0.10 + 0.015 * front) * hf
                - roll * (0.65 - 0.61 * front + 1.2 * back)
                - notch * mouth * 1.41
                + shoulder * (back * (1.04 - 0.94 * mouth) - front * 1.64))
                .exp2();
            // Accumulate the denominator of five second-order resonators
            // at h Hz and take its complex reciprocal only once.
            let (mut x, mut y) = (1., 0.);
            for (&f, w) in freq.iter().zip(width) {
                let a = 1. - (h / f).powi(2);
                let b = h * w / (f * f);
                (x, y) = (x * a - y * b, x * b + y * a);
            }
            let norm = x * x + y * y;
            mag /= norm;
            *pair = (x * mag, -y * mag);
            power += mag * mag * norm;
        }
        // Let aspiration precede the pitched component, then soften
        // the harmonics first as the folds disengage.
        let closure = 1. - (-(t * (29. - 14. * mouth)).powi(2)).exp();
        let gain = 0.205 * support * closure * (1. - 0.32 * self.release.powi(2)) / (power + 0.015).sqrt();
        for (a, (x, y)) in self.harmonics.iter_mut().zip(target) {
            a.dx = (gain * x - a.x) / INTERVAL as f32;
            a.dy = (gain * y - a.y) / INTERVAL as f32;
        }
        self.instability = 0.031 + 0.24 * entering + 0.24 * onset + 0.29 * self.release + 0.045 * movement;
        self.air_poles = [(first, 195.), (second, 240.), (third, 465.)].map(|(f, w)| Pole::new(f, w, sr));
        self.air = p[ix::CH_BREATH]
            * 0.01
            * (0.0034 + 0.046 * (1. - closure) + 0.007 * onset + 0.002 * entering + 0.012 * self.release + 0.004 * movement)
            * (sr / 48000.).sqrt()
            * (0.82 + ring);
    }

    pub fn render(&mut self, p: &Patch, sr: f32, dt: &[f32], velocity: f32, released: bool, out: &mut [Col; 2]) {
        out.fill([0.; crate::poly::CHUNK]);
        let jitter_rate = 1. - (-TAU * 70. / sr).exp();
        for (i, &step) in dt.iter().enumerate() {
            if self.elapsed.is_multiple_of(INTERVAL as u64) {
                self.update(p, sr, step * sr, velocity, released);
            }
            self.elapsed += 1;
            // One phase accumulator, then complex multiplication for
            // successive harmonics. No phase resets at control boundaries.
            let (sin, cos) = (TAU * self.phase).sin_cos();
            let (mut x, mut y) = (cos, sin);
            let mut voiced = 0.;
            for partial in &mut self.harmonics {
                partial.x += partial.dx;
                partial.y += partial.dy;
                voiced += partial.x * x - partial.y * y;
                (x, y) = (x * cos - y * sin, y * cos + x * sin);
            }
            let noise = random(&mut self.seed);
            self.shimmer += jitter_rate * (random(&mut self.seed) - self.shimmer);
            self.jitter += jitter_rate * (noise - self.jitter);
            self.tuning += self.slope;
            self.phase += (step * self.tuning * (1. + self.instability * self.jitter)).min(0.49);
            self.phase -= self.phase.floor();
            let air = noise * (1. - 0.53 * cos);
            for (pole, res) in self.air_poles.iter().zip(&mut self.noise) {
                pole.tick(res, air);
            }
            let sample = voiced * (1. + self.shimmer * (0.21 + 3.4 * self.instability))
                + self.air * (self.noise[0].band + 0.67 * self.noise[1].band + 1.46 * self.noise[2].band);
            // Soft knee for extreme colour/velocity combinations.
            let excess = (sample.abs() - 0.50).max(0.);
            let sample = sample - (excess * excess / (0.15 + excess)).copysign(sample);
            out[0][i] = sample;
            out[1][i] = sample;
        }
    }
}
