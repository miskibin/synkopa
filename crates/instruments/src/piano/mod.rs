//! Synkopa Piano: a concert grand computed from its vibrating strings (channel kind `piano`).
//!
//! ```text
//! key ─ hammer (speed, felt) ─► 88 × up to 320 damped string and soundboard modes ─┐
//!                               knock of the hammer ────────────────────────────────┤ bridge
//!        undamped strings nobody struck ◄──────────── what the bridge carries ◄─────┤
//!                               └────────────► lid ─► microphones ─► room ─► out ◄──┘
//! ```
//!
//! One [`PianoInst`] per channel lives on the audio thread in the [`PianoBank`], made off it and
//! handed over through the command ring, like the synth's instances: the strings of a piano
//! answer each other, so the instrument is one thing, not a set of voices. There are no
//! recordings: [`table`] holds the modes measured on a concert grand (numbers), [`voice`] runs
//! them, [`strings`] is the harp that rings along.
//!
//! Real time: nothing here allocates, locks or does I/O once built. The work is bounded: when
//! more than [`MODE_BUDGET`] modes sound, the quietest are dropped sooner.

pub mod bank;
pub mod hall;
pub mod knock;
pub mod params;
#[cfg(target_arch = "x86_64")]
mod simd;
pub mod strings;
pub mod table;
pub mod voice;

use crate::instbank::{Inst, Scratch};
use crate::{pan_gains, Dest, Id};
use hall::Hall;
use strings::Strings;
use voice::Voice;

/// Keys of the instrument, from A0 (MIDI 21).
pub const KEYS: usize = 88;
pub const LOW: u8 = 21;
/// Above F6 the strings have no dampers.
pub const HIGHEST_DAMPED: u8 = 89;
/// Notes that can ring at once (a long pedal holds many) and slots for the ones fading out.
pub const POLY: usize = 72;
pub const CHUNK: usize = 32;
/// Modes computed at once before the quietest go early.
const MODE_BUDGET: usize = 7000;
const MAX_EVENTS: usize = 1024;
/// Output level: one loud note near −11 dBFS, like Synkopa Instruments' grand.
const HEADROOM: f32 = 0.25;

/// The top the measured microphones missed against hall recordings, dB.
const AIR: f32 = 5.5;

/// Resolved settings (see `model::PianoState` for the knobs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Felt hardness, 0..1 (0.5 = as built).
    pub hammer: f32,
    /// How much velocity changes the level, 0..1.5.
    pub dynamics: f32,
    /// How much velocity changes the brightness, dB per doubling and octave above 1 kHz.
    pub tilt: f32,
    /// Detuning inside each note's strings, 0..2 (1 = as measured).
    pub unison: f32,
    /// Length of the ring, ×.
    pub sustain: f32,
    /// Strings that ring along, 0..2.
    pub resonance: f32,
    /// Knock of the hammer and the noises of the action, dB and linear.
    pub knock_db: f32,
    pub noise: f32,
    /// 0 closed .. 1 fully open.
    pub lid: f32,
    /// Microphones: 0 at the strings .. 1 in the hall.
    pub distance: f32,
    pub width: f32,
    /// Room level and size, 0..1.
    pub space: f32,
    pub room: f32,
    /// Semitones.
    pub tune: f32,
    /// Pedals, 0..1.
    pub pedal: f32,
    pub soft: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            hammer: 0.5,
            dynamics: 1.0,
            tilt: 0.3,
            unison: 1.0,
            sustain: 1.0,
            resonance: 1.0,
            knock_db: 0.0,
            noise: 1.0,
            lid: 1.0,
            distance: 0.3,
            width: 0.9,
            space: 0.15,
            room: 0.8,
            tune: 0.0,
            pedal: 0.0,
            soft: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
enum Ev {
    Off { id: u32 },
    On { key: u8, vel: f32, id: u32, live: bool, pan: (f32, f32), fine: f32 },
}

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    ev: Ev,
}

