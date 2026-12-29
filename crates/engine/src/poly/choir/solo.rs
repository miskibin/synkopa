//! One glottal source. Sample the tract's complex response only at voiced
//! harmonics. Interpolating both quadratures keeps phase continuous through
//! vowel and register changes. Aspiration has a separate, unpitched path.
use super::{ix, random, vowel, Col, Patch};
use std::f32::consts::{PI, TAU};

// C2 needs more than 40 harmonics to reach the singer's formant.
// Keep the usual 32-partial loop for voices above the bass register.
const CORE: usize = 32;
const EXTRA: usize = 20;
const PARTIALS: usize = CORE + EXTRA;
const INTERVAL: usize = 32;

// One row per XY anchor in VOWELS. R1..R5 in Hz, R1/R2 rise across
// registers, glottal tilt, fundamental emphasis and its change.
const SOPRANO: [[f32; 10]; super::VOWELS.len()] = [
    [375., 2315., 2925., 3700., 4565., 90., -24., -0.49, 0.57, 0.38], // ee
    [388., 1740., 2760., 3620., 4490., 90., 125., -0.42, 0.62, -0.25],
    [369., 939., 2643., 3524., 4406., 90., 315., -0.36, 0.70, -0.68], // oo
    [480., 2020., 2860., 3640., 4510., 105., 5., -0.35, 0.72, -0.1],
    [490., 1140., 2830., 3560., 4450., 110., 245., -0.34, 0.63, -1.0],
    [578., 1661., 2703., 3570., 4525., 143., -7., -0.14, 0.96, -0.72], // eh
    [595., 1480., 2820., 3550., 4490., 95., 100., -0.31, 0.83, -0.56],
    [565., 959., 2937., 3504., 4527., 124., 275., -0.31, 0.61, -1.45], // oh
    [795., 1620., 2890., 3610., 4520., 115., 55., -0.31, 1.0, -0.28],
    [879., 1192., 3023., 3607., 4507., 83., 164., -0.45, 1.07, 0.10], // ah
    [725., 1100., 2980., 3570., 4520., 103., 220., -0.36, 0.88, -0.65],
];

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
    fn new(seed: &mut u32) -> Self {
        Self { phase: 0.5 + 0.5 * random(seed), start: random(seed), end: random(seed) }
    }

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
    soprano: bool,
    seed: u32,
    elapsed: u64,
    release: f32,
    phase: f32,
    vibrato: f32,
    scoop: f32,
    rate: f32,
    pace: f32,
    weight: f32,
    continuity: f32,
    jitter: f32,
    instability: f32,
    shimmer: f32,
    pressure: Motion,
    drift: Motion,
    jaw: Motion,
    lips: Motion,
    focus: Motion,
    shape: [f32; 5],
    tract: [f32; 10],
    harmonics: [Partial; CORE],
    extension: [Partial; EXTRA],
    extra: usize,
    previous_extra: usize,
    pub(super) target_velocity: Option<f32>,
    velocity: f32,
    pub(super) velocity_gain: Col,
    pitch_memory: f32,
    tuning: f32,
    slope: f32,
    noise: [Cavity; 3],
    air: f32,
    air_poles: [Pole; 3],
}

impl Solo {
    pub fn new(seed: u32, soprano: bool) -> Self {
        // Different streams when the two registers share the same MIDI part.
        let mut seed = (if soprano { seed.rotate_left(13) ^ 0x9e37_79b9 } else { seed }) | 1;
        Self {
            soprano,
            vibrato: random(&mut seed) * PI,
            scoop: 112. + 55. * random(&mut seed),
            phase: 0.5 + 0.5 * random(&mut seed),
            rate: 5.2 + 0.55 * random(&mut seed),
            pace: 1. + 0.11 * random(&mut seed),
            pressure: Motion::new(&mut seed),
            drift: Motion::new(&mut seed),
            jaw: Motion::new(&mut seed),
            lips: Motion::new(&mut seed),
            focus: Motion::new(&mut seed),
            seed,
            ..Default::default()
        }
    }

