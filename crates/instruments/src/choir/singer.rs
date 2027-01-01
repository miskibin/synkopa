//! One singer: where the voice is (pitch, vowel, strength) and the pulses of the vocal folds that
//! come of it. Every pulse excites the mouth's response ([`super::table::Shapes`]) once.

use super::simd;
use super::table::{low_voice, Rush, Shapes, FRONT, HUM, LAYERS, OPEN, REGS, REG_KEYS};
use super::words::{Mouth, Phone, Sung, Talk};

/// Seconds of a breath between two phrases, and its strength against the air of a sung note.
const DRAW: f32 = 0.45;
/// Consonants of a section against a soloist's, dB: many do not fall together, and are softened.
const MANY: f32 = 2.0;
/// Seconds from the first consonant that leads to a note until that note, at most.
const LED: f32 = 0.5;
/// Quickness of a singer told to stop at once.
const HUSH: f32 = 20.0;
const INHALE: f32 = 5.0;

/// Where a held vowel never stands still: middle (Hz), width (octaves) and movement (dB), as the
/// sustained notes of trained singers show it.
const LIFE: [(f32, f32, f32); 6] =
    [(620.0, 0.8, 1.2), (1250.0, 0.7, 1.9), (2100.0, 0.6, 1.9), (3000.0, 0.5, 2.4), (4100.0, 0.5, 2.2), (7000.0, 1.0, 2.3)];

pub struct Rng(pub u32);

impl Rng {
    /// −1..1, even.
    pub fn draw(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 * (1.0 / 2_147_483_648.0)
    }
    /// About normal, variance 1.
    pub fn normal(&mut self) -> f32 {
        (self.draw() + self.draw() + self.draw()) * 1.0
    }
}

/// A random walk that returns to 0 (variance 1), for everything a body does not hold still.
#[derive(Clone, Copy, Default)]
pub struct Wander(f32, f32);

impl Wander {
    pub fn step(&mut self, dt: f32, tau: f32, r: &mut Rng) -> f32 {
        let a = (-dt / tau).exp();
        self.0 = self.0 * a + (1.0 - a * a).sqrt() * r.normal();
        // muscles have mass: the way is smooth, without the walk's own rustle
        self.1 += (self.0 - self.1) * (1.0 - (-3.0 * dt / tau).exp());
        self.1 * 1.15
    }
}

/// What the whole choir is asked for, in the units the singers use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direct {
    /// Place on the plane of the vowels, 0..1: tongue back to front, mouth closed to open.
    pub vowel: [f32; 2],
    /// Lips closing on the vowel, 0..1 = humming.
    pub hum: f32,
    /// Added to a note's strength, −1..1.
    pub swell: f32,
    /// Peak vibrato, cents.
    pub vibrato: f32,
    /// How far singers stray in pitch and time, 1 = a trained choir.
    pub human: f32,
    /// Air in the voice, amplitude (1 = as measured).
    pub breath: f32,
    /// Seconds.
    pub attack: f32,
    pub release: f32,
    /// Semitones, tuning and bend.
    pub tune: f32,
    /// Speed of a slide between two notes, 1 = as sung.
    pub glide: f32,
    /// How loud the breath between two phrases is, amplitude (0 = none).
    pub inhale: f32,
    /// How much the colour of a held note moves, 1 = as measured.
    pub life: f32,
}

/// How a section breathes as one: the strength and the vowel its singers share, since they listen to
/// each other. Left to themselves, many voices average to an organ's stillness.
#[derive(Clone, Copy, Default)]
pub struct Common {
    pub push: f32,
    pub mouth: [f32; 2],
}

/// A bell of `db` around `w` (radians per sample), `oct` octaves wide, over `x`.
pub(super) fn bell(x: &mut [f32], w: f32, oct: f32, db: f32, state: &mut [f32; 2]) {
    if w > 2.9 || db.abs() < 0.02 {
        return;
    }
    let a = 10f32.powf(db / 40.0);
    let q = w.sin() * (0.3466 * oct * w / w.sin()).sinh();
    let (b0, b2, a0, a2) = (1.0 + q * a, 1.0 - q * a, 1.0 + q / a, 1.0 - q / a);
    let k = 1.0 / a0;
    let (b0, b1, b2, a2) = (b0 * k, -2.0 * w.cos() * k, b2 * k, a2 * k);
    let [mut z1, mut z2] = *state;
    for x in x {
        let y = b0 * *x + z1;
        z1 = b1 * (*x - y) + z2;
        z2 = b2 * *x - a2 * y;
        *x = y;
    }
    *state = [z1, z2];
}

