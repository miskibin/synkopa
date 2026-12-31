//! The audio thread's guitars, and what each shows of its strings and left hand.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{GuitarInst, STRINGS};
use crate::instbank::InstBank;
use crate::model::Id;

/// Guitar channels the audio thread can hold.
pub const MAX_GUITARS: usize = 32;

pub type GuitarBank = InstBank<GuitarInst>;

/// One string as shown, thickest first: level (0.35 dB a step, 255 full scale), the place of the
/// finger in tenths of a fret (0 open), what is done to it ([`HELD`], [`MOVING`], [`NODE`]), and how
/// far it is pulled aside (hundredths of a semitone above 128, 2 a step).
pub type Seen = [u8; 4];

pub const HELD: u8 = 1;
pub const MOVING: u8 = 2;
/// Only touched, for a harmonic.
pub const NODE: u8 = 4;

impl GuitarBank {
    /// Publishes every guitar at work (see [`Views`]).
    pub fn publish(&self, to: &Views) {
        for (i, slot) in to.0.iter().enumerate() {
            match self.insts.get(i).filter(|s| crate::instbank::Inst::busy(&***s)) {
                Some(s) => {
                    for (a, x) in slot.strings.iter().zip(s.seen()) {
                        a.store(u32::from_le_bytes(x), Relaxed);
                    }
                    slot.chan.store(s.chan, Relaxed);
                }
                None => slot.chan.store(NONE, Relaxed),
            }
        }
    }
}

const NONE: Id = Id::MAX;

/// What the guitars show, written by the audio callback, read for the telemetry frame.
pub struct Views(Vec<View>);

struct View {
    chan: AtomicU64,
    strings: [AtomicU32; STRINGS],
}

impl Default for Views {
    fn default() -> Self {
        Self((0..MAX_GUITARS).map(|_| View { chan: AtomicU64::new(NONE), strings: Default::default() }).collect())
    }
}

impl Views {
    /// The sounding guitars: channel and strings.
    pub fn read(&self) -> Vec<(Id, [Seen; STRINGS])> {
        self.0
            .iter()
            .filter_map(|v| {
                let chan = Some(v.chan.load(Relaxed)).filter(|c| *c != NONE)?;
                Some((chan, std::array::from_fn(|i| v.strings[i].load(Relaxed).to_le_bytes())))
            })
            .collect()
    }
}