    // A small gap separates syllables, but the singer is still on the
    // same breath. Keep the slow motion, never the old note's harmonics
    // or filter history. Release reaches 1 after about 71 ms.
    pub(super) fn continue_phrase(&mut self, prev: &Self) {
        if self.soprano != prev.soprano || prev.elapsed == 0 || prev.release >= 1. {
            return;
        }
        self.continuity = ((1. - prev.release) * 2.).min(1.);
        self.vibrato = prev.vibrato;
        self.rate = prev.rate;
        self.pressure = prev.pressure.clone();
        self.jaw = prev.jaw.clone();
        self.lips = prev.lips.clone();
        self.drift = prev.drift.clone();
        self.focus = prev.focus.clone();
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
            // A short attack needs the folds and pitch to settle within a
            // syllable. Latch its timing so automation cannot rewind a vowel.
            let slow = ((p[ix::AMP_A] - 24.) / 65.).clamp(0., 1.) * (1. - self.continuity);
            // Even after a rest, get through the pitch dip before the amp
            // envelope peaks. Otherwise an entire eighth can sound flat.
            self.weight = 0.20 + 0.49 * slow;
            self.pace *= 2.65 - 1.03 * slow;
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
        let fresh = 1. - self.continuity;
        // A slow scoop and a large simultaneous formant sweep make low
        // syllables sound like a brass attack. Start nearer the vowel.
        let low_voice = if self.soprano { 0. } else { ((265. - pitch) / 65.).clamp(0., 1.) };
        // Open a rounded back vowel gradually through the low register.
        // Taper the correction towards closed OO and the tenor range.
        let rounded = low_voice * ((back - 0.23) * 1.33).clamp(0., 1.) * (mouth * 2.5).clamp(0., 1.);
        let lift = ((pitch - 116.) / 65.).clamp(0., 1.);
        let entry_time = t * self.pace * (1. - 0.21 * low_voice);
        let onset = (-entry_time * (18. - 9. * mouth)).exp();
        let entering = (-((entry_time - 0.14) * 12.).powi(2)).exp() * mouth.powi(2);
        let covered = back * (1. - mouth * 1.6).max(0.);
        let settle = (-((entry_time - 0.17) * 14.).powi(2)).exp() * (1. - mouth);
        let vibr = self.vibrato.sin();
        self.vibrato = (self.vibrato + TAU * seconds * (self.rate + 0.9 * pressure + 0.35 * drift)) % TAU;
        let depth = (0.22 + 0.78 * ((t - 0.08 - 0.10 * low_voice) * (3.1 - 1.6 * low_voice) + 0.46 * self.continuity).clamp(0., 1.))
            * (1. + 0.46 * pressure + 0.23 * lips)
            * (1. - 0.6 * movement);
        let approach = if self.soprano {
            let entry = 0.55 + 0.6 * back - 1.08 * mouth - 1.7 * front * mouth;
            self.scoop * entry * (-entry_time * 13.).exp() - 34. * entering - 24. * self.release
        } else {
            -(105. + 70. * front) * entering - self.scoop * onset * (1. - 2.1 * front * (1. - mouth).powi(2) - 1.60 * mouth.powi(3))
                + (34. + 23. * back) * settle
                - 34. * back * (-((entry_time - 0.31) * 12.).powi(2)).exp()
                - (122. - 154. * front - 103. * mouth.powi(2)) * self.release
        };
        // A brief catch in pitch and pressure as the vocal folds engage.
        let catch = (-((entry_time - 0.10) * 12.).powi(2)).exp() * (1. - self.weight) * (0.32 + 0.68 * fresh);
        let start = (-entry_time * 12.).exp();
        let rebound = (-((entry_time - 0.145) * 13.).powi(2)).exp();
        let entry = fresh * (1. - self.weight) * (self.scoop * 0.92 * start - (16. + 10. * pressure) * rebound);
        let pulse = vibr * depth * (p[ix::CH_VIB] * 0.02);
        let motion = -(entry + (0.20 * self.scoop + 25. * jaw) * catch) * (1. - 0.82 * low_voice)
            + (27. - 8. * low_voice) * pulse
            + (14. - 8. * low_voice) * drift
            + 8. * pressure
            + 5. * jaw
            + (4. - 2. * low_voice) * focus;
        // Settle into a low vowel from a small, slowly decaying pitch offset.
        let arrive = (-t * 9.).exp() * fresh * low_voice;
        let cents = approach * self.weight * (1. - 0.45 * low_voice)
            + motion * if self.soprano { 0.92 } else { 1. }
            + (85. * back - 83. * mouth + 48. * pressure - 20. - 62. * rounded) * arrive
            + rounded * (29. + 16. * jaw) * (-((t - 0.205) * 8.).powi(2)).exp() * fresh
            - low_voice * movement * (15. + 16. * jaw);
        let tune = (cents / 1200.).exp2();
        if self.elapsed == 0 {
            self.tuning = tune;
        }
        self.slope = (tune - self.tuning) / INTERVAL as f32;
        let f0 = (pitch * tune).clamp(15., sr * 0.49);
        let reg = ((f0 - 145.) / 225.).clamp(0., 1.);
        let high = ((f0 - 330.) / 186.).clamp(0., 1.);
        let attack = if self.soprano {
            1. - self.weight * (0.50 + 0.25 * mouth) * (-entry_time * 3.2).exp()
        } else {
            1. - self.weight * 0.80 * (-(entry_time * 4.25).powi(3)).exp() * mouth.powi(2)
                - 0.24 * (-entry_time * 2.7).exp() * mouth * (1. - mouth)
                - 0.22 * (-entry_time * 11.).exp() * (1. - mouth)
        };
        let bloom = (-((entry_time - 0.23) * 6.).powi(2)).exp();
        // Vary breath pressure independently of the pitch oscillator.
        let swell = 0.91 - (0.47 - 0.19 * low_voice) * catch + (0.19 - 0.12 * low_voice) * bloom - 0.15 * start;
        let engagement = 1. - 0.46 * arrive;
        let support = attack
            * swell
            * engagement
            * (1. + (0.20 * pressure + 0.057 * drift + 0.058 * focus + 0.053 * pulse + 0.067 * jaw) * (1. - 0.18 * low_voice)
                - 0.17 * movement);
        let effort = -0.46 * arrive
            + rounded * (0.054 * lips + 0.065 * focus)
            + low_voice * (0.05 * drift + 0.05 * jaw + 0.04 * pressure)
            + (velocity - 0.82) * 0.63
            + 0.26 * colour
            + 0.18 * pressure
            + 0.11 * focus
            + 0.074 * pulse
            - 0.36 * catch
            + 0.08 * bloom
            - 0.12 * movement
            - 0.09 * high
            - 0.27 * onset
            - 0.14 * entering
            - 0.52 * self.release;
        // Open the tract as the pitch rises. F1 follows the fundamental
        // when a closed vowel would otherwise put the note above it.
        let (mut freq, width, length, tilt, rolloff, fundamental) = if self.soprano {
            let shape = super::interpolate(p[ix::VOWEL_X], p[ix::VOWEL_Y], |i, _| SOPRANO[i]);
            for (f, target) in self.tract.iter_mut().zip(shape) {
                *f += ease * (target - *f);
            }
            let [r1, r2, r3, r4, r5, lift, opening, tilt, emphasis, rise] = self.tract;
            let register = ((f0 - 310.) / 410.).clamp(0., 1.);
            let length = (1. + 0.105 * colour) * (1. + 0.007 * pressure + 0.004 * focus);
            let first =
                ((r1 + register * lift + 31. * jaw + 21. * pulse + 9. * focus) * length * (1. - 0.08 * onset - 0.06 * self.release))
                    .max(1.10 * f0);
            let second = ((r2 + register * opening + 28. * lips) * length).max(first + 150.);
            let upper = 65. * register + 30. * focus + 26. * lips;
            let freq = [first, second, (r3 + upper) * length, (r4 + upper) * length, (r5 + upper) * length];
            let fundamental =
                emphasis + rise * register - high * (0.72 - 0.47 * mouth) + 0.18 * pressure + 1.2 * onset + 1.5 * self.release;
            (freq, [135. + 55. * high, 145. + 30. * high, 240., 320., 380.], length, tilt, 0.70 * register, fundamental)
        } else {
            let length = (1. + 0.12 * colour + 0.205 * high) * (1. + 0.008 * pressure + 0.006 * focus);
            let first = ((f1 * (0.955 - 0.237 * mouth)
                + front * mouth * 303.
                + reg * 24.
                + high * mouth * 106.
                + jaw * 26.
                + pulse * 15.
                + 7. * focus
                + 33. * covered
                + back * (43. * settle + 85. * onset))
                * length
                * (1. - onset * 0.16 * mouth - 0.12 * entering - 0.12 * self.release))
                .max(f0 * 1.04);
            let second =
                ((f2 * 0.897 + back * 36. - front * (187. + 618. * mouth) + lips * 35. - back * 38. * onset) * length).max(first + 155.);
            let third = (f3 * 0.96 + back * (194. - 108. * mouth) - front * (386. - mouth * 110.) + focus * 19. + pressure * 23.) * length;
            let first = (first + low_voice * (25. * mouth - 36. * back + 5. * jaw - 10. * pulse + 28. * pressure)).max(1.04 * f0);
            let second = (second + low_voice * (12. * mouth - 49. * back - 12. * lips)).max(first + 150.);
            // Keep the vowel audible as the second harmonic passes F1.
            let first = first + rounded * (38. + 167. * lift + 4. * jaw + 52. * start * fresh - 9. * pulse - 30. * pressure);
            let second = second + rounded * (56. + 244. * lift - 21. * lips);
            let third = third + (62. + 565. * lift) * rounded;
            let freq = [
                first,
                second,
                third,
                (2880. + (12. + 415. * lift) * rounded + (110. - mouth * 540.) * front) * length,
                (3580. + 65. * back) * length,
            ];
            let width = [113. - 19. * low_voice + rounded * 20., 100. - 7. * low_voice, 230. + 105. * back, 247., 297.];
            let fundamental = self.weight * (onset * (3.25 - 2.9 * back) + entering * 1.87) + 0.25 * pressure + 0.60 - 1.79 * mouth
                + 1.23 * high
                + 0.73 * (1. - reg * 1.7).max(0.) * mouth
                + 1.37 * back
                - 0.89 * covered
                + (2.6 + 1.7 * mouth) * self.release;
            (freq, width, length, 0., 1.8 * high, fundamental)
        };
        // Extend the tract at onset, then open into the vowel. Jaw
        // travel and lip rounding move the first two formants separately.
        let opening = (1. - 0.49 * low_voice) * (1. - self.weight * 0.7) * (-entry_time * 9.).exp() * (0.28 + 0.72 * fresh);
        freq[0] = (freq[0] * (1. - (0.32 + jaw * 0.10) * opening) + 32. * rebound * mouth).max(1.03 * f0);
        freq[1] = (freq[1] + (1550. - freq[1]) * 0.70 * opening).max(freq[0] + 150.);
        let fundamental = fundamental + 2.25 * opening - 0.40 * rebound + 0.14 * lips - 0.14 * pulse;
        let [first, second, third, _, _] = freq;
        // A more open glottis during onset lets a little air escape
        // before the upper partials reach their sustained strength.
        let open_folds = (-((t - 0.033) * 28.).powi(2)).exp() * (0.35 + 0.65 * fresh);
        let mut power = 0.;
        // A rounded vowel already reinforces the lowest partials.
        // Leave some weight at the bottom of the range for very low notes.
        let low_cut = 0.18 * rounded + low_voice * (0.75 + 0.93 * back - 0.22 * ((125. - f0) / 55.).clamp(0., 1.));
        let limit = (sr * 0.46).min(8400.);
        let mut extra = 0;
        let mut target = [(0., 0.); PARTIALS];
        for (i, pair) in target.iter_mut().enumerate() {
            let n = (i + 1) as f32;
            let h = n * f0;
            let mut fade = ((limit - h) / (limit * 0.24)).clamp(0., 1.);
            if i >= CORE {
                fade *= low_voice * ((3850. - h) / 850.).clamp(0., 1.);
                if fade > 0. {
                    extra = i + 1 - CORE;
                }
            }
            if fade <= 0. {
                break;
            }
            // Approximate -6 dB/octave roll-off of differentiated glottal
            // flow. As the folds close more firmly, higher harmonics grow.
            let hf = (h / 2400.).min(2.);
            let mut mag =
                fade / n * (1. + hf * hf) * (1. + 0.42 * hf * hf) * ((effort + tilt) * n.log2() + effort * 0.3 * hf - rolloff * hf).exp2();
            if i == 0 {
                mag *= (fundamental - low_cut).exp2();
            }
            let centre = h / length;
            if !self.soprano {
                // The broad singer’s formant and the valley below it travel
                // with vocal tract length, independently of oscillator pitch.
                let band = |hz: f32, width: f32| 1. / (1. + ((centre - hz) / width).powi(2));
                let peak = band(2360., 490.);
                let notch = band(1350., 170.);
                // Lip rounding increases the low-mid shoulder. Front vowels
                // have a deeper valley between the first two formants.
                let shoulder = band(1150., 310.);
                let roll = ((centre - 2380.) / 560.).clamp(0., 1.);
                // Separate the two upper lobes in chest voice. The lower
                // valleys are strongest with an open jaw.
                let chest = if low_voice > 0. {
                    let valleys = 0.92 * band(378., 67.) + 1.15 * band(767., 75.);
                    low_voice
                        * (0.68 * band(630., 370.) - 0.16 * hf - valleys * mouth.powi(3)
                            + (0.25 - 0.7 * jaw) * band(2150., 125.)
                            + (1.75 + 0.45 * pressure) * band(2730., 88.)
                            - (0.89 + 0.26 * focus) * band(2380., 148.))
                } else {
                    0.
                };
                // Follow the shift in the upper resonances without raising
                // the aspiration level or brightening other vowels.
                let projection = if rounded > 0. {
                    rounded
                        * ((0.67 + 3.02 * lift) * band(2670. + 667. * lift, 307.)
                            - 0.71 * band(2380., 316.)
                            - 0.84 * band(651. + 237. * lift, 68.))
                } else {
                    0.
                };
                mag *= (projection
                    + chest
                    + peak * (1.63 + low_voice * (0.30 + 0.18 * lips) + back * (4.44 - 3.03 * mouth) - 0.98 * front)
                    + (-0.10 + 0.015 * front) * hf
                    - roll * (0.65 - 0.61 * front + 1.2 * back)
                    - notch * mouth * 1.41
                    + shoulder * (back * (1.04 - 0.94 * mouth) - front * 1.64))
                    .exp2();
            }
            // Accumulate the denominator of five second-order resonators
            // at h Hz and take its complex reciprocal only once.
            let (mut x, mut y) = (1., 0.);
            for (&f, w) in freq.iter().zip(width) {
                let a = 1. - (h / f).powi(2);
                let b = h * w / (f * f);
                (x, y) = (x * a - y * b, x * b + y * a);
            }
            let norm = x * x + y * y;
            // Reduce the narrow middle peak and recover voiced upper
            // harmonics lost in the cascade, without boosting aspiration.
            let edge = ((centre - 2500.) / 2200.).clamp(0., 1.);
            let presence = (centre - 2150.) / 800.;
            mag *= (1. + 7. * edge * edge) / (1. + 0.55 / (1. + presence * presence));
            if self.soprano && i > 0 {
                // In the upper register the fundamental can monopolize a
                // closed vowel. Keep some upper harmonics in the radiated sound.
                mag *= 1. + (0.9 - 0.55 * mouth) * high;
            }
            // Soften isolated formant peaks and keep a little voiced edge
            // between the peaks, especially for widely spaced harmonics.
            let tube = norm.sqrt();
            let direct = if self.soprano { 0.15 * high } else { 0.065 - 0.043 * low_voice };
            let leakage = direct / (1. + (h / 2700.).powi(4));
            mag *= (1. + leakage * tube) / (norm + 0.055 * tube);
            mag *= (1. - 0.62 * open_folds * hf.min(1.)).max(0.);
            *pair = (x * mag, -y * mag);
            power += mag * mag * norm;
        }
        // Let aspiration precede the pitched component, then soften
        // the harmonics first as the folds disengage.
        let closure = 1. - (-(entry_time * (29. - 14. * mouth)).powi(2)).exp();
        let level = if self.soprano { 0.219 } else { 0.205 };
        let gain = level * support * closure * (1. - 0.32 * self.release.powi(2)) / (power + 0.015).sqrt();
        // Render disappearing partials for one more interval to reach zero.
        self.extra = extra.max(self.previous_extra);
        self.previous_extra = extra;
        for (a, (x, y)) in self.harmonics.iter_mut().chain(&mut self.extension[..self.extra]).zip(target) {
            a.dx = (gain * x - a.x) / INTERVAL as f32;
            a.dy = (gain * y - a.y) / INTERVAL as f32;
        }
        self.instability = (0.052 + 0.048 * low_voice + 0.11 * entering + 0.11 * onset + 0.29 * self.release + 0.062 * movement)
            * if self.soprano { 0.65 } else { 1. };
        self.air_poles = [(first, 195.), (second, 240.), (third, 465.)].map(|(f, w)| Pole::new(f, w, sr));
        // A short swell of aspiration on every note stacks into a hiss
        // in unison. Fade up to the sustained breath over the first 100 ms.
        // Legato and breath automation do not restart this ramp.
        let u = ((t - 0.050) / 0.050).clamp(0., 1.);
        let breath = 0.07 + 0.93 * u * u * (3. - 2. * u);
        self.air = p[ix::CH_BREATH]
            * 0.01
            * breath
            * engagement
            * (0.0052 + 0.006 * self.release + 0.004 * movement)
            * (sr / 48000.).sqrt()
            * (0.82 + ring)
            * if self.soprano { 0.52 } else { 1. };
    }

