//! Plugin-instrument channels on the audio thread: one hosted [`Instrument`] per channel,
//! fed sample-accurate note events.
//!
//! [`PlugInst`] mirrors the built-in synth's instance API (`poly::SynthInst`): sequenced
//! notes are scheduled with a delay and a length in samples, live keys go down and up, and
//! the output lands where the latest note was played, or on the channel's audition insert before
//! any host note, scaled by the channel's gain and pan.
//! Everything is preallocated when the instance is made (off the audio thread); the audio
//! thread only moves events between fixed-capacity buffers.

use crate::model::Id;
use crate::processor::{InstEvent, InstMsg, Instrument, ProcessCtx, MAX_INST_EVENTS};
use crate::rt::{ChanRt, InsertRt};
use crate::synth::{pan_gains, Dest};

/// Most plugin-instrument channels the audio thread plays at once.
pub const MAX_PLUGS: usize = 64;
/// Scheduled events an instance holds ahead of time (a dense pattern block is far below).
const PENDING: usize = 4096;
/// Releases must still fit when ordinary admission stops. At most 128 accepted live
/// keys, one sustain release and one bend reset can need slots beyond PENDING.
/// Nothing new (other than releases) is admitted while this reserve is occupied.
const RELEASE_RESERVE: usize = 128 + 2;
/// Bound *all* outstanding note-ons (queued and delivered), not just one render batch.
/// This also guarantees that stop_all can queue an off for every sounding note.
const SOUNDING: usize = PENDING;
/// What sharing a block's instruments between threads must save (ns) to be worth waking them:
/// light plugins stay on the audio thread.
const WORTH_SHARING: f32 = 50_000.0;

/// MIDI controllers the host sends.
pub const CC_MOD_WHEEL: u8 = 1;
pub const CC_SUSTAIN: u8 = 64;

/// A queued event. For paired sequenced note-offs, `since_attack` is the
/// sample distance to their own attack, including after any truncation.
/// Live/stop releases occur at `now` and don't need an earlier attack time.
#[derive(Clone, Copy)]
struct Scheduled {
    at: u64,
    msg: InstMsg,
    since_attack: u32,
}

/// One plugin-instrument channel's instance and its event schedule.
pub struct PlugInst {
    pub chan: Id,
    inst: Box<dyn Instrument>,
    /// Where the output goes: where the latest note was played.
    pub dest: Option<Dest>,
    /// Samples rendered so far (the schedule's clock).
    now: u64,
    /// Events not yet delivered, by time; events of one instant keep the order they were
    /// queued in (a note's off always follows its on; a retriggered key's old note ends first).
    pending: Vec<Scheduled>,
    batch: Vec<InstEvent>,
    /// Notes the plugin is playing now (key, note id).
    sounding: Vec<(u8, i32)>,
    /// Live key → note id (0 = up).
    live: [i32; 128],
    /// Accepted note-ons whose corresponding off has not been delivered.
    outstanding: usize,
    next_id: i32,
    /// Sustain state at the end of the pending event stream.
    pedal: bool,
    /// Last sustain state actually handed to the plugin.
    pedal_delivered: bool,
    bl: Vec<f32>,
    br: Vec<f32>,
    /// Output gains as the previous block played them (glide to the new ones).
    gain: (f32, f32),
    /// Level of the route the latest note took on top of the channel's (the fader of a
    /// track whose insert the channel skips).
    route: f32,
    /// What rendering one frame costs (ns): follows a rise at once, a fall slowly.
    cost: f32,
    /// This block's output: gains, and the buffers it is mixed into (`None`: nowhere).
    mix: (f32, f32, Option<Dest>),
    /// This block renders beside the other instruments, into `bl`/`br`.
    shared: bool,
}

impl PlugInst {
    /// Wraps a prepared instrument for channel `chan` (allocates: call off the audio thread).
    pub fn new(chan: Id, inst: Box<dyn Instrument>, max_block: usize) -> Self {
        Self {
            chan,
            inst,
            dest: None,
            now: 0,
            pending: Vec::with_capacity(PENDING + RELEASE_RESERVE),
            batch: Vec::with_capacity(MAX_INST_EVENTS),
            sounding: Vec::with_capacity(SOUNDING),
            live: [0; 128],
            outstanding: 0,
            next_id: 1,
            pedal: false,
            pedal_delivered: false,
            bl: vec![0.0; max_block.max(1)],
            br: vec![0.0; max_block.max(1)],
            gain: (0.0, 0.0),
            route: 1.0,
            cost: 0.0,
            mix: (0.0, 0.0, None),
            shared: false,
        }
    }

