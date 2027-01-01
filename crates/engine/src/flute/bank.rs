//! Fingerings and air pressure, one atomic snapshot per instrument.
use super::FluteInst;
use crate::{instbank::InstBank, model::Id};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub const MAX_FLUTES: usize = 32;
pub type FluteBank = InstBank<FluteInst>;

#[derive(Default)]
pub struct Views([(AtomicU64, AtomicU64); MAX_FLUTES]);

impl FluteBank {
    pub fn publish(&self, to: &Views) {
        for (i, (chan, data)) in to.0.iter().enumerate() {
            let (id, keys) = self.insts.get(i).map_or((0, 0), |s| (s.chan, u64::from_le_bytes(s.motion())));
            data.store(keys, Relaxed);
            chan.store(id, Relaxed);
        }
    }
}

impl Views {
    pub fn read(&self) -> Vec<(Id, [u8; 8])> {
        self.0
            .iter()
            .filter_map(|(id, data)| {
                let keys = data.load(Relaxed);
                (keys != 0).then(|| (id.load(Relaxed), keys.to_le_bytes()))
            })
            .collect()
    }
}