impl Event {
    /// Time order; at one instant note-offs come first, so a repeated key is let go and struck.
    fn key(&self) -> (u64, u8) {
        (self.at, matches!(self.ev, Ev::On { .. }) as u8)
    }
}

/// First-order shelf pair and low-pass of the lid and the microphone's distance.
#[derive(Clone, Copy, Default)]
struct Tone {
    low: [f32; 2],
    lp: [f32; 2],
    mid: [f32; 2],
}

pub struct PianoInst {
    pub chan: Id,
    sr: f32,
    knobs: [f32; params::N],
    target: Params,
    p: Params,
    f0: [f32; KEYS],
    voices: Vec<Voice>,
    strings: Strings,
    knock: knock::Knock,
    events: Vec<Event>,
    now: u64,
    next_id: u32,
    age: u64,
    live: [u32; 128],
    /// The live sustain pedal (MIDI CC 64).
    foot: bool,
    /// It is this piano being played while the pedal is down: other pianos keep their dampers.
    footed: bool,
    lift: [f32; KEYS],
    /// The pedal as the dampers follow it, 0..1.
    pedal: f32,
    pub dest: Option<Dest>,
    rng: u32,
    tone: Tone,
    hall: Hall,
    wet: f32,
    thump: (f32, f32, [f32; 2]),
    gain: (f32, f32),
    idle: bool,
    quiet: usize,
    cull: f32,
    scratch: Scratch,
}

impl Inst for PianoInst {
    const MAX: usize = bank::MAX_PIANOS;
    fn chan(&self) -> Id {
        self.chan
    }
    fn dest(&self) -> Option<Dest> {
        self.dest
    }
    fn busy(&self) -> bool {
        PianoInst::busy(self)
    }
    fn run(&mut self, n: usize, gl: f32, gr: f32, sink: impl FnMut(usize, &[f32], &[f32])) {
        self.process(n, gl, gr, sink);
    }
    fn room(&mut self, ir: std::sync::Arc<hall::Ir>) -> [Option<std::sync::Arc<hall::Ir>>; 2] {
        self.set_hall(ir)
    }
    fn scratch(&mut self) -> &mut Scratch {
        &mut self.scratch
    }
}

/// The tuning of a concert grand: octaves stretched to the strings' own overtones, cents by key.
fn stretch(key: f32) -> f32 {
    let x = (key - 64.0) / 44.0;
    STRETCH.iter().fold(0.0, |a, c| a * x + c)
}
const STRETCH: [f32; 5] = [-11.1, 12.86, 12.48, 5.94, -0.85];

/// How strongly the open strings answer at 100 %.
const RESONANCE: f32 = 1.7;

/// A key's fundamental, Hz.
pub fn key_hz(key: u8) -> f32 {
    440.0 * 2f32.powf((key as f32 - 69.0 + stretch(key as f32) / 100.0) / 12.0)
}

impl PianoInst {
    /// A new instrument for channel `chan` (allocates: call off the audio thread).
    pub fn new(chan: Id, p: Params, sr: f32) -> Self {
        Self::build(chan, p, sr, hall::ir(sr, p.room))
    }

    /// The same from a channel's knob values.
    pub fn from_knobs(chan: Id, knobs: &[f32; params::N], sr: f32, ir: std::sync::Arc<hall::Ir>) -> Self {
        Self { knobs: *knobs, ..Self::build(chan, params::resolve(knobs), sr, ir) }
    }