    /// [`Self::process`] with this block's gains, timed.
    fn play(&mut self, n: usize, ctx: &ProcessCtx, sink: impl FnMut(usize, &[f32], &[f32])) {
        let t0 = std::time::Instant::now();
        self.process(n, ctx, self.mix.0, self.mix.1, sink);
        let cost = t0.elapsed().as_nanos() as f32 / n.max(1) as f32;
        self.cost = cost.max(self.cost + (cost - self.cost) / 16.0);
    }

    fn new_id(&mut self) -> i32 {
        let id = self.next_id;
        self.next_id = if id == i32::MAX { 1 } else { id + 1 };
        id
    }

    /// Queues `msg` at absolute time `at`; `false` (and nothing queued) when the schedule is full.
    fn push(&mut self, at: u64, msg: InstMsg) -> bool {
        self.push_bounded(at, msg, PENDING)
    }

    /// The reserve is only for terminating already accepted live/control state.
    fn push_release(&mut self, at: u64, msg: InstMsg) -> bool {
        self.push_bounded(at, msg, PENDING + RELEASE_RESERVE)
    }

    fn push_bounded(&mut self, at: u64, msg: InstMsg, limit: usize) -> bool {
        if self.pending.len() >= limit {
            return false;
        }
        let i = self.pending.partition_point(|e| e.at <= at);
        self.pending.insert(i, Scheduled { at, msg, since_attack: 0 });
        true
    }