    pub fn render(&mut self, p: &Patch, sr: f32, dt: &[f32], velocity: f32, released: bool, out: &mut [Col; 2]) {
        out.fill([0.; crate::poly::CHUNK]);
        // A slur changes lung pressure without restarting the oscillators.
        // Send its gain envelope to the amp stage, downstream of any drive.
        let target = self.target_velocity.unwrap_or(velocity);
        if self.elapsed == 0 {
            self.velocity = velocity;
        }
        let slew = 1. - (-27. / sr).exp();
        let jitter_rate = 1. - (-TAU * 70. / sr).exp();
        for (i, &step) in dt.iter().enumerate() {
            if self.elapsed.is_multiple_of(INTERVAL as u64) {
                self.update(p, sr, step * sr, self.velocity, released);
            }
            self.elapsed += 1;
            // One phase accumulator, then complex multiplication for
            // successive harmonics. No phase resets at control boundaries.
            let (sin, cos) = (TAU * self.phase).sin_cos();
            let (mut x, mut y) = (cos, sin);
            let mut voiced = 0.;
            let mut accumulate = |partial: &mut Partial| {
                partial.x += partial.dx;
                partial.y += partial.dy;
                voiced += partial.x * x - partial.y * y;
                (x, y) = (x * cos - y * sin, y * cos + x * sin);
            };
            self.harmonics.iter_mut().for_each(&mut accumulate);
            self.extension[..self.extra].iter_mut().for_each(accumulate);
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
            let sample = voiced * (1. + self.shimmer * (0.29 + 2.8 * self.instability))
                + self.air * (self.noise[0].band + 0.67 * self.noise[1].band + 1.46 * self.noise[2].band);
            // Soft knee for extreme colour/velocity combinations.
            let excess = (sample.abs() - 0.50).max(0.);
            let sample = sample - (excess * excess / (0.15 + excess)).copysign(sample);
            self.velocity += slew * (target - self.velocity);
            self.velocity_gain[i] = (0.2 + 0.8 * self.velocity).powi(2);
            out[0][i] = sample;
            out[1][i] = sample;
        }
    }
}
