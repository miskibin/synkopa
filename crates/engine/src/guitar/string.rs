//! One vibrating string: its modes across and along the top, run as damped rotations four at a
//! time. The state is the force each mode puts on the bridge, so what the body hears is their sum.
//! Everything a player does to the string (plucking, hammering a fret, sliding, touching a node,
//! a palm by the bridge) is a change of these modes worked out from the string's shape.

use std::f32::consts::{PI, TAU};

use std::sync::Arc;

use wide::f32x4;

use super::CHUNK;

/// Modes that move the top directly, and those along it (a second, slower decay).
pub const ACROSS: usize = 112;
pub const ALONG: usize = 32;
pub const MODES: usize = ACROSS + ALONG;
const Q: usize = MODES / 4;
const ZERO: f32x4 = f32x4::ZERO;
/// Modes a hammered or pulled string carries over to its new length.
const CARRY: usize = 40;
/// Scale length, metres.
pub const SCALE: f32 = 0.65;

/// How one string is made: open key, losses in 1/s (constant, per kHz, per kHz²), stiffness of
/// the open string and turns of its winding per metre (0 = plain).
#[derive(Clone, Copy, Debug)]
pub struct Make {
    pub key: u8,
    pub loss: [f32; 3],
    pub stiff: f32,
    pub winding: f32,
    /// How firmly it holds the bridge: its share of the body's losses.
    pub grip: f32,
}

/// Measured on the notes of a concert classical guitar (see `docs/guitar.md`), low string first.
pub const NYLON: [Make; 6] = [
    Make { key: 40, loss: [0.45, 1.3, 0.95], stiff: 2.8e-5, winding: 7000.0, grip: 1.0 },
    Make { key: 45, loss: [0.45, 1.3, 0.85], stiff: 2.0e-5, winding: 7800.0, grip: 0.9 },
    Make { key: 50, loss: [0.5, 1.0, 0.80], stiff: 2.4e-5, winding: 9000.0, grip: 0.8 },
    Make { key: 55, loss: [0.7, 1.5, 0.62], stiff: 12.0e-5, winding: 0.0, grip: 1.0 },
    Make { key: 59, loss: [0.7, 1.1, 0.55], stiff: 6.0e-5, winding: 0.0, grip: 0.9 },
    Make { key: 64, loss: [0.9, 0.8, 0.46], stiff: 4.0e-5, winding: 0.0, grip: 0.8 },
];

/// Hz between two entries of [`appetite`].
const GRID: f32 = 4.0;
const TOP: f32 = 13_000.0;

/// What a mode at each pitch loses to the body per second: a lot at the air and top resonances,
/// and above them more or less from one small mode of the wood to the next. This is why no two
/// partials of a note fade alike. The second number is how far the giving wood pulls the mode's
/// pitch, in the same unit: what moves along the top is not pulled, so the two beat slowly.
pub fn appetite() -> Arc<[[f32; 2]]> {
    let r = |hz: f32, f0: f32, q: f32| {
        let d = q * (hz / f0 - f0 / hz);
        [1.0 / (1.0 + d * d), d / (1.0 + d * d)]
    };
    let mut rng = super::noise::Rng(0x51F1_5EED);
    let eat: Vec<(f32, f32, f32)> = super::body::modes()
        .filter(|m| m.0 > 300.0)
        .map(|(f, q)| {
            let u = (rng.next() * 0.5 + 0.5).clamp(0.02, 0.98);
            (f, q * 1.2, -u.ln() * (0.35 + 0.35 * f * 1e-3).min(1.6) * 2.2)
        })
        .collect();
    (0..(TOP / GRID) as usize + 2)
        .map(|i| {
            let hz = (i as f32 * GRID).max(20.0);
            let big = [(106.0, 12.0, 1.9), (224.0, 15.0, 9.0), (410.0, 14.0, 1.5)];
            big.iter().chain(&eat).fold([0.2, 0.0], |a, (f, q, g)| {
                let x = r(hz, *f, *q);
                [a[0] + g * x[0], a[1] + g * x[1]]
            })
        })
        .collect()
}

