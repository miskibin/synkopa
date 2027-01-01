//! A jet driving a harmonic stack and three damped air resonances.
//! Recompute the pressure and the spectrum every 32 samples and ramp between them.
use super::{
    levels::{LEVELS, VIBRATO},
    params::{Body, N},
};
use std::f32::consts::TAU;

#[derive(Default)]
struct Band {
    x: f32,
    y: f32,
    c: f32,
    s: f32,
    feed: f32,
}
impl Band {
    // Complex rotation has the same decay and noise energy even while changing fingering.
    fn tune(&mut self, freq: f32, width: f32, sr: f32) {
        let r = (-0.5 * TAU * width / sr).exp();
        let (s, c) = (TAU * (freq / sr).min(0.43)).sin_cos();
        self.s = s * r;
        self.c = c * r;
        self.feed = (1.0 - r * r).sqrt();
    }
    fn tick(&mut self, n: f32) -> f32 {
        (self.x, self.y) = (self.c * self.x - self.s * self.y + self.feed * n, self.s * self.x + self.c * self.y);
        self.y
    }
}

#[derive(Default)]
pub(super) struct Voice {
    pub id: u32,
    pub key: u8,
    pub started: u64,
    pub held: bool,
    pub pan: (f32, f32),
    pub velocity: f32,
    pub pitch: f32,
    pub slide: f32,
    pub remaining: u32,
    pub air: f32,
    pub hush: bool,
    players: [Player; 3],
    pub body: Body,
    pub short: f32,
    pub duration: f32,
}

#[derive(Default)]
struct Player {
    rng: u32,
    age: f32,
    note_age: f32,
    phrase_age: f32,
    warm: bool,
    flow: f32,
    ring: Ring,
    step: f32,
    speech_time: f32,
    initial_low: f32,
    initial_high: f32,
    shape: [f32; 16],
    bore: f32,
    air_db: f32,
    depth: f32,
    inflection: f32,
    intent: f32,
    taper: f32,
    released: f32,
    takeover: bool,
    overlap: f32,
    pressure: f32,
    energy: f32,
    flutter: f32,
    vib: f32,
    shade: f32,
    velocity: f32,
    note: f32,
    phase: f32,
    bands: [Band; 3],
    amps: [f32; 16],
    gains: [f32; 2],
    air: f32,
    wind: f32,
    intake: f32,
    finger: f32,
    wander: [f32; 5],
    colour: [f32; 16],
    count: usize,
}

// A change of fingering briefly leaves both sets of modes in the tube.
// Carry the three strongest low modes until the new fingering speaks.
#[derive(Default)]
struct Ring {
    phase: f32,
    step: f32,
    levels: [f32; 3],
    weight: f32,
}
impl Ring {
    fn start(&mut self, phase: f32, amps: &mut [f32; 16]) {
        self.phase = phase;
        self.weight = 1.0;
        for (h, gain) in self.levels.iter_mut().zip(amps) {
            *h = std::mem::take(gain);
        }
    }

