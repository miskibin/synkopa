//! Synkopa Guitar: a classical guitar computed from its strings, its body and the two hands that
//! play it (channel kind `guitar`).
//!
//! ```text
//! notes ─ left hand (string, fret) ─► 6 strings × 144 damped modes ─► bridge ─► 3 × 192 modes of the
//!         right hand (pluck, mute) ──►      ▲ slides, hammers, nodes     │        body ─► mics ─► room
//!         skin on the winding, nails ───────┴──────── rings along ◄──────┘
//! ```
//!
//! One [`GuitarInst`] per channel lives on the audio thread, made off it, like the piano's: six
//! strings share a bridge, and the left hand chooses a string for each note.
//! A few real sounds of a hand lie over them ([`touch`]). `docs/guitar.md` has the model and its sources.
//!
//! Real time: nothing here allocates, locks or does I/O once built, and the work is bounded by
//! the six strings.

pub mod bank;
pub mod between;
mod body;
mod contact;
pub mod hand;
pub mod noise;
pub mod params;
mod room;
pub mod string;
mod touch;

use std::sync::Arc;

use crate::instbank::{Inst, Scratch};
use crate::piano::hall::Ir;
use crate::{pan_gains, Dest, Id};

use body::Body;
use hand::{Hand, Seen, Want};
use noise::{Blow, Burst, Rng};
use string::{Str, Touch, NYLON, SCALE};

pub const STRINGS: usize = 6;
pub const CHUNK: usize = 32;
const MAX_EVENTS: usize = 1024;

/// Scale on the measured string lifetimes.
const RING: f32 = 2.25;
const HEADROOM: f32 = 0.085;
/// Clearance in metres at the next fret, scaled with the sounding length.
const CLEARANCE: f32 = 0.000239;

// Centre of the hand, before finger-specific reach and wrist movement.
fn pick_point(position: f32) -> f32 {
    0.035 + 0.21 * position + 0.038 * position * (1.0 - position)
}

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

/// Seconds before a stroke that the hands start to move.
pub const AHEAD: f32 = 0.3;

/// The next stroke: how many samples from the start of the block, and its notes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coming {
    pub delay: u32,
    pub high: u8,
    pub low: u8,
    pub notes: u8,
}

impl Coming {
    /// Adds a note `delay` samples away. Notes that start within 30 ms of the first are one stroke.
    pub fn add(&mut self, delay: u32, key: u8) {
        const TOGETHER: u32 = 1440;
        if self.notes == 0 || delay + TOGETHER < self.delay {
            *self = Self { delay, high: key, low: key, notes: 1 };
        } else if delay < self.delay + TOGETHER {
            (self.high, self.low) = (self.high.max(key), self.low.min(key));
            self.delay = self.delay.min(delay);
            self.notes = self.notes.saturating_add(1);
        }
    }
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
    /// Time from the first to the last string of a strum of three or more notes, ms.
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
            attack: 0.285,
            position: 0.635,
            dynamics: 1.0,
            sustain: 1.0,
            let_ring: 0.6,
            resonance: 1.0,
            noise: 0.98,
            strum: 30.0,
            mute: 0.0,
            vibrato: 0.9,
            width: 1.0,
            space: 0.388,
            room: 0.52,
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
    pan: f32,
    arts: u16,
    string: Option<u8>,
    /// Part of a strum: down 1, up -1.
    stroke: i8,
    partner: Option<u8>,
}