    fn build(chan: Id, p: Params, sr: f32, ir: std::sync::Arc<hall::Ir>) -> Self {
        table::blends();
        let f0 = std::array::from_fn(|i| key_hz(i as u8 + LOW));
        Self {
            chan,
            sr,
            knobs: params::PianoState::default().values(),
            target: p,
            p,
            f0,
            voices: (0..POLY).map(|_| Voice::default()).collect(),
            strings: Strings::new(sr, &f0),
            knock: knock::Knock::new(sr),
            events: Vec::with_capacity(MAX_EVENTS),
            now: 0,
            next_id: 1,
            age: 0,
            live: [0; 128],
            foot: false,
            footed: false,
            lift: [0.0; KEYS],
            pedal: 0.0,
            dest: None,
            rng: 0x2545_F491 ^ (chan as u32).wrapping_mul(0x9E37_79B9) | 1,
            tone: Tone::default(),
            hall: Hall::new(sr, ir),
            wet: 0.0,
            thump: (0.0, 0.0, [0.0; 2]),
            gain: (0.0, 0.0),
            idle: true,
            quiet: 0,
            cull: 1.0,
            scratch: Scratch::default(),
        }
    }

    pub fn set_params(&mut self, p: &Params) {
        self.target = *p;
    }

    pub fn set_knobs(&mut self, v: &[f32; params::N]) {
        self.knobs = *v;
        self.target = params::resolve(v);
    }

    /// One knob (index into [`params::KNOBS`]) at `x` in its own units.
    pub fn set_knob(&mut self, i: usize, x: f32) {
        if let Some(k) = self.knobs.get_mut(i) {
            *k = x;
            self.target = params::resolve(&self.knobs);
        }
    }

    /// Sounding, or about to.
    pub fn busy(&self) -> bool {
        !self.idle || !self.events.is_empty()
    }

    pub fn params(&self) -> &Params {
        &self.target
    }

    /// The room's response changed (made off the audio thread by [`hall::ir`]); returns the ones to drop there.
    pub fn set_hall(&mut self, ir: std::sync::Arc<hall::Ir>) -> [Option<std::sync::Arc<hall::Ir>>; 2] {
        self.hall.set(ir, self.idle)
    }

    fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    fn push(&mut self, e: Event) {
        if self.events.len() < self.events.capacity() {
            let k = e.key();
            let at = self.events.partition_point(|x| x.key() <= k);
            self.events.insert(at, e);
        }
    }