/// How a syllable begins.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Onset {
    #[default]
    Open,
    M,
    N,
    L,
    V,
    R,
    D,
}

impl Onset {
    /// Seconds shut, level while shut (dB), the place of the grid the shut mouth sounds like, and air.
    fn shape(self) -> (f32, f32, usize, f32) {
        match self {
            Onset::Open => (0.0, 0.0, HUM, 0.0),
            Onset::M => (0.070, -5.0, HUM, 0.0),
            Onset::N => (0.060, -6.5, HUM, 0.0),
            Onset::L => (0.055, -5.0, 1, 0.0),
            Onset::V => (0.045, -8.0, 0, 1.6),
            Onset::R => (0.026, -9.0, FRONT + 2, 0.3),
            Onset::D => (0.042, -20.0, 1, 1.0),
        }
    }
}

/// One syllable: how it begins and the vowel it is sung on (`None`: the one the choir is given).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Syllable {
    pub onset: Onset,
    pub vowel: Option<[f32; 2]>,
    /// A word of the lyrics: its vowel is meant as written.
    pub word: bool,
    /// Its consonants were sung at the end of the note before.
    pub led: bool,
}

impl Syllable {
    /// The vowel to sing: the text's, coloured by the one the choir is given.
    fn wanted(&self, d: &Direct) -> [f32; 2] {
        let own = if self.word { 0.85 } else { 0.65 };
        self.vowel.map_or(d.vowel, |v| std::array::from_fn(|i| own * v[i] + (1.0 - own) * d.vowel[i]))
    }
}

#[derive(Clone)]
pub struct Singer {
    pub on: bool,
    /// Whether this is a soloist, heard closely.
    pub alone: bool,
    /// Row of the table.
    pub who: usize,
    /// −1 left .. 1 right.
    pub seat: f32,
    /// Seconds until this singer follows the conductor's entry or cut-off.
    wait: f32,
    late: f32,
    held: bool,
    /// Singing, or letting the note go (`held` as this singer has noticed it).
    sings: bool,
    /// Cents above A4 the singer is at, its speed, and where to.
    pitch: f32,
    speed: f32,
    goal: f32,
    /// The way from the last note: where it began, how far along (0..1), and its length in seconds.
    from: f32,
    way: f32,
    span: f32,
    /// The voice's give while it passes to a note, dB: wanted at the middle of the way, and now.
    give: f32,
    dip: f32,
    /// How much slower than asked this voice enters (it joins others who sing already).
    ease: f32,
    /// Seconds in this note, and since the voice began.
    age: f32,
    sung: f32,
    /// Own habits: tuning (cents), vibrato rate (Hz) and share, quickness, vowel, strength.
    off: f32,
    /// Cents this singer missed the note by, on the way to finding it.
    miss: f32,
    rate: f32,
    depth: f32,
    quick: f32,
    colour: [f32; 2],
    push: f32,
    vib: f32,
    slow: Wander,
    fine: Wander,
    vibw: Wander,
    ratew: Wander,
    press: Wander,
    mouth: [Wander; 2],
    hum: f32,
    lips: Wander,
    /// The syllable, how far its consonant shuts the mouth now, and for how long still.
    say: Syllable,
    shut: f32,
    hold: f32,
    /// How fully the mouth shuts for it: inside a phrase a consonant only leans on the line.
    firm: f32,
    /// The sounds sung now; those at the end of the note, and the second of the note they begin at.
    talk: Talk,
    last: Talk,
    last_at: f32,
    /// The mouth for them, once they began; the voice through it (amplitude) and what it sounds like.
    mouthed: Option<Mouth>,
    through: f32,
    at: usize,
    /// Seconds since the last of them, and since the last that led to another note.
    said: f32,
    led: f32,
    /// Air of a consonant: which, its place in the loop, its strength now and at the end of the block.
    rush: (Rush, usize, f32, f32),
    /// Slow rise and fall of a line.
    arc: Wander,
    /// Seconds this note lasts, where that is known, and how far the voice has swelled in it, dB.
    long: f32,
    swell: f32,
    /// Seconds into the breath after a phrase; 0 = not breathing in.
    draw: f32,
    /// Breath support, two smoothing stages.
    env: [f32; 2],
    /// Slow movement of throat and mouth: gains around [`LIFE`], and the filters' coefficients.
    life: [Wander; LIFE.len()],
    vel: f32,
    /// `vel` as the voice has followed it.
    power: f32,
    vowel: [f32; 2],
    /// Samples to the next pulse and to the next puff of air; samples in a period.
    next: f32,
    puff: f32,
    period: f32,
    gain: f32,
    pub level: f32,
    /// Extra air of a consonant.
    hiss: f32,
    /// The response sung now, and what it was mixed for.
    ir: Vec<f32>,
    was: [f32; 5],
    since: f32,
    rng: u32,
}

