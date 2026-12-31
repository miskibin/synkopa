//! The audio thread's pianos, and what each shows of its strings.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{PianoInst, KEYS};
use crate::instbank::InstBank;
use crate::Id;

/// Piano channels the audio thread can hold.
pub const MAX_PIANOS: usize = 128;

pub type PianoBank = InstBank<PianoInst>;

impl PianoBank {
    /// Publishes how every string moves (see [`Views`]).
    pub fn publish(&self, to: &Views) {
        for (i, slot) in to.0.iter().enumerate() {
            match self.insts.get(i).filter(|s| s.busy()) {
                Some(s) => {
                    let mut m = [[0.0; KEYS]; 2];
                    s.motion(&mut m);
                    slot.pedal.store(s.pedal().to_bits(), Relaxed);
                    for (a, x) in slot.levels.iter().zip(m.iter().flatten()) {
                        a.store(x.to_bits(), Relaxed);
                    }
                    slot.chan.store(s.chan, Relaxed);
                }
                None => slot.chan.store(NONE, Relaxed),
            }
        }
    }
}

/// A level as shown: 0 still .. 255 full scale, 0.35 dB a step.
pub fn level(x: f32) -> u8 {
    (255.0 + 20.0 * x.max(1e-9).log10() / 0.35).clamp(0.0, 255.0) as u8
}

const NONE: Id = Id::MAX;

/// What the pianos show, written by the audio callback, read for the telemetry frame.
pub struct Views(Vec<View>);

struct View {
    chan: AtomicU64,
    pedal: AtomicU32,
    levels: [AtomicU32; KEYS * 2],
}

impl Default for Views {
    fn default() -> Self {
        let view = || View { chan: AtomicU64::new(NONE), pedal: AtomicU32::new(0), levels: std::array::from_fn(|_| AtomicU32::new(0)) };
        Self((0..MAX_PIANOS).map(|_| view()).collect())
    }
}

impl Views {
    /// The sounding pianos: channel, pedal 0..1, and per string how strongly it moves, first as
    /// struck then as ringing along: 0 still .. 255 full scale, 0.35 dB a step.
    pub fn read(&self) -> Vec<(Id, f32, [u8; KEYS * 2])> {
        self.0
            .iter()
            .filter_map(|v| {
                let chan = Some(v.chan.load(Relaxed)).filter(|c| *c != NONE)?;
                Some((
                    chan,
                    f32::from_bits(v.pedal.load(Relaxed)),
                    std::array::from_fn(|i| level(f32::from_bits(v.levels[i].load(Relaxed)))),
                ))
            })
            .collect()
    }
}
