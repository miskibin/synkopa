//! The shared block: what the audio thread hands the plugin host for one `process` call, and
//! where the host leaves the result.
//!
//! ```text
//! Header  (fixed size, repr(C))
//!   magic, version, capacity          checked by the host when it maps the region
//!   req, done, quit                   the handoff counters (atomics)
//!   the request: frames, ProcessCtx, parameter changes, note events
//! l[capacity], r[capacity]            f32 audio, in place: input in, output out
//! key_l[capacity], key_r[capacity]    an effect's sidechain (`Call::side`), read only
//! ```
//!
//! Ownership follows the counters. The parent writes the request and the audio only while
//! `done == req` (the host is idle), then bumps `req` (`Release`) and rings. The host reads and
//! writes them only between seeing the new `req` (`Acquire`) and storing `done = req`
//! (`Release`). A parent that stops waiting (deadline) does not touch the block again until
//! `done` catches up, so the two never write it at once.

use std::sync::atomic::AtomicU32;

use wave_engine::{InstEvent, InstMsg, ProcessCtx, MAX_INST_EVENTS};

pub const MAGIC: u32 = 0x534e_4b42; // "SNKB"
/// Bumped whenever the layout below changes: parent and host normally come from one build.
pub const VERSION: u32 = 2;
/// Parameter changes one block carries; more wait for the next block.
pub const MAX_BLOCK_PARAMS: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WireParam {
    pub id: u32,
    pub value: f32,
}

/// An [`InstEvent`] in fixed-width form.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WireEvent {
    pub offset: u32,
    /// 0 note on, 1 note off, 2 controller, 3 pitch bend
    pub kind: u32,
    /// key, or controller number
    pub key: u32,
    pub id: i32,
    /// velocity, controller value or bend
    pub a: f32,
    /// note-on tuning (cents)
    pub b: f32,
}

impl WireEvent {
    pub fn from_event(e: &InstEvent) -> Self {
        let (kind, key, id, a, b) = match e.msg {
            InstMsg::NoteOn { key, vel, id, tuning } => (0, key, id, vel, tuning),
            InstMsg::NoteOff { key, id } => (1, key, id, 0.0, 0.0),
            InstMsg::Control { cc, value } => (2, cc, 0, value, 0.0),
            InstMsg::Bend(v) => (3, 0, 0, v, 0.0),
        };
        Self { offset: e.offset, kind, key: u32::from(key), id, a, b }
    }

    /// `None` for a kind this build does not know (a corrupted block).
    pub fn to_event(&self) -> Option<InstEvent> {
        let key = self.key.min(127) as u8;
        let msg = match self.kind {
            0 => InstMsg::NoteOn { key, vel: self.a, id: self.id, tuning: self.b },
            1 => InstMsg::NoteOff { key, id: self.id },
            2 => InstMsg::Control { cc: key, value: self.a },
            3 => InstMsg::Bend(self.a),
            _ => return None,
        };
        Some(InstEvent { offset: self.offset, msg })
    }
}

#[repr(C)]
pub struct Header {
    pub magic: u32,
    pub version: u32,
    /// Frames each channel buffer holds (the `max_block` the plugin was prepared for).
    pub capacity: u32,
    pub _pad0: u32,
    /// Bumped by the parent: a request is ready.
    pub req: AtomicU32,
    /// Set to `req` by the host: the request is answered.
    pub done: AtomicU32,
    /// Set by the parent: the host's audio thread exits.
    pub quit: AtomicU32,
    pub _pad1: u32,
    pub call: Call,
}

/// The request (parent writes, host reads): borrowed only by the side that owns it, apart from
/// the counters both sides read all the time.
#[repr(C)]
pub struct Call {
    pub frames: u32,
    pub playing: u32,
    pub sample_rate: f32,
    pub n_params: u32,
    pub bpm: f64,
    pub beat: f64,
    pub n_events: u32,
    /// 1: the block carries a sidechain in `key_l` / `key_r` (an effect with `Fx::key`), 0:
    /// none, the plugin's sidechain input hears silence.
    pub side: u32,
    pub params: [WireParam; MAX_BLOCK_PARAMS],
    pub events: [WireEvent; MAX_INST_EVENTS],
}

impl Call {
    pub fn ctx(&self) -> ProcessCtx {
        ProcessCtx { sample_rate: self.sample_rate, bpm: self.bpm, beat: self.beat, playing: self.playing != 0 }
    }
}

// the request starts where it did when `call` was a run of the header's own fields
const _: () = assert!(std::mem::offset_of!(Header, call) == 32);

/// Bytes of a block for `capacity` frames per channel.
pub fn size(capacity: usize) -> usize {
    std::mem::size_of::<Header>() + 4 * capacity * std::mem::size_of::<f32>()
}