impl Singer {
    /// A singer at rest, for responses of `len` samples.
    pub fn new(len: usize) -> Self {
        Self {
            on: false,
            alone: false,
            who: 0,
            seat: 0.0,
            wait: 0.0,
            late: 0.0,
            held: false,
            sings: false,
            pitch: 0.0,
            speed: 0.0,
            goal: 0.0,
            from: 0.0,
            way: 1.0,
            span: 0.1,
            give: 0.0,
            dip: 0.0,
            ease: 1.0,
            age: 0.0,
            sung: 0.0,
            off: 0.0,
            miss: 0.0,
            rate: 5.5,
            depth: 1.0,
            quick: 1.0,
            colour: [0.0; 2],
            push: 0.0,
            vib: 0.0,
            slow: Wander(0.0, 0.0),
            fine: Wander(0.0, 0.0),
            vibw: Wander(0.0, 0.0),
            ratew: Wander(0.0, 0.0),
            press: Wander(0.0, 0.0),
            mouth: [Wander(0.0, 0.0); 2],
            hum: 0.0,
            lips: Wander(0.0, 0.0),
            say: Syllable::default(),
            shut: 0.0,
            hold: 0.0,
            firm: 1.0,
            talk: Talk::default(),
            last: Talk::default(),
            last_at: f32::MAX,
            mouthed: None,
            through: 1.0,
            at: HUM,
            said: 9.0,
            led: 9.0,
            rush: (Rush::S, 0, 0.0, 0.0),
            arc: Wander(0.0, 0.0),
            long: f32::MAX,
            swell: 0.0,
            draw: 0.0,
            env: [0.0; 2],
            life: [Wander(0.0, 0.0); LIFE.len()],
            vel: 0.0,
            power: 0.0,
            vowel: [0.0; 2],
            next: 0.0,
            puff: 0.0,
            period: 200.0,
            gain: 0.0,
            level: 0.0,
            hiss: 0.0,
            ir: vec![0.0; len + 3],
            was: [-9.0; 5],
            since: 0.0,
            rng: 1,
        }
    }

    /// Breathes in and starts a note.
    #[allow(clippy::too_many_arguments)]
    pub fn start(&mut self, who: usize, seat: f32, cents: f32, vel: f32, say: Syllable, d: &Direct, seed: u32) {
        let mut r = Rng(seed | 1);
        self.on = true;
        (self.who, self.seat) = (who, seat);
        self.late = (0.5 + 0.5 * r.draw()) * 0.045 * d.human;
        self.wait = self.late;
        self.held = true;
        self.sings = false;
        self.off = r.normal() * if self.alone { 4.0 } else { 9.0 };
        self.miss = r.normal() * if self.alone { 5.0 } else { 14.0 };
        self.rate = 5.45 + 0.42 * r.draw() + if low_voice(who) { -0.15 } else { 0.1 };
        self.depth = 1.0 + if self.alone { 0.15 } else { 0.35 } * r.draw();
        self.quick = 1.0 + 0.3 * r.draw();
        self.colour = [0.07 * r.draw(), 0.07 * r.draw()];
        // in a choir some voices stand out and others hide, which keeps it from sounding as one pipe
        self.push = if self.alone { 0.10 } else { 0.28 } * r.draw();
        self.vib = r.draw() * std::f32::consts::PI;
        self.goal = cents;
        // most singers reach the note from a little below
        self.pitch = cents - (38.0 + 34.0 * r.draw()) * d.human.min(1.5) / self.ease;
        (self.from, self.way, self.give, self.swell) = (cents, 1.0, 0.0, 0.0);
        self.speed = 0.0;
        self.age = 0.0;
        self.sung = 0.0;
        for w in [&mut self.slow, &mut self.fine, &mut self.vibw, &mut self.ratew, &mut self.press, &mut self.arc] {
            w.0 = r.normal();
            w.1 = w.0;
        }
        for w in self.life.iter_mut().chain(&mut self.mouth) {
            w.0 = r.normal();
            w.1 = w.0;
        }
        self.env = [0.0; 2];
        self.dip = 0.0;
        (self.vel, self.power) = (vel, vel);
        self.say = say;
        self.firm = 1.0;
        (self.shut, self.hold, self.draw) = ((say.onset != Onset::Open) as u8 as f32, say.onset.shape().0, 0.0);
        (self.vowel, self.hum) = (say.wanted(d), d.hum);
        (self.talk, self.last, self.last_at, self.mouthed) = (Talk::default(), Talk::default(), f32::MAX, None);
        (self.through, self.said, self.led, self.rush) = (1.0, 9.0, 9.0, (Rush::S, r.draw().to_bits() as usize, 0.0, 0.0));
        self.next = (0.5 + 0.5 * r.draw()) * 100.0;
        self.puff = 0.0;
        self.level = 0.0;
        self.was = [-9.0; 5];
        self.since = 1.0;
        self.rng = r.0;
    }