/// What holds the string besides the frets, as extra loss in 1/s.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Touch {
    /// Flesh laid on the whole string (a lifted finger, a stopping hand).
    pub flesh: f32,
    /// The palm on the saddle.
    pub palm: f32,
    /// A fingertip on a node, and where (0..1 of the sounding length).
    pub node: f32,
    pub at: f32,
}

pub struct Str {
    pub make: Make,
    eat: Arc<[[f32; 2]]>,
    sr: f32,
    re: [f32x4; Q],
    im: [f32x4; Q],
    cr: [f32x4; Q],
    ci: [f32x4; Q],
    /// Radians per sample and decay per sample as last worked out in full, at pitch `full`.
    w: [f32x4; Q],
    r: [f32x4; Q],
    full: f32,
    /// Input gain from the bridge.
    g: [f32x4; Q],
    /// Sounding pitch, semitones above the open string (follows slides, bends, vibrato).
    pub semi: f32,
    tuned: f32,
    pub ring: f32,
    touch: Touch,
    /// The rest position the string is let back to after a pluck, and its fall per sample.
    rest: f32,
    rest_k: f32,
    pub level: f32,
    pub awake: bool,
}

fn sinc(x: f32) -> f32 {
    if x.abs() < 1e-4 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

impl Str {
    pub fn new(make: Make, eat: Arc<[[f32; 2]]>, sr: f32) -> Self {
        let mut s = Self {
            make,
            eat,
            sr,
            re: [ZERO; Q],
            im: [ZERO; Q],
            cr: [ZERO; Q],
            ci: [ZERO; Q],
            w: [ZERO; Q],
            r: [ZERO; Q],
            full: f32::NAN,
            g: [ZERO; Q],
            semi: 0.0,
            tuned: f32::NAN,
            ring: 1.0,
            touch: Touch::default(),
            rest: 0.0,
            rest_k: (-1.0 / (0.012 * sr)).exp(),
            level: 0.0,
            awake: false,
        };
        s.tune(0.0, 1.0, Touch::default());
        s
    }

    pub fn hz(&self) -> f32 {
        440.0 * 2f32.powf((self.make.key as f32 - 69.0 + self.semi) / 12.0)
    }

    /// Number of the mode behind slot `i`, from 1.
    fn number(i: usize) -> f32 {
        (if i < ACROSS { i } else { i - ACROSS }) as f32 + 1.0
    }

    /// Sets pitch, ring and touch; works the rotations out again only when something moved.
    pub fn tune(&mut self, semi: f32, ring: f32, touch: Touch) {
        if semi == self.tuned && ring == self.ring && touch == self.touch {
            return;
        }
        let bent = ring == self.ring && touch == self.touch && (semi - self.full).abs() < 0.4;
        (self.semi, self.tuned, self.ring, self.touch) = (semi, semi, ring, touch);
        if bent {
            // vibrato, bends and the settling of a loud note move every mode alike
            let k = 2f32.powf((semi - self.full) / 12.0);
            for q in 0..Q {
                let (s, c) = (self.w[q] * k).sin_cos();
                (self.cr[q], self.ci[q]) = (self.r[q] * c, self.r[q] * s);
            }
            return;
        }
        self.full = semi;
        let f0 = self.hz();
        let b = self.make.stiff * 2f32.powf(semi / 6.0);
        // a shorter string loses a little more to the finger that stops it
        let stop = 1.0 + 0.018 * semi.max(0.0);
        let [l0, l1, l2] = self.make.loss;
        let top = (self.sr * 0.45).min(TOP);
        let mut lane = [[0f32; 4]; 2];
        for i in 0..MODES {
            let n = Self::number(i);
            let along = i >= ACROSS;
            let k = n * f0 * 1e-3;
            // along the top the string is a hair sharp: the bridge gives way less
            let hz = n * f0 * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
            let [eat, pull] = self.eat[((hz / GRID) as usize).min(self.eat.len() - 1)];
            // no string is quite round: along the top each mode sits a fraction of a hertz off
            let uneven = ((n * 12.9898 + self.make.key as f32 * 78.233 + (semi + 0.5).floor() * 3.17).sin() * 43758.547).fract();
            // the player tunes the note, so the wood pulls only what lies above it
            let (pull, uneven) = if n < 1.5 { (0.0, uneven - 0.5) } else { (pull, uneven) };
            let hz =
                if along { hz + 0.35 * uneven * (1.0 + 0.5 * k).min(6.0) } else { hz + (pull * self.make.grip / TAU).clamp(-1.2, 1.2) };
            let k = hz * 1e-3;
            let own = (l0 + 0.7 / (n * n) + (l1 * k + l2 * k * k) * 0.75) * stop;
            let body = eat * self.make.grip * if along { 0.05 } else { 1.0 };
            let mut loss = (own + body) / ring;
            let t = &touch;
            if t.flesh > 0.0 {
                loss += t.flesh * (1.0 + 1.6 * k.min(6.0));
            }
            if t.palm > 0.0 {
                // flesh two centimetres from the saddle: the short waves feel it first
                let s = (PI * n * 0.036).sin();
                loss += t.palm * (3.5 + 130.0 * if n < 14.0 { s * s } else { 1.0 });
            }
            if t.node > 0.0 {
                let s = (PI * n * t.at).sin();
                loss += t.node * 260.0 * s * s;
            }
            let dead = hz >= top;
            lane[0][i & 3] = TAU * hz / self.sr;
            lane[1][i & 3] = if dead { 0.0 } else { (-loss / self.sr).exp() };
            // what the moving bridge gives back is what the body takes at that pitch
            let mut g = self.g[i / 4].to_array();
            g[i & 3] = if dead || along { 0.0 } else { (0.8 + 0.5 * body) / self.sr };
            self.g[i / 4] = f32x4::from_array(g);
            if i & 3 == 3 {
                let (w, r) = (f32x4::from_array(lane[0]), f32x4::from_array(lane[1]));
                let (s, c) = w.sin_cos();
                (self.w[i / 4], self.r[i / 4]) = (w, r);
                (self.cr[i / 4], self.ci[i / 4]) = (r * c, r * s);
            }
        }
    }

    fn each(&mut self, mut f: impl FnMut(usize, f32, &mut f32, &mut f32)) {
        let sr = self.sr;
        for q in 0..Q {
            let (mut a, mut b, w) = (self.re[q].to_array(), self.im[q].to_array(), self.w[q].to_array());
            for j in 0..4 {
                let i = q * 4 + j;
                f(i, w[j] * sr / TAU, &mut a[j], &mut b[j]);
            }
            (self.re[q], self.im[q]) = (f32x4::from_array(a), f32x4::from_array(b));
        }
    }

    /// Lets go of the string pulled aside with `force` at `at` metres from the saddle: `soft` is
    /// the frequency above which the flesh rounds the corner off, `side` 0..1 how much of the
    /// pull is along the top.
    pub fn pluck(&mut self, force: f32, at: f32, soft: f32, side: f32) {
        self.awake = true;
        let beta = at / self.length();
        let (up, flat) = ((1.0 - side * side).sqrt(), side);
        let mut sum = 0.0;
        self.each(|i, hz, re, _| {
            let n = Self::number(i);
            let x = hz / soft;
            // the fingertip's width fills the comb's deepest notches a little
            let a = force * (PI * n * beta).sin() / n / (1.0 + x * x).sqrt() * if i < ACROSS { up } else { flat * 0.9 };
            *re += a;
            sum += a;
        });
        self.rest -= sum;
    }

    /// The finger comes down on the string and stops it at a new length (or a held one lets go
    /// and the string is longer): the present shape goes on over the new length, and the blow
    /// adds its own kink at the fret.
    pub fn refret(&mut self, semi: f32, blow: f32, soft: f32) {
        self.awake = true;
        let rho = 2f32.powf((self.semi - semi) / 12.0);
        let mut old = [[0f32; 2]; CARRY];
        let mut pair = [[0f32; 2]; ALONG];
        self.each(|i, _, re, im| {
            if i < CARRY {
                old[i] = [*re, *im];
            } else if i >= ACROSS {
                pair[i - ACROSS] = [*re, *im];
            }
        });
        let carry = |from: &[[f32; 2]], n: f32| {
            let (mut a, mut b) = (0.0, 0.0);
            for (m, x) in from.iter().enumerate() {
                let m = m as f32 + 1.0;
                // overlap of the old shape with the new mode over the shorter of the two lengths
                let k = if rho <= 1.0 { sinc(m * rho - n) - sinc(m * rho + n) } else { (sinc(m - n / rho) - sinc(m + n / rho)) / rho };
                a += k * x[0] * n / (m * rho);
                // the other half of the state is speed, which has no length in it
                b += k * x[1];
            }
            (a, b)
        };
        let touch = self.touch;
        let ring = self.ring;
        self.tune(semi, ring, touch);
        let mut sum = 0.0;
        self.each(|i, hz, re, im| {
            let n = Self::number(i);
            if i >= ACROSS {
                (*re, *im) = if n <= ALONG as f32 { carry(&pair, n) } else { (0.0, 0.0) };
            } else if i < CARRY {
                (*re, *im) = carry(&old, n);
            } else {
                (*re, *im) = (*re * 0.3, *im * 0.3);
            }
            let x = hz / soft;
            let sign = if i & 1 == 0 { 1.0 } else { -1.0 };
            let a = blow * sign / (1.0 + x * x) * if i < ACROSS { 1.0 } else { 0.25 };
            *re += a;
            sum += a;
        });
        self.rest -= sum;
    }

    /// A finger passing a fret while it slides: the short waves lose some of their energy and the
    /// new contact gives the string a small kick.
    pub fn cross(&mut self, kick: f32) {
        let mut sum = 0.0;
        let top = 3500.0;
        self.each(|i, hz, re, im| {
            let k = 1.0 / (1.0 + (hz / 5200.0).powi(2) * 0.5);
            (*re, *im) = (*re * k, *im * k);
            let x = hz / top;
            let a = kick * if i & 1 == 0 { 1.0 } else { -1.0 } / (1.0 + x * x);
            *re += a;
            sum += a;
        });
        self.rest -= sum;
    }

    /// A knock on the box, felt at the bridge by every string.
    pub fn shake(&mut self, g: f32) {
        self.awake = true;
        self.each(|_, hz, _, im| *im += g / (1.0 + (hz / 500.0).powi(2)));
    }

    pub fn length(&self) -> f32 {
        SCALE * 2f32.powf(-self.semi / 12.0)
    }

    /// Runs the string `x.len()` samples, pushed at the bridge by `x`; writes its force to `out`.
    pub fn run(&mut self, x: &[f32], out: &mut [f32; CHUNK]) {
        let mut a = [ZERO; CHUNK];
        let mut e = ZERO;
        for q in 0..Q {
            let (mut re, mut im, cr, ci, g) = (self.re[q], self.im[q], self.cr[q], self.ci[q], self.g[q]);
            for (o, x) in a.iter_mut().zip(x) {
                *o += re;
                (re, im) = (re * cr - im * ci + g * *x, re * ci + im * cr);
            }
            (self.re[q], self.im[q]) = (re, im);
            e += re * re + im * im;
        }
        for (o, a) in out[..x.len()].iter_mut().zip(&a) {
            *o = a.reduce_add() + self.rest;
            self.rest *= self.rest_k;
        }
        self.level = e.reduce_add().sqrt();
        if self.level < 1e-6 && self.rest.abs() < 1e-6 {
            self.hush();
        }
    }

    pub fn hush(&mut self) {
        (self.re, self.im, self.rest, self.level, self.awake) = ([ZERO; Q], [ZERO; Q], 0.0, 0.0, false);
    }
}