    /// A sequenced note: starts `delay` samples from now and lasts `len` samples. `route`: the
    /// level of where it plays on top of the channel's (see [`PlugInst::route`]). `fine`: the
    /// note's detune in cents (see [`InstMsg::NoteOn`]).
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, delay: u32, len: u32, key: u8, vel: f32, dest: Dest, route: f32, fine: f32) {
        if self.pending.len() + 2 > PENDING || self.outstanding >= SOUNDING {
            return;
        }
        let id = self.new_id();
        let at = self.now + u64::from(delay);
        self.dest = Some(dest);
        self.route = if route.is_finite() { route.max(0.0) } else { 1.0 };
        let key = key.min(127);
        // Most plugins end a note by its key, not its id (JUCE-built VST3s map every note-off
        // to a MIDI one), so two notes of one key must never overlap: the older one's off,
        // even a sample late, would silence the newer. As in FL Studio, a note ends where the
        // next note of its key starts, its off delivered just before that note's on.
        let next = self.end_key_at(key, at);
        let off = (at + u64::from(len.max(1))).min(next.unwrap_or(u64::MAX));
        self.push(at, InstMsg::NoteOn { key, vel: vel.clamp(0.0, 1.0), id, tuning: if fine.is_finite() { fine } else { 0.0 } });
        self.push_first(Scheduled { at: off, msg: InstMsg::NoteOff { key, id }, since_attack: (off - at) as u32 });
        self.outstanding += 1;
    }

    /// Queues an event ahead of what is already queued for that instant (a note-off
    /// before the note-on it makes room for).
    fn push_first(&mut self, event: Scheduled) {
        if self.pending.len() < self.pending.capacity() {
            let i = self.pending.partition_point(|e| e.at < event.at);
            self.pending.insert(i, event);
        }
    }

    /// Moves to `at` the note-off of every note of `key` that starts before `at` and would
    /// still sound after it. Returns the next strictly later attack if one is queued.
    fn end_key_at(&mut self, key: u8, at: u64) -> Option<u64> {
        let mut i = self.pending.partition_point(|e| e.at <= at);
        let mut next = None;
        while i < self.pending.len() {
            let mut event = self.pending[i];
            i += 1;
            match event.msg {
                InstMsg::NoteOn { key: k, .. } if k == key => {
                    if next.is_none() {
                        next = Some(event.at);
                    }
                }
                InstMsg::NoteOff { key: k, .. } if k == key => {
                    let attack = event.at - u64::from(event.since_attack);
                    // Stacked attacks at the same instant retain their own lengths.
                    if attack < at {
                        self.pending.remove(i - 1);
                        event.at = at;
                        event.since_attack = (at - attack) as u32;
                        self.push_first(event);
                    }
                }
                _ => {}
            }
        }
        next
    }

    /// A live key went down; it sounds until [`Self::key_up`] (the plugin applies the pedal).
    pub fn key_down(&mut self, key: u8, vel: f32, dest: Dest) {
        let k = key as usize & 127;
        if self.pending.len() + 2 > PENDING || self.outstanding >= SOUNDING {
            return;
        }
        if self.live[k] != 0 {
            let old = self.live[k];
            self.push(self.now, InstMsg::NoteOff { key: k as u8, id: old });
        }
        let id = self.new_id();
        self.live[k] = id;
        self.dest = Some(dest);
        self.route = 1.0;
        self.push(self.now, InstMsg::NoteOn { key: k as u8, vel: vel.clamp(0.0, 1.0), id, tuning: 0.0 });
        self.outstanding += 1;
    }

    pub fn key_up(&mut self, key: u8) {
        let k = key as usize & 127;
        let id = self.live[k];
        if id != 0 && self.push_release(self.now, InstMsg::NoteOff { key: k as u8, id }) {
            self.live[k] = 0;
        }
    }

    pub fn sustain(&mut self, down: bool) {
        if self.pedal != down {
            let msg = InstMsg::Control { cc: CC_SUSTAIN, value: if down { 1.0 } else { 0.0 } };
            let queued = if down { self.push(self.now, msg) } else { self.push_release(self.now, msg) };
            if queued {
                self.pedal = down;
            }
        }
    }

    /// Pitch bend in semitones within the MIDI bend range (`midi::BEND_RANGE`).
    pub fn set_bend(&mut self, st: f32) {
        let v = (0.5 + st / (2.0 * crate::midi::BEND_RANGE)).clamp(0.0, 1.0);
        self.push(self.now, InstMsg::Bend(v));
    }

    pub fn set_wheel(&mut self, v: f32) {
        self.push(self.now, InstMsg::Control { cc: CC_MOD_WHEEL, value: v.clamp(0.0, 1.0) });
    }

    /// Releases every live key, the pedal and the bend.
    pub fn all_notes_off(&mut self) {
        for k in 0..128 {
            self.key_up(k);
        }
        self.sustain(false);
        if !self.push(self.now, InstMsg::Bend(0.5)) {
            // At most one extra reset is necessary while regular admission is closed:
            // repeated all_notes_off calls must not consume the release reserve.
            let reset_queued = self
                .pending
                .iter()
                .rev()
                .find_map(|e| match e.msg {
                    InstMsg::Bend(v) => Some(v == 0.5),
                    _ => None,
                })
                .unwrap_or(false);
            if !reset_queued {
                self.push_release(self.now, InstMsg::Bend(0.5));
            }
        }
    }

    /// Transport stop or jump: nothing scheduled plays any more, and every sounding note
    /// gets its note-off now (its release still rings, as on a hardware synth).
    pub fn stop_all(&mut self) {
        self.pending.clear();
        self.live = [0; 128];
        self.outstanding = self.sounding.len();
        for i in 0..self.sounding.len() {
            let (key, id) = self.sounding[i];
            self.pending.push(Scheduled { at: self.now, msg: InstMsg::NoteOff { key, id }, since_attack: 0 });
        }
        if self.pedal || self.pedal_delivered {
            self.pedal = false;
            self.pending.push(Scheduled { at: self.now, msg: InstMsg::Control { cc: CC_SUSTAIN, value: 0.0 }, since_attack: 0 });
        }
    }

    /// Notes the plugin is playing now.
    pub fn sounding(&self) -> usize {
        self.sounding.len()
    }

    /// Renders `n` frames and hands them to `sink`, scaled by the output gains (gliding from
    /// the previous call's).
    pub fn process(&mut self, n: usize, ctx: &ProcessCtx, gl: f32, gr: f32, mut sink: impl FnMut(usize, &[f32], &[f32])) {
        let max = self.bl.len();
        let (gl, gr) = (gl * self.route, gr * self.route);
        let mut done = 0;
        let (g0l, g0r) = self.gain;
        while done < n {
            let m = (n - done).min(max);
            let end = self.now + m as u64;
            // this chunk's events, oldest first; what does not fit waits for the next chunk
            self.batch.clear();
            let mut take = 0;
            while take < self.pending.len() && self.pending[take].at < end && self.batch.len() < self.batch.capacity() {
                let Scheduled { at, msg, .. } = self.pending[take];
                let offset = at.saturating_sub(self.now) as u32;
                self.batch.push(InstEvent { offset, msg });
                take += 1;
            }
            self.pending.drain(..take);
            for e in &self.batch {
                match e.msg {
                    InstMsg::NoteOn { key, id, .. } => {
                        if self.sounding.len() < self.sounding.capacity() {
                            self.sounding.push((key, id));
                        }
                    }
                    InstMsg::NoteOff { id, .. } => {
                        if let Some(i) = self.sounding.iter().position(|s| s.1 == id) {
                            self.sounding.swap_remove(i);
                            self.outstanding -= 1;
                        }
                    }
                    InstMsg::Control { cc: CC_SUSTAIN, value } => {
                        self.pedal_delivered = value >= 0.5;
                    }
                    _ => {}
                }
            }
            let beat = ctx.beat + done as f64 / f64::from(ctx.sample_rate.max(1.0)) * ctx.bpm / 60.0;
            let c = ProcessCtx { beat, ..*ctx };
            let (l, r) = (&mut self.bl[..m], &mut self.br[..m]);
            self.inst.process(&self.batch, l, r, &c);
            let inv = 1.0 / n as f32;
            for i in 0..m {
                let t = (done + i + 1) as f32 * inv;
                let (a, b) = (l[i], r[i]);
                // a misbehaving plugin must not poison the mix
                let (a, b) = (if a.is_finite() { a } else { 0.0 }, if b.is_finite() { b } else { 0.0 });
                l[i] = a * (g0l + (gl - g0l) * t);
                r[i] = b * (g0r + (gr - g0r) * t);
            }
            sink(done, l, r);
            self.now = end;
            done += m;
        }
        self.gain = (gl, gr);
    }
}