    /// Goes on to another note in the same breath. A trained voice crosses a step in about 60 ms and a
    /// leap hardly slower, gives way only in the leaps, and lets nothing sag on a note it keeps.
    /// `again`: the same note is struck anew.
    pub fn slur(&mut self, cents: f32, vel: f32, say: Syllable, again: bool, d: &Direct) {
        let mut r = Rng(self.rng);
        self.held = true;
        let far = (cents - self.pitch).abs() * 0.01;
        // a section moves to the next note over a moment, a soloist nearly at once
        let spread = if self.alone { 0.014 } else { 0.055 } * d.human;
        self.wait = (0.5 + 0.25 * (r.draw() + r.draw())) * spread;
        self.goal = cents;
        (self.from, self.way) = (self.pitch, if far < 0.5 { 1.0 } else { 0.0 });
        // and slides there more broadly, which is what makes a choir's change of chord soft
        let base = if self.alone { 0.1 } else { 0.24 };
        self.span = (base + 0.005 * far.min(12.0)) * (1.0 + 0.25 * r.draw()) / d.glide.max(0.05);
        if say.led {
            // the consonant hides the way: the vowel is there with its note
            self.wait *= 0.5;
            self.span *= 0.6;
        }
        self.give = if far < 0.5 { 0.0 } else { (0.3 * (far - 1.5)).clamp(0.2, 2.8) * (1.0 + 0.3 * r.draw()) };
        if again && !say.led {
            (self.way, self.span, self.give) = (0.0, 0.13, 6.0);
        }
        if far > 0.5 {
            self.off = 0.6 * self.off + 0.8 * r.normal() * if self.alone { 4.0 } else { 9.0 };
            self.miss = r.normal() * if self.alone { 5.0 } else { 14.0 };
        }
        self.age = 0.0;
        self.hold = if say.onset != Onset::Open { say.onset.shape().0 * (1.0 + 0.2 * r.draw()) } else { 0.0 };
        self.say = say;
        self.firm = 0.6;
        self.vel = vel;
        self.rng = r.0;
    }

    /// Tells the singer how long the note just begun will last.
    pub fn plan(&mut self, seconds: f32) {
        self.long = seconds;
    }

    /// Gives the words of the note just begun: its vowel ends after `until` seconds.
    pub fn tell(&mut self, s: &Sung, until: f32, d: &Direct) {
        let mut r = Rng(self.rng);
        // mouths open and shut within some hundredths of a second of each other
        let stray = if self.alone { 0.003 } else { 0.007 } * d.human;
        if s.before[0] != Phone::None && !s.led {
            self.talk = Talk::new(&s.before, s.vowel, f32::MAX);
            self.mouthed = None;
        } else if !s.led || self.talk.to == Phone::None {
            self.talk = Talk::default();
        }
        self.last = Talk::new(&s.after, s.next, until);
        self.last_at = until - self.last.seconds() + stray * r.normal().clamp(-2.0, 2.0);
        self.rng = r.0;
    }

    /// Whether it has just sung the consonants of a note to come.
    pub fn leads(&self) -> bool {
        self.led < LED
    }

    /// The end of the vowel, for a note whose length was not known when it began.
    pub fn until(&mut self, seconds: f32) {
        self.last = self.last.pressed(seconds);
        self.last_at = seconds - self.last.seconds();
    }

