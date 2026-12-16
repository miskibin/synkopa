//! Noise sources shared by StinStudio's own devices.

use super::super::flush;

/// xorshift32 white noise in -1..1: cheap, deterministic, never denormal.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.max(1))
    }
    #[inline]
    pub fn white(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Pink noise from white (P. Kellet's economy filter, about ±0.5 dB from 9 Hz up).
#[derive(Clone, Copy, Debug, Default)]
pub struct Pink {
    b: [f32; 3],
}

impl Pink {
    #[inline]
    pub fn next(&mut self, w: f32) -> f32 {
        self.b[0] = flush(0.99765 * self.b[0] + w * 0.099_046);
        self.b[1] = flush(0.963 * self.b[1] + w * 0.296_516_4);
        self.b[2] = flush(0.57 * self.b[2] + w * 1.052_691_3);
        (self.b[0] + self.b[1] + self.b[2] + w * 0.1848) * 0.3
    }
}