/// The audio thread's plugin-instrument instances, by channel id.
pub struct PlugBank {
    // boxed: an instance arrives in a command and leaves as garbage by pointer, never copied
    #[allow(clippy::vec_box)]
    insts: Vec<Box<PlugInst>>,
}

impl Default for PlugBank {
    fn default() -> Self {
        Self { insts: Vec::with_capacity(MAX_PLUGS) }
    }
}

impl PlugBank {
    /// Takes an instance; returns what has to be thrown away (a replaced one, or this one
    /// when the bank is full).
    pub fn add(&mut self, inst: Box<PlugInst>) -> Option<Box<PlugInst>> {
        if let Some(i) = self.insts.iter().position(|x| x.chan == inst.chan) {
            return Some(std::mem::replace(&mut self.insts[i], inst));
        }
        if self.insts.len() < self.insts.capacity() {
            self.insts.push(inst);
            None
        } else {
            Some(inst)
        }
    }

    pub fn remove(&mut self, chan: Id) -> Option<Box<PlugInst>> {
        let i = self.insts.iter().position(|x| x.chan == chan)?;
        Some(self.insts.swap_remove(i))
    }

    /// Sets parameter `param_id` of channel `chan`'s plugin to `normalized` 0..1 (automation,
    /// a learned controller). No instance (not loaded): nothing. Allocation-free.
    pub fn set_param(&mut self, chan: Id, param_id: u32, normalized: f32) {
        if let Some(p) = self.get(chan) {
            p.inst.set_plugin_param(param_id, normalized);
        }
    }

    pub fn get(&mut self, chan: Id) -> Option<&mut PlugInst> {
        self.insts.iter_mut().find(|x| x.chan == chan).map(|b| &mut **b)
    }

    pub fn len(&self) -> usize {
        self.insts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.insts.is_empty()
    }

    pub fn key_up(&mut self, chan: Id, key: u8) {
        if let Some(s) = self.get(chan) {
            s.key_up(key);
        }
    }

    pub fn sustain(&mut self, down: bool) {
        self.insts.iter_mut().for_each(|s| s.sustain(down));
    }

    pub fn set_bend(&mut self, st: f32) {
        self.insts.iter_mut().for_each(|s| s.set_bend(st));
    }

    pub fn set_wheel(&mut self, v: f32) {
        self.insts.iter_mut().for_each(|s| s.set_wheel(v));
    }

    pub fn all_notes_off(&mut self) {
        self.insts.iter_mut().for_each(|s| s.all_notes_off());
    }

    pub fn stop_all(&mut self) {
        self.insts.iter_mut().for_each(|s| s.stop_all());
    }

