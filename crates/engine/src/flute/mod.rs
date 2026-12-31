//! Synkopa Flute. Four fingerings, each with optional partners.
//! The queue holds only starts and slides. A release belongs to the voice
//! itself, so a full queue cannot lose a note-off.
pub mod bank;
mod levels;
pub mod params;
mod voice;
use crate::instbank::{Inst, Scratch};
use crate::model::Id;
use crate::piano::hall::{self, Hall};
use crate::synth::{pan_gains, Dest};
use std::sync::Arc;
use voice::Voice;

pub const ROOM: f32 = 0.64;
const POLY: usize = 4;
const CHUNK: usize = 32;

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    len: u32,
    key: u8,
    vel: f32,
    pan: (f32, f32),
    fine: f32,
    slide: bool,
}
// Held keys belong to a single live breath. Chords have independent
// histories, and a pedal-held note is not a physically held key.
struct HeldKeys {
    notes: [(u8, f32); 128],
    len: usize,
}

impl Default for HeldKeys {
    fn default() -> Self {
        Self { notes: [(0, 0.0); 128], len: 0 }
    }
}

impl HeldKeys {
    fn press(&mut self, key: u8, velocity: f32) {
        self.release(key);
        if self.len == self.notes.len() {
            self.notes.rotate_left(1);
            self.len -= 1;
        }
        self.notes[self.len] = (key, velocity);
        self.len += 1;
    }

    // Only lifting the most recent key changes the fingering.
    fn release(&mut self, key: u8) -> bool {
        let Some(i) = self.notes[..self.len].iter().position(|n| n.0 == key) else { return false };
        self.notes.copy_within(i + 1..self.len, i);
        self.len -= 1;
        i == self.len
    }
}

#[derive(Default)]
struct Player {
    voice: Voice,
    until: u64,
    live: HeldKeys,
    pedal: bool,
    tail: Voice,
}
pub struct FluteInst {
    chan: Id,
    sr: f32,
    now: u64,
    next: u32,
    events: Vec<Event>,
    players: [Player; POLY],
    // Two milliseconds at up to 192 kHz, shared by overlapping steals.
    fades: [[f32; 2]; 384],
    fade_left: usize,
    knobs: [f32; params::N],
    current: [f32; params::N],
    bend: f32,
    dest: Option<Dest>,
    foot: bool,
    hall: Hall,
    idle: bool,
    quiet: usize,
    gain: (f32, f32),
    balance: f32,
    scratch: Scratch,
}

