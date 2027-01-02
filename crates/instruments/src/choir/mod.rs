//! Synkopa Choir: singers computed one by one (channel kind `choir`).
//!
//! ```text
//! note ─► section ─► singers: pitch (spring, vibrato, drift) ─► pulses of the vocal folds ─┐
//!                             vowel, register, strength ─► response of the mouth ──────────┤
//!                             breath ─► air ───────────────────────────────────────────────┤
//!                                            seats ─► both ears ─► distance ─► room ─► out ◄┘
//! ```
//!
//! A pulse adds the mouth's response once, so a voice costs one short vector sum per period and
//! dozens of singers fit in a few per cent of a core. The mouths come from [`table`]: levels
//! measured on trained singers. There are no recordings. One [`ChoirInst`] per channel lives on the
//! audio thread in the [`bank::ChoirBank`], as the pianos do, in the same kind of hall.
//!
//! Real time: nothing here allocates, locks or does I/O once built; at most [`POLY`] notes of
//! [`PER_NOTE`] singers sound at once.

pub mod bank;
pub mod params;
mod simd;
pub mod singer;
pub mod table;
pub mod words;

use std::sync::Arc;

use crate::instbank::{Inst, Scratch};
use crate::piano::hall::{self, Hall};
use crate::{pan_gains, Dest, Id};
use singer::{Common, Direct, Rng, Singer, Wander};
pub use singer::{Onset, Syllable};
use table::Shapes;
use words::Sung;

pub const POLY: usize = 24;
pub const PER_NOTE: usize = 16;
pub const CHUNK: usize = 64;
/// Seconds before a note that its first consonants may begin.
pub const AHEAD: f32 = 0.45;
/// Samples by which two reports of one beat may differ, and how much too early one may be told.
const NEAR: u64 = 96;
const SOON: u64 = 2048;
const MAX_EVENTS: usize = 1024;
// Seats are in [-1, 1] and the width control reaches 150%.
const MAX_WIDTH: f32 = 1.5;

fn mic_delay(x: f32, sr: f32) -> f32 {
    (x.clamp(0.0, MAX_WIDTH) * 0.00042 + 0.0001) * sr
}

const HEADROOM: f32 = 0.16;
/// Up to this many singers on a note each sing as a soloist; more are a section.
const SOLOISTS: usize = 3;
/// Decibels taken out of the middle of a section's sound.
const SOFT: f32 = -4.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub direct: Direct,
    /// First singer of the section.
    pub who: usize,
    /// Singers per note.
    pub voices: usize,
    /// 0 mixed by pitch, 1 women, 2 men, 3 sopranos, 4 altos, 5 tenors, 6 basses.
    pub section: usize,
    /// 0..1: notes that touch are sung in one breath.
    pub legato: bool,
    /// One line, as one person sings: a new note takes the singers over from the last.
    pub mono: bool,
    pub width: f32,
    pub space: f32,
    pub room: f32,
    /// What is sung: 0 the vowel alone, 1 on "ma", 2 on "la", 3 words.
    pub text: usize,
    /// Shelf above 2.5 kHz, dB.
    pub tone: f32,
}

impl Params {
    /// Who sings: notes with the same can pass into each other.
    fn cast(&self) -> [usize; 3] {
        [self.section, self.voices, self.who]
    }
}

