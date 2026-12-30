//! The audio thread's choirs, and what each shows of its singers.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{ChoirInst, PER_NOTE, POLY};
use crate::instbank::InstBank;
use crate::model::Id;

/// Choir channels the audio thread can hold.
pub const MAX_CHOIRS: usize = 32;
/// Singers one choir can show.
pub const CAST: usize = POLY * PER_NOTE;

pub type ChoirBank = InstBank<ChoirInst>;

/// One singer as shown: who (row of the table, and 16 while drawing breath), number within the note, level
/// (0.35 dB a step, 255 full scale), pitch (cents above MIDI 0, two bytes), tongue, mouth, and how
/// far a consonant or humming shuts it.
pub type Seen = [u8; 8];

impl ChoirBank {
    /// Publishes every singer at work (see [`Views`]).
    pub fn publish(&self, to: &Views) {
        for (i, slot) in to.0.iter().enumerate() {
            match self.insts.get(i).filter(|s| crate::instbank::Inst::busy(&***s)) {
                Some(s) => {
                    let mut n = 0;
                    s.singers(|x| {
                        if let Some(a) = slot.cast.get(n) {
                            a.store(u64::from_le_bytes(x), Relaxed);
                            n += 1;
                        }
                    });
                    slot.n.store(n as u32, Relaxed);
                    slot.chan.store(s.chan, Relaxed);
                }
                None => slot.chan.store(NONE, Relaxed),
            }
        }
    }
}

const NONE: Id = Id::MAX;

/// What the choirs show, written by the audio callback, read for the telemetry frame.
pub struct Views(Vec<View>);

struct View {
    chan: AtomicU64,
    n: AtomicU32,
    cast: Vec<AtomicU64>,
}

impl Default for Views {
    fn default() -> Self {
        let view = || View { chan: AtomicU64::new(NONE), n: AtomicU32::new(0), cast: (0..CAST).map(|_| AtomicU64::new(0)).collect() };
        Self((0..MAX_CHOIRS).map(|_| view()).collect())
    }
}

impl Views {
    /// The sounding choirs: channel and singers.
    pub fn read(&self) -> Vec<(Id, Vec<Seen>)> {
        self.0
            .iter()
            .filter_map(|v| {
                let chan = Some(v.chan.load(Relaxed)).filter(|c| *c != NONE)?;
                let n = (v.n.load(Relaxed) as usize).min(CAST);
                Some((chan, v.cast[..n].iter().map(|a| a.load(Relaxed).to_le_bytes()).collect()))
            })
            .collect()
    }
}