impl FluteInst {
    pub fn from_knobs(chan: Id, knobs: &[f32; params::N], sr: f32, ir: Arc<hall::Ir>) -> Self {
        Self {
            chan,
            sr,
            now: 0,
            next: 1,
            events: Vec::with_capacity(512),
            players: Default::default(),
            fades: [[0.0; 2]; 384],
            fade_left: 0,
            knobs: *knobs,
            current: *knobs,
            bend: 0.0,
            dest: None,
            foot: false,
            hall: Hall::new(sr, ir),
            idle: true,
            quiet: 0,
            gain: (1.0, 1.0),
            balance: 1.0,
            scratch: Scratch::default(),
        }
    }
    pub fn set_knobs(&mut self, v: &[f32; params::N]) {
        self.knobs = *v;
    }
    pub fn set_knob(&mut self, i: usize, x: f32) {
        if let Some(v) = self.knobs.get_mut(i) {
            *v = x;
        }
    }
    pub fn set_bend(&mut self, st: f32) {
        self.bend = st;
    }
    fn queue(&mut self, e: Event) {
        if self.events.len() < self.events.capacity() {
            let i = self.events.partition_point(|x| (x.at, x.slide) <= (e.at, e.slide));
            self.events.insert(i, e);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, pan: f32, gain: f32, fine: f32) {
        if vel <= 0.0 {
            return;
        }
        self.dest = Some(dest);
        let (l, r) = pan_gains(pan);
        self.queue(Event { at: self.now + delay as u64, len: len.max(1), key, vel, pan: (l * gain, r * gain), fine, slide: false });
    }
    pub fn slide(&mut self, delay: u32, key: u8, len: u32) {
        self.queue(Event { at: self.now + delay as u64, len: len.max(1), key, vel: 0.0, pan: (0.0, 0.0), fine: 0.0, slide: true });
    }
    pub fn key_down(&mut self, key: u8, vel: f32, dest: Dest) {
        if vel <= 0.0 {
            return;
        }
        self.dest = Some(dest);
        self.begin(Event { at: self.now, len: 0, key, vel, pan: pan_gains(0.0), fine: 0.0, slide: false });
    }
    pub fn key_up(&mut self, key: u8) {
        for p in &mut self.players {
            if !p.live.release(key) {
                continue;
            }
            if self.knobs[6] > 0.0 {
                if let Some(&(raw, velocity)) = p.live.notes[..p.live.len].last() {
                    let v = &mut p.voice;
                    v.key = v.body.key(raw as i32);
                    v.pitch = v.key as f32;
                    v.velocity = velocity;
                    v.started = self.now;
                    v.remaining = 0;
                    v.slur();
                    continue;
                }
            }
            p.live.len = 0;
            p.pedal = self.foot;
            if !self.foot {
                p.until = self.now.max(p.voice.started + (self.sr * 0.035) as u64);
            }
        }
    }
    pub fn sustain(&mut self, down: bool) {
        self.foot = down;
        if !down {
            for p in &mut self.players {
                if p.pedal {
                    p.pedal = false;
                    p.until = self.now;
                }
            }
        }
    }
    pub fn all_notes_off(&mut self) {
        self.sustain(false);
        self.bend = 0.0;
        for p in &mut self.players {
            if p.live.len != 0 {
                p.live.len = 0;
                p.until = self.now;
            }
        }
    }
    pub fn stop_all(&mut self) {
        self.all_notes_off();
        self.events.clear();
        for p in &mut self.players {
            p.until = self.now;
            for v in [&mut p.voice, &mut p.tail] {
                v.held = false;
                v.hush = true;
            }
        }
    }
    pub fn silence(&mut self) {
        self.stop_all();
        self.players = Default::default();
        self.fades.fill([0.0; 2]);
        self.fade_left = 0;
        self.hall.reset();
        self.idle = true;
    }
    // When all release slots are busy, finish the oldest tail into a
    // short buffer. Count backwards so simultaneous fades add in place.
    fn fade_tail(&mut self, slot: usize) {
        let v = &mut self.players[slot].tail;
        if v.id == 0 || (v.started == self.now && v.air == 0.0) {
            return;
        }
        let len = ((self.sr * 0.002).round() as usize).clamp(1, self.fades.len());
        self.fade_left = len;
        for offset in (0..len).step_by(CHUNK) {
            let m = CHUNK.min(len - offset);
            let (mut l, mut r) = ([0.0; CHUNK], [0.0; CHUNK]);
            v.play(&self.current, self.sr, &mut l[..m], &mut r[..m]);
            for j in 0..m {
                let left = len - offset - j;
                let x = left as f32 / len as f32;
                let gain = x * x * (3.0 - 2.0 * x);
                let sample = &mut self.fades[left - 1];
                sample[0] += gain * l[j];
                sample[1] += gain * r[j];
            }
            if v.id == 0 {
                break;
            }
        }
    }

    fn release_slot(&mut self, i: usize) {
        let slot = if self.players[i].tail.id == 0 {
            i
        } else {
            self.players.iter().enumerate().min_by_key(|(_, p)| (p.tail.id != 0, p.tail.started, p.tail.id)).map_or(i, |(j, _)| j)
        };
        self.fade_tail(slot);
        let mut tail = std::mem::take(&mut self.players[i].voice);
        tail.hush = self.players[i].until > self.now;
        tail.hand_over();
        tail.held = false;
        self.players[slot].tail = tail;
    }

    fn begin(&mut self, e: Event) {
        if e.slide {
            // a held note stays on its own body, whichever is chosen for the next one
            if let Some(top) = self.players.iter().filter(|p| p.voice.held).map(|p| p.voice.key).max() {
                for v in self.players.iter_mut().map(|p| &mut p.voice).filter(|v| v.held) {
                    v.key = v.body.key(v.key as i32 + e.key as i32 - top as i32);
                    v.slide = (v.key as f32 - v.pitch) / e.len as f32;
                    v.remaining = e.len;
                }
            }
            return;
        }
        let body = params::Body::from_index(self.knobs[12]);
        let key = body.key(e.key as i32);
        let live = e.len == 0;
        let now = self.now;
        let legato = self.knobs[6];
        // Spread chords get separate players. A live overlap after 32 ms
        // or a sequenced overlap near the end of the note changes fingering.
        let slur = self.players.iter().position(|p| {
            let v = &p.voice;
            legato > 0.0
                && v.held
                && body == v.body
                && key != v.key
                && now >= v.started + (0.032 * self.sr) as u64
                && ((live && p.live.len != 0) || (!live && p.until > now && p.until - now <= (self.sr * legato * 0.0015) as u64))
        });
        let Some(i) = slur.or_else(|| {
            self.players
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| (p.voice.id != 0, p.until > now, p.until <= now && p.tail.id != 0, p.voice.started, p.voice.id))
                .map(|(i, _)| i)
        }) else {
            return;
        };
        // A brief tongue can separate two notes within the same breath.
        let breath = if legato > 0.0 && slur.is_none() {
            self.players
                .iter()
                .filter(|p| p.voice.id != 0 && p.voice.body == body && p.until <= now && now - p.until < (self.sr * 0.095) as u64)
                .max_by_key(|p| p.until)
                .map(|p| p.voice.breath())
        } else {
            None
        };
        if slur.is_none() {
            for part in &mut self.players {
                if part.voice.id != 0 && part.until <= now {
                    part.voice.hand_over();
                }
            }
            if self.players[i].voice.id != 0 {
                self.release_slot(i);
            }
        }
        let p = &mut self.players[i];
        if slur.is_none() {
            p.voice = Voice::default();
        }
        if slur.is_none() || !live {
            p.live.len = 0;
        }
        if live {
            p.live.press(e.key, e.vel.clamp(0.0, 1.0));
        }
        p.pedal = false;
        p.until = if live { u64::MAX } else { now + e.len as u64 };
        let v = &mut p.voice;
        v.duration = if live { f32::INFINITY } else { e.len as f32 / self.sr };
        v.short = if live { 0.0 } else { (1.0 - e.len as f32 / (0.30 * self.sr)).max(0.0) };
        v.held = true;
        v.started = now;
        v.key = key;
        v.pitch = key as f32 + e.fine * 0.01;
        v.remaining = 0;
        v.velocity = e.vel.clamp(0.0, 1.0);
        v.pan = e.pan;
        if slur.is_none() {
            v.id = self.next;
            v.body = body;
            v.start(self.next.wrapping_mul(2654435761) ^ (self.chan as u32), breath);
            self.next = self.next.wrapping_add(1).max(1);
        } else {
            v.slur();
        }
        if self.idle {
            self.current = self.knobs;
        }
        self.idle = false;
    }