    /// For a voice that joins others who sing already: it steals in.
    pub fn ease(&mut self, x: f32) {
        self.ease = x;
    }

    pub fn let_go(&mut self, d: &Direct) {
        if self.held {
            let mut r = Rng(self.rng);
            self.held = false;
            self.wait = (0.5 + 0.5 * r.draw()) * 0.05 * d.human;
            self.rng = r.0;
        }
    }

    /// Fades out now, whatever the release (a restart, or the seat is needed).
    pub fn hush(&mut self) {
        self.held = false;
        self.wait = 0.0;
        self.quick = HUSH;
        // and draws no breath after it
        self.draw = 2.0 * DRAW;
    }

    /// Slides by `cents` over `seconds` without a new syllable (a slide note).
    pub fn slide(&mut self, cents: f32, seconds: f32) {
        (self.from, self.way, self.span, self.give) = (self.pitch, 0.0, seconds.max(0.03), 0.0);
        (self.goal, self.wait) = (self.goal + cents, 0.0);
    }

    /// Whether the voice draws breath between two phrases.
    pub fn inhales(&self) -> bool {
        self.draw > 0.0 && self.draw < DRAW
    }

    /// Tongue, mouth, and how far the lips or the tongue shut it, 0..1.
    pub fn shape(&self) -> [f32; 3] {
        [self.vowel[0], self.vowel[1], self.shut.max(self.hum)]
    }