    fn fill(&mut self, out: &mut [f32], weight: f32) {
        if self.weight == 0.0 {
            return;
        }
        let (mut s, mut c) = self.phase.sin_cos();
        let (ds, dc) = self.step.sin_cos();
        let dw = (weight - self.weight) / out.len() as f32;
        let [a, b, d] = self.levels;
        for x in out.iter_mut() {
            (s, c) = (s * dc + c * ds, c * dc - s * ds);
            self.weight += dw;
            *x = self.weight * (a * s + b * (c * c - s * s) + d * s * (3.0 - 4.0 * s * s));
        }
        self.phase = (self.phase + self.step * out.len() as f32) % TAU;
        self.weight = weight;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Breath {
    wander: [f32; 5],
    phase: f32,
    age: f32,
    flow: f32,
}
fn random(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    *seed as i32 as f32 * (1.0 / 2147483648.0)
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Voice {
    pub fn breath(&self) -> [Breath; 3] {
        self.players.each_ref().map(|p| Breath { wander: p.wander, phase: p.vib, age: p.phrase_age, flow: p.flow })
    }

    pub fn start(&mut self, seed: u32, breath: Option<[Breath; 3]>) {
        let mut seed = seed;
        for (i, p) in self.players.iter_mut().enumerate() {
            random(&mut seed);
            p.rng = seed ^ (i as u32).wrapping_mul(0x9e3779b9);
            p.shade = random(&mut p.rng);
            p.phase = TAU * random(&mut p.rng);
            p.vib = TAU * random(&mut p.rng);
            p.velocity = self.velocity;
            p.intent = random(&mut p.rng);
            p.inflection = random(&mut p.rng);
            p.note = self.pitch;
            p.finger = 1.0;
            p.age = -[0.0, 0.011, 0.021][i] * (1.0 + 0.45 * p.shade);
            p.gains = [self.pan.0, self.pan.1];
            if let Some(b) = breath {
                p.warm = true;
                p.wander = b[i].wander;
                p.vib = b[i].phase;
                p.phrase_age = b[i].age;
                p.flow = b[i].flow;
            }
        }
    }

    pub fn hand_over(&mut self) {
        for p in &mut self.players {
            p.takeover = true;
        }
    }

    pub fn slur(&mut self) {
        for p in &mut self.players {
            p.ring.start(p.phase, &mut p.amps);
            p.ring.step = p.step;
            p.note = self.pitch;
            p.finger = 0.0;
            p.note_age = 0.0;
            p.intent = random(&mut p.rng);
            p.inflection = random(&mut p.rng);
        }
    }

    pub fn play(&mut self, knobs: &[f32; N], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let step = self.remaining.min(l.len() as u32);
        self.pitch += self.slide * step as f32;
        self.remaining -= step;
        let mix = knobs[10] * 0.01;
        let gain = (1.0 + 1.68 * mix * mix).sqrt().recip();
        let mut sounding = false;
        for (p, side) in self.players.iter_mut().zip([0.0, -1.0, 1.0]) {
            if side != 0.0 && mix < 0.0001 && p.count == 0 {
                p.note = self.pitch;
                continue;
            }
            p.play(
                knobs,
                sr,
                l,
                r,
                self.body,
                self.pitch,
                self.velocity,
                self.pan,
                self.short,
                self.duration,
                self.held,
                self.hush,
                side,
                if side == 0.0 { gain } else { gain * mix },
            );
            sounding |= p.pressure >= 0.0001 || p.intake > 0.00001;
        }
        self.air = self.players[0].air;
        if !self.held && !sounding {
            self.id = 0;
        }
    }
}

impl Player {
    #[allow(clippy::too_many_arguments)]
    fn play(
        &mut self,
        p: &[f32; N],
        sr: f32,
        l: &mut [f32],
        r: &mut [f32],
        body: Body,
        pitch: f32,
        velocity: f32,
        pan: (f32, f32),
        short: f32,
        duration: f32,
        held: bool,
        hush: bool,
        side: f32,
        gain: f32,
    ) {
        let [breath, brightness, vibrato, rate, attack, release, legato, dynamics, _, tune, _, flutter, _] = *p;
        // Bore length relative to C, speech time, edge centre, bandwidth, jet loss and radiation tilt.
        let (offset, speech, edge_hz, width, leak, tilt) = match body {
            Body::Concert => (0.0, 1.0, 3100.0, 1.0, 1.0, 0.0),
            Body::Alto => (-5.0, 1.44, 1550.0, 0.91, 1.29, -5.2),
            Body::Traverso => (2.0, 1.04, 2140.0, 0.54, 1.09, -4.8),
            Body::Piccolo => (12.0, 1.04, 3050.0, 0.91, 1.10, -4.3),
        };
        let n = l.len() as f32;
        let dt = n / sr;
        self.age += dt;
        if self.age <= 0.0 {
            return;
        }
        let follow = |t: f32| 1.0 - (-dt / t).exp();
        let piccolo = body == Body::Piccolo;
        self.velocity += (velocity - self.velocity) * follow(0.048);
        let v = self.velocity;
        self.finger += dt;
        self.note_age += dt;
        self.phrase_age += dt;
        let transition = self.finger / (0.008 * speech + legato * 0.00006);
        let dip = transition * 2.72 * (-transition).exp();
        self.note += (pitch - self.note) * follow(0.00058 + legato * 0.000018 + side.abs() * 0.001);
        let shift = if piccolo { 3.0 } else { 0.0 } - offset;
        let key = self.note + shift;
        let high = smooth((key - 76.0) / 15.0);
        let low = smooth((70.0 - key) / 10.0);
        // Only a new tongue opens the jet. Changing register on a slur
        // must never re-evaluate a previous note's attack.
        if self.speech_time == 0.0 {
            self.initial_low = low * v * v * (1.0 - short);
            self.initial_high = high * high * (1.0 - short);
            self.speech_time = speech
                * attack
                * 0.001
                * (2.47 - 1.64 * v + 0.20 * self.shade + 0.10 * high + 1.32 * self.initial_low + 0.23 * low)
                * (1.0 - 0.56 * short);
            self.speech_time = self.speech_time.min((duration * 0.65).max(0.012));
        }
        let bloom = self.initial_low;
        let upper = if piccolo { smooth((self.note - 80.0) / 17.0) } else { 0.0 };
        // Attack character stays with the tongue, even in a fast slur.
        let time = self.speech_time * if self.warm { 0.72 + 0.20 * self.shade } else { 1.0 };
        let onset = self.age / time;
        let opening = 1.0 - smooth(onset / 1.25);
        let rise = smooth((onset - 0.055) / 0.945);
        let a = rise + 0.61 * self.shade * rise * (1.0 - rise);
        let tongue = self.age / (0.015 * speech * (1.3 - 0.55 * v + 0.34 * self.shade));
        let chiff = tongue * 2.72 * (-tongue).exp() * if self.warm { 0.38 } else { 1.0 };
        // A sustained note begins to yield before lift. A slur can still
        // take over the same pressure. Live keys have no predicted end.
        let tail = (duration * 0.35).min(0.90);
        let ending = smooth((self.note_age - duration + tail) / tail);
        let amount = 0.27 * smooth(duration / 0.55) + 0.51 * smooth((duration - 0.44) / 1.45);
        self.taper += (ending * amount - self.taper) * follow(0.036);
        if held {
            self.pressure = smooth(self.age / 0.013) * (1.0 - 0.23 * self.taper);
            self.energy = a
                * (1.0 - 0.78 * bloom * (1.0 - smooth((self.age - 0.12) / 0.23)))
                * (1.0 - 0.50 * self.initial_high * (1.0 - smooth(self.age / 0.60)));
        } else {
            // Let the jet leave the edge progressively. Turbulence lasts
            // longer than the oscillation, even on a short detached note.
            self.released += dt;
            let fall = (0.062 + release * 0.00043) * (1.0 - 0.29 * short) * (1.0 + 0.12 * self.shade);
            let scale = if hush {
                0.003
            } else if self.takeover {
                // Retire an overtaken jet once the next tongue is sounding.
                self.overlap += dt;
                0.035 - 0.033 * smooth(self.overlap / 0.048)
            } else {
                fall
            };
            // The last oscillations lose support at slightly different
            // pressures. A loose embouchure closes earlier.
            let close = smooth(self.released / ((2.20 + 0.47 * self.intent) * fall));
            self.energy *= 1.0 - follow(scale * (1.22 - 0.78 * close));
            self.pressure *= 1.0 - follow(scale * (1.50 - 0.81 * close));
        }
        // Independent, approximately unit-variance fluctuations in physical time.
        for (x, time) in self.wander.iter_mut().zip([0.019, 0.135, 0.24, 0.34, 0.028]) {
            let k = follow(time);
            *x += (k * (2.0 - k) * 3.0).sqrt() * random(&mut self.rng) - k * *x;
        }
        let [jet, drift, speed, depth, tongue] = self.wander;
        let yielding = smooth(self.released / 0.16);
        // Phrase pressure moves more slowly than a fingering. A short passing
        // note may stay straight, even between two notes with vibrato.
        let settled = smooth(self.finger / 0.18);
        let long = smooth((duration - 0.18) / 0.55);
        let delay = 0.11 + 0.105 * self.intent + 0.10 * (1.0 - v) + 0.06 * high;
        let rise = smooth((self.note_age - delay) / (0.39 + 0.20 * self.inflection));
        let lean = (self.flow - 1.0) * smooth(self.phrase_age / 0.55);
        let expression = (0.93 + 0.26 * self.intent + 0.40 * (v - 0.58) + 0.48 * depth + 0.26 * speed + 1.05 * lean).clamp(0.0, 1.26);
        let wanted = vibrato * 0.01 * long * rise * expression * (1.0 - self.taper * 0.7);
        self.depth += (wanted - self.depth) * follow(0.083);
        let speed = 1.0
            + 0.128 * speed
            + 0.18 * lean
            + 0.039 * self.shade
            + side * 0.033
            + 0.044 * (1.0 - settled)
            + 0.047 * high
            + 0.05 * self.depth;
        self.vib = (self.vib + dt * TAU * rate * speed) % TAU;
        self.flutter = (self.flutter + dt * TAU * (24.0 + 3.1 * tongue + 1.6 * drift)) % TAU;
        let pulse = self.depth * (self.vib.sin() + 0.115 * (2.0 * self.vib + drift).sin());
        let colour = self.depth * (self.vib + 0.72 + 0.6 * self.shade + 0.39 * drift).sin();
        let progress = (self.note_age / duration).min(1.0);
        let support = long * (std::f32::consts::PI * progress).sin();
        let carry = smooth(self.phrase_age / 1.35);
        let aim = 1.0 + 0.29 * support - 0.11 * long * smooth(duration.recip() * 8.0)
            + 0.083 * depth
            + 0.052 * drift
            + 0.038 * carry
            + (0.155 + 0.068 * upper)
                * long
                * (self.note_age * (2.4 + 0.4 * self.inflection) + self.intent).sin()
                * smooth(self.note_age / 0.55)
            + 0.075 * self.inflection * (1.0 - smooth(self.note_age / 0.55))
            - 0.08 * smooth((self.phrase_age - 2.8) / 3.2);
        if self.flow == 0.0 {
            self.flow = 0.92;
        }
        self.flow += (aim - self.flow) * follow(0.095);
        let arch = self.flow;
        let roll = flutter * 0.01 * (self.flutter.sin() + 0.17 * tongue);
        let swell = 1.0 + (0.29 - 0.095 * high + 0.054 * upper) * pulse + 0.46 * roll + 0.026 * jet;
        let strength = (0.68 + (v - 0.68) * dynamics * 0.011).clamp(0.035, 1.1);
        let high_gain = if piccolo { 1.0 - 0.59 * smooth((self.note - 80.0) / 14.0) } else { 1.0 };
        let accent = 1.0 + 0.14 * self.shade * opening - 0.11 * low * short * (1.0 - smooth((v - 0.7) / 0.28));
        let level = accent
            * high_gain
            * strength
            * swell.clamp(0.1, 1.56)
            * arch
            * (1.0 - (0.07 + 0.04 * self.intent) * dip)
            * (1.0 - 0.63 * self.taper);
        self.air = self.pressure * level / (1.0 - 0.31 * self.taper);
        let cents = tune
            + (24.0 - 10.0 * high) * pulse
            + (2.36 + 0.97 * upper) * drift
            + 4.5 * (arch - 1.0)
            + (1.05 + opening * 3.3 + 0.8 * high + 0.83 * upper) * jet
            + 2.3 * self.shade
            + side * 7.0
            - (15.0 + 32.0 * bloom - 8.0 * v + 10.0 * self.shade) * (1.0 - a)
            - 18.0 * (1.0 - self.pressure)
            + yielding * (5.0 * jet + 6.5 * self.intent + 3.0 * drift)
            + 4.0 * self.taper;
        let f = (440.0 * ((self.note - 69.0 + cents / 100.0) / 12.0).exp2()).min(sr * 0.38);
        let i = LEVELS.partition_point(|row| row.0 < key).clamp(1, LEVELS.len() - 1);
        let (lo, s0, l0) = &LEVELS[i - 1];
        let (hi, s1, l1) = &LEVELS[i];
        let t = ((key - lo) / (hi - lo)).clamp(0.0, 1.0);
        let effort = v + 0.52 * (arch - 1.0) + 0.08 * pulse - 0.16 * self.taper;
        let drive = ((effort - 0.26) * 1.48).clamp(0.0, 1.0);
        let singing = (vibrato * 0.017).min(0.90)
            * smooth((v - 0.30) * 2.5)
            * smooth(self.age / 0.18)
            * (1.0 - (if body == Body::Alto { 0.55 } else { 0.76 }) * low)
            * (0.42 + 0.58 * long);
        let upward = smooth((f / self.bore.max(1.0) - 1.0) * 2.5);
        let travel = if self.bore == 0.0 { 1.0 } else { follow(0.009 + 0.046 * (1.0 - settled)) };
        self.bore += travel * (f - self.bore);
        let db_at = |j: usize| {
            let soft = s0[j] + t * (s1[j] - s0[j]);
            let loud = l0[j] + t * (l1[j] - l0[j]);
            // The low register brightens as the air column fills.
            let growth = smooth((self.age - time * 0.65) / (time * 1.35));
            let db = soft + (loud - soft) * drive * (1.0 - 0.44 * bloom * (1.0 - growth));
            let sung = VIBRATO[i - 1][j] + (VIBRATO[i][j] - VIBRATO[i - 1][j]) * t;
            db + (sung - db) * singing
        };
        let mut target = [0.0; 16];
        let mut power = 0.0;
        let count = ((sr * 0.48).min(11600.0) / f).ceil().clamp(1.0, 16.0) as usize;
        let lip = 0.16 * (brightness - 54.0)
            + 9.0 * (v - 0.62) * (1.0 - smooth((v - 0.78) / 0.2))
            + 8.0 * (arch - 1.0)
            + 0.87 * self.shade
            + 8.6 * colour
            + 2.6 * roll
            + 0.6 * jet
            + low * (0.78 * depth + 0.69 * drift)
            - 4.2 * opening
            - (if body == Body::Alto { 0.7 } else { 3.7 }) * low * (1.0 - smooth((v - 0.70) / 0.28))
            - 4.0 * self.taper;
        let k = follow(0.036);
        let fast = follow(0.003);
        let motion = (k * (2.0 - k) * 3.0).sqrt();
        for (j, h) in target.iter_mut().enumerate().take(count) {
            let order = (j + 1) as f32;
            self.colour[j] += motion * random(&mut self.rng) - k * self.colour[j];
            let mut db = self.colour[j] * (0.27 + 0.21 * order + yielding + low * 0.33);
            if j > 0 {
                db += db_at(j - 1) + lip * (0.78 + 0.06 * order) + tilt * order.log2()
                    - (1.0 - self.pressure) * order * 3.8
                    - (1.0 - a) * 4.0;
                // Keep the low pipe soft until the player leans into the note.
                let middle = 1.0 - low - high;
                db += match body {
                    Body::Concert => {
                        let light = 1.0 - smooth((v - 0.72) / 0.25);
                        if j <= 2 {
                            ((1.0 + 2.6 * long) * middle - 3.4 * low) * light
                        } else {
                            2.1 * light
                        }
                    }
                    Body::Alto => {
                        if j == 2 {
                            -3.6 * low
                        } else {
                            0.0
                        }
                    }
                    Body::Traverso => {
                        if j % 2 == 1 {
                            -7.2
                        } else {
                            3.0 * middle
                        }
                    }
                    Body::Piccolo => 2.3 * high - 4.5 * opening - 6.4 * low - 1.8 * middle + upper * (2.5 * drift + 1.5 * jet),
                };
            }
            let amplitude = (db / 6.0206).exp2();
            // Do not move a strong low mode bodily into a much higher band.
            // Lose the excess while the previous note is still ringing.
            let lose = if j >= 2 && amplitude < self.shape[j] { upward * (1.0 - settled) } else { 0.0 };
            self.shape[j] += (amplitude - self.shape[j]) * (travel + lose * (fast - travel));
            *h = self.shape[j] * smooth((0.48 - f * order / sr) * 14.0) * smooth((11600.0 - f * order) / 1600.0);
            power += *h * *h;
        }
        let transfer = smooth(self.finger / (0.010 + legato * (0.00018 + 0.00007 * self.inflection)));
        let mut ring = [0.0; super::CHUNK];
        self.ring.fill(&mut ring[..l.len()], (1.0 - transfer).sqrt());
        let amp = transfer.sqrt() * gain * level * self.energy / power.max(0.001).sqrt();
        for a in target.iter_mut().take(count) {
            *a *= amp;
        }
        self.air_db += (db_at(15) - self.air_db) * travel;
        let turbulence = (self.air_db / 6.0206).exp2();
        let close = breath * 0.014;
        let air = close * (1.0 + 0.31 * upper) * (0.012 + 1.06 * turbulence) * (1.41 - 0.46 * v + 0.21 * low);
        let wind = (1.0 - 0.29 * low * short)
            * gain
            * self.air
            * leak
            * (air * (0.46 + 0.54 * a) * (1.12 + (0.15 + 0.07 * yielding) * jet + 0.17 * high + 0.09 * drift + 0.12 * self.shade)
                + close * (0.019 + 0.009 * self.shade) * chiff
                + close * (0.007 + 0.004 * self.inflection) * dip
                + 0.0005 * flutter);
        // A little reverse flow after a long breath. It never delays a
        // live attack. The next player takes over even during the intake.
        let rest = self.released - 0.21 - 0.055 * self.shade;
        let inhale = if self.takeover || hush {
            0.0
        } else {
            smooth((self.phrase_age - self.released - 0.9) / 1.4) * smooth(rest / 0.095) * (1.0 - smooth((rest - 0.10) / 0.19))
        };
        let intake = gain * close * inhale * (0.0024 + 0.00055 * drift);
        let di = (intake - self.intake) / n;
        let dw = (wind - self.wind) / n;
        let place = 0.35 * side + 0.026 * depth + 0.012 * drift;
        let pan = [pan.0 * (1.0 - place), pan.1 * (1.0 + place)];
        let dg = [(pan[0] - self.gains[0]) / n, (pan[1] - self.gains[1]) / n];
        let w = TAU * f / sr;
        self.step = w;
        let (ds, dc) = w.sin_cos();
        let (mut s, mut c) = self.phase.sin_cos();
        self.phase = (self.phase + n * w) % TAU;
        let [tube, edge, hiss] = &mut self.bands;
        let f = self.bore;
        let bore_key = 69.0 + 12.0 * (f / 440.0).log2() + shift;
        let low = smooth((70.0 - bore_key) / 10.0);
        let high = smooth((bore_key - 76.0) / 15.0);
        tube.tune(f * (1.0 + 0.32 * low * v), (0.14 * f + 28.0) * width * (1.0 - 0.43 * upper), sr);
        edge.tune(f * (2.0 + 0.08 * width + 1.6 * low * v - 1.06 * high), (0.37 * f + 75.0) * width, sr);
        hiss.tune(edge_hz + f * 0.42, 1370.0 * width, sr);
        // More of the air escapes close to the fundamental on the
        // large bore and at the top of the piccolo.
        let focus = if body == Body::Alto { 1.0 } else { upper };
        let core = 0.92 + 0.29 * focus;
        let edge_gain = 0.74 - 0.16 * focus;
        let jet_gain = 0.49 + 0.15 * low * v - 0.21 * focus;
        let size = count.max(self.count);
        let delta: [f32; 16] = std::array::from_fn(|j| (target[j] - self.amps[j]) / n);
        // Fixed quadrants distribute the partials around the cycle.
        let phases = [0, 1, 0, 2, 3, 2, 2, 1, 0, 3, 0, 1, 3, 1, 2, 3];
        for ((x, y), residual) in l.iter_mut().zip(r).zip(ring) {
            (s, c) = (s * dc + c * ds, c * dc - s * ds);
            let (mut a, mut b) = (s, c);
            let mut tone = 0.0;
            for j in 0..size {
                self.amps[j] += delta[j];
                tone += self.amps[j]
                    * match phases[j] {
                        0 => a,
                        1 => b,
                        2 => -a,
                        _ => -b,
                    };
                (a, b) = (a * c + b * s, b * c - a * s);
            }
            let noise = random(&mut self.rng);
            let lip_air = hiss.tick(noise);
            let resonant = core * tube.tick(noise) + edge_gain * edge.tick(noise) + jet_gain * lip_air;
            self.wind += dw;
            self.intake += di;
            let sample = tone + residual + self.intake * lip_air + self.wind * resonant * (1.0 + 0.57 * s);
            self.gains[0] += dg[0];
            self.gains[1] += dg[1];
            *x += self.gains[0] * sample;
            *y += self.gains[1] * sample;
        }
        self.gains = pan;
        self.wind = wind;
        self.intake = intake;
        self.amps = target;
        self.count = if gain < 0.0001 { 0 } else { count };
    }
}