    /// Mixes each instance where its notes were played. Before the first host note, use the
    /// channel's audition route so the plugin's own keyboard can sound.
    ///
    /// With a `pool`, instances heavy enough for it render side by side into their own buffers
    /// and are mixed here in order: the same result as one after another. An instance is only
    /// ever in one call at a time, but may change threads between blocks, as hosts do; one that
    /// asks for it ([`Instrument::one_core`]) stays on this thread, with nothing beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        n: usize,
        tracks: &mut [(Vec<f32>, Vec<f32>)],
        inserts: &mut [InsertRt],
        chans: &[ChanRt],
        ctx: &ProcessCtx,
        pool: Option<&crate::pool::RtPool>,
        track_dirty: &mut [bool],
    ) {
        let (mut sum, mut most) = (0f32, 0f32);
        for s in self.insts.iter_mut() {
            let chan = chans.iter().find(|c| c.id == s.chan);
            let (g, pan) = chan.map(|c| (if c.on { c.gain } else { 0.0 }, c.pan)).unwrap_or((0.0, 0.0));
            let (pl, pr) = pan_gains(pan);
            let dest = s.dest.or_else(|| chan.map(|c| Dest::Insert(c.home)));
            let dest = dest.filter(|d| match *d {
                Dest::Track(t) => t < tracks.len(),
                Dest::Insert(k) => k < inserts.len(),
                Dest::Click => false,
            });
            s.mix = if dest.is_some() { (g * pl, g * pr, dest) } else { (0.0, 0.0, None) };
            // (a block longer than its buffers renders in pieces, each mixed at once)
            s.shared = pool.is_some() && n <= s.bl.len() && !s.inst.one_core();
            if s.shared {
                let cost = s.cost * n as f32;
                (sum, most) = (sum + cost, most.max(cost));
            }
        }
        // side by side they take as long as the longest one at best
        let pool = pool.filter(|_| sum - most > WORTH_SHARING);
        if let Some(pool) = pool {
            pool.for_each_mut(&mut self.insts, &|_, s| {
                if s.shared {
                    s.play(n, ctx, |_, _, _| {});
                }
            });
        }
        for s in self.insts.iter_mut() {
            let mut out: Option<(&mut [f32], &mut [f32])> = match s.mix.2 {
                Some(Dest::Track(t)) => tracks.get_mut(t).map(|(l, r)| {
                    track_dirty[t] = true;
                    (&mut l[..], &mut r[..])
                }),
                Some(Dest::Insert(k)) => inserts.get_mut(k).map(|i| {
                    i.dirty = true;
                    (&mut i.l[..], &mut i.r[..])
                }),
                _ => None,
            };
            let mut add = |o: usize, a: &[f32], b: &[f32]| {
                if let Some((l, r)) = out.as_mut() {
                    for i in 0..a.len() {
                        l[o + i] += a[i];
                        r[o + i] += b[i];
                    }
                }
            };
            if pool.is_some() && s.shared {
                add(0, &s.bl[..n], &s.br[..n]);
            } else {
                s.play(n, ctx, add);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records what it is sent, outputs a constant.
    struct Probe {
        log: Log,
        t: u64,
    }

    impl Instrument for Probe {
        fn prepare(&mut self, _: f32, _: usize) {}
        fn process(&mut self, events: &[InstEvent], l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
            let mut log = self.log.lock();
            for e in events {
                assert!((e.offset as usize) < l.len(), "offset {} in a block of {}", e.offset, l.len());
                log.push((self.t, *e));
            }
            l.fill(0.5);
            r.fill(0.25);
            self.t += l.len() as u64;
        }
    }

    type Log = std::sync::Arc<parking_lot::Mutex<Vec<(u64, InstEvent)>>>;

    fn probe(max_block: usize) -> (PlugInst, Log) {
        let log = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        (PlugInst::new(7, Box::new(Probe { log: log.clone(), t: 0 }), max_block), log)
    }

    fn ctx() -> ProcessCtx {
        ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true }
    }

    /// Absolute sample time and message of everything delivered.
    fn times(log: &[(u64, InstEvent)]) -> Vec<(u64, InstMsg)> {
        log.iter().map(|(t, e)| (t + u64::from(e.offset), e.msg)).collect()
    }

    #[test]
    fn notes_arrive_sample_accurate_across_block_boundaries() {
        let (mut p, log) = probe(64);
        p.note(100, 30, 60, 0.8, Dest::Insert(0), 1.0, -12.5);
        p.note(127, 1, 62, 1.0, Dest::Insert(0), 1.0, 0.0);
        for _ in 0..4 {
            p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        }
        let got = times(&log.lock());
        assert_eq!(
            got,
            vec![
                (100, InstMsg::NoteOn { key: 60, vel: 0.8, id: 1, tuning: -12.5 }),
                (127, InstMsg::NoteOn { key: 62, vel: 1.0, id: 2, tuning: 0.0 }),
                (128, InstMsg::NoteOff { key: 62, id: 2 }),
                (130, InstMsg::NoteOff { key: 60, id: 1 }),
            ]
        );
        assert_eq!(p.sounding(), 0);
    }

    #[test]
    fn a_long_host_block_is_split_into_the_instruments_block_size() {
        let (mut p, log) = probe(32);
        p.note(70, 10, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        let mut seen = vec![];
        p.process(100, &ctx(), 1.0, 1.0, |o, a, _| seen.push((o, a.len())));
        assert_eq!(seen, vec![(0, 32), (32, 32), (64, 32), (96, 4)]);
        assert_eq!(times(&log.lock())[0].0, 70);
    }

    fn on(key: u8, id: i32) -> InstMsg {
        InstMsg::NoteOn { key, vel: 1.0, id, tuning: 0.0 }
    }

    fn off(key: u8, id: i32) -> InstMsg {
        InstMsg::NoteOff { key, id }
    }

    #[test]
    fn an_overlapping_note_of_one_key_ends_where_the_next_starts() {
        let (mut p, log) = probe(256);
        p.note(0, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(50, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.process(256, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(times(&log.lock()), vec![(0, on(60, 1)), (50, off(60, 1)), (50, on(60, 2)), (150, off(60, 2))]);
        assert_eq!(p.sounding(), 0);
    }

    /// Issue #731: back-to-back notes of one key whose boundaries round a sample apart (the
    /// second scheduled a block later) — the first note's off must not land after the
    /// second's on, or a plugin that ends notes by key silences the second.
    #[test]
    fn a_late_off_never_follows_the_next_note_of_its_key() {
        let (mut p, log) = probe(64);
        p.note(10, 55, 60, 1.0, Dest::Insert(0), 1.0, 0.0); // off at 65
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        p.note(0, 40, 60, 1.0, Dest::Insert(0), 1.0, 0.0); // on at 64
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(times(&log.lock()), vec![(10, on(60, 1)), (64, off(60, 1)), (64, on(60, 2)), (104, off(60, 2))]);
    }

    #[test]
    fn back_to_back_notes_queued_latest_first_end_before_the_next_starts() {
        let (mut p, log) = probe(256);
        p.note(100, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(0, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(0, 100, 62, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.process(256, &ctx(), 1.0, 1.0, |_, _, _| {});
        let got: Vec<_> = times(&log.lock())
            .into_iter()
            .filter(|(_, m)| !matches!(m, InstMsg::NoteOn { key: 62, .. } | InstMsg::NoteOff { key: 62, .. }))
            .collect();
        assert_eq!(got, vec![(0, on(60, 2)), (100, off(60, 2)), (100, on(60, 1)), (200, off(60, 1))]);
        assert_eq!(p.sounding(), 0);
    }

    #[test]
    fn repeated_out_of_order_truncations_preserve_each_attacks_origin() {
        let (mut p, log) = probe(256);
        p.note(90, 40, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(20, 200, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(50, 150, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(35, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(35, 5, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.process(256, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(
            times(&log.lock()),
            vec![
                (20, on(60, 2)),
                (35, off(60, 2)),
                (35, on(60, 4)),
                (35, on(60, 5)),
                (40, off(60, 5)),
                (50, off(60, 4)),
                (50, on(60, 3)),
                (90, off(60, 3)),
                (90, on(60, 1)),
                (130, off(60, 1))
            ]
        );
        assert_eq!(p.sounding(), 0);
    }

    #[test]
    fn attack_distance_can_span_the_full_note_length_and_id_wrap() {
        let (mut p, log) = probe(64);
        p.next_id = i32::MAX;
        p.note(0, u32::MAX, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(u32::MAX - 1, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        assert!(p.pending.iter().any(|e| e.at == u64::from(u32::MAX - 1) && e.msg == off(60, i32::MAX)));
        assert!(p.pending.iter().any(|e| e.at == u64::from(u32::MAX - 1) && e.msg == on(60, 1)));
        // Earlier retrigger shortens the original off again, even after its on was delivered.
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        p.note(0, 20, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(times(&log.lock()), vec![(0, on(60, i32::MAX)), (64, off(60, i32::MAX)), (64, on(60, 2)), (84, off(60, 2))]);
        p.stop_all();
        assert_eq!(p.outstanding, 0);
        assert!(p.pending.is_empty());
    }

    #[test]
    fn stacked_notes_of_one_key_keep_their_own_lengths() {
        let (mut p, log) = probe(256);
        p.note(0, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(0, 50, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.process(256, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(times(&log.lock()), vec![(0, on(60, 1)), (0, on(60, 2)), (50, off(60, 2)), (100, off(60, 1))]);
    }

    #[test]
    fn a_stop_ends_sounding_notes_and_drops_scheduled_ones() {
        let (mut p, log) = probe(64);
        p.note(0, 10_000, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.note(5_000, 10, 64, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.sustain(true);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.sounding(), 1);
        p.stop_all();
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        for _ in 0..200 {
            p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        }
        let got = times(&log.lock());
        assert!(got.contains(&(64, InstMsg::NoteOff { key: 60, id: 1 })), "{got:?}");
        assert!(got.contains(&(64, InstMsg::Control { cc: CC_SUSTAIN, value: 0.0 })), "{got:?}");
        assert!(!got.iter().any(|(_, m)| matches!(m, InstMsg::NoteOn { key: 64, .. })), "the scheduled note never starts");
        assert_eq!(p.sounding(), 0);
    }

    #[test]
    fn live_keys_retrigger_and_controllers_are_mapped() {
        let (mut p, log) = probe(64);
        p.key_down(60, 0.5, Dest::Insert(1));
        p.key_down(60, 0.7, Dest::Insert(1));
        p.set_bend(crate::midi::BEND_RANGE);
        p.set_wheel(0.25);
        p.key_up(60);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        let got: Vec<_> = times(&log.lock()).into_iter().map(|(_, m)| m).collect();
        assert_eq!(
            got,
            vec![
                InstMsg::NoteOn { key: 60, vel: 0.5, id: 1, tuning: 0.0 },
                InstMsg::NoteOff { key: 60, id: 1 },
                InstMsg::NoteOn { key: 60, vel: 0.7, id: 2, tuning: 0.0 },
                InstMsg::Bend(1.0),
                InstMsg::Control { cc: CC_MOD_WHEEL, value: 0.25 },
                InstMsg::NoteOff { key: 60, id: 2 },
            ]
        );
        assert_eq!(p.sounding(), 0);
        assert_eq!(p.dest, Some(Dest::Insert(1)));
    }

    #[test]
    fn output_glides_to_the_channel_gain_and_drops_non_finite_samples() {
        struct Nan;
        impl Instrument for Nan {
            fn prepare(&mut self, _: f32, _: usize) {}
            fn process(&mut self, _: &[InstEvent], l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
                l.fill(f32::NAN);
                r.fill(1.0);
            }
        }
        let mut p = PlugInst::new(1, Box::new(Nan), 16);
        let mut last = (0.0, 0.0);
        p.process(16, &ctx(), 0.5, 0.5, |_, a, b| last = (a[15], b[15]));
        assert_eq!(last, (0.0, 0.5));
        let mut first = 0.0;
        p.process(16, &ctx(), 1.0, 1.0, |_, _, b| first = b[0]);
        assert!(first > 0.5 && first < 1.0, "glides from 0.5: {first}");
    }

    #[test]
    fn stop_does_not_discard_the_already_delivered_pedals_release() {
        let (mut p, log) = probe(64);
        p.sustain(true);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        p.sustain(false);
        p.stop_all(); // seek/stop before the queued release reaches the instrument
        p.stop_all(); // repeated stops before the next audio block
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(
            times(&log.lock()),
            vec![(0, InstMsg::Control { cc: CC_SUSTAIN, value: 1.0 }), (64, InstMsg::Control { cc: CC_SUSTAIN, value: 0.0 }),]
        );
        assert!(!p.pedal && !p.pedal_delivered);
        p.stop_all();
        assert!(p.pending.is_empty(), "a delivered reset is not repeated");
    }

    #[test]
    fn saturated_schedule_keeps_every_live_release_and_controller_reset() {
        let (mut p, log) = probe(64);
        for key in 0..128 {
            p.key_down(key, 1.0, Dest::Insert(0));
        }
        p.sustain(true);
        p.set_bend(crate::midi::BEND_RANGE);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.sounding(), 128);
        for _ in 0..PENDING {
            p.set_wheel(0.5);
        }
        assert_eq!(p.pending.len(), PENDING);
        p.all_notes_off();
        assert_eq!(p.pending.len(), PENDING + RELEASE_RESERVE);
        for _ in 0..8 {
            p.all_notes_off();
            p.sustain(true); // rejected at capacity, never changes the queued state
            p.key_down(60, 1.0, Dest::Insert(0));
        }
        assert_eq!(p.pending.len(), PENDING + RELEASE_RESERVE);
        assert!(p.live.iter().all(|id| *id == 0));
        assert!(!p.pedal);
        for _ in 0..10 {
            p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        }
        assert_eq!(p.sounding(), 0);
        assert_eq!(p.outstanding, 0);
        assert!(!p.pedal_delivered);
        assert!(p.pending.is_empty());
        let got = times(&log.lock());
        for key in 0..128 {
            let id = i32::from(key) + 1;
            assert_eq!(got.iter().filter(|(_, msg)| *msg == off(key, id)).count(), 1);
        }
        assert_eq!(got.last().unwrap().1, InstMsg::Bend(0.5));
        assert_eq!(got.iter().filter(|(_, m)| *m == InstMsg::Control { cc: CC_SUSTAIN, value: 0.0 }).count(), 1);
        assert_eq!(p.pending.capacity(), PENDING + RELEASE_RESERVE);
        // Input can resume after pressure drops.
        p.key_down(63, 1.0, Dest::Insert(0));
        p.sustain(true);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.sounding(), 1);
        assert!(p.pedal_delivered);
    }

    #[test]
    fn a_stop_releases_more_than_one_instrument_batch_of_held_notes() {
        let (mut p, log) = probe(64);
        // Same-instant stacked notes keep their separate lengths/IDs.
        for i in 0..1024 {
            p.note(0, 10_000, (i % 128) as u8, 1.0, Dest::Insert(0), 1.0, 0.0);
        }
        p.note(5000, 10, 64, 1.0, Dest::Insert(0), 1.0, 0.0);
        for _ in 0..2 {
            p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        }
        assert_eq!(p.sounding(), 1024);
        assert_eq!(p.outstanding, 1025);
        p.stop_all();
        assert_eq!(p.outstanding, 1024);
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.sounding(), 512);
        p.stop_all(); // a second stop must only requeue the still outstanding offs
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.outstanding, 0);
        assert_eq!(p.sounding(), 0);
        let got = times(&log.lock());
        let mut ons = Vec::new();
        let mut offs = Vec::new();
        for (_, msg) in got {
            match msg {
                InstMsg::NoteOn { id, .. } => ons.push(id),
                InstMsg::NoteOff { id, .. } => offs.push(id),
                _ => {}
            }
        }
        ons.sort_unstable();
        offs.sort_unstable();
        assert_eq!(ons, (1..=1024).collect::<Vec<_>>());
        assert_eq!(ons, offs);
        assert_eq!(p.sounding.capacity(), SOUNDING);
    }

    #[test]
    fn outstanding_limit_includes_held_notes_and_recovers_after_stop() {
        let (mut p, _) = probe(64);
        // Model the valid state after several previous blocks: sequenced notes are
        // sounding, and their (far-future) offs are still pending. Leave room for
        // all 128 live keys, then exercise actual admission and stop processing.
        for id in 1..=(SOUNDING - 128) as i32 {
            let key = id as u8 & 127;
            p.sounding.push((key, id));
            p.pending.push(Scheduled { at: 1_000_000, msg: off(key, id), since_attack: 1_000_000 });
        }
        p.outstanding = p.sounding.len();
        p.next_id = p.outstanding as i32 + 1;
        for key in 0..127 {
            p.key_down(key, 1.0, Dest::Insert(0));
        }
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        p.key_down(127, 1.0, Dest::Insert(0));
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.outstanding, SOUNDING);
        assert_eq!(p.sounding(), SOUNDING);
        assert!(p.pending.len() + 2 <= PENDING);
        p.note(0, 100, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        p.key_down(60, 1.0, Dest::Insert(0));
        assert_eq!(p.outstanding, SOUNDING);
        p.stop_all();
        for _ in 0..10 {
            p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        }
        assert_eq!(p.outstanding, 0);
        assert_eq!(p.sounding(), 0);
        assert!(p.pending.is_empty());
        p.key_down(61, 1.0, Dest::Insert(0));
        p.process(64, &ctx(), 1.0, 1.0, |_, _, _| {});
        assert_eq!(p.sounding(), 1);
    }

    #[test]
    fn a_full_schedule_refuses_rather_than_allocates() {
        let (mut p, _) = probe(64);
        for i in 0..(PENDING as u32) {
            p.note(i, 1, 60, 1.0, Dest::Insert(0), 1.0, 0.0);
        }
        assert_eq!(p.pending.len(), PENDING);
        assert_eq!(p.pending.capacity(), PENDING + RELEASE_RESERVE);
    }
}
