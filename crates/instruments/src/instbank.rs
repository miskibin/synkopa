//! Instruments that are one thing per channel (a piano, a choir), by channel id, as an audio thread
//! holds them.

use std::sync::Arc;

use crate::piano::hall::Ir;
use crate::{Dest, Id};

/// Longest block an instrument can render beside others.
pub const OUT_CAP: usize = 8192;

/// What an instrument renders into when several work side by side.
pub struct Scratch {
    pub out: (Vec<f32>, Vec<f32>),
    pub wrote: bool,
}

impl Default for Scratch {
    fn default() -> Self {
        Self { out: (vec![0.0; OUT_CAP], vec![0.0; OUT_CAP]), wrote: false }
    }
}

pub trait Inst: Send {
    /// Channels of this kind the audio thread can hold.
    const MAX: usize;
    fn chan(&self) -> Id;
    fn dest(&self) -> Option<Dest>;
    /// Sounding, or about to.
    fn busy(&self) -> bool;
    /// Renders `n` samples; each finished stretch goes to `sink(offset, l, r)`.
    fn run(&mut self, n: usize, gl: f32, gr: f32, sink: impl FnMut(usize, &[f32], &[f32]));
    fn room(&mut self, ir: Arc<Ir>) -> [Option<Arc<Ir>>; 2];
    fn scratch(&mut self) -> &mut Scratch;
}

pub struct InstBank<T> {
    // the box is what arrives from, and goes back to, the threads that may allocate and free
    #[allow(clippy::vec_box)]
    pub insts: Vec<Box<T>>,
}

impl<T: Inst> Default for InstBank<T> {
    fn default() -> Self {
        Self { insts: Vec::with_capacity(T::MAX) }
    }
}

impl<T: Inst> InstBank<T> {
    /// Takes an instance; returns what has to be thrown away (a replaced one, or this one when
    /// the bank is full).
    pub fn add(&mut self, inst: Box<T>) -> Option<Box<T>> {
        if let Some(i) = self.insts.iter().position(|x| x.chan() == inst.chan()) {
            return Some(std::mem::replace(&mut self.insts[i], inst));
        }
        if self.insts.len() == self.insts.capacity() {
            return Some(inst);
        }
        self.insts.push(inst);
        None
    }

    pub fn remove(&mut self, chan: Id) -> Option<Box<T>> {
        let i = self.insts.iter().position(|x| x.chan() == chan)?;
        Some(self.insts.swap_remove(i))
    }

    pub fn get(&mut self, chan: Id) -> Option<&mut T> {
        self.insts.iter_mut().find(|x| x.chan() == chan).map(|b| &mut **b)
    }

    /// Another room for channel `chan`; returns responses to be dropped off the audio thread.
    pub fn set_hall(&mut self, chan: Id, ir: Arc<Ir>) -> [Option<Arc<Ir>>; 2] {
        match self.get(chan) {
            Some(s) => s.room(ir),
            None => [Some(ir), None],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.insts.is_empty()
    }

    pub fn each(&mut self, f: impl FnMut(&mut Box<T>)) {
        self.insts.iter_mut().for_each(f);
    }
}