    pub fn motion(&self) -> [u8; 8] {
        let mut keys = [0; 8];
        for (pair, p) in keys.as_chunks_mut::<2>().0.iter_mut().zip(&self.players) {
            let v = &p.voice;
            if v.id != 0 && (v.held || v.air >= 1.0 / 255.0) {
                pair[0] = v.key;
                pair[1] = (v.air * 255.0) as u8;
            }
        }
        keys
    }
    pub fn render_into(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.run(l.len().min(r.len()), 1.0, 1.0, |at, a, b| {
            for i in 0..a.len() {
                l[at + i] += a[i];
                r[at + i] += b[i];
            }
        });
    }
}
impl Inst for FluteInst {
    const MAX: usize = bank::MAX_FLUTES;
    fn chan(&self) -> Id {
        self.chan
    }
    fn dest(&self) -> Option<Dest> {
        self.dest
    }
    fn busy(&self) -> bool {
        !self.idle || !self.events.is_empty()
    }
    fn room(&mut self, ir: Arc<hall::Ir>) -> [Option<Arc<hall::Ir>>; 2] {
        self.hall.set(ir, self.idle)
    }
    fn scratch(&mut self) -> &mut Scratch {
        &mut self.scratch
    }
    fn run(&mut self, n: usize, gl: f32, gr: f32, mut sink: impl FnMut(usize, &[f32], &[f32])) {
        let mut done = 0;
        while done < n {
            while self.events.first().is_some_and(|e| e.at <= self.now) {
                let e = self.events.remove(0);
                self.begin(e);
            }
            let mut m = (n - done).min(CHUNK);
            if let Some(e) = self.events.first() {
                m = m.min((e.at - self.now) as usize);
            }
            for p in &mut self.players {
                if p.until <= self.now {
                    p.voice.held = false;
                } else if p.voice.held {
                    m = m.min((p.until - self.now) as usize);
                }
            }
            self.now += m as u64;
            if !self.idle {
                let k = 1.0 - (-(m as f32) / (0.016 * self.sr)).exp();
                let mut target = self.knobs;
                target[9] += 100.0 * self.bend;
                for (x, y) in self.current.iter_mut().zip(target) {
                    *x += (y - *x) * k;
                }
                let (mut l, mut r) = ([0.0; CHUNK], [0.0; CHUNK]);
                let mut active = false;
                for p in &mut self.players {
                    for v in [&mut p.voice, &mut p.tail] {
                        if v.id != 0 {
                            v.play(&self.current, self.sr, &mut l[..m], &mut r[..m]);
                            active = true;
                        }
                    }
                }
                for j in 0..m.min(self.fade_left) {
                    self.fade_left -= 1;
                    let [x, y] = std::mem::take(&mut self.fades[self.fade_left]);
                    l[j] += x;
                    r[j] += y;
                }
                let (mut a, mut b) = (l, r);
                self.hall.process(&mut a[..m], &mut b[..m]);
                let space = self.current[8] * 0.01;
                let wet = 0.078 * space / (space + 0.015) + 0.25 * space + 0.45 * space * space;
                // Reserve headroom for several players without changing the solo level.
                let count = self.players.iter().filter(|p| p.voice.held).count().max(1);
                let balance = self.balance + (1.0 / (1.0 + 0.14 * (count - 1) as f32) - self.balance) * k;
                let mut peak = 0.0_f32;
                for j in 0..m {
                    let t = (j + 1) as f32 / m as f32;
                    let scale = 0.086 * (self.balance + t * (balance - self.balance));
                    l[j] = (l[j] + wet * a[j]) * scale * (self.gain.0 + t * (gl - self.gain.0));
                    r[j] = (r[j] + wet * b[j]) * scale * (self.gain.1 + t * (gr - self.gain.1));
                    peak = peak.max(a[j].abs()).max(b[j].abs());
                }
                self.balance = balance;
                self.gain = (gl, gr);
                sink(done, &l[..m], &r[..m]);
                if active || peak > 0.00001 {
                    self.quiet = 0;
                } else {
                    self.quiet += m;
                }
                if self.quiet > (self.sr * 0.4) as usize {
                    self.idle = true;
                    self.hall.reset();
                }
            }
            done += m;
        }
    }
}