    /// Moves the singer on by `dt` seconds.
    pub fn tick(&mut self, d: &Direct, all: &Common, sh: &Shapes, dt: f32, fast: bool) {
        let mut r = Rng(self.rng);
        let sr = sh.sr as f32;
        self.wait -= dt;
        let ready = self.wait <= 0.0;
        // pitch: an even way to the note, and a mass on a spring after it, which overshoots a little,
        // as throats do
        if ready && self.way < 1.0 {
            self.way = (self.way + dt / self.span).min(1.0);
        }
        let x = self.way;
        let goal = self.from + (self.goal - self.from) * if self.sung < 0.05 { 1.0 } else { x * x * x * (10.0 + x * (6.0 * x - 15.0)) };
        let w = if self.sung < 0.3 { 26.0 * self.quick } else { 75.0 };
        let moving = (std::f32::consts::PI * x).sin();
        self.dip += (self.give * moving - self.dip) * (1.0 - (-dt / 0.018).exp());
        let sub = (dt * w / 0.25).ceil().max(1.0);
        for _ in 0..sub as usize {
            let h = dt / sub;
            self.speed += (w * w * (goal - self.pitch) - 1.5 * w * self.speed) * h;
            self.pitch += self.speed * h;
        }
        if ready {
            self.sings = self.held;
        }
        let slow = self.slow.step(dt, 0.9, &mut r);
        let fine = self.fine.step(dt, 0.035, &mut r);
        let vw = self.vibw.step(dt, 0.8, &mut r);
        let rw = self.ratew.step(dt, 0.5, &mut r);
        let press = self.press.step(dt, 0.28, &mut r);
        let lips = self.lips.step(dt, 0.09, &mut r);
        let mouth = self.mouth.each_mut().map(|w| w.step(dt, 0.45, &mut r));
        self.vib += std::f32::consts::TAU * self.rate * (1.0 + 0.05 * rw) * dt;
        if self.vib > std::f32::consts::PI {
            self.vib -= std::f32::consts::TAU;
        }
        // the vibrato opens within the first beat of a phrase and runs on through its notes, wider in
        // the high notes and with the strength of the voice
        let bloom = 0.35 + 0.65 * ((self.sung - 0.05) / 0.45).clamp(0.0, 1.0);
        let high = 1.0 + 0.25 * ((self.pitch * 0.01 + 69.0 - REG_KEYS[low_voice(self.who) as usize][1]) / 12.0).clamp(-1.0, 1.5);
        // a soloist's is as wide at the bottom of the voice as at the top
        let high = if self.alone { 1.1 } else { high };
        let wide = high * (0.75 + 0.35 * self.power);
        let vib = self.vib.sin() * d.vibrato * self.depth * (1.0 + 0.24 * vw).max(0.1) * bloom * wide * (1.0 - 0.35 * moving);
        let h = d.human;
        let cents = self.pitch + d.tune * 100.0 + vib + h * (self.off + self.miss * (-self.age / 0.35).exp() + 8.0 * slow + 4.0 * fine);
        let f0 = (440.0 * (cents / 1200.0).exp2()).clamp(20.0, 0.3 * sr);
        self.period = sr / f0;

        // breath support
        let want = if self.sings { 1.0 } else { 0.0 };
        // hushed, a long Release fades no slower than the usual one
        let release = if self.quick >= HUSH { d.release.min(0.3) } else { d.release };
        let tau = if want > 0.5 { d.attack * self.ease } else { release } / 3.2 / self.quick;
        let a = 1.0 - (-dt / tau.max(0.001)).exp();
        self.env[0] += (want - self.env[0]) * a;
        self.env[1] += (self.env[0] - self.env[1]) * a;
        let (_, hush, at, hiss) = self.say.onset.shape();
        // words: the sounds at the end of the note begin in their time, and lead to the next vowel
        if self.age >= self.last_at && !self.last.is_empty() {
            (self.talk, self.last) = (self.last, Talk::default());
            if let Some(v) = self.talk.to.vowel() {
                self.say.vowel = Some(v);
                self.led = 0.0;
            }
        }
        self.mouthed = if self.talk.is_empty() { None } else { self.talk.step(dt) };
        if self.mouthed.is_none() {
            self.talk = Talk::default();
        }
        self.said = if self.mouthed.is_some() { 0.0 } else { self.said + dt };
        self.led += dt;
        let mut heard = 1.0;
        let mut air = None;
        if let Some(m) = &self.mouthed {
            heard = if m.voice > -50.0 { 10f32.powf(m.voice / 20.0) } else { 0.0 };
            air = m.air;
            if m.shut > 0.0 {
                self.at = m.at;
            }
            self.shut += (m.shut - self.shut) * (1.0 - (-dt / 0.009).exp());
        } else if self.say.onset != Onset::Open {
            self.at = at;
        }
        self.through += (heard - self.through) * (1.0 - (-dt / 0.006).exp());
        if ready && self.mouthed.is_none() {
            self.hold -= dt;
            let (to, tau) = if self.hold > 0.0 { (self.firm, 0.014) } else { (0.0, 0.022) };
            self.shut += (to - self.shut) * (1.0 - (-dt / tau).exp());
        }
        let arc = self.arc.step(dt, 1.1, &mut r);
        if self.env[1] > 0.02 || self.sung > 0.0 {
            self.sung += dt;
        }
        self.age += dt;
        self.power += (self.vel - self.power) * (1.0 - (-dt / 0.09).exp());
        // a voice speaks at once, then grows into the note
        let env = self.env[1];
        let grown = 1.0 - 0.42 * (-self.sung / 0.1).exp() - 0.12 * (-self.sung / 0.5).exp();
        // the upper partials come some 0.15 s after the voice and go before it does
        let fresh = (-(self.sung / 0.15).powf(1.5)).exp();
        let last = if self.sings { 0.0 } else { 1.0 - env };
        let dark = fresh.max(last).max(0.5 * self.shut).max(0.09 * self.dip.min(4.0));
        // a long note swells to its middle and sinks back to where the next one takes it up
        let swell = if self.long < 60.0 {
            ((self.long - 0.9) / 1.5).clamp(0.0, 1.0) * 2.0 * (std::f32::consts::PI * (self.age / self.long).min(1.0)).sin()
        } else {
            0.0
        };
        self.swell += (swell - self.swell) * (1.0 - (-dt / 0.25).exp());
        let swell = self.swell;
        if !self.held && ready && env < 0.02 && self.draw == 0.0 && self.sung > 1.2 && d.inhale > 0.0 {
            self.draw = 1e-3;
        }
        if self.draw > 0.0 {
            self.draw += dt;
        }
        if !self.held && ready && env < 3e-4 && (self.draw == 0.0 || self.draw > DRAW) {
            self.on = false;
            self.level = 0.0;
            self.rng = r.0;
            return;
        }
        // a trained voice alone keeps its strength steadier than one in a crowd
        let even = if self.alone { 0.4 } else { 1.0 };
        let strength = (self.power + d.swell + all.push + even * h * (self.push + 0.06 * press)).clamp(0.0, 1.0);
        // twenty-two decibels between a whisper of a note and the full voice
        let up = (cents * 0.01 + 69.0 - REG_KEYS[low_voice(self.who) as usize][1]) / 12.0;
        let db = -22.0 * (1.0 - strength) - self.dip
            + 4.5 * up.clamp(-1.5, 1.5)
            + 1.3 * even * h.min(1.5) * arc
            + hush * self.shut
            + h.min(1.0) * swell;
        let many = if self.alone { 0.0 } else { MANY };
        // a consonant is there with the first breath, before the voice has opened
        let (kind, blow) = air.map_or((self.rush.0, 0.0), |(k, db)| (k, 10f32.powf((db + many - 16.0 * (1.0 - strength)) / 20.0)));
        let blow = if self.sings || env > 0.3 { blow } else { blow * env };
        self.rush = (kind, self.rush.1, self.rush.3, blow);
        self.gain = self.through * env * grown * (1.0 + 0.05 * h * press + 0.04 * vib / d.vibrato.max(1.0)) * 10f32.powf(db / 20.0);
        self.level = self.gain;

        // the mouth: vowel, register, strength
        // the air is there before the folds close on it
        self.hiss = (hiss * self.shut + 0.7 * (-self.sung / 0.05).exp() * want) * (0.3 + 0.7 * strength);
        let k = 1.0 - (-dt * if self.sung > 0.1 { 9.0 } else { 14.0 } * self.quick).exp();
        // in and right after a consonant the mouth is quick
        let fast_k = 1.0 - (-dt * if self.mouthed.is_some() { 60.0 } else { 34.0 }).exp();
        let quick = if self.said < 0.15 { fast_k } else { k };
        for (i, (v, to)) in self.vowel.iter_mut().zip(self.say.wanted(d)).enumerate() {
            let to = self.mouthed.as_ref().map_or(to, |m| to + (m.place[i] - to) * m.pull);
            *v += (to - *v) * quick;
        }
        self.hum += (d.hum - self.hum) * k;
        self.since += dt;
        if self.since > 0.003 {
            let place = |i: usize, n: usize| {
                (self.vowel[i] + h * (self.colour[i] + 0.035 * d.life * mouth[i]) + all.mouth[i]).clamp(0.0, 1.0) * (n - 1) as f32
            };
            let (front, open) = (place(0, FRONT), place(1, OPEN));
            let keys = &REG_KEYS[low_voice(self.who) as usize];
            let key = 69.0 + cents * 0.01;
            let mut reg = 0.0;
            for i in 0..REGS - 1 {
                reg += ((key - keys[i]) / (keys[i + 1] - keys[i])).clamp(0.0, 1.0);
            }
            // a voice opens as it swells and closes as it dies away
            // among others one sings with less edge, so that the voices melt together
            let effort = if self.alone { 1.0 } else { 0.7 };
            let dy = effort + ((strength + 0.05 * h * arc + 0.03 * swell - 0.2) / 0.5).clamp(0.0, 1.0) - dark;
            let now = [
                front,
                open,
                (reg + 0.3 * h * lips).clamp(0.0, (REGS - 1) as f32),
                (dy + 0.12 * h * press).clamp(0.0, (LAYERS - 1) as f32),
                self.shut.max(self.hum),
            ];
            let far = now.iter().zip(&self.was).zip([0.03, 0.03, 0.03, 0.015, 0.02]).any(|((a, b), e)| (a - b).abs() > e);
            if far || self.since > 0.03 {
                self.was = now;
                self.since = 0.0;
                let split = |x: f32, n: usize| {
                    let i = (x as usize).min(n - 2);
                    (i, x - i as f32)
                };
                let ((v, vt), (o, ot), (g, gt), (y, yt)) =
                    (split(now[0], FRONT), split(now[1], OPEN), split(now[2], REGS), split(now[3], LAYERS));
                // a consonant or humming: the shut mouth's response over the vowel's
                let shut = if now[4] > 0.02 { now[4] } else { 0.0 };
                let at = if self.shut > self.hum { self.at } else { HUM };
                let mut xs: [&[f32]; 20] = [&[]; 20];
                let mut ws = [0f32; 20];
                let mut n = 0;
                for i in 0..20 {
                    let (a, b) = (i & 1, i >> 1 & 1);
                    let p = |k: usize, t: f32| if k == 1 { t } else { 1.0 - t };
                    let (step, k) = if i < 16 {
                        let (c, e) = (i >> 2 & 1, i >> 3 & 1);
                        ((o + e) * FRONT + v + c, p(c, vt) * p(e, ot) * (1.0 - shut))
                    } else {
                        (at, shut)
                    };
                    let w = k * p(a, gt) * p(b, yt);
                    if w > 0.004 {
                        (xs[n], ws[n]) = (sh.ir(self.who, step, g + a, y + b), w);
                        n += 1;
                    }
                }
                simd::mix(fast, &mut self.ir[..sh.len + 3], &xs[..n], &ws[..n]);
                // alone, a voice is heard this closely; among others, its wandering mouth is enough
                let life = if self.alone { d.life } else { 0.0 };
                for (w, (hz, oct, db)) in self.life.iter().zip(LIFE) {
                    bell(&mut self.ir[..sh.len + 3], hz * std::f32::consts::TAU / sr, oct, db * life * w.1, &mut [0.0; 2]);
                }
            }
        }
        for w in &mut self.life {
            w.step(dt, 0.16, &mut r);
        }
        self.rng = r.0;
    }