impl Default for Params {
    fn default() -> Self {
        Self {
            direct: Direct {
                vowel: [0.5, 0.95],
                hum: 0.0,
                swell: 0.0,
                vibrato: 26.0,
                human: 1.0,
                breath: 1.0,
                attack: 0.09,
                release: 0.07,
                tune: 0.0,
                glide: 1.0,
                inhale: 0.4,
                life: 1.0,
            },
            who: 0,
            voices: 6,
            section: 0,
            legato: true,
            mono: false,
            width: 0.8,
            space: 0.3,
            room: 0.8,
            text: 0,
            tone: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
enum Ev {
    Off {
        id: u32,
    },
    On {
        key: u8,
        vel: f32,
        id: u32,
        pan: (f32, f32),
        fine: f32,
        sung: Option<Sung>,
        lead: f32,
    },
    /// The held notes slide by the distance from the highest to `key`, over `len` samples.
    Slide {
        key: u8,
        len: u32,
    },
}

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    ev: Ev,
}

impl Event {
    /// Time order; at one instant notes end, then begin, then slide.
    fn key(&self) -> (u64, u8) {
        let turn = match self.ev {
            Ev::Off { .. } => 0,
            Ev::On { .. } => 1,
            Ev::Slide { .. } => 2,
        };
        (self.at, turn)
    }
}

/// A note asked for.
#[derive(Clone, Copy, Default)]
struct Ask {
    key: u8,
    id: u32,
    vel: f32,
    fine: f32,
    pan: (f32, f32),
    /// Seconds, or `f32::MAX` where nobody knows.
    long: f32,
    /// Its words, and how many seconds ahead of the beat it was begun for them.
    sung: Option<Sung>,
    lead: f32,
}

impl Ask {
    fn cents(&self) -> f32 {
        (self.key as f32 - 69.0) * 100.0 + self.fine
    }

    /// Seconds until its vowel ends.
    fn until(&self) -> f32 {
        self.lead + (self.long - self.lead) * self.sung.map_or(1.0, |s| s.cut)
    }

    /// The syllable: its own, or else `say`.
    fn syllable(&self, say: Syllable) -> Syllable {
        match self.sung {
            Some(s) => Syllable { onset: Onset::Open, vowel: s.vowel.vowel(), word: true, led: s.led },
            None => say,
        }
    }
}

struct Note {
    on: bool,
    held: bool,
    key: u8,
    id: u32,
    born: u64,
    freed: u64,
    n: usize,
    pan: (f32, f32),
    /// What was asked, the key these singers came from, and when they turned to this one (0: they
    /// began on it).
    ask: Ask,
    /// Who was asked to sing it ([`Params::cast`]).
    cast: [usize; 3],
    from: u8,
    turned: u64,
    again: bool,
    who: [Singer; PER_NOTE],
}

pub struct ChoirInst {
    pub chan: Id,
    sr: f32,
    fast: bool,
    knobs: [f32; params::N],
    target: Params,
    p: Params,
    shapes: Arc<Shapes>,
    notes: Vec<Note>,
    events: Vec<Event>,
    now: u64,
    next_id: u32,
    /// Keys held on one line, waiting under the note that took over.
    under: Vec<Ask>,
    /// Place in the text, and when that syllable began.
    word: usize,
    word_at: u64,
    /// Live keys that are down, and those the pedal holds after they came up.
    live: [u32; 128],
    kept: [u32; 128],
    foot: bool,
    /// Pitch bend, semitones.
    bend: f32,
    pub dest: Option<Dest>,
    /// The words of the next [`Self::note`].
    said: Option<Sung>,
    /// Notes begun ahead of their beat, for the consonants: when that is, key, id.
    early: Vec<(u64, u8, u32)>,
    rng: u32,
    buf: [Vec<f32>; 2],
    /// Strength and vowel each voice type shares, and its dice.
    sway: [([Wander; 3], u32); 4],
    shelf: [f32; 2],
    /// The section's softening bell: its decibels now, and its state at each ear.
    blend: (f32, [[f32; 2]; 2]),
    hall: Hall,
    wet: f32,
    gain: (f32, f32),
    idle: bool,
    quiet: usize,
    scratch: Scratch,
}

/// "Amore mio, luna, anima mia, vola lontano": vowels and the soft consonants a line can lean on.
const WORDS: [(Onset, [f32; 2]); 16] = {
    use Onset::*;
    const A: [f32; 2] = [0.5, 1.0];
    const E: [f32; 2] = [0.95, 0.42];
    const I: [f32; 2] = [0.95, 0.08];
    const O: [f32; 2] = [0.0, 0.5];
    const U: [f32; 2] = [0.0, 0.05];
    [
        (Open, A),
        (M, O),
        (R, E),
        (M, I),
        (Open, O),
        (L, U),
        (N, A),
        (Open, A),
        (N, I),
        (M, A),
        (M, I),
        (Open, A),
        (V, O),
        (L, A),
        (L, O),
        (N, A),
    ]
};

/// Rows of the table a section owns.
fn rows(section: usize) -> std::ops::Range<usize> {
    section * 4..section * 4 + 4
}

impl ChoirInst {
    /// A new instrument for channel `chan` (allocates and may compute: call off the audio thread).
    pub fn new(chan: Id, p: Params, sr: f32) -> Self {
        Self::build(chan, p, table::shapes(sr), hall::ir(sr, p.room))
    }

    /// The same from a channel's knob values.
    pub fn from_knobs(chan: Id, knobs: &[f32; params::N], shapes: Arc<Shapes>, ir: Arc<hall::Ir>) -> Self {
        Self { knobs: *knobs, ..Self::build(chan, params::resolve(knobs), shapes, ir) }
    }

    fn build(chan: Id, p: Params, shapes: Arc<Shapes>, ir: Arc<hall::Ir>) -> Self {
        let sr = shapes.sr as f32;
        let long = shapes.len;
        let pad = mic_delay(MAX_WIDTH, sr).ceil() as usize;
        let len = CHUNK + pad + long.max(512) + 8;
        let note = || Note {
            on: false,
            held: false,
            key: 0,
            id: 0,
            born: 0,
            freed: 0,
            n: 0,
            pan: (1.0, 1.0),
            ask: Ask::default(),
            cast: p.cast(),
            from: 0,
            turned: 0,
            again: false,
            who: std::array::from_fn(|_| Singer::new(long)),
        };
        Self {
            chan,
            sr,
            fast: simd::fast(),
            knobs: params::ChoirState::default().values(),
            target: p,
            p,
            shapes,
            notes: (0..POLY).map(|_| note()).collect(),
            events: Vec::with_capacity(MAX_EVENTS),
            now: 0,
            next_id: 1,
            under: Vec::with_capacity(32),
            word: 0,
            word_at: 0,
            live: [0; 128],
            kept: [0; 128],
            foot: false,
            bend: 0.0,
            dest: None,
            said: None,
            early: Vec::with_capacity(POLY),
            rng: 0x2545_F491 ^ (chan as u32).wrapping_mul(0x9E37_79B9) | 1,
            buf: [vec![0.0; len], vec![0.0; len]],
            sway: std::array::from_fn(|i| (Default::default(), 0x9E37_79B9u32.wrapping_mul(2 * i as u32 + 3))),
            shelf: [0.0; 2],
            blend: (0.0, [[0.0; 2]; 2]),
            hall: Hall::new(sr, ir),
            wet: p.space,
            gain: (1.0, 1.0),
            idle: true,
            quiet: 0,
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

    pub fn set_bend(&mut self, st: f32) {
        self.bend = st;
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
    /// top of the strength, `fine` detune in cents.
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32) {
        if self.events.len() + 2 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        let sung = self.said.take();
        let at = self.now + delay as u64;
        let end = at + len.max(1) as u64;
        self.dest = Some(dest);
        // its consonants are being sung already
        if let Some(i) = self.early.iter().position(|e| e.1 == key && e.0.abs_diff(at) < NEAR) {
            let id = self.early.swap_remove(i).2;
            self.events.retain(|e| !matches!(e.ev, Ev::Off { id: off } if off == id));
            self.push(Event { at: end, ev: Ev::Off { id } });
            let long = (end - self.now) as f32 / self.sr;
            for v in self.notes.iter_mut().filter(|v| v.on && v.id == id) {
                v.ask.long = (self.now - v.born.max(v.turned)) as f32 / self.sr + long;
                let (n, a) = (v.n, v.ask);
                v.who[..n].iter_mut().for_each(|s| {
                    s.plan(a.long);
                    s.until(a.until());
                });
            }
            return;
        }
        let id = self.new_id();
        let (l, r) = pan_gains(pan);
        self.push(Event { at, ev: Ev::On { key, vel, id, pan: (l * gain, r * gain), fine, sung, lead: 0.0 } });
        self.push(Event { at: end, ev: Ev::Off { id } });
    }

    /// The words of the note that [`Self::note`] brings next.
    pub fn say(&mut self, sung: Option<Sung>) {
        self.said = sung;
    }

    /// Tells of a note `delay` samples from now, up to [`AHEAD`] seconds ahead, so that the consonants
    /// it opens with are sung before its beat. [`Self::note`] still has to bring it.
    #[allow(clippy::too_many_arguments)]
    pub fn coming(&mut self, delay: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32, sung: Sung) {
        let now = self.now;
        let at = now + delay as u64;
        self.early.retain(|e| e.0 + NEAR > now);
        let ahead = (sung.lead() * self.sr) as u64;
        // one still further off is told of again
        if ahead == 0
            || vel <= 0.0
            || delay as u64 > ahead + SOON
            || self.early.len() == self.early.capacity()
            || self.events.len() + 2 > self.events.capacity()
            || self.early.iter().any(|e| e.1 == key && e.0.abs_diff(at) < NEAR)
        {
            return;
        }
        let from = at.saturating_sub(ahead).max(now);
        let lead = ((at - from) as f32 / self.sr).max(1e-3);
        self.dest = Some(dest);
        let id = self.new_id();
        let (l, r) = pan_gains(pan);
        self.push(Event { at: from, ev: Ev::On { key, vel, id, pan: (l * gain, r * gain), fine, sung: Some(sung), lead } });
        // should it never come, they fall silent
        self.push(Event { at: at + (0.05 * self.sr) as u64, ev: Ev::Off { id } });
        self.early.push((at, key, id));
    }

    /// A slide note `delay` samples from now, `len` samples long.
    pub fn slide(&mut self, delay: u32, key: u8, len: u32) {
        self.push(Event { at: self.now + delay as u64, ev: Ev::Slide { key, len } });
    }

    fn slide_now(&mut self, key: u8, len: u32) {
        let held = |v: &&mut Note| v.on && v.held;
        let Some(top) = self.notes.iter_mut().filter(held).map(|v| v.key).max() else { return };
        let by = key as i32 - top as i32;
        for v in self.notes.iter_mut().filter(held) {
            v.key = (v.key as i32 + by).clamp(0, 127) as u8;
            (v.ask.key, v.turned) = (v.key, 0);
            let n = v.n;
            v.who[..n].iter_mut().for_each(|s| s.slide(by as f32 * 100.0, len as f32 / self.sr));
        }
    }

    /// A live key went down; it sounds until [`Self::key_up`] (and the pedal).
    pub fn key_down(&mut self, key: u8, vel: f32, dest: Dest) {
        let k = key as usize & 127;
        if self.events.len() + 3 > self.events.capacity() || vel <= 0.0 {
            return;
        }
        for old in [std::mem::take(&mut self.live[k]), std::mem::take(&mut self.kept[k])] {
            if old != 0 {
                self.end(old);
            }
        }
        let id = self.new_id();
        self.live[k] = id;
        self.dest = Some(dest);
        self.push(Event { at: self.now, ev: Ev::On { key, vel, id, pan: pan_gains(0.0), fine: 0.0, sung: None, lead: 0.0 } });
    }

    /// A live key came up: the note ends, unless the pedal holds it.
    pub fn key_up(&mut self, key: u8) {
        let k = key as usize & 127;
        let id = std::mem::take(&mut self.live[k]);
        if id != 0 && self.foot {
            self.kept[k] = id;
        } else if id != 0 {
            self.end(id);
        }
    }

    fn end(&mut self, id: u32) {
        // pressed and let go before the same block: the note is still to come, and is a short one
        let waits = self.events.iter().any(|e| matches!(e.ev, Ev::On { id: on, .. } if on == id));
        let at = self.now + if waits { (0.05 * self.sr) as u64 } else { 0 };
        self.push(Event { at, ev: Ev::Off { id } });
    }

    pub fn sustain(&mut self, down: bool) {
        self.foot = down;
        if !down {
            for id in std::mem::replace(&mut self.kept, [0; 128]).into_iter().filter(|id| *id != 0) {
                self.end(id);
            }
        }
    }

    /// Releases every live note, the pedal and the wheel.
    pub fn all_notes_off(&mut self) {
        self.bend = 0.0;
        self.sustain(false);
        for k in 0..128 {
            self.key_up(k);
        }
    }

    /// Transport restart: pending notes are dropped and everybody stops at once, without a click.
    pub fn stop_all(&mut self) {
        self.events.clear();
        self.early.clear();
        self.said = None;
        self.under.clear();
        (self.live, self.kept, self.foot) = ([0; 128], [0; 128], false);
        for v in self.notes.iter_mut().filter(|v| v.on) {
            (v.held, v.freed) = (false, u64::MAX);
            v.who.iter_mut().for_each(Singer::hush);
        }
    }

    /// Panic: nothing is heard any more, tails included.
    pub fn silence(&mut self) {
        self.stop_all();
        self.notes.iter_mut().for_each(|v| v.on = false);
        self.buf.iter_mut().for_each(|b| b.fill(0.0));
        self.shelf = [0.0; 2];
        self.blend = (0.0, [[0.0; 2]; 2]);
        self.hall.reset();
        self.idle = true;
    }

    /// Hands every singer at work to `f`, as the panel shows them.
    pub fn singers(&self, mut f: impl FnMut(bank::Seen)) {
        let byte = |x: f32| (x * 255.0).clamp(0.0, 255.0).round() as u8;
        for v in self.notes.iter().filter(|v| v.on) {
            for (i, s) in v.who[..v.n].iter().enumerate().filter(|(_, s)| s.on) {
                let level = (255.0 + 20.0 * s.level.max(1e-9).log10() / 0.35).clamp(0.0, 255.0) as u8;
                let [lo, hi] = ((s.cents() + 6900.0 + 100.0 * (self.p.direct.tune + self.bend)).clamp(0.0, 12_800.0) as u16).to_le_bytes();
                let [front, open, shut] = s.shape().map(byte);
                f([s.who as u8 | (s.inhales() as u8) << 4, i as u8, level, lo, hi, front, open, shut]);
            }
        }
    }

    fn seed(&mut self) -> u32 {
        let mut r = Rng(self.rng);
        r.draw();
        self.rng = r.0;
        self.rng
    }

    /// The syllable of a note that begins now: notes struck together share one, and the text starts
    /// over after a rest.
    fn syllable(&mut self) -> Syllable {
        let ms = |x: f32| (x * 0.001 * self.sr) as u64;
        let since = self.now - self.word_at;
        if self.notes.iter().all(|v| !v.on || !v.held) && (since > ms(1500.0) || self.word_at == 0) {
            self.word = 0;
        } else if since > ms(50.0) {
            self.word = (self.word + 1) % WORDS.len();
        }
        if since > ms(50.0) || self.word == 0 {
            self.word_at = self.now;
        }
        match self.target.text {
            0 => Syllable::default(),
            1 => Syllable { onset: Onset::M, ..Syllable::default() },
            2 => Syllable { onset: Onset::L, ..Syllable::default() },
            _ => {
                let (onset, v) = WORDS[self.word];
                Syllable { onset, vowel: Some(v), ..Syllable::default() }
            }
        }
    }

    fn apply_due(&mut self) {
        let mut n = 0;
        while let Some(e) = self.events.get(n).copied().filter(|e| e.at <= self.now) {
            n += 1;
            match e.ev {
                Ev::On { key, vel, id, pan, fine, sung, lead } => {
                    self.sing(Ask { key, id, vel, fine, pan, long: f32::MAX, sung, lead });
                }
                Ev::Slide { key, len } => self.slide_now(key, len),
                Ev::Off { id } => {
                    let now = self.now;
                    self.under.retain(|u| u.id != id);
                    // on one line the voice goes back to the key still held
                    if self.p.mono {
                        if let Some(u) = self.under.last().copied() {
                            let d = self.p.direct;
                            let say = self.syllable();
                            if let Some(v) = self.notes.iter_mut().find(|v| v.on && v.held && v.id == id) {
                                (v.key, v.id) = (u.key, u.id);
                                let n = v.n;
                                v.who[..n].iter_mut().for_each(|s| s.slur(u.cents(), u.vel, say, false, &d));
                                continue;
                            }
                        }
                    }
                    if let Some(v) = self.notes.iter_mut().find(|v| v.on && v.held && v.id == id) {
                        (v.held, v.freed) = (false, now);
                    }
                }
            }
        }
        self.events.drain(..n);
        // a freed note waits a moment for one to follow it in the same breath
        let d = self.p.direct;
        let grace = if self.p.legato { (0.045 * self.sr) as u64 } else { 0 };
        for v in self.notes.iter_mut().filter(|v| v.on && !v.held && v.freed != u64::MAX) {
            if self.now >= v.freed + grace {
                v.freed = u64::MAX;
                let n = v.n;
                v.who[..n].iter_mut().for_each(|s| s.let_go(&d));
            }
        }
    }

    fn sing(&mut self, ask: Ask) {
        self.idle = false;
        self.quiet = 0;
        let p = self.target;
        let say = self.syllable();
        let Ask { key, id, lead, .. } = ask;
        let long = self
            .events
            .iter()
            .find(|e| matches!(e.ev, Ev::Off { id: i } if i == id))
            .map_or(f32::MAX, |e| (e.at - self.now) as f32 / self.sr);
        // the consonants the note before was to sing are heard only if it played
        let led = self.notes.iter().any(|v| v.on && v.who[..v.n].iter().any(|s| s.leads()));
        let sung = ask.sung.map(|s| Sung { led: s.led && led, ..s });
        // begun ahead of its beat, its end is still to be told
        let ask = Ask { long: if lead > 0.0 { f32::MAX } else { long }, sung, ..ask };
        if p.mono {
            if self.under.len() < self.under.capacity() {
                self.under.push(ask);
            }
            for v in self.notes.iter_mut().filter(|v| v.on && (v.held || v.freed != u64::MAX)) {
                if v.cast == p.cast() {
                    let again = v.key == key;
                    Self::turn(v, ask, say, again, self.now, &p.direct);
                    return;
                }
                // somebody else is asked to go on
                (v.held, v.freed) = (false, u64::MAX);
                let n = v.n;
                v.who[..n].iter_mut().for_each(|s| s.let_go(&p.direct));
            }
        } else if p.legato {
            self.lead(ask, say);
            return;
        }
        self.begin(ask, say);
    }

    /// The singers of `v` pass to another note.
    fn turn(v: &mut Note, a: Ask, say: Syllable, again: bool, now: u64, d: &Direct) {
        let say = a.syllable(say);
        (v.held, v.key, v.id, v.pan, v.ask, v.turned) = (true, a.key, a.id, a.pan, a, now);
        let n = v.n;
        v.who[..n].iter_mut().for_each(|s| {
            s.slur(a.cents(), a.vel, say, again, d);
            s.plan(a.long);
            if let Some(sung) = &a.sung {
                s.tell(sung, a.until(), d);
            }
        });
    }

    /// One more note of a chord that follows another: every part of the new chord is dealt again to
    /// the parts of the old one, so that nobody crosses, tones both chords share stay where they are
    /// and the rest move as little as they can. The notes of a chord come one by one, but singers have
    /// hardly moved by the time the last is known.
    fn lead(&mut self, ask: Ask, say: Syllable) {
        const SKIP: f32 = 6.6;
        let ms = |x: f32| (x * 0.001 * self.sr) as u64;
        let (soon, window, now) = (self.now + ms(80.0), ms(30.0), self.now);
        // (key it sang, slot), (note, slot it has now)
        let (mut old, mut new) = ([(0u8, 0usize); POLY], [(Ask::default(), usize::MAX); POLY + 1]);
        let (mut n, mut m) = (0, 1);
        new[0].0 = ask;
        let cast = self.target.cast();
        for (i, v) in self.notes.iter().enumerate().filter(|(_, v)| v.on && v.cast == cast) {
            if v.held && v.turned > 0 && now - v.turned <= window {
                (old[n], new[m]) = ((v.from, i), (v.ask, i));
                (n, m) = (n + 1, m + 1);
            } else if if v.held {
                v.born + window < now && self.events.iter().any(|e| e.at <= soon && matches!(e.ev, Ev::Off { id } if id == v.id))
            } else {
                v.freed != u64::MAX
            } {
                old[n] = (v.key, i);
                n += 1;
            }
        }
        old[..n].sort_unstable_by_key(|x| x.0);
        new[..m].sort_unstable_by_key(|x| x.0.key);
        // least movement over all ways to pair both chords in order
        let pair = |i: usize, j: usize| {
            let d = old[i].0.abs_diff(new[j].0.key) as f32;
            if d > 12.0 {
                f32::MAX
            } else {
                d + 0.01 * d * d
            }
        };
        let mut cost = [[0f32; POLY + 2]; POLY + 1];
        for i in 0..=n {
            for j in 0..=m {
                cost[i][j] = match (i, j) {
                    (0, _) => j as f32 * SKIP,
                    (_, 0) => i as f32 * SKIP,
                    _ => (cost[i - 1][j - 1] + pair(i - 1, j - 1)).min(cost[i - 1][j] + SKIP).min(cost[i][j - 1] + SKIP),
                };
            }
        }
        let mut to = [usize::MAX; POLY];
        let mut from = [usize::MAX; POLY + 1];
        let (mut i, mut j, mut still) = (n, m, n == m);
        while i > 0 && j > 0 {
            if cost[i][j] == cost[i - 1][j - 1] + pair(i - 1, j - 1) {
                (i, j) = (i - 1, j - 1);
                (to[i], from[j]) = (j, i);
                still &= old[i].0 == new[j].0.key;
            } else if cost[i][j] == cost[i - 1][j] + SKIP {
                i -= 1;
            } else {
                j -= 1;
            }
        }
        let d = self.target.direct;
        for i in 0..n {
            let (key, slot) = old[i];
            let v = &mut self.notes[slot];
            if to[i] != usize::MAX {
                let a = new[to[i]].0;
                let turned = v.turned > 0 && now - v.turned <= window;
                // already on the way there, and nothing about the way has changed
                if turned && v.id == a.id && !(key == a.key && v.again != still) {
                    continue;
                }
                v.from = key;
                v.again = still;
                Self::turn(v, a, say, still, now, &d);
            } else if v.held && v.turned > 0 && now - v.turned <= window {
                // it had been given a note another part takes: back, and out
                let a = Ask { key, id: 0, sung: None, ..v.ask };
                Self::turn(v, a, Syllable::default(), false, now, &d);
                (v.held, v.freed, v.turned) = (false, now, 0);
            }
        }
        for j in 0..m {
            if from[j] == usize::MAX {
                self.begin(new[j].0, say);
            }
        }
    }

    /// Singers who were silent start a note.
    fn begin(&mut self, a: Ask, say: Syllable) {
        let p = self.target;
        let Ask { key, id, vel, pan, long, .. } = a;
        let say = a.syllable(say);
        let cents = a.cents();
        // those who join a sounding choir steal in
        let ease = if self.notes.iter().any(|v| v.on && v.held && self.now - v.born > (0.1 * self.sr) as u64) { 1.6 } else { 1.0 };
        let slot = match self.notes.iter().position(|v| !v.on) {
            Some(i) => i,
            None => (0..POLY).min_by_key(|&i| (self.notes[i].held, self.notes[i].born)).unwrap_or(0),
        };
        let n = p.voices.clamp(1, PER_NOTE);
        let first = p.who;
        for i in 0..n {
            let seed = self.seed();
            let mut r = Rng(seed | 1);
            let k = key as f32 + 2.0 * r.draw();
            let section = match p.section {
                0 => (k > 53.0) as usize + (k > 59.0) as usize + (k > 66.0) as usize,
                1 => (k > 66.0) as usize ^ 1,
                2 => 2,
                s => s - 3,
            };
            let section = match (p.section, section) {
                (0, s) => 3 - s,
                (2, _) => 2 + (k < 54.0) as usize,
                (_, s) => s,
            };
            let who = rows(section).start + (first + i) % 4;
            // sopranos and tenors left, altos and basses right, everyone overlapping a little
            let middle = [-0.55, 0.3, -0.2, 0.55][section] * if p.voices == 1 { 0.3 } else { 1.0 };
            let spread = if n > 1 { (i as f32 / (n - 1) as f32 * 2.0 - 1.0) * 0.42 } else { 0.0 };
            let seat = (middle + spread + 0.06 * r.draw()).clamp(-1.0, 1.0);
            let s = &mut self.notes[slot].who[i];
            s.alone = n <= SOLOISTS;
            s.ease(ease);
            s.start(who, seat, cents, vel, say, &p.direct, self.rng ^ seed.rotate_left(9));
            s.plan(long);
            if let Some(sung) = &a.sung {
                s.tell(sung, a.until(), &p.direct);
            }
        }
        let v = &mut self.notes[slot];
        v.who[n..].iter_mut().for_each(|s| s.on = false);
        (v.on, v.held, v.key, v.id, v.born, v.freed, v.n, v.pan) = (true, true, key, id, self.now, 0, n, pan);
        (v.ask, v.cast, v.from, v.turned, v.again) = (a, p.cast(), key, 0, false);
    }

    pub fn process(&mut self, n: usize, gl: f32, gr: f32, mut sink: impl FnMut(usize, &[f32], &[f32])) {
        let sr = self.sr;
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
            let dt = m as f32 / sr;
            let (tone, width, k) = (self.p.tone, self.p.width, 1.0 - (-dt / 0.02).exp());
            self.p = self.target;
            (self.p.tone, self.p.width) = (tone + (self.p.tone - tone) * k, width + (self.p.width - width) * k);
            let mut d = self.p.direct;
            d.tune += self.bend;
            // Only start an inhale while another part is singing. Let an existing
            // breath finish at its original level in render, even after key-up.
            let mut phrasing = d;
            if !self.notes.iter().any(|v| v.on && v.held) {
                phrasing.inhale = 0.0;
            }
            let sh = self.shapes.clone();
            let all = self.sway.each_mut().map(|(w, seed)| {
                let mut r = Rng(*seed);
                let [a, b, c] = w.each_mut().map(|w| w.step(dt, 0.55, &mut r) * d.life * d.human.min(1.5));
                *seed = r.0;
                Common { push: 0.08 * a, mouth: [0.08 * b, 0.09 * c] }
            });
            let (mut sections, mut sounding) = (0, 0);
            let [bl, br] = &mut self.buf;
            for v in self.notes.iter_mut().filter(|v| v.on) {
                let k = 1.0 / (v.n as f32).sqrt();
                let mut any = false;
                for s in v.who[..v.n].iter_mut().filter(|s| s.on) {
                    let all = if s.alone { Common::default() } else { all[(s.who / 4).min(3)] };
                    s.tick(&phrasing, &all, &sh, dt, self.fast);
                    if !s.on {
                        continue;
                    }
                    any = true;
                    // each seat reaches the two microphones at its own time and strength
                    let x = s.seat * self.p.width;
                    let (a, b) = pan_gains(x * 0.75);
                    let late = |x: f32| mic_delay(x, sr);
                    let ear = [(late(x), a * k * v.pan.0), (late(-x), b * k * v.pan.1)];
                    s.render(&d, &sh, m, ear, bl, br, self.fast);
                }
                v.on = any;
                sounding += any as usize;
                sections += (any && v.n > SOLOISTS) as usize;
            }
            let (mut l, mut r) = ([0f32; CHUNK], [0f32; CHUNK]);
            for (b, o) in self.buf.iter_mut().zip([&mut l, &mut r]) {
                o[..m].copy_from_slice(&b[..m]);
                b.copy_within(m.., 0);
                let e = b.len() - m;
                b[e..].fill(0.0);
            }
            // by the notes that sound: a held one keeps its singers when others are asked for
            if sounding > 0 {
                let soft = SOFT * sections as f32 / sounding as f32;
                self.blend.0 += (soft - self.blend.0) * k;
            }
            self.stage(&mut l, &mut r, m);
            let (g0, g1) = self.gain;
            let mut pk = 0f32;
            for i in 0..m {
                let t = (i + 1) as f32 / m as f32;
                pk = pk.max(l[i].abs()).max(r[i].abs());
                l[i] *= HEADROOM * (g0 + (gl - g0) * t);
                r[i] *= HEADROOM * (g1 + (gr - g1) * t);
            }
            self.gain = (gl, gr);
            sink(done, &l[..m], &r[..m]);
            if pk > 3e-6 || self.notes.iter().any(|v| v.on) {
                self.quiet = 0;
            } else {
                self.quiet += m;
                if self.quiet > (0.4 * sr) as usize {
                    self.idle = true;
                    self.hall.reset();
                }
            }
            self.now += m as u64;
            done += m;
        }
    }

    fn stage(&mut self, l: &mut [f32; CHUNK], r: &mut [f32; CHUNK], m: usize) {
        // many trained voices together pile up energy around 1..4 kHz, where their partials beat
        // against each other and sound rough; the lows and the air above stay
        let (db, state) = &mut self.blend;
        for (ear, z) in [&mut l[..m], &mut r[..m]].into_iter().zip(state) {
            singer::bell(ear, std::f32::consts::TAU * 1750.0 / self.sr, 2.45, *db, z);
        }
        let a = 1.0 - (-std::f32::consts::TAU * 2500.0 / self.sr).exp();
        let hi = 10f32.powf(self.p.tone / 20.0);
        let (mut wl, mut wr) = ([0f32; CHUNK], [0f32; CHUNK]);
        for i in 0..m {
            for (z, x) in self.shelf.iter_mut().zip([&mut l[i], &mut r[i]]) {
                *z += (*x - *z) * a;
                *x = *z + (*x - *z) * hi;
            }
            (wl[i], wr[i]) = (0.7 * l[i] + 0.3 * r[i], 0.7 * r[i] + 0.3 * l[i]);
        }
        self.hall.process(&mut wl[..m], &mut wr[..m]);
        for i in 0..m {
            self.wet += (self.p.space - self.wet) * 0.002;
            l[i] += wl[i] * self.wet;
            r[i] += wr[i] * self.wet;
        }
    }

    pub fn sounding(&self) -> usize {
        self.notes.iter().filter(|v| v.on).map(|v| v.n).sum()
    }

    pub fn render_into(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.process(l.len(), 1.0, 1.0, |o, a, b| {
            for i in 0..a.len() {
                l[o + i] += a[i];
                r[o + i] += b[i];
            }
        });
    }
}

impl Inst for ChoirInst {
    const MAX: usize = bank::MAX_CHOIRS;
    fn chan(&self) -> Id {
        self.chan
    }
    fn dest(&self) -> Option<Dest> {
        self.dest
    }
    fn busy(&self) -> bool {
        !self.idle || !self.events.is_empty()
    }
    fn run(&mut self, n: usize, gl: f32, gr: f32, sink: impl FnMut(usize, &[f32], &[f32])) {
        self.process(n, gl, gr, sink);
    }
    fn room(&mut self, ir: Arc<hall::Ir>) -> [Option<Arc<hall::Ir>>; 2] {
        self.hall.set(ir, self.idle)
    }
    fn scratch(&mut self) -> &mut Scratch {
        &mut self.scratch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;
    const DEST: Dest = Dest::Track(0);

    fn choir(edit: impl Fn(&mut Params)) -> ChoirInst {
        let mut p = Params { voices: 4, space: 0.0, ..Params::default() };
        edit(&mut p);
        ChoirInst::new(1, p, SR)
    }

    fn run(c: &mut ChoirInst, seconds: f32) -> Vec<f32> {
        let n = (seconds * SR) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        c.render_into(&mut l, &mut r);
        l
    }

    fn chord(c: &mut ChoirInst, at: f32, len: f32, keys: &[(u8, f32)]) {
        for (k, late) in keys {
            c.note(((at + late) * SR) as u32, (len * SR) as u32, *k, 0.7, DEST, 0.0, 1.0, 0.0);
        }
    }

    /// (key it came from, key) of every part that sings, by the key it came from.
    fn parts(c: &ChoirInst) -> Vec<(u8, u8)> {
        let mut v: Vec<_> = c.notes.iter().filter(|v| v.on && v.held).map(|v| (v.from, v.key)).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn only_a_sounding_section_is_softened() {
        for (voices, db) in [(1, 0.0), (3, 0.0), (4, SOFT), (12, SOFT)] {
            let mut c = choir(|p| p.voices = voices);
            c.note(0, SR as u32 * 2, 60, 0.7, DEST, 0.0, 1.0, 0.0);
            let (mut l, mut r) = (vec![0.0; SR as usize / 2], vec![0.0; SR as usize / 2]);
            c.render_into(&mut l, &mut r);
            assert!((c.blend.0 - db).abs() < 0.05, "{voices} singers: {} dB", c.blend.0);
            // another cast is for the next note: the held one keeps its sound
            c.target.voices = if voices > SOLOISTS { 1 } else { 12 };
            c.render_into(&mut l, &mut r);
            assert!((c.blend.0 - db).abs() < 0.05, "{voices} singers, then others: {} dB", c.blend.0);
        }
    }

    #[test]
    fn shared_tones_stay_and_parts_do_not_cross() {
        // struck in any order, a little apart, as from a keyboard
        let next = [(74, 0.012), (34, 0.0), (65, 0.004), (70, 0.018), (58, 0.009), (62, 0.001)];
        let mut c = choir(|_| {});
        chord(&mut c, 0.0, 1.02, &[38, 57, 62, 65, 69, 74].map(|k| (k, 0.0)));
        chord(&mut c, 1.0, 2.0, &next);
        run(&mut c, 1.3);
        assert_eq!(parts(&c), [(38, 34), (57, 58), (62, 62), (65, 65), (69, 70), (74, 74)]);
        assert_eq!(c.sounding(), 24, "nobody was replaced");
    }

    #[test]
    fn final_chord_releases_without_an_inhale() {
        let tail = |inhale| {
            let mut c = choir(|p| p.direct.inhale = inhale);
            let keys = [60, 64, 67];
            for key in keys {
                c.key_down(key, 0.7, DEST);
            }
            run(&mut c, 1.5);
            for key in keys {
                c.key_up(key);
            }
            run(&mut c, 2.0)
        };
        let dry = tail(0.0);
        assert!(dry.iter().any(|x| x.abs() > 1e-5));
        assert!(tail(2.0) == dry, "the final release should only contain the sung tail");
    }

    #[test]
    fn a_part_comes_in_or_drops_out() {
        let mut c = choir(|p| p.direct.inhale = 0.0);
        chord(&mut c, 0.0, 1.02, &[(60, 0.0), (64, 0.0), (67, 0.0)]);
        chord(&mut c, 1.0, 1.02, &[(64, 0.0), (60, 0.005), (72, 0.01), (67, 0.015)]);
        chord(&mut c, 2.0, 1.0, &[(65, 0.0), (57, 0.0)]);
        run(&mut c, 1.5);
        let mut keys: Vec<_> = parts(&c).iter().map(|p| p.1).collect();
        keys.sort_unstable();
        assert_eq!(keys, [60, 64, 67, 72]);
        run(&mut c, 1.0);
        assert_eq!(parts(&c).iter().map(|p| p.1).collect::<Vec<_>>(), [57, 65]);
        assert_eq!(c.sounding(), 8, "the rest have gone");
        run(&mut c, 2.5);
        assert_eq!(c.sounding(), 0, "no singer is left hanging");
    }

    /// Lowest level over 30 ms around a change against the level before it, dB.
    fn dip(keys: [u8; 2]) -> f32 {
        let mut worst: Vec<f32> = (0..9)
            .map(|k| {
                let mut c = choir(|p| (p.voices, p.direct.vibrato, p.direct.life, p.who) = (1, 0.0, 0.0, k));
                c.rng ^= k as u32 * 7919 + 2;
                chord(&mut c, 0.0, 0.92, &[(keys[0], 0.0)]);
                chord(&mut c, 0.9, 1.0, &[(keys[1], 0.0)]);
                let x = run(&mut c, 1.6);
                let db = |a: f32| 10.0 * x[(a * SR) as usize..((a + 0.03) * SR) as usize].iter().map(|x| x * x).sum::<f32>().log10();
                let from = 0.5 * (db(0.7) + db(0.8));
                (0..20).map(|i| db(0.88 + 0.01 * i as f32)).fold(f32::MAX, f32::min) - from
            })
            .collect();
        worst.sort_by(f32::total_cmp);
        worst[4]
    }

    #[test]
    fn a_step_does_not_sag_and_a_repeated_note_is_heard() {
        let (step, same) = (dip([69, 71]), dip([69, 69]));
        assert!(step > -3.0, "a step sinks {step} dB");
        assert!(same < -3.5, "a note sung again sinks only {same} dB");
    }
}