/// A mapped block. Raw pointers only: the other process writes the same memory.
pub struct Block {
    base: *mut u8,
    capacity: usize,
}

// SAFETY: see the module docs: the counters decide which process may touch the request and
// the audio at any time
unsafe impl Send for Block {}
unsafe impl Sync for Block {}

impl Block {
    /// # Safety
    /// `base` points at [`size`]`(capacity)` bytes, 8-byte aligned, that stay mapped while
    /// the `Block` is used.
    pub unsafe fn new(base: *mut u8, capacity: usize) -> Self {
        debug_assert_eq!(base as usize % 8, 0);
        Self { base, capacity }
    }

    fn head(&self) -> *mut Header {
        self.base.cast::<Header>()
    }

    /// Write a fresh header for a new block (the parent, before the host maps it).
    pub fn init(&self) {
        let h = self.head();
        // SAFETY: the region holds a Header at its start (constructor contract); nobody else
        // has it mapped yet. Field by field: no reference to the whole header is made.
        unsafe {
            (&raw mut (*h).magic).write(MAGIC);
            (&raw mut (*h).version).write(VERSION);
            (&raw mut (*h).capacity).write(self.capacity as u32);
        }
    }

    /// Whether this is a block of this build's layout for `capacity` frames.
    pub fn check(&self) -> Result<(), String> {
        let h = self.head();
        // SAFETY: as in `init`; written once before the host was started
        let (magic, version, capacity) =
            unsafe { ((&raw const (*h).magic).read(), (&raw const (*h).version).read(), (&raw const (*h).capacity).read()) };
        if magic != MAGIC || version != VERSION {
            return Err(format!("the plugin host speaks block version {version} (expected {VERSION})"));
        }
        if capacity as usize != self.capacity {
            return Err(format!("block of {capacity} frames, expected {}", self.capacity));
        }
        Ok(())
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The request.
    ///
    /// # Safety
    /// Only the side that owns the block now (module docs) may call this, and the reference
    /// must be gone before it hands the block over. No other reference from
    /// [`Block::call_mut`] may be alive.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn call_mut(&self) -> &mut Call {
        // SAFETY: the region holds a Header at its start (constructor contract); the counters
        // lie outside `call`, so the other side may keep reading them meanwhile
        unsafe { &mut (*self.head()).call }
    }

    /// The two channel buffers.
    ///
    /// # Safety
    /// As for [`Block::call_mut`], for the buffers.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn audio_mut(&self) -> (&mut [f32], &mut [f32]) {
        // SAFETY: the buffers follow the header, `capacity` floats each (constructor contract)
        unsafe {
            let l = self.base.add(std::mem::size_of::<Header>()).cast::<f32>();
            let r = l.add(self.capacity);
            (std::slice::from_raw_parts_mut(l, self.capacity), std::slice::from_raw_parts_mut(r, self.capacity))
        }
    }

    /// The sidechain's two channel buffers, after the audio.
    ///
    /// # Safety
    /// As for [`Block::call_mut`], for these buffers.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn key_mut(&self) -> (&mut [f32], &mut [f32]) {
        // SAFETY: they follow the two audio buffers, `capacity` floats each (constructor contract)
        unsafe {
            let l = self.base.add(std::mem::size_of::<Header>()).cast::<f32>().add(2 * self.capacity);
            let r = l.add(self.capacity);
            (std::slice::from_raw_parts_mut(l, self.capacity), std::slice::from_raw_parts_mut(r, self.capacity))
        }
    }

    pub fn req(&self) -> &AtomicU32 {
        // SAFETY: the counter lives as long as the mapping; atomics are shared freely
        unsafe { &(*self.head()).req }
    }

    pub fn done(&self) -> &AtomicU32 {
        // SAFETY: as in `req`
        unsafe { &(*self.head()).done }
    }

    pub fn quit(&self) -> &AtomicU32 {
        // SAFETY: as in `req`
        unsafe { &(*self.head()).quit }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instrument_message_survives_the_wire() {
        let all = [
            InstMsg::NoteOn { key: 60, vel: 0.75, id: 9, tuning: -12.5 },
            InstMsg::NoteOff { key: 127, id: -3 },
            InstMsg::Control { cc: 64, value: 1.0 },
            InstMsg::Bend(0.25),
        ];
        for (i, msg) in all.into_iter().enumerate() {
            let e = InstEvent { offset: i as u32 * 7, msg };
            assert_eq!(WireEvent::from_event(&e).to_event(), Some(e));
        }
        assert_eq!(WireEvent { kind: 9, ..Default::default() }.to_event(), None);
    }

    #[test]
    fn the_header_keeps_its_alignment_for_the_audio_after_it() {
        assert_eq!(std::mem::size_of::<Header>() % 8, 0);
        assert_eq!(size(512), std::mem::size_of::<Header>() + 4 * 4 * 512);
    }
}