    /// A sequenced note: starts `delay` samples from now, lasts `len` samples. `gain` is level on
    /// top of the strike, `fine` detune in cents.
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32) {
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        let id = self.new_id();
        let at = self.now + delay as u64;
        self.dest = Some(dest);
        let (l, r) = pan_gains(pan);
        self.push(Event { at, ev: Ev::On { key, vel, id, live: false, pan: (l * gain, r * gain), fine } });
        self.push(Event { at: at + len.max(1) as u64, ev: Ev::Off { id } });
    }

    /// A live key went down; it sounds until [`Self::key_up`] (and the pedal).
    pub fn key_down(&mut self, key: u8, vel: f32, dest: Dest) {
        let k = key as usize & 127;
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        let old = std::mem::take(&mut self.live[k]);
        if old != 0 {
            self.end(old);
        }
        let id = self.new_id();
        self.live[k] = id;
        self.footed = self.foot;
        self.dest = Some(dest);
        self.push(Event { at: self.now, ev: Ev::On { key, vel, id, live: true, pan: pan_gains(0.0), fine: 0.0 } });
    }

    /// A live key came up: its damper falls, unless the pedal holds it.
    pub fn key_up(&mut self, key: u8) {
        let id = std::mem::take(&mut self.live[key as usize & 127]);
        if id != 0 {
            self.end(id);
        }
    }

    fn end(&mut self, id: u32) {
        // pressed and let go before the same block: the note is still to come, and is a short one
        let waits = self.events.iter().any(|e| matches!(e.ev, Ev::On { id: on, .. } if on == id));
        let at = self.now + if waits { (0.02 * self.sr) as u64 } else { 0 };
        self.push(Event { at, ev: Ev::Off { id } });
    }

    pub fn sustain(&mut self, down: bool) {
        self.foot = down;
        self.footed = down && (self.footed || self.live.iter().any(|id| *id != 0));
        self.idle &= !self.footed;
    }

    /// Releases every live note and the pedal.
    pub fn all_notes_off(&mut self) {
        (self.foot, self.footed) = (false, false);
        for k in 0..128 {
            self.key_up(k);
        }
    }

    /// Transport restart: pending notes are dropped and everything sounding fades out fast.
    pub fn stop_all(&mut self) {
        self.events.clear();
        self.live = [0; 128];
        (self.foot, self.footed) = (false, false);
        for v in self.voices.iter_mut().filter(|v| v.on) {
            v.held = false;
            v.fade_step = v.fade_step.max(1.0 / (0.012 * self.sr));
        }
        self.strings.stop();
    }

    /// Panic: nothing is heard any more, tails included.
    pub fn silence(&mut self) {
        self.stop_all();
        self.voices.iter_mut().for_each(|v| v.on = false);
        self.strings.reset();
        self.hall.reset();
        self.tone = Tone::default();
        self.thump = (0.0, 0.0, [0.0; 2]);
        // the dampers are where the pedal is: a fall still under way would be heard
        self.pedal = self.target.pedal;
        self.idle = true;
    }

    fn seed(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    fn apply_due(&mut self) {
        let mut n = 0;
        while let Some(e) = self.events.get(n).copied().filter(|e| e.at <= self.now) {
            n += 1;
            match e.ev {
                Ev::On { key, vel, id, live, pan, fine } => self.strike(key, vel, id, live, pan, fine),
                Ev::Off { id } => {
                    if let Some(v) = self.voices.iter_mut().find(|v| v.on && v.held && v.id == id) {
                        v.held = false;
                        // the key and the damper landing: a short soft thud
                        let k = (1.2 - (v.key as f32 - 21.0) / 88.0).max(0.2);
                        self.thump.0 = self.thump.0.max(0.0016 * k);
                    }
                }
            }
        }
        self.events.drain(..n);
    }

    fn strike(&mut self, key: u8, vel: f32, id: u32, live: bool, pan: (f32, f32), fine: f32) {
        // the pool plays every key; outside the piano it moves in by octaves
        let mut key = key;
        while key < LOW {
            key += 12;
        }
        while key as usize >= LOW as usize + KEYS {
            key -= 12;
        }
        self.idle = false;
        self.quiet = 0;
        self.age += 1;
        let slot = match self.voices.iter().position(|v| !v.on) {
            Some(i) => i,
            // the quietest note gives way (it is far under the new one)
            None => (0..POLY).min_by(|&a, &b| self.voices[a].level.total_cmp(&self.voices[b].level)).unwrap_or(0),
        };
        for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
            (v.held, v.choked) = (false, true);
        }
        let seed = self.seed();
        let p = self.p;
        let f0 = self.f0[(key - LOW) as usize] * 2f32.powf((self.target.tune + fine / 100.0) / 12.0);
        self.voices[slot].strike(key, vel, f0, &p, p.soft, id, live, self.age, seed, self.sr);
        self.voices[slot].pan = pan;
    }

    /// The settings a note takes when it is struck, and those that have nothing to glide.
    fn strike_params(&mut self) {
        let (p, t) = (&mut self.p, &self.target);
        (p.hammer, p.dynamics, p.tilt, p.unison, p.sustain, p.knock_db, p.soft, p.room, p.tune, p.pedal) =
            (t.hammer, t.dynamics, t.tilt, t.unison, t.sustain, t.knock_db, t.soft, t.room, t.tune, t.pedal);
    }

    fn glide(&mut self, m: usize) {
        let k = 1.0 - (-(m as f32) / (0.02 * self.sr)).exp();
        let (p, t) = (&mut self.p, &self.target);
        for (a, b) in [
            (&mut p.resonance, t.resonance),
            (&mut p.noise, t.noise),
            (&mut p.lid, t.lid),
            (&mut p.distance, t.distance),
            (&mut p.width, t.width),
            (&mut p.space, t.space),
        ] {
            *a += (b - *a) * k;
        }
        self.strings.tune(p.tune);
        let was = self.pedal;
        let want = if self.footed { 1.0 } else { t.pedal };
        self.pedal += (want - self.pedal) * (1.0 - (-(m as f32) / (0.025 * self.sr)).exp());
        if (self.pedal - want).abs() < 1e-3 {
            self.pedal = want;
        }
        // the dampers leaving (or landing on) all the strings at once stir them
        if was < 0.5 && self.pedal >= 0.5 {
            self.thump.0 = self.thump.0.max(0.0022);
        } else if was >= 0.5 && self.pedal < 0.5 {
            self.thump.0 = self.thump.0.max(0.0014);
        }
    }

    /// Renders `n` samples; each finished stretch goes to `sink(offset, l, r)`, scaled by the
    /// output gains (gliding from the previous call's).
    pub fn process(&mut self, n: usize, gl: f32, gr: f32, mut sink: impl FnMut(usize, &[f32], &[f32])) {
        let sr = self.sr;
        let mut done = 0;
        // a note struck in this block has this block's touch: only what sounds on glides
        self.strike_params();
        while done < n {
            self.apply_due();
            let mut m = (n - done).min(CHUNK);
            if let Some(e) = self.events.first() {
                m = m.min((e.at - self.now) as usize).max(1);
            }
            if self.idle && (self.target.pedal > 0.0) == (self.pedal > 0.0) {
                self.p = self.target;
                self.gain = (gl, gr);
                self.now += m as u64;
                done += m;
                continue;
            }
            self.idle = false;
            self.glide(m);
            let (mut l, mut r) = ([0f32; CHUNK], [0f32; CHUNK]);

            // the strings that were struck
            let up = self.pedal * self.pedal * (3.0 - 2.0 * self.pedal);
            let mut struck = 0u128;
            self.lift = [up; KEYS];
            let modes: usize = self.voices.iter().map(Voice::modes).sum();
            self.cull = if modes > MODE_BUDGET { (self.cull * 1.3).min(1e3) } else { (self.cull * 0.97).max(1.0) };
            for v in self.voices.iter_mut().filter(|v| v.on) {
                let k = (v.key - LOW) as usize;
                if v.held {
                    self.lift[k] = 1.0;
                }
                if !v.choked && v.level > 2e-4 {
                    struck |= 1 << k;
                }
                let damp = if v.choked {
                    1.0
                } else if v.held {
                    0.0
                } else {
                    1.0 - up
                };
                v.set_damper(damp, sr);
                v.render(&self.knock, &mut l, &mut r, m, self.cull);
            }

            // the action's thuds, also felt by the open strings
            let mut bridge = [0f32; CHUNK];
            let (thump_goal, a) = (self.thump.0, 1.0 - (-std::f32::consts::TAU * 190.0 / sr).exp());
            self.thump.0 *= (-(m as f32) / (0.028 * sr)).exp();
            for i in 0..m {
                self.thump.1 += (thump_goal - self.thump.1) * 0.01;
                let w = self.seed() as i32 as f32 / i32::MAX as f32;
                self.thump.2[0] += (w - self.thump.2[0]) * a;
                self.thump.2[1] += (self.thump.2[0] - self.thump.2[1]) * a;
                let t = self.thump.2[1] * self.thump.1 * 9.0 * self.p.noise;
                bridge[i] = (l[i] + r[i]) * 0.5 + t * 0.5;
                l[i] += t;
                r[i] += t * 0.8;
            }

            // the strings that ring along
            self.strings.render(&bridge, &self.lift, struck, self.p.resonance * RESONANCE, &mut l, &mut r, m, sr);

            self.stage(&mut l, &mut r, m);

            let (g0, g1) = self.gain;
            let inv = 1.0 / m as f32;
            let mut pk = 0f32;
            for i in 0..m {
                let t = (i + 1) as f32 * inv;
                pk = pk.max(l[i].abs()).max(r[i].abs());
                l[i] *= HEADROOM * (g0 + (gl - g0) * t);
                r[i] *= HEADROOM * (g1 + (gr - g1) * t);
            }
            self.gain = (gl, gr);
            sink(done, &l[..m], &r[..m]);
            if pk > 3e-6 || self.voices.iter().any(|v| v.on) || !self.strings.quiet() {
                self.quiet = 0;
            } else {
                self.quiet += m;
                if self.quiet > (0.4 * sr) as usize && self.pedal == self.target.pedal && !self.footed {
                    self.idle = true;
                    self.hall.reset();
                }
            }
            self.now += m as u64;
            done += m;
        }
    }

    /// Lid, microphones and the room.
    fn stage(&mut self, l: &mut [f32; CHUNK], r: &mut [f32; CHUNK], m: usize) {
        let sr = self.sr;
        let p = self.p;
        // the shut lid and the distance both take the top away; the lid also boxes the middle in
        let shut = 1.0 - p.lid.clamp(0.0, 1.0);
        let hi = 10f32.powf((AIR - 9.0 * shut - 4.0 * p.distance) / 20.0);
        let mid = 10f32.powf(1.5 * shut / 20.0);
        let (a_hi, a_mid) = (1.0 - (-std::f32::consts::TAU * 3200.0 / sr).exp(), 1.0 - (-std::f32::consts::TAU * 420.0 / sr).exp());
        // right at the strings the bass is as strong as they are; a few metres away it thins out
        let low = 10f32.powf(-(1.0 + 4.5 * p.distance) / 20.0) - 1.0;
        let a_low = 1.0 - (-std::f32::consts::TAU * 130.0 / sr).exp();
        let w = p.width * (1.0 - 0.45 * p.distance);
        let dry = 1.0 - 0.45 * p.distance;
        let wet_to = p.space * (0.74 + 0.74 * p.distance);
        let (mut wl, mut wr) = ([0f32; CHUNK], [0f32; CHUNK]);
        for i in 0..m {
            for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                self.tone.lp[c] += (*x - self.tone.lp[c]) * a_hi;
                self.tone.low[c] += (*x - self.tone.low[c]) * a_low;
                self.tone.mid[c] += (*x - self.tone.mid[c]) * a_mid;
                *x = self.tone.lp[c] + (*x - self.tone.lp[c]) * hi + self.tone.mid[c] * (mid - 1.0) + self.tone.low[c] * low;
            }
            (wl[i], wr[i]) = (0.7 * l[i] + 0.3 * r[i], 0.7 * r[i] + 0.3 * l[i]);
            let (a, b) = ((l[i] + r[i]) * 0.5, (l[i] - r[i]) * 0.5 * w);
            (l[i], r[i]) = ((a + b) * dry, (a - b) * dry);
        }
        self.hall.process(&mut wl[..m], &mut wr[..m]);
        for i in 0..m {
            self.wet += (wet_to - self.wet) * 0.002;
            l[i] += wl[i] * self.wet;
            r[i] += wr[i] * self.wet;
        }
    }

    /// Fills `out` with how strongly each string moves now: struck, then ringing along (linear).
    pub fn motion(&self, out: &mut [[f32; KEYS]; 2]) {
        *out = [[0.0; KEYS]; 2];
        for v in self.voices.iter().filter(|v| v.on) {
            let k = (v.key - LOW) as usize;
            out[0][k] = out[0][k].max(v.level);
        }
        for (i, x) in out[1].iter_mut().enumerate() {
            *x = self.strings.level(i) * self.p.resonance * RESONANCE;
        }
    }

    pub fn pedal(&self) -> f32 {
        self.pedal
    }

    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    pub fn modes(&self) -> usize {
        self.voices.iter().map(Voice::modes).sum()
    }

    /// Standalone render (tests, tools): adds `l.len()` samples at unity gain, centre.
    pub fn render_into(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.process(l.len(), 1.0, 1.0, |o, a, b| {
            for i in 0..a.len() {
                l[o + i] += a[i];
                r[o + i] += b[i];
            }
        });
    }
}
