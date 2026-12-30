//! Synkopa Guitar: a classical guitar computed from its strings, its body and the two hands that
//! play it (channel kind `guitar`).
//!
//! ```text
//! notes ─ left hand (string, fret) ─► 6 strings × 144 damped modes ─► bridge ─► 192 modes of the
//!         right hand (pluck, mute) ──►      ▲ slides, hammers, nodes     │        body ─► mics ─► room
//!         skin on the winding, nails ───────┴──────── rings along ◄──────┘
//! ```
//!
//! One [`GuitarInst`] per channel lives on the audio thread, made off it, like the piano's: six
//! strings are one thing, not a set of voices, and a note takes the string a hand would take.
//! There are no recordings; the numbers were measured on notes of a real instrument
//! (`docs/guitar.md`).
//!
//! Real time: nothing here allocates, locks or does I/O once built, and the work is bounded by
//! the six strings.

pub mod between;
mod body;
pub mod hand;
pub mod noise;
pub mod string;

use crate::model::Id;
use crate::piano::hall::{self, Hall};
use crate::synth::{pan_gains, Dest};
use between::{Attack, Between};
use body::Body;
use hand::{Hand, Seen, Want};
use noise::{Blow, Burst, Rng, Squeak};
use string::{Str, Touch, NYLON, SCALE};

pub const STRINGS: usize = 6;
pub const CHUNK: usize = 32;
const MAX_EVENTS: usize = 1024;
const OUT_CAP: usize = 8192;
/// Output level: one firm note near −12 dBFS.
/// How much longer strings ring than the dry measured notes: fitted to a performance (see `docs/guitar.md`).
const RING: f32 = 1.8;
const HEADROOM: f32 = 0.30 * 0.71;

/// Keys under the guitar's range choose how the notes above them are played while they are held.
pub mod art {
    pub const LEGATO: u8 = 24;
    pub const VIBRATO: u8 = 25;
    pub const MUTE: u8 = 26;
    pub const DOWN: u8 = 27;
    pub const HARMONIC: u8 = 28;
    pub const SLIDE_IN: u8 = 29;
    pub const UP: u8 = 30;
    pub const SLIDE_OUT: u8 = 31;
    pub const KNOCK: u8 = 32;
    pub const DEAD: u8 = 33;
    pub const BEND: u8 = 34;
    pub const FIRST: u8 = 24;
    pub const LAST: u8 = 35;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Flesh .. nail .. pick, 0..1.
    pub attack: f32,
    /// Where the right hand plucks: at the bridge .. over the fretboard, 0..1.
    pub position: f32,
    pub dynamics: f32,
    /// Length of the ring, ×.
    pub sustain: f32,
    /// How far notes ring past their end, 0..1.
    pub let_ring: f32,
    /// Strings that ring along, 0..2.
    pub resonance: f32,
    /// Fingertips, nails, squeaks, 0..2.
    pub noise: f32,
    /// Time from the first to the last string of a chord, ms.
    pub strum: f32,
    /// Palm on the bridge, 0..1.
    pub mute: f32,
    /// Vibrato of held notes, 0..1 (the wheel adds to it).
    pub vibrato: f32,
    pub width: f32,
    pub space: f32,
    pub room: f32,
    /// Semitones.
    pub tune: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            attack: 0.3,
            position: 0.5,
            dynamics: 1.0,
            sustain: 1.0,
            let_ring: 0.6,
            resonance: 1.0,
            noise: 1.0,
            strum: 30.0,
            mute: 0.0,
            vibrato: 0.0,
            width: 1.0,
            space: 0.2,
            room: 0.6,
            tune: 0.0,
        }
    }
}

/// A note as the hands have it.
#[derive(Clone, Copy, Debug, Default)]
struct Hit {
    id: u32,
    key: u8,
    vel: f32,
    gain: f32,
    fine: f32,
    arts: u16,
    string: Option<u8>,
    /// Part of a strum: down 1, up -1.
    stroke: i8,
}

#[derive(Clone, Copy)]
enum Ev {
    Off {
        id: u32,
    },
    Art {
        bit: u16,
        on: bool,
    },
    On(Hit),
    Slide {
        key: u8,
        len: u32,
    },
    /// The right hand's part of a note the left hand has placed.
    Pluck {
        s: u8,
        hit: Hit,
        force: f32,
    },
}

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    ev: Ev,
}

