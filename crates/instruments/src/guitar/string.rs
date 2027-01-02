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
// Force transmitted through the neck relative to the saddle.
const NECK: f32 = 0.186;
fn support_gain(i: usize) -> f32 {
    if i >= ACROSS {
        1.0
    } else if i & 1 == 0 {
        1.0 + NECK
    } else {
        1.0 - NECK
    }
}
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

/// Measured on the notes of a concert classical guitar, low string first.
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
            let u = (rng.signed() * 0.5 + 0.5).clamp(0.02, 0.98);
            (f, q * 1.2, -u.ln() * (0.35 + 0.35 * f * 1e-3).min(1.6) * 2.2)
        })
        .collect();
    (0..(TOP / GRID) as usize + 2)
        .map(|i| {
            let hz = (i as f32 * GRID).max(20.0);
            let big = [(106.0, 12.0, 1.9), (224.0, 15.0, 4.1), (410.0, 14.0, 1.5)];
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
    pad: super::contact::Pad,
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
    /// Coupling rate between polarization pairs in radians per second.
    couple: [f32x4; ALONG / 4],
    /// Sounding pitch, semitones above the open string (follows slides, bends, vibrato).
    pub semi: f32,
    tuned: f32,
    pub ring: f32,
    touch: Touch,
    /// The rest position the string is let back to after a pluck, and its fall per sample.
    rest: f32,
    rest_side: f32,
    rest_k: f32,
    transient: f32,
    thumbnail: f32,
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
            pad: super::contact::Pad::default(),
            eat,
            sr,
            re: [ZERO; Q],
            im: [ZERO; Q],
            cr: [ZERO; Q],
            ci: [ZERO; Q],
            w: [ZERO; Q],
            r: [ZERO; Q],
            full: f32::NAN,
            couple: [ZERO; ALONG / 4],
            semi: 0.0,
            tuned: f32::NAN,
            ring: 1.0,
            touch: Touch::default(),
            rest: 0.0,
            rest_side: 0.0,
            transient: 0.,
            thumbnail: 0.,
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
        let stop = 1.0 + 0.008 * semi.max(0.0);
        let [l0, l1, l2] = self.make.loss;
        let top = (self.sr * 0.45).min(TOP);
        // The lowest string modes shed energy faster on the long bass strings.
        let bass = ((171.0 - f0) / 55.0).clamp(0.0, 1.0);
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
                if along { hz + 0.62 * uneven * (1.0 + 0.5 * k).min(6.0) } else { hz + (pull * self.make.grip / TAU).clamp(-1.2, 1.2) };
            let k = hz * 1e-3;
            let own = (l0 + 0.7 / (n * n) + (l1 * k + l2 * k * k) * 0.75) * stop;
            let body = eat * self.make.grip * if along { 0.037 } else { 1.19 };
            // Internal friction between the winding and the core.
            let wrap = if self.make.winding > 0.0 { 1.8 * k / (0.32 + k) } else { 0.0 };
            let wood = 1.0 / (1.0 + ((hz - 236.0) / 136.0).powi(2));
            let mut loss = (own + body + wrap + 3.25 * bass / n) * (1.0 - 0.32 * wood) / ring;
            let short = ((f0 - 315.) / 265.).clamp(0., 1.);
            loss += short * (if along { 1.14 } else { 3.04 }) / (1.0 + 0.38 * (n - 1.0).powi(2));
            if along {
                // In-plane bending radiates weakly at low frequencies.
                let band = (n - 1.0).clamp(0.0, 1.0) / (1.0 + (k / 2.5).powi(4));
                loss *= 1.0 - 0.48 * band;
            }
            // Higher partials lose energy at the ends of the string in both planes.
            // Keep the fundamental clear of this extra damping on the high frets.
            if n > 1.0 {
                let k2 = k * k;
                loss += 14.0 * k2 / (k2 + 4.2) / ring;
            }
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
            if i < ALONG {
                let mut c = self.couple[i / 4].to_array();
                c[i % 4] = if dead { 0.0 } else { (1.8 + 1.9 * eat.min(4.0)) * (0.78 + 0.22 * uneven) };
                self.couple[i / 4] = c.into();
            }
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

    /// Begin a stroke against the current modal state. The pad supplies
    /// the impulse train and retreats over the nail edge during run().
    #[allow(clippy::too_many_arguments)]
    pub fn catch(
        &mut self,
        clearance: f32,
        force: f32,
        at: f32,
        side: f32,
        hardness: f32,
        thumbnail: f32,
        samples: u32,
        angle: f32,
        speed: f32,
        noise: f32,
    ) {
        self.awake = true;
        let length = self.length();
        let beta = (at / length).clamp(0.045, 0.972);
        self.transient = 1.0;
        self.thumbnail = thumbnail;
        self.pad.start(
            &self.w,
            self.sr,
            self.hz(),
            length,
            beta,
            1.52 * force.max(0.0),
            side,
            hardness,
            samples,
            angle,
            speed,
            self.make.winding,
            noise,
            clearance,
        );
    }

    pub(super) fn approach(&mut self, amount: f32) {
        self.pad.approach(amount);
    }
    pub fn plant(&mut self, at: f32, samples: u32, weight: f32, noise: f32) {
        self.catch(1.0, 0.44 + 0.24 * weight, at, 0.35, 0.0, 0.0, samples, weight - 0.5, 0.0, noise);
        self.pad.rest(weight);
    }

    /// Faint residual displacement on lifting a stopped note.
    /// Lets go of the string pulled aside with `force` at `at` metres from the saddle: `soft` is
    /// the frequency above which the flesh rounds the corner off, `side` 0..1 how much of the
    /// pull is along the top.
    pub fn pluck(&mut self, force: f32, at: f32, soft: f32, side: f32) {
        self.awake = true;
        let beta = at / self.length();
        let mut tangential = 0.0;
        let (up, flat) = ((1.0 - side * side).sqrt(), side);
        let mut sum = 0.0;
        self.each(|i, hz, re, im| {
            let n = Self::number(i);
            let x = hz / soft;
            let beta = if i < ACROSS { beta } else { beta * 0.93 };
            // the fingertip's width fills the comb's deepest notches a little
            let shape = if n < 1.5 {
                1.12
            } else if n < 4.5 {
                0.89
            } else {
                1.0
            };
            let corner = 0.8 * (PI * n * beta).sin() + 0.2 * (PI * n * (beta + 0.034)).sin();
            let a = force * shape * corner / n / (1.0 + x * x).sqrt() * if i < ACROSS { up } else { flat * 0.49 };
            let angle = if i < ACROSS { 0.0 } else { 0.37 + hz * 0.00052 };
            let a = a * (1.0 + 0.63 * hz / (hz + 3300.0));
            *im += a * angle.sin();
            let a = a * angle.cos();
            *re += a;
            if i < ACROSS {
                sum += a * support_gain(i)
            } else {
                tangential += a
            }
        });
        self.rest -= sum;
        self.rest_side -= tangential;
    }

    /// The finger comes down on the string and stops it at a new length (or a held one lets go
    /// and the string is longer): the present shape goes on over the new length, and the blow
    /// adds its own kink at the fret.
    pub fn refret(&mut self, semi: f32, blow: f32, soft: f32) {
        self.stop(semi, blow, soft, false);
    }

    pub(super) fn stop(&mut self, semi: f32, blow: f32, soft: f32, slur: bool) {
        self.awake = true;
        let rho = 2f32.powf((self.semi - semi) / 12.0);
        let mut old = [[0f32; 2]; CARRY];
        let mut pair = [[0f32; 2]; ALONG];
        // Project the old anchored shape after bringing the new fret
        // down to zero displacement. An abrupt cut leaves a step there.
        let mut end = [0.; 2];
        let mut before = [0.; 2];
        self.each(|i, _, re, im| {
            let j = (i >= ACROSS) as usize;
            before[j] += *re * support_gain(i);
            if rho < 1.0 && !(CARRY..ACROSS).contains(&i) {
                let w = PI * Self::number(i) * rho;
                end[j] += 2.0 * w.sin() / w * *re;
            }
            if i < CARRY {
                old[i] = [*re, *im];
            } else if i >= ACROSS {
                pair[i - ACROSS] = [*re, *im];
            }
        });
        if slur {
            end = end.map(|x| x * 0.78);
        }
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
        let mut sum = [0.0; 2];
        self.each(|i, hz, re, im| {
            let n = Self::number(i);
            if i >= ACROSS {
                (*re, *im) = carry(&pair, n);
            } else if i < CARRY {
                (*re, *im) = carry(&old, n);
            } else {
                (*re, *im) = (*re * 0.3, *im * 0.3);
            }
            let j = (i >= ACROSS) as usize;
            if !(CARRY..ACROSS).contains(&i) {
                *re -= end[j] * if i & 1 == 0 { 1.0 } else { -1.0 };
            }
            // The new boundary forms over a finite part of the pad.
            // A sharp cut through a moving string would otherwise fold a
            // displacement step into the highest modes.
            let keep = 1.0 / (1.0 + (hz / if slur { 2390.0 } else { 2700.0 }).powi(4));
            *re *= keep;
            *im *= keep;
            before[j] -= *re * support_gain(i);
            let x = hz / soft;
            let sign = if i & 1 == 0 { 1.0 } else { -1.0 };
            let a = blow * sign / (1.0 + x * x) * if i < ACROSS { 1.0 } else { 0.25 };
            *re += a;
            sum[(i >= ACROSS) as usize] += a * support_gain(i);
        });
        if slur {
            // The fingertip yields during impact. Leave some motion
            // in the long wave even when the hammer opposes its phase.
            if blow > 0.0 {
                let mut v = self.im[0].to_array();
                v[0] += (blow * 2.0).copysign(v[0]);
                self.im[0] = v.into();
            }
            before = before.map(|a| a * 0.64);
        }
        self.rest += before[0] - sum[0];
        self.rest_side += before[1] - sum[1];
    }

    /// A finger passing a fret while it slides: the short waves lose some of their energy and the
    /// new contact gives the string a small kick.
    pub fn cross(&mut self, kick: f32) {
        self.cross_fret(kick, false);
    }

    pub(super) fn cross_fret(&mut self, kick: f32, seat: bool) {
        let mut sum = [0.0; 2];
        let wound = self.make.winding > 0.0;
        let top = if wound { 1490.0 } else { 2550.0 };
        self.each(|i, hz, re, im| {
            let n = Self::number(i);
            let k = 0.962 / (1.0 + (hz / 4100.0).powi(2) + 0.008 * (n - 1.0).min(4.0));
            let old = *re;
            (*re, *im) = (*re * k, *im * k);
            // The broad contact excites both planes. The moving stop
            // deflects the long wave, without severing it at each crown.
            let sign = if i & 1 == 0 { 1.0 } else { -1.0 };
            let strength = if wound { 1.24 } else { 1.0 };
            let a = kick * strength / (1.0 + (hz / top).powi(2));
            if n == 1.0 {
                // Pressure comes back as the fingertip seats on the target.
                let weight = if seat {
                    5.2
                } else if wound {
                    1.4
                } else {
                    0.78
                };
                let impulse = a * weight * if i < ACROSS { 1.0 } else { 0.45 };
                *im += impulse.copysign(*im) * impulse / (im.abs() + impulse.abs() + 1e-10);
            } else {
                *re += sign * a * if i < ACROSS { 1.0 } else { 0.47 };
            }
            sum[(i >= ACROSS) as usize] += (*re - old) * support_gain(i);
        });
        self.rest -= sum[0];
        self.rest_side -= sum[1];
    }

    // The saddle's initial displacement drives the lowest four modes
    // around the plate resonance, even before a shared harmonic builds up.
    pub(super) fn bridge_pulse(&mut self, amount: f32) {
        self.awake = true;
        let f = self.w[0] * (self.sr / (TAU * 250.0));
        self.im[0] += f * amount / (f32x4::ONE + f * f * f * f);
    }

    /// A knock on the box, felt at the bridge by every string.
    pub fn shake(&mut self, g: f32) {
        self.awake = true;
        self.each(|_, hz, _, im| *im += g / (1.0 + (hz / 500.0).powi(2)));
    }

    pub fn length(&self) -> f32 {
        SCALE * 2f32.powf(-self.semi / 12.0)
    }

    // Apply the bridge interaction to slowly changing complex amplitudes.
    // The intrinsic rotations stay at audio rate. The beat frequencies and
    // energy transfer rates are small relative to 1 / chunk duration.
    pub fn exchange(&mut self, dt: f32, strength: f32) {
        if !self.awake {
            return;
        }
        for q in 0..ALONG / 4 {
            let j = q + ACROSS / 4;
            let (x, y, u, v) = (self.re[q], self.im[q], self.re[j], self.im[j]);
            // Lossless exchange between the two vibration planes. Keep
            // the quadratic term (rotation error is fourth order).
            // A loaded saddle turns the motion most just after the
            // stroke. The coupling settles as the string rings.
            let s = self.couple[q] * (dt * strength * (1.0 + 3.4 * self.transient));
            let c = f32x4::ONE - s * s * 0.5;
            self.re[q] = c * x - s * v;
            self.im[q] = c * y + s * u;
            self.re[j] = c * u - s * y;
            self.im[j] = c * v + s * x;
        }
    }

    // Only nearby modes can drive the same bridge resonance coherently.
    // The common motion loses energy to the top, the difference does not.
    pub fn answer(&mut self, other: &mut Self, dt: f32, strength: f32) {
        if !(self.awake || other.awake) {
            return;
        }
        let mut i = 0;
        let mut j = 0;
        const LIMIT: usize = 16;
        while i < LIMIT && j < LIMIT {
            let a = self.w[i / 4].to_array()[i % 4];
            let b = other.w[j / 4].to_array()[j % 4];
            let gap = (a - b) * (self.sr / TAU);
            if gap.abs() < 16.0 {
                let base = dt * strength * (1.0 - (gap / 16.0).powi(2));
                let g = 0.88 * base;
                let k = 1.84 * base;
                // Trapezoidal integration of -(g+ik) times the sum.
                let norm = (1.0 + g) * (1.0 + g) + k * k;
                let (d, l) = ((g + g * g + k * k) / norm, k / norm);
                let mut x = self.re[i / 4].to_array();
                let mut y = self.im[i / 4].to_array();
                let mut u = other.re[j / 4].to_array();
                let mut v = other.im[j / 4].to_array();
                let (r, s) = (x[i % 4] + u[j % 4], y[i % 4] + v[j % 4]);
                let (dr, ds) = (l * s - d * r, -d * s - l * r);
                x[i % 4] += dr;
                y[i % 4] += ds;
                u[j % 4] += dr;
                v[j % 4] += ds;
                self.re[i / 4] = x.into();
                self.im[i / 4] = y.into();
                other.re[j / 4] = u.into();
                other.im[j / 4] = v.into();
                if dr.abs() + ds.abs() > 1e-8 {
                    self.awake = true;
                    other.awake = true;
                }
            }
            if gap <= 0.0 {
                i += 1
            } else {
                j += 1
            }
        }
    }

    fn settle(&mut self, dt: f32) {
        // Nonlinear loss at the bridge. The normal component sheds
        // energy rapidly when moving strongly. The sideways tail remains.
        for q in 0..8 {
            let a = self.re[q];
            let b = self.im[q];
            let n = f32x4::from_array([1., 2., 3., 4.]) + f32x4::splat(4.0 * q as f32);
            let e = (a * a + b * b) * n * n;
            let rate = (e / (e + f32x4::splat(0.18))) * (f32x4::splat(0.69) + (n - f32x4::ONE) * 0.49);
            let g = f32x4::ONE / (f32x4::ONE + rate * dt);
            self.re[q] = a * g;
            self.im[q] = b * g;
        }
    }

    // At an oblique saddle the fast-radiating direction is a mixture
    // of both planes. Lose the common projection and keep the orthogonal
    // residual. The motion turns toward this quieter plane as it rings.
    fn polar_loss(&mut self, dt: f32) {
        self.transient *= (-dt * 9.1).exp();
        let tilt = if self.make.winding > 0.0 { 0.31 } else { -0.42 };
        for q in 0..ALONG / 4 {
            let j = q + ACROSS / 4;
            let n = f32x4::from_array([1., 2., 3., 4.]) + f32x4::splat(q as f32 * 4.0);
            let rate = (n - f32x4::ONE) * (0.055 + 1.75 * self.transient);
            let k = rate * dt / (f32x4::ONE + rate * (dt * (1.0 + tilt * tilt)));
            let a = (self.re[q] + self.re[j] * tilt) * k;
            let b = (self.im[q] + self.im[j] * tilt) * k;
            self.re[q] -= a;
            self.im[q] -= b;
            self.re[j] -= a * tilt;
            self.im[j] -= b * tilt;
        }
    }

    /// Use sample order during contact, then rotate each bank over the
    /// block. Sum the squared low-mode slopes for a tension proxy.
    pub fn run(&mut self, m: usize, out: &mut [f32; CHUNK], side: &mut [f32; CHUNK], local: &mut [f32; CHUNK], tension: &mut [f32; CHUNK]) {
        self.settle(m as f32 / self.sr);
        self.polar_loss(m as f32 / self.sr);
        // At the nut or fret the even modes pull in the opposite
        // direction. Account for both supports during the moving stroke.
        let alternate = f32x4::from_array([1., -1., 1., -1.]);

        // Broad soundboard motion driven by the longest wave of
        // a short string. Keep its pressure separate from the nail.
        let hz = self.hz();
        let plate = ((hz - 400.0) / 180.0).clamp(0., 1.);
        let fundamental = |re: f32x4, im: f32x4| plate * (re.to_array()[0] * 0.44 + im.to_array()[0] * 3.1);
        // Project in-plane motion onto a broad soundboard response.
        // Leave out the fundamental. As energy changes planes, these
        // partials can emerge after the finger has left the string.
        // On wound strings the edge of the thumb excites a wider band
        // above the plate resonance. Carry this through the same modes
        // as the note, so the colour follows the fret and dies with it.
        let wound = self.make.winding > 0.0;
        // Below the main plate resonance more of the sound comes from
        // the octave and twelfth. Weight the bridge drive only, leaving
        // the actual vibration available to the finger and other strings.
        let bass = ((174.0 - hz) / 46.0).clamp(0., 1.);
        let load = f32x4::ONE + f32x4::from_array([-0.16, 1.08, 0.87, 0.]) * bass;
        let edge = (0.6 + 17.0 * self.thumbnail) * self.transient;
        let khz = hz * 0.001;
        let mut partials = [ZERO; 6];
        let partials = &mut partials[..if wound { 6 } else { 4 }];
        for (q, k) in partials.iter_mut().enumerate() {
            let n = f32x4::from_array([1., 2., 3., 4.]) + f32x4::splat(q as f32 * 4.);
            let f = n * khz;
            let d = (f - f32x4::splat(1.63)) * 2.35;
            let harmonic = (n - f32x4::ONE).min(f32x4::ONE);
            let peak = harmonic / (f32x4::ONE + d * d);
            if !wound {
                *k = peak * (4.0 - 2.0 * plate);
                continue;
            }
            let upper = (f - f32x4::splat(3.35)) * 0.95;
            let roll = f * f / (f * f + f32x4::splat(5.5));
            // The lower partials remain audible as the sharper edge fades.
            let low = (f - f32x4::splat(0.60)) * 5.25;
            let warmth = f32x4::splat(3.2) / (f32x4::ONE + low * low);
            *k = peak * 1.05 + harmonic * (warmth + roll * edge / (f32x4::ONE + upper * upper));
        }
        if self.pad.active() {
            for i in 0..m {
                local[i] += fundamental(self.re[0], self.im[0]);
                let rub = self.pad.interact(&self.re, &mut self.im);
                let mut sum = [ZERO; 2];
                for q in 0..Q {
                    let (a, b) = (self.re[q], self.im[q]);
                    sum[(q >= ACROSS / 4) as usize] += if q == 0 { a * load } else { a };
                    if (ACROSS / 4..ACROSS / 4 + partials.len()).contains(&q) {
                        local[i] += (partials[q - ACROSS / 4] * b).reduce_add();
                    }
                    if q < 3 || q == ACROSS / 4 {
                        tension[i] += (a * a).reduce_add();
                    }
                    self.re[q] = a * self.cr[q] - b * self.ci[q];
                    self.im[q] = a * self.ci[q] + b * self.cr[q];
                }
                out[i] = sum[0].reduce_add()
                    + (sum[0] * alternate).reduce_add() * NECK
                    + self.rest
                    + 0.095 * rub
                    + (0.27 - 0.12 * ((self.make.key as f32 + self.semi - 60.) * 0.075).clamp(0., 1.)) * self.pad.palm;
                local[i] += rub;
                side[i] += sum[1].reduce_add() + self.rest_side;
                self.rest *= self.rest_k;
                self.rest_side *= self.rest_k;
            }
            let mut energy = ZERO;
            for q in 0..Q {
                energy += self.re[q] * self.re[q] + self.im[q] * self.im[q];
            }
            self.level = energy.reduce_add().sqrt();
            return;
        }
        let mut sum = [[ZERO; CHUNK]; 2];
        let mut e = ZERO;
        for q in 0..Q {
            let (mut re, mut im, cr, ci) = (self.re[q], self.im[q], self.cr[q], self.ci[q]);
            for (i, o) in sum[(q >= ACROSS / 4) as usize][..m].iter_mut().enumerate() {
                if q < 3 || q == ACROSS / 4 {
                    tension[i] += (re * re).reduce_add();
                }
                if q == 0 {
                    local[i] += fundamental(re, im);
                }
                if (ACROSS / 4..ACROSS / 4 + partials.len()).contains(&q) {
                    local[i] += (partials[q - ACROSS / 4] * im).reduce_add();
                }
                *o += if q == 0 { re * load } else { re };
                (re, im) = (re * cr - im * ci, re * ci + im * cr);
            }
            (self.re[q], self.im[q]) = (re, im);
            e += re * re + im * im;
        }
        for i in 0..m {
            out[i] = sum[0][i].reduce_add() + (sum[0][i] * alternate).reduce_add() * NECK + self.rest;
            side[i] += sum[1][i].reduce_add() + self.rest_side;
            self.rest_side *= self.rest_k;
            self.rest *= self.rest_k;
        }
        self.level = e.reduce_add().sqrt();
        if self.level < 1e-6 && self.rest.abs() < 1e-6 && self.rest_side.abs() < 1e-6 {
            self.hush();
        }
    }

    pub fn hush(&mut self) {
        self.transient = 0.0;
        self.thumbnail = 0.0;
        self.pad = super::contact::Pad::default();
        self.rest_side = 0.0;
        (self.re, self.im, self.rest, self.level, self.awake) = ([ZERO; Q], [ZERO; Q], 0.0, 0.0, false);
    }
}