#[derive(Clone, Copy)]
enum Ev {
    Off {
        id: u32,
    },
    Art {
        bit: u16,
        on: bool,
        /// From a key under a finger, not from the song.
        live: bool,
        vel: f32,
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
    /// start, and slides move what plays by then. Keys played live within one block share an
    /// instant and keep the order they came in.
    fn key(&self) -> (u64, u8) {
        let k = match self.ev {
            Ev::Off { .. } => 0,
            Ev::Art { live: true, .. } => 2,
            Ev::Art { on: false, .. } => 0,
            Ev::Art { .. } => 1,
            Ev::On(_) => 2,
            Ev::Pluck { .. } => 3,
            Ev::Slide { .. } => 4,
        };
        (self.at, k)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Move {
    /// Move to another stop, run off the string, or pull it sideways.
    Slide,
    Release,
    Bend,
}

#[derive(Clone, Copy)]
struct Travel {
    how: Move,
    from: f32,
    to: f32,
    elapsed: u32,
    length: u32,
}

fn ease(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

impl Travel {
    fn new(how: Move, from: f32, to: f32, length: u32) -> Self {
        Self { how, from, to, elapsed: 0, length: length.max(1) }
    }

    fn progress(&self) -> f32 {
        self.elapsed as f32 / self.length as f32
    }

    fn place(&self, sr: f32) -> f32 {
        let x = self.progress();
        if self.elapsed == self.length {
            return self.to;
        }
        let y = ease(x);
        let y = match self.how {
            Move::Bend => {
                // A push has two stages: taking up the slack and the wrist
                // turning under load. A returning finger lets go sooner.
                let load = if self.to > self.from { 0.71 } else { 1.24 };
                let turn = ease(((x - 0.37) / 0.46).clamp(0.0, 1.0));
                let transfer = 0.15 * ease((x * 3.2).min(1.0)) + 0.27 * turn;
                0.58 * y * (load + (1.0 - load) * y) + transfer
            }
            Move::Slide => {
                // A short shift gathers speed late. Keep the full travel
                // time on a long glissando and always reach the written beat.
                let gather = (0.068 * sr / self.length as f32).min(0.42);
                ease(((x - gather) / (1.0 - gather)).max(0.0))
            }
            Move::Release => x * x * (2.0 - x),
        };
        if self.how == Move::Bend {
            self.from + (self.to - self.from) * y
        } else {
            // Equal distances on the neck cover more frets near the body.
            let span = reach(self.to) - reach(self.from);
            let fret = -12.0 * (1.0 - (reach(self.from) + span * y) / SCALE).log2();
            fret.clamp(self.from.min(self.to), self.from.max(self.to))
        }
    }
}

/// A moving pad bridges two crowns briefly. At speed the next contact starts
/// before the last has quite settled. The frets stay audible: a smoother run sounded like rubber.
fn stopped(place: f32, speed: f32) -> f32 {
    let base = place.floor();
    let width = (0.048 + 0.0025 * speed).min(0.07);
    let mix = ((place - base - 0.5) / (2.0 * width) + 0.5).clamp(0.0, 1.0);
    base + ease(mix)
}

/// What the two hands do on one string.
#[derive(Clone, Copy)]
struct Finger {
    hit: Hit,
    held: bool,
    /// Pitch the finger stops, semitones above the open string; the finger's own place while it moves.
    fret: f32,
    place: f32,
    path: Option<Travel>,
    fine: f32,
    /// Seconds since the string was struck and since the note ended.
    t: f32,
    freed: f32,
    phase: f32,
    rate: f32,
    sway: f32,
    swing: f32,
    /// Seconds a finger still lies on the string before it plucks, or on a node.
    lift: f32,
    land: f32,
    node: f32,
    at: f32,
}

impl Default for Finger {
    fn default() -> Self {
        Self {
            hit: Hit::default(),
            held: false,
            fret: 0.0,
            place: 0.0,
            path: None,
            fine: 0.0,
            t: 1e3,
            freed: 1e3,
            phase: 0.0,
            rate: 5.4,
            sway: 0.0,
            swing: 1.0,
            lift: 0.0,
            land: 0.0,
            node: 0.0,
            at: 0.0,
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
    rub: [touch::Rub; STRINGS],
    /// Keep the preparation for a pluck clear of the previous gesture.
    after_gesture: bool,
    /// Reaction transmitted through the neck when the left hand stops a note.
    stops: [Blow; STRINGS],

    live_play: bool,
    prepared: u64,
    planted: Option<(u64, usize)>,
    stroke_rng: Rng,
    last_load: Option<u64>,
    /// Fret crossings, releases and knocks on the wood.
    ticks: [Burst; STRINGS],
    wood: Burst,
    blow: Blow,
    /// What each string put on the bridge in the last stretch.
    pull: [[f32; CHUNK]; STRINGS],
    body: Body,
    top: body::Top,
    direct: [f32; 2],
    rim: between::Rim,
    transverse: Body,
    upper: Body,

    hand: Hand,
    room: room::Room,
    early: between::Early,
    events: Vec<Event>,
    now: u64,
    next_id: u32,
    live: [u32; 128],
    arts: u16,
    /// What keys hold, and how many notes of the song hold each way of playing.
    live_arts: u16,
    song_arts: [u8; ARTS],
    /// Where the sounding notes are panned, eased.
    balance: f32,
    /// Live pedal, pitch wheel (semitones) and modulation wheel.
    foot: bool,
    wheel: f32,
    modw: f32,
    strummed: Option<(u64, bool)>,
    pub dest: Option<Dest>,
    rng: Rng,
    /// Where the right hand has wandered, metres, and how much nail it shows.
    drift: [f32; 2],
    // Finger recovery and the last direction of travel of the hand.
    used: [Option<u64>; 4],
    aim: [f32; 2],
    pinch: Option<(u64, f32)>,
    last_pick: u64,
    wet: f32,
    focus: [f32; 2],
    spread: [f32; 2],
    low: [f32; 2],
    gain: (f32, f32),
    idle: bool,
    quiet: usize,
    fade: f32,
    fading: bool,
    /// The stroke [`GuitarInst::coming`] was last told of, and the string its player chose for the next note.
    expect: u64,
    chosen: Option<u8>,
    knobs: [f32; params::N],
    hands: touch::Hands,
    scratch: Scratch,
}

impl Inst for GuitarInst {
    const MAX: usize = bank::MAX_GUITARS;
    fn chan(&self) -> Id {
        self.chan
    }
    fn dest(&self) -> Option<Dest> {
        self.dest
    }
    fn busy(&self) -> bool {
        GuitarInst::busy(self)
    }
    fn run(&mut self, n: usize, gl: f32, gr: f32, sink: impl FnMut(usize, &[f32], &[f32])) {
        self.process(n, gl, gr, sink);
    }
    /// (its room is its own)
    fn room(&mut self, ir: Arc<Ir>) -> [Option<Arc<Ir>>; 2] {
        [Some(ir), None]
    }
    fn scratch(&mut self) -> &mut Scratch {
        &mut self.scratch
    }
}

/// How many ways of playing the low keys choose.
const ARTS: usize = (art::LAST - art::FIRST + 1) as usize;

fn has(arts: u16, key: u8) -> bool {
    arts >> (key - art::FIRST) & 1 == 1
}

/// Metres from the nut to fret `f`.
fn reach(f: f32) -> f32 {
    SCALE * (1.0 - 2f32.powf(-f / 12.0))
}

impl GuitarInst {
    pub fn new(chan: Id, p: Params, sr: f32) -> Self {
        let eat = string::appetite();
        let body = Body::new(sr, false);

        Self {
            chan,
            sr,
            target: p,
            p,
            strings: NYLON.map(|m| Str::new(m, eat.clone(), sr)),
            fingers: [Finger::default(); STRINGS],
            rub: [touch::Rub::default(); STRINGS],
            after_gesture: false,
            stops: [Blow::default(); STRINGS],

            live_play: false,
            prepared: 0,
            planted: None,
            last_load: None,
            stroke_rng: Rng(0x9E37_79B9 ^ (chan as u32).wrapping_mul(0x35bb33d7) | 1),
            ticks: [Burst::default(); STRINGS],
            wood: Burst::default(),
            blow: Blow::default(),
            pull: [[0.0; CHUNK]; STRINGS],
            body,
            top: body::Top::new(sr),
            direct: [0.; 2],
            rim: between::Rim::new(sr),
            transverse: Body::new(sr, true),
            upper: Body::upper(sr),

            hand: Hand { at: 1.0 },
            room: room::Room::new(sr, p.room),
            early: between::Early::new(sr),
            events: Vec::with_capacity(MAX_EVENTS),
            now: 0,
            next_id: 1,
            live: [0; 128],
            arts: 0,
            live_arts: 0,
            song_arts: [0; ARTS],
            balance: 0.0,
            foot: false,
            wheel: 0.0,
            modw: 0.0,
            strummed: None,
            dest: None,
            rng: Rng(0x2545_F491 ^ (chan as u32).wrapping_mul(0x9E37_79B9) | 1),
            drift: [0.0; 2],
            used: [None; 4],
            aim: [0.; 2],
            pinch: None,
            last_pick: 0,
            wet: 0.0,

            focus: [0.; 2],
            spread: [0.0; 2],
            low: [0.0; 2],
            gain: (0.0, 0.0),
            idle: true,
            quiet: 0,
            fade: 1.0,
            fading: false,
            expect: 0,
            chosen: None,
            knobs: params::GuitarState::default().values(),
            hands: touch::Hands::new(sr, 0x6C07_8965 ^ (chan as u32).wrapping_mul(0x9E37_79B9)),
            scratch: Scratch::default(),
        }
    }

    /// The same from a channel's knob values.
    pub fn from_knobs(chan: Id, knobs: &[f32; params::N], sr: f32) -> Self {
        Self { knobs: *knobs, ..Self::new(chan, params::resolve(knobs), sr) }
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

    /// A sequenced note: starts `delay` samples from now, lasts `len`. The string may have been
    /// chosen ([`Self::choose`]).
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32) {
        let string = self.chosen.take().filter(|s| (0..=hand::FRETS).contains(&(key as i32 - Self::open(*s as usize) as i32)));
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        self.live_play = false;
        let at = self.now + delay as u64;
        let end = at + len.max(1) as u64;
        self.dest = Some(dest);
        if (art::FIRST..=art::LAST).contains(&key) {
            let bit = 1 << (key - art::FIRST);
            self.push(Event { at, ev: Ev::Art { bit, on: true, live: false, vel } });
            self.push(Event { at: end, ev: Ev::Art { bit, on: false, live: false, vel: 0.0 } });
            return;
        }
        let id = self.new_id();
        self.push(Event { at, ev: Ev::On(Hit { id, key, vel, gain, fine, pan, arts: 0, string, stroke: 0, partner: None }) });
        self.push(Event { at: end, ev: Ev::Off { id } });
    }

    /// The string its player chose for the next [`Self::note`], 1 = the highest, as in a tablature.
    pub fn choose(&mut self, string: Option<u8>) {
        self.chosen = string.filter(|s| (1..=STRINGS as u8).contains(s)).map(|s| STRINGS as u8 - s);
    }

    /// Tells the hands what they will have to play next, `delay` samples from now: they get ready.
    pub fn coming(&mut self, next: &Coming) {
        let Coming { delay, high, low, notes } = *next;
        if notes == 0 {
            return;
        }
        let mut when = self.now + delay as u64;
        // told again every block, and a changing tempo rounds: still the same stroke
        if when.abs_diff(self.expect) < 96 {
            when = self.expect;
        } else {
            self.expect = when;
        }
        let dt = delay as f32 / self.sr;
        // In a quick treble run the playing finger can guide a change
        // of position. Anticipate travel only if the note ends by that beat.
        let top = &self.fingers[5];
        let moving = dt < AHEAD
            && notes == 1
            && high > Self::open(5)
            && top.fret > 0.0
            && top.path.is_none()
            && top.hit.arts == 0
            && top.hit.key != high
            && top.t + dt < 0.35
            && self.arts == 0
            && !self.foot
            && !self.after_gesture;
        let guide = moving
            && ((!top.held && top.freed < 0.06)
                || (top.held && self.events.iter().any(|e| e.at <= when && matches!(e.ev, Ev::Off { id } if id == top.hit.id))));
        if !self.idle && dt < AHEAD && !has(self.arts, art::LEGATO) && !self.hands.led(when) {
            // Without a guide finger, only anticipate travel when
            // the next pitch lies outside the span on every string.
            let from = self.hand.at;
            let upper = high as f32 - Self::open(5) as f32 - 3.0;
            let lower = low as f32 - Self::open(0) as f32;
            let treble = high as f32 - Self::open(5) as f32;
            let to = if guide && treble < from - 1.0 {
                treble
            } else if upper > from + 2.0 {
                upper
            } else if lower > 0.0 && lower < from - 3.0 && !NYLON.iter().any(|s| s.key == low) {
                lower
            } else {
                from
            };
            let source = self.fingers.iter().enumerate().find(|(s, f)| {
                to != from
                    && f.fret > 0.0
                    && f.path.is_none()
                    && ((!f.held && f.freed < 0.24) || (guide && *s == 5))
                    && !has(f.hit.arts, art::HARMONIC)
                    && !has(f.hit.arts, art::SLIDE_OUT)
            });
            if let Some((s, f)) = source {
                self.hands.shift(when, delay, reach(to) - reach(from), s < 3, f.hit.gain * (0.3 + 0.7 * f.hit.vel));
            } else if (to == from && !self.after_gesture) || dt <= 0.065 {
                // Don't start an unrelated long preparation during a slide,
                // or while waiting for the previous stop to lift.
                // Preview has pitches only. Follow the recent phrase dynamics
                // so the hand doesn't drown out a run of quiet notes.
                let repeated = notes == 1 && self.fingers.iter().any(|f| f.hit.key == high && f.t < 0.7);
                let touch = if repeated {
                    0.37
                } else if guide {
                    0.63
                } else {
                    0.68
                };
                self.hands.lead(when, delay, touch + self.aim[1].min(0.12));
            }
        }
        if self.idle || self.foot || dt > 0.124 || dt < 0.018 || has(self.arts, art::LEGATO) {
            return;
        }
        // Release only stops the new position cannot accommodate.
        // Leave single-note slurs to the actual note event.
        if notes == 2 && low != high && dt <= 0.068 && self.prepared != when && self.arts == 0 {
            self.prepared = when;
            let seen = std::array::from_fn(|s| Seen {
                open: Self::open(s),
                held: self.fingers[s].held,
                ringing: self.fingers[s].hit.id != 0 && self.strings[s].level > 0.06,
                key: self.fingers[s].hit.key,
            });
            let want = [Want { key: high, string: None }, Want { key: low, string: None }];
            let at = hand::place(&want, &seen, self.hand);
            let mut next = self.hand;
            next.follow((0..2).filter_map(|i| at[i].map(|s| want[i].key as i32 - Self::open(s as usize) as i32)));
            for (s, f) in self.fingers.iter_mut().enumerate() {
                if !f.held || f.path.is_some() || f.fret < 0.5 || f.t < 0.18 || f.hit.arts != 0 || f.hit.key == low || f.hit.key == high {
                    continue;
                }
                let distance = (next.at - f.fret).max(f.fret - next.at - 3.0).max(0.0);
                let crossing = at[..2].contains(&Some(s as u8));
                if distance >= 1.0 || crossing {
                    let advance = (0.010 + 0.013 * distance + 0.005 * (s < 3) as u8 as f32).min(0.060);
                    f.land = dt;
                    f.lift = advance;
                }
            }
        }
        // Rest a finger only when it is coming back to the same
        // string. Its time on the string depends on the interval since
        // the last stroke and how much vibration it has to arrest.
        if self.planted.is_some_and(|(t, _)| t == when) || notes != 1 || high != low || self.p.mute > 0.01 {
            return;
        }
        let Some(s) = self.fingers.iter().position(|f| f.hit.id != 0 && f.hit.key == high && f.path.is_none() && f.t > 0.2) else {
            return;
        };
        let f = &self.fingers[s];
        if s > 4 || (f.fret + Self::open(s) as f32 - high as f32).abs() > 0.1 || f.node > 0.0 {
            return;
        }
        let ringing = self.strings[s].level.min(0.55);
        let gap = (self.now.saturating_sub(self.last_pick) as f32 / self.sr + dt).min(1.0);
        let ready = ((gap - 0.18) / 0.42).clamp(0., 1.);
        let weight = (0.22 + 1.52 * ringing + 0.38 * ready - 0.37 * (f.t - 0.42)).clamp(0., 1.);
        let time = 0.006 + 0.035 * ready + 0.045 * weight;
        if dt > time || weight < 0.27 || ringing < 0.052 || (ringing < 0.124 && ready > 0.55) {
            return;
        }
        self.planted = Some((when, s));
        let length = self.strings[s].length();
        let at = (pick_point(self.p.position) + self.drift[0]) * (0.27 + 0.73 * length / SCALE);
        self.strings[s].plant(at.max(0.024), delay + 2, weight, self.p.noise * (0.27 + 0.65 * weight));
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
            self.push(Event { at: self.now, ev: Ev::Art { bit: 1 << (key - art::FIRST), on: true, live: true, vel } });
            return;
        }
        let string = self.chosen.take().filter(|s| (0..=hand::FRETS).contains(&(key as i32 - Self::open(*s as usize) as i32)));
        let old = std::mem::take(&mut self.live[k]);
        if old != 0 {
            self.push(Event { at: self.now, ev: Ev::Off { id: old } });
        }
        let id = self.new_id();
        self.live[k] = id;
        self.push(Event {
            at: self.now,
            ev: Ev::On(Hit { id, key, vel, gain: 1.0, fine: 0.0, pan: 0.0, arts: 0, string, stroke: 0, partner: None }),
        });
    }

    pub fn key_up(&mut self, key: u8) {
        if (art::FIRST..=art::LAST).contains(&key) {
            self.push(Event { at: self.now, ev: Ev::Art { bit: 1 << (key - art::FIRST), on: false, live: true, vel: 0.0 } });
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
    pub fn set_bend(&mut self, semitones: f32) {
        self.wheel = semitones;
    }
    pub fn set_wheel(&mut self, x: f32) {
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
        (self.arts, self.live_arts, self.song_arts, self.foot) = (0, 0, [0; ARTS], false);
        self.fingers.iter_mut().for_each(|f| (f.held, f.path) = (false, None));
        self.fading = !self.idle;
    }

    /// Panic: nothing is heard any more, tails included.
    pub fn silence(&mut self) {
        self.stop_all();
        self.hush();

        self.idle = true;
    }

    fn hush(&mut self) {
        self.strings.iter_mut().for_each(Str::hush);
        self.prepared = 0;
        self.planted = None;
        self.direct = [0.; 2];
        self.rim.reset();
        self.hands.reset();
        self.body.reset();
        self.top.reset();
        self.transverse.reset();
        self.upper.reset();

        self.rub = [touch::Rub::default(); STRINGS];
        self.after_gesture = false;
        self.stops = [Blow::default(); STRINGS];
        self.blow = Blow::default();

        self.ticks = [Burst::default(); STRINGS];
        self.wood = Burst::default();
        self.pull = [[0.0; CHUNK]; STRINGS];
        self.fingers = [Finger::default(); STRINGS];
        self.last_load = None;
        self.strummed = None;
        self.used = [None; 4];
        self.aim = [0.; 2];
        self.pinch = None;
        self.last_pick = 0;
        self.low = [0.0; 2];
        self.spread = [0.0; 2];
        self.focus = [0.; 2];
        self.early.reset();
        self.room.reset();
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
        loop {
            let next = self.events.first().copied().filter(|e| e.at <= self.now);
            // Flush even a trailing chord before leaving this sample.
            // A zero-delay stroke must find the prepared pad still in place.
            if n > 0 && !matches!(next, Some(Event { ev: Ev::On(_), .. })) {
                if !self.hands.led(self.now) && !has(self.arts, art::LEGATO) {
                    let vel = chord[..n].iter().fold(0f32, |a, h| a.max(h.vel));
                    self.hands.touch(0.4 + 0.6 * vel);
                }
                self.fret(&mut chord, n);
                n = 0;
                continue;
            }
            let Some(e) = next else {
                break;
            };
            self.events.remove(0);
            match e.ev {
                Ev::Off { id } => self.let_go(id),
                Ev::Art { bit, on, live, vel } => {
                    if on && bit == 1 << (art::KNOCK - art::FIRST) {
                        self.knock(vel.clamp(0.0, 1.0));
                    }
                    let held = &mut self.song_arts[bit.trailing_zeros() as usize];
                    match (live, on) {
                        (true, true) => self.live_arts |= bit,
                        (true, false) => self.live_arts &= !bit,
                        (false, true) => *held = held.saturating_add(1),
                        (false, false) => *held = held.saturating_sub(1),
                    }
                    self.arts = if self.live_arts & bit != 0 || *held > 0 { self.arts | bit } else { self.arts & !bit };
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
                        self.travel(s, key as f32 - Self::open(s) as f32, len, how);
                    }
                }
                Ev::Pluck { s, hit, force } => self.pluck(s as usize, hit, force),
            }
        }
    }
    fn nearest(&self, key: u8, taken: u8) -> Option<usize> {
        let gap = |s: usize| (Self::open(s) as f32 + self.fingers[s].fret - key as f32).abs();
        (0..STRINGS)
            .filter(|&s| self.fingers[s].held && taken >> s & 1 == 0 && key >= Self::open(s) && key <= Self::open(s) + 24)
            .min_by(|&a, &b| gap(a).total_cmp(&gap(b)))
    }

    fn let_go(&mut self, id: u32) {
        let Some(s) = self.fingers.iter().position(|f| f.held && f.hit.id == id) else {
            return;
        };
        // a strum has yet to reach this string: the note ends once it has been struck
        let late = self.events.iter().find(|e| matches!(e.ev, Ev::Pluck { hit, .. } if hit.id == id)).map(|e| e.at);
        if let Some(at) = late {
            self.push(Event { at: at + (0.02 * self.sr) as u64, ev: Ev::Off { id } });
            return;
        }
        let out = has(self.fingers[s].hit.arts, art::SLIDE_OUT) && self.fingers[s].place > 1.0;
        if out {
            // the finger runs down the neck and leaves the string on the way
            let from = self.fingers[s].place;
            let to = (from - 7.0).max(1.0);
            let len = (0.065 + 0.017 * (from - to)) * self.sr;
            self.travel(s, to, len as u32, Move::Release);
        } else {
            self.fingers[s].path = None;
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
        // A harder tap shortens contact with the wood. Some of it reaches the strings.
        let d = self.rng.signed();
        self.blow.start(1.92 * v, 0.00365 - 0.00153 * v + 0.00035 * d, self.sr);
        self.wood.start(1.17 * v, 1350.0 + 1050.0 * v + 230.0 * d, 1.02, 0.00024, 0.0071, self.sr);
        for s in &mut self.strings {
            s.shake(0.0065 * v);
        }
    }

    fn travel(&mut self, s: usize, to: f32, len: u32, how: Move) {
        let f = &mut self.fingers[s];
        if f.fret == to && f.path.is_none() {
            return;
        }
        let from = if how == Move::Bend { f.fret } else { f.place };
        let piece = if s >= 3 {
            4
        } else if how == Move::Slide && to < from && (from - to) >= 5.0 {
            5
        } else {
            (to as usize + s + 2 * (to < from) as usize) % 4
        };
        self.rub[s] = touch::Rub::new(piece);
        f.path = Some(Travel::new(how, from, to, len));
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

        if n == 1 {
            if let Some(s) = self.joins(&hits[0]) {
                self.join(s, hits[0]);
                return;
            }
        }
        // no octave node below the lowest string's: such a note is played as written
        let ringing = hits.partition_point(|h| h.key >= Self::open(0) + 12);
        let (hits, n) = if has(hits[0].arts, art::HARMONIC) {
            let mut taken = 0;
            for h in hits[..ringing].iter() {
                self.harmonic(*h, &mut taken);
            }
            hits.iter_mut().for_each(|h| h.arts &= !(1 << (art::HARMONIC - art::FIRST)));
            (&mut hits[ringing..], n - ringing)
        } else {
            (hits, n)
        };
        if n == 0 {
            return;
        }
        let seen: [Seen; STRINGS] = std::array::from_fn(|s| Seen {
            open: Self::open(s),
            held: self.fingers[s].held,
            ringing: self.fingers[s].hit.id != 0 && self.strings[s].level > 0.06,
            key: self.fingers[s].hit.key,
        });
        let want: [Want; STRINGS] =
            std::array::from_fn(|i| if i < n { Want { key: hits[i].key, string: hits[i].string } } else { Want::default() });
        let mut busy = 0;
        for (s, f) in self.fingers.iter().enumerate() {
            if f.held && f.t < 0.124 {
                busy |= 1 << s;
            }
        }
        let at = hand::place_free(&want[..n], &seen, self.hand, busy);
        self.hand.follow((0..n).filter_map(|i| at[i].map(|s| hits[i].key as i32 - Self::open(s as usize) as i32)));

        // the right hand: down is from the thick strings to the thin ones
        let count = at[..n].iter().flatten().count();
        let returning = self.strummed.is_some_and(|(at, up)| !up && self.now.saturating_sub(at) < (0.45 * self.sr) as u64);
        let up = has(hits[0].arts, art::UP) || (!has(hits[0].arts, art::DOWN) && count > 3 && returning);
        let total = if count > 2 { self.target.strum * 1e-3 * self.sr } else { 0.0 };
        if count > 2 {
            self.strummed = Some((self.now, up));
        }
        let sweep = has(hits[0].arts, art::DOWN) || has(hits[0].arts, art::UP);
        // A fast return stroke has less travel. Share that effort across
        // the strings of a wide chord instead of six full-strength plucks.
        let share = if let Some(last) = self.last_load.filter(|_| count > 3) {
            let gap = self.now.saturating_sub(last) as f32 / self.sr;
            let rush = (1.0 - gap / 0.30).max(0.0);
            1.0 / (1.0 + rush * (count - 3) as f32 * if sweep { 0.5 } else { 0.57 })
        } else {
            1.0
        };
        // One wrist angle per automatic stroke affects both depth and acceleration.
        let angle = if !sweep && total > 0.0 { self.stroke_rng.signed() } else { 0.0 };
        let mut order = 0;
        for i in 0..n {
            let i = if up { i } else { n - 1 - i };
            let (mut h, Some(s)) = (hits[i], at[i]) else { continue };
            if total > 0.0 {
                h.stroke = if up { -1 } else { 1 };
            }
            if n == 2 && count == 2 {
                h.partner = Some(hits[1 - i].key);
            }
            let su = s as usize;
            let k = order as f32 / (count.max(2) - 1) as f32;
            // a stroke speeds up and its first strings take most of the weight
            let force = if total > 0.0 {
                let scatter = 0.09 * self.stroke_rng.signed();
                if sweep {
                    if up {
                        0.98 - 0.49 * k + scatter
                    } else {
                        1.0 - 0.32 * k + 0.20 * k.powi(3) + scatter
                    }
                } else {
                    (if up { 0.91 - 0.30 * k } else { 1.0 }) * (1.0 - (0.12 + 0.15 * angle) * k + scatter)
                }
            } else {
                1.0 + 0.052 * self.stroke_rng.signed()
            };
            // The bass can lean into a wide reach. A returning finger
            // under a held top note rolls the hand the other way.
            let late = if count == 2 && n == 2 && !self.live_play {
                let stretch = at[0].unwrap().abs_diff(at[1].unwrap()) as f32;
                let top = self.fingers[at[0].unwrap() as usize];
                let connected = top.held && top.t < 0.7;
                let roll = 0.0028 * (stretch - 1.6) + 0.039 * (hits[1].vel - hits[0].vel) + if connected { -0.007 } else { 0.003 };
                let delay = if i == 0 { roll } else { -roll };
                (delay.clamp(0.0, 0.023) * self.sr) as u64
            } else if total == 0.0 {
                0
            } else {
                let arc = if sweep {
                    if up {
                        0.44
                    } else {
                        0.31
                    }
                } else {
                    0.15 + angle * 0.49 + 0.08 * self.stroke_rng.signed()
                };
                (total * (k + arc * k * (1.0 - k))) as u64
            };
            order += 1;
            self.fingers[su].hit = h;
            self.fingers[su].held = true;
            self.push(Event { at: self.now + late, ev: Ev::Pluck { s, hit: h, force: force * share } });
        }
    }

    /// The string a note is hammered on or pulled off, if it is played that way: asked for by
    /// key, or a short overlap with a note close by (the way melodies are drawn legato).
    fn joins(&self, h: &Hit) -> Option<usize> {
        let asked = has(h.arts, art::LEGATO);
        // An overlapping inner note of a broken chord is a fresh finger.
        if has(h.arts, art::SLIDE_IN) || has(h.arts, art::HARMONIC) {
            return None;
        }
        if !asked && self.last_load.is_some_and(|at| self.now.saturating_sub(at) < (self.sr * 0.135) as u64) {
            return None;
        }
        (0..STRINGS)
            .filter(|&s| {
                let (f, o) = (&self.fingers[s], Self::open(s));
                let gap = h.key as i32 - (o as i32 + f.fret.round() as i32);
                if h.key < o || gap == 0 || gap.abs() > 5 || self.strings[s].level < 0.01 {
                    return false;
                }
                if h.string.is_some_and(|x| x as usize != s) {
                    return false;
                }
                let soon = self.events.iter().any(|e| {
                    matches!(e.ev, Ev::Off { id } if id == f.hit.id)
                        && e.at > self.now + (0.036 * self.sr) as u64
                        && e.at < self.now + (0.09 * self.sr) as u64
                });
                (asked && (f.held || f.freed < 0.06)) || (f.held && soon)
            })
            .min_by_key(|&s| (h.key as i32 - Self::open(s) as i32 - self.fingers[s].fret.round() as i32).abs())
    }

    fn join(&mut self, s: usize, h: Hit) {
        let to = h.key as f32 - Self::open(s) as f32;
        let from = self.fingers[s].fret;
        let v = 0.35 + 0.65 * h.vel;
        let f = &mut self.fingers[s];
        (f.hit, f.held, f.path, f.fret, f.place, f.freed) = (h, true, None, to, to, 1e3);
        f.land = 0.0;
        f.node = 0.0;
        (f.t, f.fine) = (0.0, h.fine * 0.01);
        self.hand.follow(std::iter::once(to as i32));
        let level = self.strings[s].level;
        // Changing the stop drives the neck as well as the string.
        // On very short strings the impact can be louder than the ring.
        let short = ((h.key as f32 - 68.) * 0.14).clamp(0., 1.);
        self.after_gesture = true;
        let hammer = to > from;
        let tap = if hammer { 0.29 + 0.18 * short } else { 0.11 + 0.08 * short };
        self.stops[s].start(self.p.noise * v * tap, 0.00225 + 0.00055 * v, self.sr);
        if hammer {
            self.strings[s].stop(to + self.p.tune, (0.067 + 0.025 * short) * v * h.gain, 780.0 + 630.0 * h.vel, true);
            self.ticks[s].start(0.049 * v * self.p.noise, 1740.0, 1.1, 0.0004, 0.0042, self.sr);
        } else {
            // the finger leaves sideways and plucks the longer string where it stood
            self.strings[s].stop(to + self.p.tune, 0.0, 1000.0, true);
            let at = self.strings[s].length() * 2f32.powf(-(from - to) / 12.0);
            let kick = (0.175 / (1.0 - at / self.strings[s].length()).max(0.08)).clamp(0.46, 2.03);
            self.strings[s].catch(
                1.0,
                (kick * v * (1.0 - 0.15 * short) * h.gain).max(0.27 * level),
                at,
                0.70,
                0.13,
                0.0,
                (self.sr * (0.0064 + 0.0016 * short)) as u32,
                -0.43,
                -0.45,
                self.p.noise * (0.33 + 0.39 * short),
            );
        }
    }

    /// A natural harmonic that sounds the key asked for, or one an octave over a fretted note.
    fn harmonic(&mut self, h: Hit, taken: &mut u8) {
        let free = !*taken;
        let mut best: Option<(usize, f32, f32, f32)> = None;
        for (s, finger) in self.fingers.iter().enumerate().filter(|(s, _)| free >> s & 1 == 1) {
            for (semi, at) in [(12.0, 0.5), (19.02, 1.0 / 3.0), (24.0, 0.25), (27.86, 0.2)] {
                let off = (Self::open(s) as f32 + semi - h.key as f32).abs();
                let c = off * 10.0 + semi * 0.1 + if finger.held { 20.0 } else { 0.0 };
                if off < 0.3 && best.is_none_or(|b| c < b.3) {
                    best = Some((s, 0.0, at, c));
                }
            }
        }
        let place = best.map(|b| (b.0, b.1, b.2)).or_else(|| {
            let k = h.key as i32 - 12;
            let mut strings = (0..STRINGS).rev().filter(|s| free >> s & 1 == 1);
            let s = strings.clone().find(|&s| k >= Self::open(s) as i32).or_else(|| strings.next_back())?;
            Some((s, (k - Self::open(s) as i32).max(0) as f32, 0.5))
        });
        let Some((s, fret, at)) = place else { return };
        *taken |= 1 << s;
        let mut hit = h;
        hit.key = (Self::open(s) as f32 + fret) as u8;
        let f = &mut self.fingers[s];
        // Compensate for stiffness at the sounding partial.
        let n = 1.0 / at;
        let b = NYLON[s].stiff * 2f32.powf(fret / 6.0);
        let above = 12.0 * (n * ((1.0 + b * n * n) / (1.0 + b)).sqrt()).log2();
        hit.fine += 100.0 * (h.key as f32 - hit.key as f32 - above);
        (f.hit, f.held, f.at) = (hit, true, at);

        self.push(Event { at: self.now, ev: Ev::Pluck { s: s as u8, hit, force: 1.6 } });
    }

    fn pluck(&mut self, s: usize, h: Hit, force: f32) {
        let p = self.target;
        let o = Self::open(s) as f32;
        let to = h.key as f32 - o;
        let v = h.vel.clamp(0.0, 1.0);
        let (r0, r1, r2) = (self.stroke_rng.signed(), self.stroke_rng.signed(), self.stroke_rng.signed());
        // no hand plucks twice in the same place
        self.drift = [self.drift[0] * 0.86 + 0.002 * r1, self.drift[1] * 0.7 + 0.10 * r0];
        // A passing part between two ringing voices yields weight
        // to the top note. Use the actual state of the adjacent parts.
        let mut canopy = 0.0f32;
        let mut foundation = 0.0f32;
        if h.partner.is_none() && h.stroke == 0 && !self.live_play {
            for (j, other) in self.fingers.iter().enumerate() {
                if j == s || !other.held || other.t > 1.3 || other.t < 0.08 {
                    continue;
                }
                let presence = (self.strings[j].level * 4.5).min(1.0) * other.hit.vel * (1.0 - other.t * 0.53);
                if other.hit.key > h.key {
                    canopy = canopy.max(presence);
                }
                if other.hit.key < h.key {
                    foundation = foundation.max(presence);
                }
            }
        }
        let inner = (2.0 * canopy.min(foundation) + 0.48 * canopy).min(1.0);
        let f = &mut self.fingers[s];
        if f.hit.id != h.id {
            return;
        }
        self.after_gesture = false;
        let old_fret = f.fret;
        let previous_age = f.t;
        let returning = (1.0 - f.t / 0.55).clamp(0.0, 1.0);
        // Repeated visits to a treble string leave little room for a full
        // rest stroke. Alternate under the pad, closer to the sound hole.
        let run = if s >= 3 && h.stroke == 0 && h.partner.is_none() && h.arts == 0 {
            ease(((0.35 - previous_age) / 0.24).clamp(0.0, 1.0))
        } else {
            0.0
        };
        let shift = (to - old_fret).clamp(-5.0, 5.0) * 0.2;
        (f.path, f.fret, f.place) = (None, to, to);
        (f.t, f.land, f.freed, f.fine) = (0.0, 0.0, if f.held { 1e3 } else { 0.0 }, h.fine * 0.01);

        f.node = if has(h.arts, art::HARMONIC) { 0.069 } else { 0.0 };
        if has(h.arts, art::SLIDE_IN) && to > 1.0 {
            let from = (to - 3.0).max(1.0);
            (f.fret, f.place) = (from, from);
            self.rub[s] = touch::Rub::new(if s < 3 { s } else { 4 });
            let len = (0.056 + 0.018 * (to - from)) * self.sr;
            f.path = Some(Travel::new(Move::Slide, from, to, len as u32));
        }
        let dead = has(h.arts, art::DEAD);
        // Thumb, index, middle, ring. Roll the hand into the top voice
        // of a pair. Alternate the free fingers on a close run.
        let lower = h.partner.is_some_and(|k| k > h.key);
        let upper = h.partner.is_some_and(|k| k < h.key);
        let chord = h.stroke != 0;
        let rest = (self.now.saturating_sub(self.last_pick) as f32 / self.sr).min(1.0);
        // Use the nearest rested finger. The last active finger has
        // farther to travel after a supported stroke.
        let age = |j: usize| self.used[j].map_or(2.0, |t| (self.now - t) as f32 / self.sr);
        let repeat = (old_fret - to).abs() < 0.1 && previous_age < 1.3;
        let alternate = if repeat { 1.0 } else { 0.51 };
        let finger = if s < 3 || lower && s == 3 {
            0
        } else if upper && s >= 4 {
            3
        } else if (age(1) < alternate && age(2) > age(1)) || (s == 5 && age(2) > 0.42) {
            2
        } else {
            1
        };
        let recovery = age(finger).min(1.0);
        self.used[finger] = Some(self.now);
        if finger > 0 {
            self.last_pick = self.now;
        }
        let returning_note = (old_fret - to).abs() < 0.1 && previous_age < 1.6;
        let paired = h.partner.is_some();
        let press = (1.0 - rest / 0.55).max(0.0);
        let warm = if returning_note { (1.0 - previous_age / 1.4).max(0.0) } else { 0.0 };
        let old_velocity = self.aim[0];
        let motion = if old_velocity > 0.0 { (v - old_velocity).clamp(-0.45, 0.45) } else { 0.0 };
        if !lower {
            self.aim[0] = v;
            self.aim[1] = 0.58 * self.aim[1] + 0.42 * (v - 0.52);
        }
        // The wrist turns after a thumb and finger pinch. A quick reply
        // stays under the pad. Given time, the fingertip arcs back towards
        // the bridge and can catch the string with the edge of the nail.
        if let Some(bass) = h.partner.filter(|&k| k < h.key) {
            let opening = h.key.abs_diff(bass) as f32;
            self.pinch = Some((self.now, ((opening - 5.0) / 10.0).clamp(0.0, 1.0)));
        }
        let pivot = if finger > 0 && !chord && !paired {
            self.pinch.take().map_or(0.0, |(time, opening)| {
                let gap = (self.now - time) as f32 / self.sr;
                opening * ((gap - 0.347) * 9.7).clamp(-1., 1.) * (inner * 1.6).min(1.0) * ((0.75 - gap) * 6.0).clamp(0., 1.)
            })
        } else {
            0.0
        };
        let prepared = if self.planted == Some((self.now, s)) && repeat { 1.0 } else { 0.0 };
        let release = if repeat && finger == 2 {
            0.47
        } else if repeat {
            -0.36
        } else {
            0.0
        };
        // Finger angle recovers a little sooner than the full travel.
        let roll =
            self.last_load.map_or(0.0, |t| if chord || paired { 0.0 } else { (1.0 - (self.now - t) as f32 / self.sr / 0.145).max(0.0) });
        // After a pause the hand can reset and approach from above.
        // On a soft finger stroke the nail can touch before the pad.
        let upright = if finger > 0 && !paired && !chord {
            let gap = self.last_load.map_or(0.0, |t| (self.now - t) as f32 / self.sr);
            ((gap - 0.433) * 7.5).clamp(0.0, 1.0) * ((0.64 - v) * 3.2).clamp(0.0, 1.0) * (0.58 + 0.42 * inner)
        } else {
            0.0
        };
        // An unprepared, recovered finger can land squarely
        // on a quiet inner part. A planted pad already has the load.
        let flying = if finger > 0 && !chord && !paired {
            ((0.88 * pivot + 1.75 * upright + inner * 0.29 + release * 0.33 - 0.245) * recovery * (1.0 - prepared)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Brush a quiet repeated note more lightly while a lower voice rings.
        let light = run * warm * (1.0 - v) * (foundation * 3.0).min(1.0);
        let edge = (0.94 * press - 0.95 * roll + inner * (0.27 * prepared - 0.25) + 0.65 * motion + 0.63 * self.aim[1] + 0.25 * warm
            - 0.24
            + 0.46 * pivot
            + 0.68 * upright
            + 0.47 * flying
            + release
            - 0.31 * prepared
            - 0.74 * light)
            .clamp(-0.62, 0.74);
        let live = self.strings[s].level.min(0.65);
        // A quiet stroke uses more pad, a little farther from the bridge.
        let weak = (0.60 - v).max(0.0);
        // Supported strokes rotate into the string. A passing note
        // barely brushes it, especially on an early return.
        // An index stroke digs in and the middle finger recovers across
        // the string. Couple contact time, colour and depth to that motion.
        let dig = run * (if finger == 1 { 0.48 } else { -0.34 } + 0.36 * r1 + 1.65 * motion).clamp(-1.0, 1.0);
        let support = (0.97 * v
            + 0.33 * dig
            + if upper {
                0.25
            } else if lower {
                -0.20
            } else {
                -0.06
            }
            - 0.5 * returning
            + 0.20 * (recovery - 0.45)
            + 0.23 * motion
            - 0.25 * live)
            .clamp(0.0, 1.0);
        let brush = 1.0 - support;
        f.phase = (0.37 + 0.29 * shift + 0.11 * r2).clamp(0.0, 0.96);
        f.rate = 4.5 + 1.23 * support + 0.32 * r2;
        f.swing = 0.6 + 0.56 * support;
        let span = 2f32.powf(-f.fret / 12.0) * SCALE;
        let accent = if upper {
            0.8
        } else if lower {
            -0.62
        } else {
            0.0
        };
        let lean =
            ([0.24, -0.23, 0.12, 0.32][finger] + 0.22 * r1 + 0.65 * edge + 0.12 * accent - 0.65 * live + 0.24 * shift).clamp(-1.0, 1.0);
        let speed = (1.48 * (support - 0.45) + 0.16 * r0 + 0.18 * accent - 0.3 * live).clamp(-1.0, 1.0);
        let effort = body::effort(h.key as f32 + self.p.tune + h.fine * 0.01);
        // Close fingers cannot travel independently as far as
        // a widely spaced thumb and ring finger.
        let response = body::response(s, to + self.p.tune);
        let joint = h.partner.map_or(1.0, |key| {
            let close = (1.0 - h.key.abs_diff(key) as f32 / 13.0).max(0.0);
            let partner = body::effort(key as f32 + self.p.tune);
            // Ease both fingers when the interval sets the box ringing.
            let shared = ((partner * effort).sqrt() - 1.0).clamp(-0.4, 0.12);
            // Stretching to a high position leaves less travel for both fingers.
            let stretch = ((h.key.max(key) as f32 - 70.0) / 6.0).clamp(0.0, 1.0);
            0.785 - 0.177 * stretch - close * (if lower { 0.35 } else { 0.23 }) - 0.235 * (v - 0.7).max(0.0) + 0.40 * shared
        });
        // A broken chord shares the hand's effort over several
        // close attacks. Simultaneous partners already share it above.
        let overlap = self.last_load.map_or(0.0, |t| {
            let dt = self.now.saturating_sub(t) as f32 / self.sr;
            if chord || paired || dt == 0.0 {
                0.0
            } else {
                (1.0 - dt / 0.159).max(0.0)
            }
        });
        self.last_load = Some(self.now);
        // Lean into rising accents and let the next finger brush past.
        let accent = accent + 0.96 * dig;
        let pull = (1.0 + (response - 1.0) * if response < 1.0 { 0.93 } else { 0.42 })
            * (1.0 - overlap * (0.45 + 0.48 * (1.0 - v)))
            * joint
            * (0.24 + 0.76 * effort)
            * [0.91, 0.90, 1.06, 1.04, 0.98, 0.96][s]
            * (1.0 + 0.112 * accent)
            * (1.0 - 0.61 * light)
            * (1.0 - 0.25 * live - 0.21 * inner * (1.0 - v).max(0.0))
            * (1.0 + 0.08 * motion - 0.11 * warm + 0.12 * prepared + 0.18 * release - 0.02 * upright)
            * 10f32.powf((v - 1.0) * 14.0 * p.dynamics / 20.0)
            * force;
        // A soft travel limit preserves increasing force with velocity.
        let loud = h.gain * pull * 1.27 / (1.0 + 1.68 * pull.powi(4)).powf(0.25);
        // A shorter string draws the hand towards the bridge. Blending
        // absolute reach and sounding length avoids a fixed harmonic null.
        let treble = ((h.key as f32 - 64.0) / 10.0).clamp(0.0, 1.0);
        let automatic = chord && !has(h.arts, art::DOWN) && !has(h.arts, art::UP);
        let sweep_offset = if !automatic {
            0.0
        } else if h.stroke < 0 {
            0.036 - 0.048 * (force - 0.6)
        } else {
            0.008 - 0.053 * (force - 0.9)
        };
        let pos = sweep_offset + 0.011 * run - 0.018 * dig + pick_point(p.position) + [0.027, 0.011, -0.013, -0.027][finger];
        let at = (pos * (0.36 + 0.64 * span / SCALE) * (1.0 - 0.20 * treble) + self.drift[0] + 0.003 * r2
            - 0.065 * edge * (1.0 - 0.60 * treble)
            + 0.026 * shift
            + 0.052 * weak
            + 0.008 * prepared
            - 0.032 * pivot
            + 0.021 * (0.6 - recovery))
            .clamp(0.028, 0.41 * span.max(0.2));
        // Aim near the antinode of the desired partial. It still needs
        // some off-centre excitation to keep the attack alive.
        let at = if f.node > 0.0 { 0.35 * at + 0.65 * span * f.at * 0.36 } else { at };
        let nail = if chord {
            if has(h.arts, art::UP) {
                0.22 - 0.14 * (1.0 - s as f32 / 5.0)
            } else if has(h.arts, art::DOWN) {
                0.05 + 0.12 * s as f32 / 5.0
            } else if h.stroke < 0 {
                0.26
            } else {
                0.12
            }
        } else {
            [-0.09, 0.055, 0.016, -0.018][finger]
        };
        let hardness = (p.attack * (0.88 + 0.21 * p.attack)
            + 0.071 * treble
            + 0.28 * flying
            + nail
            + 0.12 * speed
            + 0.17 * upright
            + 0.31 * edge
            + 0.07 * brush
            + 0.034 * r1
            - 0.042 * live
            - 0.46 * weak
            - 0.12 * run
            + 0.19 * dig
            + 0.08 * self.drift[1])
            .clamp(0.0, 1.0);
        let hardness = if f.node > 0.0 { 0.38 + 0.52 * hardness } else { hardness };
        let semi = f.fret;
        let node = f.node;
        let (ring, touch) = (RING * self.p.sustain, self.touch(s));
        let duration = if automatic {
            // Light strings slip off the nail sooner than the bass.
            let drag = 1.0 - s as f32 / 5.0;
            0.0045 + 0.005 * (1.0 - v) + 0.004 * drag + 0.0018 * r0
        } else if self.live_play || chord {
            0.0055
        } else {
            ([0.016, 0.012, 0.015, 0.017][finger] + 0.003 * r0 + 0.003 * returning + 0.0065 * dig + 0.003 * live - 0.005 * edge
                + 0.009 * roll
                - 0.004 * brush)
                .clamp(0.006, 0.032)
        };
        let st = &mut self.strings[s];
        let step = (old_fret - semi).abs();
        if step > 0.05 && (to > 0.0 || st.level > 0.0005) {
            let press = if to > 0.0 && node == 0.0 && h.stroke == 0 && !dead {
                let fall = (step / 4.0).clamp(0.35, 1.0) * (0.42 + 0.58 * v) * (1.0 + 0.72 * r2);
                self.stops[s].start(p.noise * 0.11 * fall, 0.0025 + 0.001 * r1, self.sr);
                fall * p.noise * 0.015
            } else {
                0.0
            };
            st.refret(semi + self.p.tune, press, 2100.0);
        }
        st.tune(semi + self.p.tune, ring, touch);
        // Past the midpoint of Nail, the exposed edge can catch the
        // winding of an individually plucked bass. Leave sweeps alone.
        let thumbnail = if s < 3 && !chord && !dead && node == 0.0 {
            let nail = ((p.attack - 0.285) / 0.285).clamp(0.0, 1.0);
            nail * (0.20 + 0.68 * v + 0.27 * lean - 0.16 * live).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The exposed edge meets the winding with less pad cushioning.
        st.catch(
            if to > 0.0 && !dead && node == 0.0 { CLEARANCE } else { 1.0 },
            loud,
            at,
            ([0.84, 0.63, 0.67, 0.54][finger] + 0.132 * r2 - 0.37 * (support - 0.33)).clamp(0.1, 0.98),
            hardness + 0.24 * thumbnail * (1.0 - hardness),
            thumbnail,
            (duration * self.sr) as u32,
            lean,
            speed,
            p.noise
                * (1.0 + 0.49 * thumbnail)
                * (0.70 + 1.72 * flying + 0.34 * treble + 1.21 * upright + 0.72 * edge - 1.11 * roll
                    + 0.07 * inner * prepared
                    + 0.55 * brush
                    - 0.18 * run
                    - 0.65 * live
                    - 0.75 * weak
                    + 1.12 * release)
                    .clamp(0.07, 3.1),
        );
        if flying > 0.0 {
            st.approach(flying);
        }
        // The initial load on the saddle also reaches the unfretted basses.
        if s >= 3 && !dead && p.resonance > 0.0 && p.mute < 1.0 && loud > 0.0 {
            let drive = 0.0092 * loud * p.resonance * (1.0 - p.mute);
            for (f, string) in self.fingers[..3].iter().zip(&mut self.strings[..3]) {
                if !f.held && f.fret == 0.0 {
                    string.bridge_pulse(drive);
                }
            }
        }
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
        if f.land > 0.0 && f.land < f.lift {
            t.flesh = t.flesh.max(if f.land > 0.67 * f.lift { 22.0 } else { 79.0 });
        }
        if f.node > 0.0 {
            (t.node, t.at) = (1.65 * (f.node / 0.016).min(1.0), f.at);
        }
        if !f.held && f.path.is_none() && !self.foot {
            // the finger lifts off a fretted string and lies on it for a moment
            // (a harmonic has no finger on it any more, an open string none to lift)
            let free = if has(f.hit.arts, art::HARMONIC) {
                0.25
            } else if f.fret == 0.0 {
                if f.freed > 0.25 {
                    0.0
                } else {
                    0.85
                }
            } else {
                1.0
            };
            let k = (1.0 - p.let_ring).clamp(0.0, 1.0) * free;
            t.flesh = t.flesh.max(25.0 * k * k);
        }
        if let Some(path) = f.path.filter(|p| p.how != Move::Bend) {
            let x = path.progress();
            // The pad gives at speed. Regain pressure before the landing, or
            // lay the finger flat to kill the ring on a falling release.
            let loose = if path.how == Move::Release {
                0.7 + 12.0 * x.powi(3)
            } else {
                let pressure_loss = 4.0 * x * (1.0 - x);
                // Do not accumulate a fast shift's losses over a slow slide.
                let rate = (0.18 * self.sr / path.length as f32).min(1.0);
                (pressure_loss * 6.0).round() * rate * if s < 3 { 0.32 } else { 0.83 }
            };
            t.flesh = t.flesh.max(loose);
        }
        t
    }

    /// One stretch of one string: where the finger is, what it touches, how the pitch moves.
    fn play(&mut self, s: usize, m: usize, side: &mut [f32; CHUNK], local: &mut [f32; CHUNK], tension: &mut [f32; CHUNK]) {
        let dt = m as f32 / self.sr;
        let mut skin = 0.0;
        let mut rub_gain = 0.0;
        let mut kick = 0.0;
        let mut seat = false;
        let mut roll_off = 0.0;
        let f = &mut self.fingers[s];
        f.t += dt;
        f.freed += dt;
        f.land = (f.land - dt).max(0.0);
        f.node = (f.node - dt).max(0.0);
        if let Some(mut path) = f.path {
            self.after_gesture = true;
            path.elapsed = path.elapsed.saturating_add(m as u32).min(path.length);
            let place = path.place(self.sr);
            let done = path.elapsed == path.length;
            if path.how == Move::Bend {
                f.fret = place;
                if done {
                    f.phase = if path.to > path.from { 0.0 } else { 0.5 };
                    f.swing = 0.74;
                }
            } else {
                skin = (reach(place) - reach(f.place)).abs() / dt;
                let tail = ((1.0 - path.progress()) * 9.0).min(1.0);
                let pressure = if path.how == Move::Release { 0.78 - 0.44 * path.progress() } else { 1.0 };
                rub_gain = self.p.noise * f.hit.gain * (0.32 + 0.68 * f.hit.vel) * tail * pressure;
                let speed = (place - f.place).abs() / dt;
                let stop = stopped(place, speed);
                let up = path.to > path.from;
                f.fret = if done {
                    path.to
                } else if up {
                    stop.max(f.fret)
                } else {
                    stop.min(f.fret)
                };
                if place.round() != f.place.round() {
                    let landing = place.round() == path.to;
                    seat = landing && path.how == Move::Slide;
                    let weight = if path.how == Move::Release {
                        0.42 * (1.0 - path.progress())
                    } else if seat && s >= 3 {
                        2.8
                    } else if landing {
                        1.9
                    } else {
                        0.52 + 0.29 * skin.min(1.0)
                    };
                    if seat {
                        // The sideways release is small across neighbouring frets.
                        if s >= 3 {
                            roll_off = (0.11 * (path.to - path.from).abs()).min(0.68) * f.hit.gain * f.hit.vel;
                        }
                        self.stops[s].start(0.23 * f.hit.vel * self.p.noise * f.hit.gain, 0.0031, self.sr);
                    }
                    kick = (0.016 + 0.038 * self.strings[s].level.min(0.6)) * weight * (0.4 + 0.6 * f.hit.vel) * f.hit.gain;
                }
                f.place = place;
            }
            f.path = (!done).then_some(path);
        }

        // Small residual tuning offsets in semitones, low to high.
        let mut semi = f.fret + f.fine + self.p.tune;
        semi += [-0.008, 0.013, -0.019, 0.016, 0.005, -0.011][s];
        if f.land > 0.0 && f.land < f.lift {
            semi -= 0.075 * (1.0 - f.land / f.lift);
        }
        if f.fret > 0.0 {
            semi += f.hit.vel * 0.064 * (-f.t / 0.048).exp() + 0.015 * f.swing * f.sway;
            semi += self.wheel;
            // a hand rocks along the string once the note has settled
            let deep = if has(f.hit.arts, art::VIBRATO) { 1.0 } else { self.p.vibrato };
            let bending = f.path.is_some_and(|p| p.how == Move::Bend);
            let deep = (deep + self.modw).min(1.6)
                * if bending {
                    0.28
                } else if f.path.is_some() {
                    0.13
                } else if has(f.hit.arts, art::BEND) {
                    1.32
                } else {
                    0.63
                };
            // a finger is never quite still, least of all while it pushes the string aside
            let push = bending || f.fret.fract().abs() > 0.02 || has(f.hit.arts, art::BEND);
            f.sway = (f.sway + 3.0 * dt.sqrt() * self.rng.signed() - 5.0 * dt * f.sway).clamp(-2.0, 2.0);
            if f.held || self.foot {
                semi += f.sway * if push { 0.030 } else { 0.023 } * (f.t / 0.15).min(1.0);
            }
            if deep > 0.0 && (f.held || self.foot) {
                // measured on real players: about ten cents either way, five to the second, each
                // swing its own size; it starts slowly and a little late
                let expressive = has(f.hit.arts, art::VIBRATO) || has(f.hit.arts, art::BEND) || self.modw > 0.0;
                let grow = if expressive { ease(((f.t - 0.115) / 0.43).clamp(0.0, 1.0)) } else { ((f.t - 0.082) / 0.33).clamp(0.0, 1.0) };
                f.phase += f.rate * (0.88 + 0.12 * grow) * dt;
                if f.phase >= 1.0 {
                    f.phase -= 1.0;
                    f.rate = (f.rate * 0.7 + 0.3 * 5.2 + 0.35 * self.rng.signed()).clamp(4.4, 6.0);
                    f.swing = 1.0 + 0.3 * self.rng.signed();
                }
                let w = (f.phase * std::f32::consts::TAU).sin();
                // the hand pulls towards the bridge more readily than it pushes away
                if expressive {
                    let rise = (f.t / 1.4).min(1.0);
                    let depth = 0.123 + 0.036 * rise;
                    semi += depth * deep * grow * f.swing * (w + 0.27 * (0.5 - w * w));
                } else {
                    semi += 0.118 * deep * grow * f.swing * (w + 0.18 * (1.0 - w * w) - 0.09);
                }
            }
        }

        let st = &self.strings[s];
        // a string swinging wide is tighter: loud notes start a few cents sharp
        semi += 0.028 * (st.level * st.level).min(1.5);
        let wound = st.make.winding;
        let touch = self.touch(s);
        let ring = RING * self.p.sustain;
        // rounding keeps a still string from being worked out again every stretch
        let semi = (semi * 2048.0).round() / 2048.0;
        self.strings[s].tune(semi, ring, touch);
        if kick > 0.0 {
            self.strings[s].cross_fret(kick, seat);
            if roll_off > 0.0 {
                // A sliding fingertip rolls off the last crown sideways.
                let at = self.strings[s].length() * 0.90;
                self.strings[s].pluck(roll_off, at, 1450.0, 0.61);
            }
            let g = kick * 1.24 * self.p.noise;
            self.ticks[s].start(g, 1550.0, 1.15, 0.00045, 0.0025, self.sr);
        }

        let mut out = [0f32; CHUNK];
        if self.strings[s].awake {
            self.strings[s].run(m, &mut out, side, local, tension);
        }
        if skin > 0.0 {
            let gain = rub_gain * if wound > 0.0 { 0.57 } else { 0.19 };
            let mut rub = [0.0; CHUNK];
            self.rub[s].run(skin, gain, self.sr, &mut rub[..m]);
            for i in 0..m {
                local[i] += rub[i];
                out[i] += rub[i] * 0.42;
            }
        }
        self.ticks[s].run(&mut self.rng, &mut out[..m]);
        self.pull[s] = out;
        // a note long over leaves the string open again
        let f = &mut self.fingers[s];
        if !f.held && f.path.is_none() && f.fret != 0.0 && self.strings[s].level < 0.006 {
            let was = f.fret;
            (f.fret, f.place, f.hit.arts) = (0.0, 0.0, 0);
            self.strings[s].refret(self.p.tune, 0.0, 1000.0);
            if was > 0.0 && self.p.noise > 0.0 {
                let at = self.strings[s].length() * 2f32.powf(-was / 12.0);
                self.strings[s].pluck(0.004 * self.p.noise * f.hit.vel, at, 700.0, 0.5);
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
            for f in &self.fingers {
                if let Some(path) = f.path {
                    m = m.min((path.length - path.elapsed) as usize);
                }
            }
            self.glide(m);
            let mut side = [0.0; CHUNK];
            let mut local = [0.0; CHUNK];
            let mut tension = [0.0; CHUNK];
            for s in 0..STRINGS {
                self.play(s, m, &mut side, &mut local, &mut tension);
            }
            let strength = 0.38 * self.p.resonance.clamp(0.0, 2.0);
            if strength > 0.0 {
                let dt = m as f32 / self.sr;
                for s in 0..STRINGS {
                    let (lo, hi) = self.strings.split_at_mut(s);
                    hi[0].exchange(dt, strength);
                    for other in lo {
                        hi[0].answer(other, dt, strength);
                    }
                }
            }
            let mut x = [0f32; CHUNK];
            let mut torque = [0f32; CHUNK];
            for (s, p) in self.pull.iter().enumerate() {
                // Track the pull from the shorter strings separately.
                let leverage = ((self.strings[s].hz() - 340.0) / 240.0).clamp(0.0, 1.0);
                for i in 0..m {
                    x[i] += p[i];
                    torque[i] += leverage * p[i];
                }
            }

            let mut knock = [0f32; CHUNK];
            self.blow.run(&mut knock[..m]);
            self.wood.run(&mut self.rng, &mut knock[..m]);
            for p in &mut self.stops {
                p.run(&mut knock[..m]);
            }
            for i in 0..m {
                x[i] += knock[i];
            }

            let (mut l, mut r) = ([0f32; CHUNK], [0f32; CHUNK]);
            // A slightly tilted saddle. The torque from the outboard strings
            // excites the rocking path even on a purely normal stroke.
            for i in 0..m {
                let mut moment = 0.0;
                for (p, w) in self.pull.iter().zip([-0.16, -0.11, -0.04, 0.04, 0.12, 0.17]) {
                    moment += p[i] * w;
                }
                let normal = x[i];
                x[i] = normal + side[i] * 0.27 - 0.37 * torque[i];
                side[i] = side[i] * 0.83 + moment + 0.24 * normal + 0.16 * torque[i];
                torque[i] *= 0.39;
            }
            let still = self.body.run(&x[..m], &mut l, &mut r);
            self.transverse.run(&side[..m], &mut r, &mut l);
            self.upper.run(&torque[..m], &mut r, &mut l);
            let k = 1.0 - (-std::f32::consts::TAU * 3980.0 / self.sr).exp();
            for i in 0..m {
                // Short high-frequency path from the saddle to the microphones.
                let z = x[i] + side[i] * 0.55;

                self.direct[0] += k * (z - self.direct[0]);
                let hi = z - self.direct[0];
                self.direct[1] += k * (hi - self.direct[1]);
                let edge = (hi - self.direct[1]) * 0.88;
                let [left, right] = self.rim.run(edge + local[i] * 0.89);
                let air = self.top.run(x[i] + 0.3 * side[i], tension[i] * 0.78);
                l[i] += 0.22 * edge + local[i] * 0.33 + 0.18 * left + 0.82 * air[0];
                r[i] += 0.18 * edge + local[i] * 0.42 + 0.20 * right + 0.82 * air[1];
            }
            self.hands.run(1.06 * self.p.noise, &mut l[..m], &mut r[..m]);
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
            self.lean(&mut l[..m], &mut r[..m]);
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
                    self.room.reset();
                }
            }
            self.now += m as u64;
            done += m;
        }
    }

    /// Note panning. The strings share one box, so the whole guitar goes where the strings that
    /// sound now are panned.
    fn lean(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (mut sum, mut all) = (0.0, 0.0);
        for (f, s) in self.fingers.iter().zip(&self.strings) {
            sum += f.hit.pan * s.level;
            all += s.level;
        }
        let goal = if all > 1e-6 { sum / all } else { self.balance };
        if goal == 0.0 && self.balance.abs() < 1e-4 {
            self.balance = 0.0;
            return;
        }
        let k = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
        for (l, r) in l.iter_mut().zip(r) {
            self.balance += (goal - self.balance) * k;
            let (a, b) = pan_gains(self.balance);
            *l *= a;
            *r *= b;
        }
    }

    /// Microphones and the room.
    fn stage(&mut self, l: &mut [f32; CHUNK], r: &mut [f32; CHUNK], m: usize) {
        let w = self.p.width;
        let cross = 1.0 - (-std::f32::consts::TAU * 510.0 / self.sr).exp();
        self.room.set(self.p.room);
        let k = 1.0 - (-std::f32::consts::TAU * 53.0 / self.sr).exp();
        for i in 0..m {
            self.low[0] += k * (l[i] - self.low[0]);
            self.low[1] += k * (r[i] - self.low[1]);
            l[i] -= self.low[0];
            r[i] -= self.low[1];
            let side = (l[i] - r[i]) * 0.5;
            self.spread[0] += cross * (side - self.spread[0]);
            self.spread[1] += cross * (self.spread[0] - self.spread[1]);
            let a = (l[i] + r[i]) * 0.5 + 0.16 * (side - self.spread[0]);
            // The back reflection arrives on the far side of the pair.
            // Subtract the direct component of the near path to centre the image.
            let b = -self.room.back(a) * 0.46 + side * 0.56 - self.spread[0] * 0.185 + self.spread[1] * 0.085 + 0.166 * self.room.near(a)
                - 0.164 * a;
            let [el, er] = self.early.run(a + b, a - b);
            let [dl, dr] = self.room.scatter(a + b + el * 0.27, a - b + er * 0.27);
            self.wet += (self.p.space - self.wet) * 0.002;
            let left = a + b + self.wet * (0.73 * el + 1.21 * dl);
            let right = a - b + self.wet * (0.73 * er + 1.21 * dr);
            let mean = (left + right) * 0.5;
            let b = (left - right) * 0.5;
            // The broad lower-middle modes radiate to both capsules.
            let g = std::f32::consts::PI * 461.0 / self.sr;
            let [v, pos] = self.focus;
            let u = (v + g * (b - pos)) / (1.0 + g * (0.61 + g));
            self.focus = [2.0 * u - v, pos + 2.0 * g * u];
            let b = b - 0.19 * u;
            let diff = b * w * 0.72;
            l[i] = mean + diff;
            r[i] = mean - diff;
        }
    }

    /// What each string does now, for the picture.
    pub fn seen(&self) -> [bank::Seen; STRINGS] {
        std::array::from_fn(|s| {
            let f = &self.fingers[s];
            let level = 255.0 + 20.0 * self.strings[s].level.max(1e-6).log10() / 0.35;
            let mut what = 0;
            if f.held {
                what |= bank::HELD;
            }
            if f.path.is_some() {
                what |= bank::MOVING;
            }
            if f.node > 0.0 {
                what |= bank::NODE;
            }
            let aside = 128.0 + 50.0 * (f.fret - f.place);
            [level.clamp(0.0, 255.0) as u8, (f.place * 10.0).clamp(0.0, 255.0) as u8, what, aside.clamp(0.0, 255.0) as u8]
        })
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