impl Event {
    /// Time order; at one instant notes end first, then the way of playing changes, then notes
    /// start, and slides move what plays by then.
    fn key(&self) -> (u64, u8) {
        let k = match self.ev {
            Ev::Off { .. } => 0,
            Ev::Art { on: false, .. } => 0,
            Ev::Art { .. } => 1,
            Ev::On(_) => 2,
            Ev::Slide { .. } => 3,
            Ev::Pluck { .. } => 4,
        };
        (self.at, k)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Move {
    /// Over the frets, or by pulling the string aside.
    Slide,
    Bend,
}

/// What the two hands do on one string.
#[derive(Clone, Copy)]
struct Finger {
    hit: Hit,
    held: bool,
    /// Pitch the finger stops, semitones above the open string; the finger's own place while it moves.
    fret: f32,
    place: f32,
    blur: f32,
    path: Option<(Move, f32, f32, f32, f32)>,
    /// Pitch as heard so far (contacts are not instant).
    semi: f32,
    fine: f32,
    /// Seconds since the string was struck and since the note ended.
    t: f32,
    freed: f32,
    phase: f32,
    rate: f32,
    sway: f32,
    swing: f32,
    early: f32,
    /// Seconds a finger still lies on the string before it plucks, or on a node.
    land: f32,
    node: f32,
    at: f32,
    /// Skin speed for a hand that only shifts, m/s and seconds left.
    shift: (f32, f32),
    pan: f32,
}

impl Default for Finger {
    fn default() -> Self {
        Self {
            hit: Hit::default(),
            held: false,
            fret: 0.0,
            place: 0.0,
            blur: 0.002,
            path: None,
            semi: 0.0,
            fine: 0.0,
            t: 0.0,
            freed: 1e3,
            phase: 0.0,
            rate: 5.4,
            sway: 0.0,
            swing: 1.0,
            early: 0.0,
            land: 0.0,
            node: 0.0,
            at: 0.0,
            shift: (0.0, 0.0),
            pan: 0.0,
        }
    }
}

pub struct GuitarInst {
    pub chan: Id,
    sr: f32,
    target: Params,
    p: Params,
    strings: [Str; STRINGS],
    fingers: [Finger; STRINGS],
    squeaks: [Squeak; STRINGS],
    /// The push of each finger through the string into the top, and what of it the strings feel.
    pushes: [Blow; STRINGS],
    knock: noise::Buf,
    between: Between,
    live_play: bool,
    /// Fingertip or nail on each string, and knocks on the wood.
    ticks: [Burst; STRINGS],
    wood: [Burst; 2],
    blow: Blow,
    /// What each string put on the bridge in the last stretch.
    pull: [[f32; CHUNK]; STRINGS],
    body: Body,
    rock: Body,
    hand: Hand,
    hall: Hall,
    events: Vec<Event>,
    now: u64,
    next_id: u32,
    live: [u32; 128],
    arts: u16,
    /// Live pedal, pitch wheel (semitones) and modulation wheel.
    foot: bool,
    wheel: f32,
    modw: f32,
    strummed: (u64, bool),
    pub dest: Option<Dest>,
    rng: Rng,
    /// Where the right hand has wandered, metres, and how much nail it shows.
    drift: [f32; 2],
    wet: f32,
    /// The room's treble: a small bright room, where the shared hall is a dark one.
    air: [f32; 2],
    /// The microphones' presence bell (middle, side) and the side's treble.
    bell: [[f32; 2]; 2],
    side: f32,
    low: [f32; 2],
    gain: (f32, f32),
    idle: bool,
    quiet: usize,
    fade: f32,
    fading: bool,
    out: (Vec<f32>, Vec<f32>),
    wrote: bool,
}

fn has(arts: u16, key: u8) -> bool {
    arts >> (key - art::FIRST) & 1 == 1
}

/// Metres from the nut to fret `f`.
fn reach(f: f32) -> f32 {
    SCALE * (1.0 - 2f32.powf(-f / 12.0))
}

impl GuitarInst {
    pub fn new(chan: Id, p: Params, sr: f32) -> Self {
        Self::build(chan, p, sr, hall::ir(sr, p.room))
    }

    fn build(chan: Id, p: Params, sr: f32, ir: std::sync::Arc<hall::Ir>) -> Self {
        let eat = string::appetite();
        let body = Body::new(sr);
        let mut between = Between::new(sr);
        between.sit_in(&body);
        Self {
            chan,
            sr,
            target: p,
            p,
            strings: NYLON.map(|m| Str::new(m, eat.clone(), sr)),
            fingers: [Finger::default(); STRINGS],
            squeaks: [Squeak::default(); STRINGS],
            pushes: [Blow::default(); STRINGS],
            knock: [0.0; CHUNK],
            between,
            live_play: false,
            ticks: [Burst::default(); STRINGS],
            wood: [Burst::default(); 2],
            blow: Blow::default(),
            pull: [[0.0; CHUNK]; STRINGS],
            body,
            rock: Body::rocking(sr),
            hand: Hand { at: 1.0 },
            hall: Hall::new(sr, ir),
            events: Vec::with_capacity(MAX_EVENTS),
            now: 0,
            next_id: 1,
            live: [0; 128],
            arts: 0,
            foot: false,
            wheel: 0.0,
            modw: 0.0,
            strummed: (0, false),
            dest: None,
            rng: Rng(0x2545_F491 ^ (chan as u32).wrapping_mul(0x9E37_79B9) | 1),
            drift: [0.0; 2],
            wet: 0.0,
            air: [0.0; 2],
            bell: [[0.0; 2]; 2],
            side: 0.0,
            low: [0.0; 2],
            gain: (0.0, 0.0),
            idle: true,
            quiet: 0,
            fade: 1.0,
            fading: false,
            out: (vec![0.0; OUT_CAP], vec![0.0; OUT_CAP]),
            wrote: false,
        }
    }

    pub fn set_params(&mut self, p: &Params) {
        self.target = *p;
    }

    pub fn busy(&self) -> bool {
        !self.idle || !self.events.is_empty()
    }

    fn push(&mut self, e: Event) {
        if self.events.len() < self.events.capacity() {
            let k = e.key();
            let at = self.events.partition_point(|x| x.key() <= k);
            self.events.insert(at, e);
        }
    }

    fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    /// A sequenced note: starts `delay` samples from now, lasts `len`. `string` (0 = lowest) is
    /// the player's own choice from a tablature.
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32, string: Option<u8>) {
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        self.live_play = false;
        let at = self.now + delay as u64;
        let end = at + len.max(1) as u64;
        self.dest = Some(dest);
        let _ = pan_gains(pan);
        if (art::FIRST..=art::LAST).contains(&key) {
            let bit = 1 << (key - art::FIRST);
            self.push(Event { at, ev: Ev::Art { bit, on: true } });
            self.push(Event { at: end, ev: Ev::Art { bit, on: false } });
            return;
        }
        let id = self.new_id();
        self.push(Event { at, ev: Ev::On(Hit { id, key, vel, gain, fine, arts: 0, string, stroke: 0 }) });
        self.push(Event { at: end, ev: Ev::Off { id } });
    }

    /// Tells the hands what they will have to play next, `delay` samples from now: they get ready.
    pub fn coming(&mut self, delay: u32, high: u8, low: u8, notes: u8) {
        self.between.coming(Attack { at: self.now + delay as u64, high, low, notes });
    }

    /// A slide note: the nearest sounding string is taken to `key` over `len` samples.
    pub fn slide(&mut self, delay: u32, key: u8, len: u32) {
        self.push(Event { at: self.now + delay as u64, ev: Ev::Slide { key, len } });
    }

    pub fn key_down(&mut self, key: u8, vel: f32, dest: Dest) {
        let k = key as usize & 127;
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        self.dest = Some(dest);
        self.live_play = true;
        if (art::FIRST..=art::LAST).contains(&key) {
            self.push(Event { at: self.now, ev: Ev::Art { bit: 1 << (key - art::FIRST), on: true } });
            return;
        }
        let old = std::mem::take(&mut self.live[k]);
        if old != 0 {
            self.push(Event { at: self.now, ev: Ev::Off { id: old } });
        }
        let id = self.new_id();
        self.live[k] = id;
        self.push(Event { at: self.now, ev: Ev::On(Hit { id, key, vel, gain: 1.0, fine: 0.0, arts: 0, string: None, stroke: 0 }) });
    }

    pub fn key_up(&mut self, key: u8) {
        if (art::FIRST..=art::LAST).contains(&key) {
            self.push(Event { at: self.now, ev: Ev::Art { bit: 1 << (key - art::FIRST), on: false } });
            return;
        }
        let id = std::mem::take(&mut self.live[key as usize & 127]);
        if id != 0 {
            // pressed and let go before the same block: the note is still to come, and is a short one
            let waits = self.events.iter().any(|e| matches!(e.ev, Ev::On(h) if h.id == id));
            let at = self.now + if waits { (0.02 * self.sr) as u64 } else { 0 };
            self.push(Event { at, ev: Ev::Off { id } });
        }
    }

    pub fn sustain(&mut self, down: bool) {
        self.foot = down;
    }
    /// The pitch wheel, in semitones: fretted strings are pulled aside.
    pub fn bend(&mut self, semitones: f32) {
        self.wheel = semitones;
    }
    pub fn modulation(&mut self, x: f32) {
        self.modw = x;
    }

    pub fn all_notes_off(&mut self) {
        self.foot = false;
        for k in 0..128 {
            self.key_up(k);
        }
    }

    /// Transport restart: pending notes are dropped and everything sounding fades out fast.
    pub fn stop_all(&mut self) {
        self.events.clear();
        self.live = [0; 128];
        (self.arts, self.foot) = (0, false);
        self.fingers.iter_mut().for_each(|f| (f.held, f.path) = (false, None));
        self.fading = !self.idle;
    }

    /// Panic: nothing is heard any more, tails included.
    pub fn silence(&mut self) {
        self.stop_all();
        self.hush();
        self.hall.reset();
        self.idle = true;
    }

    fn hush(&mut self) {
        self.strings.iter_mut().for_each(Str::hush);
        self.body.reset();
        self.rock.reset();
        self.squeaks = [Squeak::default(); STRINGS];
        self.pushes = [Blow::default(); STRINGS];
        self.knock = [0.0; CHUNK];
        self.between.reset();
        self.ticks = [Burst::default(); STRINGS];
        self.wood = [Burst::default(); 2];
        self.pull = [[0.0; CHUNK]; STRINGS];
        self.fingers = [Finger::default(); STRINGS];
        self.low = [0.0; 2];
        (self.fade, self.fading) = (1.0, false);
    }

    fn open(s: usize) -> u8 {
        NYLON[s].key
    }

    /// Everything due now. Notes that start together are one chord for the hand.
    fn apply_due(&mut self) {
        let mut chord = [Hit::default(); STRINGS];
        let mut n = 0;
        let mut taken = 0u8;
        while let Some(e) = self.events.first().copied().filter(|e| e.at <= self.now) {
            if n > 0 && !matches!(e.ev, Ev::On(_)) {
                self.fret(&mut chord, n);
                n = 0;
                // what the hand just decided comes first
                continue;
            }
            self.events.remove(0);
            match e.ev {
                Ev::Off { id } => self.let_go(id),
                Ev::Art { bit, on } => {
                    if on && bit == 1 << (art::KNOCK - art::FIRST) {
                        self.knock(0.8);
                    }
                    self.arts = if on { self.arts | bit } else { self.arts & !bit };
                }
                Ev::On(mut h) => {
                    h.arts = self.arts;
                    if n < STRINGS {
                        chord[n] = h;
                        n += 1;
                    }
                }
                Ev::Slide { key, len } => {
                    if let Some(s) = self.nearest(key, taken) {
                        taken |= 1 << s;
                        let how = if has(self.arts, art::BEND) { Move::Bend } else { Move::Slide };
                        self.travel(s, key as f32 - Self::open(s) as f32, len as f32 / self.sr, how);
                    }
                }
                Ev::Pluck { s, hit, force } => self.pluck(s as usize, hit, force),
            }
        }
        if n > 0 {
            self.fret(&mut chord, n);
        }
    }

    fn nearest(&self, key: u8, taken: u8) -> Option<usize> {
        let gap = |s: usize| (Self::open(s) as f32 + self.fingers[s].fret - key as f32).abs();
        (0..STRINGS)
            .filter(|&s| self.fingers[s].held && taken >> s & 1 == 0 && key >= Self::open(s) && key <= Self::open(s) + 24)
            .min_by(|&a, &b| gap(a).total_cmp(&gap(b)))
    }

    fn let_go(&mut self, id: u32) {
        let Some(s) = self.fingers.iter().position(|f| f.held && f.hit.id == id) else { return };
        let out = has(self.fingers[s].hit.arts, art::SLIDE_OUT) && self.fingers[s].fret > 2.0;
        if out {
            // the finger runs down the neck and leaves the string on the way
            let to = (self.fingers[s].fret - 7.0).max(1.0);
            self.travel(s, to, 0.26, Move::Slide);
        }
        let f = &mut self.fingers[s];
        (f.held, f.freed) = (false, 0.0);
        if !out && self.p.let_ring < 0.9 && !self.foot {
            let g = 0.0011 * self.p.noise * (0.5 + 0.5 * f.hit.vel);
            self.ticks[s].start(g, 900.0, 0.9, 0.002, 0.012, self.sr);
        }
    }

    fn knock(&mut self, v: f32) {
        self.idle = false;
        // the heel of the hand, its bones a moment later, and all six strings shaken by it
        self.blow.start(1.5 * v, 0.0034 + 0.0006 * self.rng.next(), self.sr);
        self.wood[1].start(0.22 * v, 1500.0, 1.5, 0.0003, 0.0045, self.sr);
        for s in &mut self.strings {
            s.shake(0.016 * v);
        }
    }

    fn travel(&mut self, s: usize, to: f32, secs: f32, how: Move) {
        let f = &mut self.fingers[s];
        f.path = Some((how, f.place, to, 0.0, secs.max(0.02)));
        if how == Move::Slide {
            self.hand.follow(std::iter::once(to.round() as i32));
        }
    }

    /// The left hand puts a chord (or a note) down and tells the right one what to pluck.
    fn fret(&mut self, chord: &mut [Hit; STRINGS], n: usize) {
        self.idle = false;
        self.quiet = 0;
        if self.fading {
            self.hush();
        }
        let hits = &mut chord[..n];
        for h in hits.iter_mut() {
            while h.key < hand::LOWEST {
                h.key += 12;
            }
            while h.key as i32 > Self::open(5) as i32 + hand::FRETS {
                h.key -= 12;
            }
        }
        hits.sort_unstable_by_key(|h| std::cmp::Reverse(h.key));
        let loud = hits.iter().map(|h| h.vel * h.gain).fold(0f32, f32::max).min(1.5);
        self.between.struck(Attack { at: self.now, high: hits[0].key, low: hits[n - 1].key, notes: n as u8 }, loud, self.live_play);
        if n == 1 {
            if let Some(s) = self.joins(&hits[0]) {
                self.join(s, hits[0]);
                return;
            }
            if has(hits[0].arts, art::HARMONIC) {
                self.harmonic(hits[0]);
                return;
            }
        }
        let seen: [Seen; STRINGS] = std::array::from_fn(|s| Seen {
            open: Self::open(s),
            held: self.fingers[s].held,
            ringing: self.strings[s].level > 0.02,
            key: self.fingers[s].hit.key,
        });
        let want: [Want; STRINGS] =
            std::array::from_fn(|i| if i < n { Want { key: hits[i].key, string: hits[i].string } } else { Want::default() });
        let at = hand::place(&want[..n], &seen, self.hand);
        let was = self.hand.at;
        self.hand.follow((0..n).filter_map(|i| at[i].map(|s| hits[i].key as i32 - Self::open(s as usize) as i32)));
        let moved = self.hand.at - was;

        // the right hand: down is from the thick strings to the thin ones
        let count = at[..n].iter().flatten().count();
        let recent = self.now.saturating_sub(self.strummed.0) < (0.45 * self.sr) as u64;
        let up = if has(hits[0].arts, art::UP) { true } else { !has(hits[0].arts, art::DOWN) && count > 3 && recent && !self.strummed.1 };
        let total = if count > 2 { self.target.strum * 1e-3 * self.sr } else { 0.0 };
        if count > 2 {
            self.strummed = (self.now, up);
        }
        let mut order = 0;
        for i in 0..n {
            let i = if up { i } else { n - 1 - i };
            let (mut h, Some(s)) = (hits[i], at[i]) else { continue };
            if total > 0.0 {
                h.stroke = if up { -1 } else { 1 };
            }
            let su = s as usize;
            if !has(h.arts, art::HARMONIC)
                && moved.abs() > 2.0
                && self.strings[su].make.winding > 0.0
                && self.fingers[su].fret > 0.5
                && self.rng.next() > 0.1
            {
                // the hand shifts with a finger still resting on a wound string
                self.fingers[su].shift = (moved.abs().min(7.0) * 0.032 / 0.075, 0.075);
            }
            let k = order as f32 / (count.max(2) - 1) as f32;
            // a stroke speeds up and its first strings take most of the weight
            let force = if total > 0.0 {
                (if up { 0.80 } else { 1.0 }) * (1.0 - 0.18 * k + 0.09 * self.rng.next())
            } else {
                1.0 + 0.04 * self.rng.next()
            };
            let late = (total * (k * 1.15 - 0.15 * k * k)) as u64;
            order += 1;
            let ringing = self.strings[su].level > 0.004;
            if ringing && late == 0 {
                self.fingers[su].land = 0.006;
            }
            let wait = if ringing { (0.005 * self.sr) as u64 } else { 0 };
            self.fingers[su].hit = h;
            self.fingers[su].held = true;
            self.push(Event { at: self.now + late + wait, ev: Ev::Pluck { s, hit: h, force } });
        }
    }

    /// The string a note is hammered on or pulled off, if it is played that way: asked for by
    /// key, or a short overlap with a note close by (the way melodies are drawn legato).
    fn joins(&self, h: &Hit) -> Option<usize> {
        let asked = has(h.arts, art::LEGATO);
        (0..STRINGS)
            .filter(|&s| {
                let (f, o) = (&self.fingers[s], Self::open(s));
                let gap = h.key as i32 - f.hit.key as i32;
                if h.key < o || gap == 0 || gap.abs() > 5 || self.strings[s].level < 0.01 {
                    return false;
                }
                if h.string.is_some_and(|x| x as usize != s) {
                    return false;
                }
                let soon = self
                    .events
                    .iter()
                    .any(|e| matches!(e.ev, Ev::Off { id } if id == f.hit.id) && e.at < self.now + (0.09 * self.sr) as u64);
                (asked && (f.held || f.freed < 0.06)) || (f.held && soon)
            })
            .min_by_key(|&s| (h.key as i32 - self.fingers[s].hit.key as i32).abs())
    }

    fn join(&mut self, s: usize, h: Hit) {
        let to = h.key as f32 - Self::open(s) as f32;
        let from = self.fingers[s].fret;
        let v = 0.35 + 0.65 * h.vel;
        let f = &mut self.fingers[s];
        (f.hit, f.held, f.path, f.fret, f.place, f.semi, f.freed) = (h, true, None, to, to, to, 1e3);
        (f.t, f.fine) = (0.0, h.fine * 0.01);
        self.hand.follow(std::iter::once(to as i32));
        let level = self.strings[s].level;
        if to > from {
            self.strings[s].refret(to, 0.020 * v, 900.0 + 900.0 * h.vel);
            self.ticks[s].start(0.002 * v * self.p.noise, 700.0, 0.8, 0.0008, 0.006, self.sr);
        } else {
            // the finger leaves sideways and plucks the longer string where it stood
            self.strings[s].refret(to, 0.0, 1000.0);
            let at = self.strings[s].length() * 2f32.powf(-(from - to) / 12.0);
            self.strings[s].pluck((0.25 * v).max(level * 0.3), at, 2200.0, 0.5);
        }
    }

    /// A natural harmonic that sounds the key asked for, or one an octave over a fretted note.
    fn harmonic(&mut self, h: Hit) {
        let mut best: Option<(usize, f32, f32, f32)> = None;
        for s in 0..STRINGS {
            for (semi, at) in [(12.0, 0.5), (19.02, 1.0 / 3.0), (24.0, 0.25), (27.86, 0.2)] {
                let off = (Self::open(s) as f32 + semi - h.key as f32).abs();
                let c = off * 10.0 + semi * 0.1 + if self.fingers[s].held { 20.0 } else { 0.0 };
                if off < 0.3 && best.is_none_or(|b| c < b.3) {
                    best = Some((s, 0.0, at, c));
                }
            }
        }
        let (s, fret, at) = best.map_or_else(
            || {
                let k = h.key as i32 - 12;
                let s = (0..STRINGS).rev().find(|&s| k >= Self::open(s) as i32).unwrap_or(0);
                (s, (k - Self::open(s) as i32).max(0) as f32, 0.5)
            },
            |b| (b.0, b.1, b.2),
        );
        let mut hit = h;
        hit.key = (Self::open(s) as f32 + fret) as u8;
        let f = &mut self.fingers[s];
        (f.hit, f.held, f.at) = (hit, true, at);
        self.fingers[s].land = 0.006;
        self.push(Event { at: self.now + (0.005 * self.sr) as u64, ev: Ev::Pluck { s: s as u8, hit, force: 1.6 } });
    }

    fn pluck(&mut self, s: usize, h: Hit, force: f32) {
        let p = self.target;
        let o = Self::open(s) as f32;
        let to = h.key as f32 - o;
        let v = h.vel.clamp(0.0, 1.0);
        let (r0, r1, r2) = (self.rng.next(), self.rng.next(), self.rng.next());
        // no hand plucks twice in the same place
        self.drift = [self.drift[0] * 0.8 + 0.03 * r1, self.drift[1] * 0.7 + 0.5 * r0];
        let f = &mut self.fingers[s];
        if f.hit.id != h.id {
            return;
        }
        (f.path, f.fret, f.place, f.semi) = (None, to, to, to);
        (f.t, f.land, f.freed, f.fine) = (0.0, 0.0, if f.held { 1e3 } else { 0.0 }, h.fine * 0.01);
        (f.phase, f.rate) = (0.0, 5.3 + 0.35 * r2);
        f.node = if has(h.arts, art::HARMONIC) { 0.045 } else { 0.0 };
        if has(h.arts, art::SLIDE_IN) && to > 2.0 {
            let from = (to - 3.0).max(1.0);
            (f.fret, f.place, f.semi) = (from, from, from);
            f.path = Some((Move::Slide, from, to, 0.0, 0.11));
        }
        let dead = has(h.arts, art::DEAD);
        let loud = 10f32.powf((v - 1.0) * 26.0 * p.dynamics / 20.0) * h.gain * force;
        // flesh rounds the corner of the string off, a nail less, a pick hardly; so does a soft touch
        // a stroke is played with the nails' backs, harder still on the way up
        let nail = if h.stroke == 0 { 0.0 } else { 0.14 + if h.stroke < 0 { 0.12 } else { 0.0 } };
        let soft = 1500.0 * 14f32.powf(p.attack + nail) * (0.25 + 1.1 * v * v) * (1.0 + self.drift[1]) * if dead { 0.7 } else { 1.0 };
        let at = (0.035 + 0.21 * p.position + self.drift[0] + 0.008 * r2 - 0.02 * (v - 0.6)).min(0.4 * self.strings[s].length().max(0.2))
            * if f.node > 0.0 { 0.6 } else { 1.0 };
        let semi = f.semi;
        let (ring, touch) = (RING * self.p.sustain, self.touch(s));
        self.strings[s].tune(semi + self.p.tune, ring, touch);
        self.strings[s].pluck(loud, at, soft, (0.7 + 0.20 * r2).min(0.95));
        // the brush of the fingertip before the string goes
        let n = p.noise * loud;
        self.wood[0].start(0.18 * n, 620.0 * (1.0 + 0.35 * r1), 0.9, 0.0008, 0.007, self.sr);
        self.pushes[s].start(-2.0 * n * (1.0 + 0.3 * r0), 0.004 * (1.0 + 0.25 * r2), self.sr);
        if dead {
            self.fingers[s].node = 0.0;
        }
    }

    fn touch(&self, s: usize) -> Touch {
        let f = &self.fingers[s];
        let p = &self.p;
        let mut t = Touch { palm: p.mute, ..Touch::default() };
        if has(f.hit.arts, art::MUTE) {
            t.palm = t.palm.max(0.6);
        }
        if has(f.hit.arts, art::DEAD) {
            t.flesh = 48.0;
        }
        if f.land > 0.0 {
            t.flesh = t.flesh.max(420.0);
        }
        if f.node > 0.0 {
            (t.node, t.at) = (1.0, f.at);
        }
        if !f.held && f.path.is_none() && !self.foot {
            // the finger lifts off a fretted string and lies on it for a moment
            // (a harmonic has no finger on it any more, an open string none to lift)
            let free = if has(f.hit.arts, art::HARMONIC) {
                0.25
            } else if f.fret == 0.0 {
                0.7
            } else {
                1.0
            };
            let k = (1.0 - p.let_ring).clamp(0.0, 1.0) * free;
            t.flesh = t.flesh.max(34.0 * k * k);
        } else if !f.held && !self.foot {
            t.flesh = t.flesh.max(9.0);
        }
        // a moving finger holds the string less firmly against the frets
        if matches!(f.path, Some((Move::Slide, ..))) {
            t.flesh = t.flesh.max(1.8);
        }
        t
    }

    /// One stretch of one string: where the finger is, what it touches, how the pitch moves.
    fn play(&mut self, s: usize, m: usize) {
        let dt = m as f32 / self.sr;
        let mut skin = 0.0;
        let mut kick = 0.0;
        let f = &mut self.fingers[s];
        f.t += dt;
        f.freed += dt;
        f.land = (f.land - dt).max(0.0);
        f.node = (f.node - dt).max(0.0);
        if let Some((how, a, b, t, len)) = f.path {
            let t = t + dt;
            let x = (t / len).min(1.0);
            // the hand starts and stops softly
            let y = x * x * (3.0 - 2.0 * x);
            let y = match how {
                // a slide leaves at once and slows into its fret
                Move::Slide => 0.35 * y + 0.65 * (1.0 - (1.0 - x) * (1.0 - x)),
                // a bend pushes against a string that pushes back harder and harder
                Move::Bend => 0.3 * x + 0.7 * y,
            };
            let place = a + (b - a) * y;
            match how {
                Move::Slide => {
                    skin = (reach(place) - reach(f.place)).abs() / dt;
                    // the fret in front of the finger stops the string
                    // frets that fly by blur into one run, a slow finger lets each be heard
                    let rush = ((b - a).abs() / len / 40.0).min(1.0);
                    f.blur = 0.0018 + 0.002 * rush;
                    let stop = if x >= 1.0 { b } else { (place - 0.15 - f.early).ceil().clamp(a.min(b), a.max(b)) };
                    if stop != f.fret {
                        let thick = if self.strings[s].make.winding > 0.0 { 0.3 } else { 1.0 };
                        kick = 0.6
                            * (0.008 + 0.07 * self.strings[s].level.min(0.5))
                            * (1.0 - 0.2 * rush)
                            * thick
                            * (0.4 + 1.2 * self.rng.next().abs());
                        f.fret = stop;
                        // the hand does not pass the frets like a ruler
                        f.early = 0.3 * self.rng.next();
                    }
                }
                Move::Bend => f.fret = place,
            }
            f.place = place;
            f.path = if x >= 1.0 { None } else { Some((how, a, b, t, len)) };
        }
        if f.shift.1 > 0.0 {
            skin = f.shift.0;
            f.shift.1 -= dt;
        }
        // the skin takes some milliseconds to stop the string at the next fret
        f.semi += (f.fret - f.semi) * (1.0 - (-dt / f.blur).exp());
        if (f.semi - f.fret).abs() < 1e-3 {
            f.semi = f.fret;
        }
        let mut semi = f.semi + f.fine + self.p.tune;
        if f.fret > 0.0 {
            semi += self.wheel;
            // a hand rocks along the string once the note has settled
            let deep = if has(f.hit.arts, art::VIBRATO) { 1.0 } else { self.p.vibrato };
            let deep = (deep + self.modw).min(1.6);
            // a finger is never quite still, least of all while it pushes the string aside
            let push = matches!(f.path, Some((Move::Bend, ..))) || f.fret.fract().abs() > 0.02 || has(f.hit.arts, art::BEND);
            f.sway = (f.sway + 3.0 * dt.sqrt() * self.rng.next() - 5.0 * dt * f.sway).clamp(-2.0, 2.0);
            if f.held || self.foot {
                semi += f.sway * if push { 0.030 } else { 0.010 } * (f.t / 0.15).min(1.0);
            }
            if deep > 0.0 && (f.held || self.foot) {
                // measured on real players: about ten cents either way, five to the second, each
                // swing its own size; it starts slowly and a little late
                let grow = ((f.t - 0.18) / 0.5).clamp(0.0, 1.0);
                f.phase += f.rate * (0.88 + 0.12 * grow) * dt;
                if f.phase >= 1.0 {
                    f.phase -= 1.0;
                    f.rate = (f.rate * 0.7 + 0.3 * 5.2 + 0.35 * self.rng.next()).clamp(4.4, 6.0);
                    f.swing = 1.0 + 0.3 * self.rng.next();
                }
                let w = (f.phase * std::f32::consts::TAU).sin();
                // the hand pulls towards the bridge more readily than it pushes away
                semi += 0.10 * deep * grow * f.swing * (w + 0.18 * (1.0 - w * w) - 0.09);
            }
        }
        let f_slides = matches!(f.path, Some((Move::Slide, ..)));
        let st = &self.strings[s];
        // a string swinging wide is tighter: loud notes start a few cents sharp
        semi += 0.03 * (st.level * st.level).min(1.5);
        let wound = st.make.winding;
        let touch = self.touch(s);
        let ring = RING * self.p.sustain;
        // rounding keeps a still string from being worked out again every stretch
        let semi = (semi * 2048.0).round() / 2048.0;
        self.strings[s].tune(semi, ring, touch);
        if kick > 0.0 {
            self.strings[s].cross(kick);
            let g = kick * 1.3 * self.p.noise;
            self.ticks[s].start(g * 0.6, 2300.0, 0.9, 0.0008, 0.003, self.sr);
        }

        // the bridge as the others move it
        let mut x = [0f32; CHUNK];
        let k = 0.5 * self.p.resonance;
        for o in (0..STRINGS).filter(|&o| o != s) {
            for i in 0..m {
                x[i] += self.pull[o][i] * k;
            }
        }
        // every knock on the top sets the open strings ringing
        for i in 0..m {
            x[i] += self.knock[i] * k;
        }
        let mut out = [0f32; CHUNK];
        let moved = x[..m].iter().any(|v| v.abs() > 1e-6);
        if self.strings[s].awake || moved {
            self.strings[s].awake = true;
            self.strings[s].run(&x[..m], &mut out);
        }
        let level = match (skin > 0.0, wound > 0.0) {
            (false, _) => 0.0,
            (_, true) => self.p.noise * if f_slides { 0.05 } else { 0.13 },
            // bare nylon only whispers
            _ => self.p.noise * if f_slides { 0.02 } else { 0.0 },
        };
        self.squeaks[s].run(skin, level, self.sr, &mut self.rng, &mut out[..m]);
        self.ticks[s].run(&mut self.rng, &mut out[..m]);
        self.pull[s] = out;
        // a note long over leaves the string open again
        let f = &mut self.fingers[s];
        if !f.held && f.path.is_none() && f.fret != 0.0 && self.strings[s].level < 0.006 {
            let was = f.fret;
            (f.fret, f.place, f.semi, f.hit.arts) = (0.0, 0.0, 0.0, 0);
            self.strings[s].refret(self.p.tune, 0.0, 1000.0);
            if was > 0.0 && self.p.noise > 0.0 {
                let at = self.strings[s].length() * 2f32.powf(-was / 12.0);
                self.strings[s].pluck(0.008 * self.p.noise * f.hit.vel, at, 700.0, 0.5);
            }
        }
    }

    fn glide(&mut self, m: usize) {
        let k = 1.0 - (-(m as f32) / (0.02 * self.sr)).exp();
        let t = self.target;
        let p = &mut self.p;
        for (a, b) in [
            (&mut p.resonance, t.resonance),
            (&mut p.noise, t.noise),
            (&mut p.mute, t.mute),
            (&mut p.vibrato, t.vibrato),
            (&mut p.width, t.width),
            (&mut p.space, t.space),
            (&mut p.sustain, t.sustain),
            (&mut p.let_ring, t.let_ring),
            (&mut p.tune, t.tune),
        ] {
            *a += (b - *a) * k;
            if (*a - b).abs() < 1e-3 {
                *a = b;
            }
        }
        (p.attack, p.position, p.dynamics, p.strum, p.room) = (t.attack, t.position, t.dynamics, t.strum, t.room);
    }

    /// Renders `n` samples; each finished stretch goes to `sink(offset, l, r)`, scaled by the
    /// output gains (gliding from the previous call's).
    pub fn process(&mut self, n: usize, gl: f32, gr: f32, mut sink: impl FnMut(usize, &[f32], &[f32])) {
        let mut done = 0;
        while done < n {
            self.apply_due();
            let mut m = (n - done).min(CHUNK);
            if let Some(e) = self.events.first() {
                m = m.min((e.at - self.now) as usize).max(1);
            }
            if self.idle {
                self.p = self.target;
                self.gain = (gl, gr);
                self.now += m as u64;
                done += m;
                continue;
            }
            self.glide(m);
            for s in 0..STRINGS {
                self.play(s, m);
            }
            let mut x = [0f32; CHUNK];
            for p in &self.pull {
                for i in 0..m {
                    x[i] += p[i];
                }
            }
            let mut knock = [0f32; CHUNK];
            self.blow.run(&mut knock[..m]);
            for w in &mut self.wood {
                w.run(&mut self.rng, &mut knock[..m]);
            }
            for p in &mut self.pushes {
                p.run(&mut knock[..m]);
            }
            for i in 0..m {
                x[i] += knock[i];
            }
            let mut past = ([0f32; CHUNK], [0f32; CHUNK]);
            self.between.run(self.now, m, self.p.noise, &mut x, &mut past.0, &mut past.1);
            let (mut l, mut r) = ([0f32; CHUNK], [0f32; CHUNK]);
            let still = self.body.run(&x[..m], &mut l, &mut r);
            // the low strings press one end of the bridge, the high ones the other
            let mut y = [0f32; CHUNK];
            let rock = 0.75;
            for (s, p) in self.pull.iter().enumerate() {
                let side = [-1.0, -0.75, 0.6, -0.5, 0.75, 1.0][s] * rock;
                for i in 0..m {
                    y[i] += p[i] * side;
                }
            }
            for i in 0..m {
                y[i] += knock[i] * 0.4 * rock;
            }
            self.rock.run(&y[..m], &mut l, &mut r);
            self.between.heard(m, &l, &r);
            for i in 0..m {
                l[i] += past.0[i];
                r[i] += past.1[i];
            }
            self.stage(&mut l, &mut r, m);

            let (g0, g1) = self.gain;
            let inv = 1.0 / m as f32;
            let step = if self.fading { 1.0 / (0.012 * self.sr) } else { 0.0 };
            let mut pk = 0f32;
            for i in 0..m {
                let t = (i + 1) as f32 * inv;
                pk = pk.max(l[i].abs()).max(r[i].abs());
                self.fade = (self.fade - step).max(0.0);
                l[i] *= HEADROOM * self.fade * (g0 + (gl - g0) * t);
                r[i] *= HEADROOM * self.fade * (g1 + (gr - g1) * t);
            }
            self.gain = (gl, gr);
            sink(done, &l[..m], &r[..m]);
            if self.fading && self.fade <= 0.0 {
                self.hush();
            }
            if pk > 3e-6 || still > 1e-4 {
                self.quiet = 0;
            } else {
                self.quiet += m;
                if self.quiet > (0.4 * self.sr) as usize {
                    self.idle = true;
                    self.hall.reset();
                }
            }
            self.now += m as u64;
            done += m;
        }
    }

    /// Microphones and the room.
    fn stage(&mut self, l: &mut [f32; CHUNK], r: &mut [f32; CHUNK], m: usize) {
        let w = self.p.width;
        let (bright, share) = (noise::env("G_SH", 3.0), 0.25);
        let corner = 1.0 - (-std::f32::consts::TAU * 1500.0 / self.sr).exp();
        let (mut wl, mut wr) = ([0f32; CHUNK], [0f32; CHUNK]);
        // the box radiates its treble from one place: both microphones hear the same of it
        let (f, k) = ((std::f32::consts::PI * 1300.0 / self.sr).tan(), 1.0 / 0.9);
        let (d, up) = (1.0 / (1.0 + f * (f + k)), 10f32.powf(0.0 / 20.0) - 1.0);
        let (near, narrow) = (1.0 - (-std::f32::consts::TAU * 900.0 / self.sr).exp(), 0.8);
        for i in 0..m {
            let mut ms = [(l[i] + r[i]) * 0.5, (l[i] - r[i]) * 0.5];
            for (x, z) in ms.iter_mut().zip(&mut self.bell) {
                let hp = (*x - z[0] * (f + k) - z[1]) * d;
                let bp = f * hp + z[0];
                let lp = f * bp + z[1];
                (z[0], z[1]) = (f * hp + bp, f * bp + lp);
                *x += up * k * bp;
            }
            self.side += (ms[1] - self.side) * near;
            let s = self.side + (ms[1] - self.side) * narrow;
            (l[i], r[i]) = (ms[0] + s, ms[0] - s);
        }
        for i in 0..m {
            (wl[i], wr[i]) = (0.75 * l[i] + 0.25 * r[i], 0.75 * r[i] + 0.25 * l[i]);
            let (a, b) = ((l[i] + r[i]) * 0.5, (l[i] - r[i]) * 0.5 * w);
            (l[i], r[i]) = (a + b, a - b);
        }
        self.hall.process(&mut wl[..m], &mut wr[..m]);
        for i in 0..m {
            self.wet += (self.p.space - self.wet) * 0.002;
            let mut hi = [0f32; 2];
            for ((z, w), h) in self.air.iter_mut().zip([wl[i], wr[i]]).zip(&mut hi) {
                *z += (w - *z) * corner;
                *h = (w - *z) * bright;
            }
            wl[i] = self.air[0] + hi[0] * (1.0 - share) + hi[1] * share;
            wr[i] = self.air[1] + hi[1] * (1.0 - share) + hi[0] * share;
            l[i] += wl[i] * self.wet;
            r[i] += wr[i] * self.wet;
        }
    }

    /// What each string does now, for the picture: level, and the fret that stops it.
    pub fn motion(&self) -> [(f32, f32, bool); STRINGS] {
        std::array::from_fn(|s| (self.strings[s].level, self.fingers[s].place, self.fingers[s].held))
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
