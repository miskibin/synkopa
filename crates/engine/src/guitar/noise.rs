//! The sounds a hand makes on a guitar besides the notes: the brush of a fingertip or nail before
//! the string goes, the squeak of the skin over a wound string's turns, the knock on the wood.

use std::f32::consts::TAU;

#[derive(Clone, Copy)]
pub struct Rng(pub u32);

impl Rng {
    pub fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// -1..1
    pub fn signed(&mut self) -> f32 {
        self.bits() as i32 as f32 / i32::MAX as f32
    }
}

/// A band of noise with a soft start and an exponential end.
#[derive(Clone, Copy, Default)]
pub struct Burst {
    g: f32,
    now: f32,
    rise: f32,
    fall: f32,
    /// State-variable filter: pitch and width.
    f: f32,
    q: f32,
    s: [f32; 2],
}

impl Burst {
    pub fn start(&mut self, g: f32, hz: f32, q: f32, rise: f32, fall: f32, sr: f32) {
        self.g = self.g.max(g);
        self.f = 2.0 * (0.5 * TAU * (hz / sr).min(0.16)).sin();
        self.q = q;
        self.rise = 1.0 - (-1.0 / (rise * sr)).exp();
        self.fall = (-1.0 / (fall * sr)).exp();
    }
    pub fn on(&self) -> bool {
        self.g > 1e-7 || self.now > 1e-7
    }
    pub fn run(&mut self, rng: &mut Rng, out: &mut [f32]) {
        if !self.on() {
            *self = Self::default();
            return;
        }
        for o in out {
            self.now += (self.g - self.now) * self.rise;
            self.g *= self.fall;
            let x = rng.signed() * self.now;
            self.s[0] += self.f * self.s[1];
            let h = x - self.s[0] - self.q * self.s[1];
            self.s[1] += self.f * h;
            *o += self.s[1];
        }
    }
}

/// One soft blow: a raised cosine as long as the contact lasts.
#[derive(Clone, Copy, Default)]
pub struct Blow {
    g: f32,
    x: f32,
    step: f32,
}

impl Blow {
    pub fn start(&mut self, g: f32, secs: f32, sr: f32) {
        (self.g, self.x, self.step) = (g, 0.0, 1.0 / (secs * sr));
    }
    pub fn run(&mut self, out: &mut [f32]) {
        if self.step == 0.0 {
            return;
        }
        for o in out {
            *o += self.g * (0.5 - 0.5 * (self.x * TAU).cos());
            self.x += self.step;
            if self.x >= 1.0 {
                self.step = 0.0;
                return;
            }
        }
    }
}