    /// Adds the pulses and the air that begin within the next `n` samples to both ears.
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, d: &Direct, sh: &Shapes, n: usize, ear: [(f32, f32); 2], l: &mut [f32], r: &mut [f32], fast: bool) {
        let mut rng = Rng(self.rng);
        // no two beats of the folds are quite alike
        let (jitter, shimmer) = if self.alone { (0.0003, 0.004) } else { (0.001, 0.02) };
        while self.next < n as f32 {
            let g = self.gain * self.period * 0.5 * (1.0 + shimmer * rng.draw());
            for ((late, side), out) in ear.iter().zip([&mut *l, &mut *r]) {
                let at = self.next + late;
                let (i, t) = (at as usize, at.fract());
                let k = g * side;
                // cubic Lagrange between samples −1..2 of the response
                let c = [
                    -t * (t - 1.0) * (t - 2.0) / 6.0,
                    (t + 1.0) * (t - 1.0) * (t - 2.0) / 2.0,
                    -(t + 1.0) * t * (t - 2.0) / 2.0,
                    (t + 1.0) * t * (t - 1.0) / 6.0,
                ];
                // the shift counts backwards: out[i] = Σ x[i − t]
                simd::add_shifted(fast, &mut out[i..i + sh.len], &self.ir[..sh.len + 3], [c[0] * k, c[1] * k, c[2] * k, c[3] * k]);
            }
            self.next += self.period * (1.0 + jitter * rng.normal());
        }
        self.next -= n as f32;
        let (kind, from, g0, g1) = self.rush;
        if g0.max(g1) > 1e-5 {
            let x = sh.rush(low_voice(self.who), kind);
            for ((_, side), out) in ear.iter().zip([&mut *l, &mut *r]) {
                for (j, y) in out[..n].iter_mut().enumerate() {
                    let g = g0 + (g1 - g0) * j as f32 / n as f32;
                    *y += g * side * x[(from + j) % x.len()];
                }
            }
        }
        self.rush.1 = (from + n) % sh.noise_len;
        const PUFF: usize = 512;
        while self.puff < n as f32 {
            let near = |x: f32, n: usize| (x.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
            let step = if self.hum > 0.5 { HUM } else { near(self.vowel[1], OPEN) * FRONT + near(self.vowel[0], FRONT) };
            let x = sh.noise(low_voice(self.who), step);
            let at = self.puff as usize;
            let from = ((rng.draw() * 0.5 + 0.5) * (sh.noise_len - PUFF) as f32) as usize;
            // the breath drawn after a phrase, a soft rush that opens and closes
            let draw =
                if self.draw > 0.0 { (std::f32::consts::PI * (self.draw / DRAW).min(1.0)).sin().powi(2) * d.inhale * INHALE } else { 0.0 };
            let k = self.gain.powf(0.8) * d.breath + self.hiss + draw;
            for ((_, side), out) in ear.iter().zip([&mut *l, &mut *r]) {
                for (j, (y, x)) in out[at..at + PUFF].iter_mut().zip(&x[from..from + PUFF]).enumerate() {
                    let t = j as f32 * (1.0 / PUFF as f32);
                    *y += k * side * 4.0 * t * (1.0 - t) * x;
                }
            }
            self.puff += PUFF as f32 * 0.5;
        }
        self.puff -= n as f32;
        self.rng = rng.0;
    }

    /// Cents above A4, without the vibrato.
    pub fn cents(&self) -> f32 {
        self.pitch
    }
}
