//! Colour and mono-compatible spread for a Keys bus. ReverbV2 handles Space and smooths
//! its wet level. The shelf and the fixed, unmodulated taps run in parallel with dry audio.
use crate::dsp::{saturator::soft_curve, Biquad, FilterType};
use crate::rt::KeysKnobs;

pub(crate) struct Colour {
    shelf: [Biquad; 2],
    delay: Vec<f32>,
    pos: usize,
    tap: usize,
    smooth: f32,
    body: f32,
    ensemble: f32,
}

impl Colour {
    pub fn new(sr: f32) -> Self {
        let mut shelf = Biquad::default();
        shelf.set(FilterType::LowShelf, sr, 380.0, 0.7, 4.0);
        Self {
            shelf: [shelf; 2],
            delay: vec![0.0; ((sr * 0.0137).round() as usize).max(1)],
            pos: 0,
            tap: (sr * 0.0061).round() as usize,
            smooth: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            body: 0.0,
            ensemble: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for s in &mut self.shelf {
            s.reset();
        }
        self.delay.fill(0.0);
        self.pos = 0;
        self.body = 0.0;
        self.ensemble = 0.0;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], knobs: KeysKnobs) {
        let glide = |x: &mut f32, goal: f32| {
            *x += (goal - *x) * self.smooth;
            if (*x - goal).abs() < 1e-6 {
                *x = goal;
            }
        };
        let len = self.delay.len();
        for (left, right) in l.iter_mut().zip(r) {
            glide(&mut self.body, knobs.body);
            glide(&mut self.ensemble, knobs.ensemble);
            for (shelf, sample) in self.shelf.iter_mut().zip([&mut *left, &mut *right]) {
                let warm = shelf.tick(*sample);
                if self.body > 0.0 {
                    *sample += self.body * (soft_curve(2.0 * warm) * 0.5 - *sample);
                }
            }
            // Opposite signs cancel exactly in the mono sum. No detuning or moving delay.
            let side = (self.delay[self.pos] - self.delay[(self.pos + self.tap) % len]) * (0.32 * self.ensemble);
            self.delay[self.pos] = (*left + *right) * 0.5;
            self.pos = (self.pos + 1) % len;
            *left += side;
            *right -= side;
        }
    }
}
