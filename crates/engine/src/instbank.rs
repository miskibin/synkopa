//! The audio thread's instruments that are one thing per channel (a piano, a choir), by channel id.

use std::sync::Arc;

use crate::model::Id;
use crate::piano::hall::Ir;
use crate::rt::{ChanRt, InsertRt};
use crate::synth::{pan_gains, Dest};

/// Longest block an instrument can render beside others.
const OUT_CAP: usize = 8192;

/// What an instrument renders into when several work side by side.
pub struct Scratch {
    out: (Vec<f32>, Vec<f32>),
    wrote: bool,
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
    pub(crate) insts: Vec<Box<T>>,
}

impl<T: Inst> Default for InstBank<T> {
    fn default() -> Self {
        Self { insts: Vec::with_capacity(T::MAX) }
    }
}

type Mix<'a> = (&'a mut [(Vec<f32>, Vec<f32>)], &'a mut [InsertRt], &'a mut [bool]);

fn gains(chans: &[ChanRt], s: &impl Inst) -> (f32, f32) {
    let Some(c) = chans.iter().find(|c| c.id == s.chan()).filter(|c| c.on && s.dest().is_some()) else { return (0.0, 0.0) };
    let (l, r) = pan_gains(c.pan);
    (c.gain * l, c.gain * r)
}

fn add(mix: &mut Mix, dest: Option<Dest>, at: usize, a: &[f32], b: &[f32]) {
    let out: Option<(&mut [f32], &mut [f32])> = match dest {
        Some(Dest::Track(t)) => match (mix.0.get_mut(t), mix.2.get_mut(t)) {
            (Some((l, r)), Some(d)) => {
                *d = true;
                Some((l, r))
            }
            _ => None,
        },
        Some(Dest::Insert(k)) => mix.1.get_mut(k).map(|i| {
            i.dirty = true;
            (&mut i.l[..], &mut i.r[..])
        }),
        _ => None,
    };
    if let Some((l, r)) = out {
        for ((l, r), (a, b)) in l[at..].iter_mut().zip(&mut r[at..]).zip(a.iter().zip(b)) {
            *l += a;
            *r += b;
        }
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

    /// Adds every instrument to where its notes were played, scaled by its channel's gain and pan.
    /// Two or more at work render side by side in the `pool`, with the same result.
    pub fn render(
        &mut self,
        n: usize,
        tracks: &mut [(Vec<f32>, Vec<f32>)],
        inserts: &mut [InsertRt],
        track_dirty: &mut [bool],
        chans: &[ChanRt],
        pool: Option<&crate::pool::RtPool>,
    ) {
        if self.insts.is_empty() {
            return;
        }
        let _no_denormals = crate::processor::NoDenormals::new();
        let mut mix: Mix = (tracks, inserts, track_dirty);
        let busy = self.insts.iter().filter(|s| s.busy()).count();
        if let Some(pool) = pool.filter(|_| n <= OUT_CAP && busy > 1) {
            pool.beside(|| {}, &mut self.insts, &|_, s| {
                let (gl, gr) = gains(chans, &**s);
                let mut out = std::mem::take(&mut s.scratch().out);
                let mut wrote = false;
                s.run(n, gl, gr, |o, a, b| {
                    if !wrote {
                        out.0[..n].fill(0.0);
                        out.1[..n].fill(0.0);
                        wrote = true;
                    }
                    out.0[o..o + a.len()].copy_from_slice(a);
                    out.1[o..o + b.len()].copy_from_slice(b);
                });
                let x = s.scratch();
                (x.out, x.wrote) = (out, wrote);
            });
            for s in self.insts.iter_mut() {
                let dest = s.dest();
                let x = s.scratch();
                if x.wrote {
                    add(&mut mix, dest, 0, &x.out.0[..n], &x.out.1[..n]);
                }
            }
            return;
        }
        for s in &mut self.insts {
            let (gl, gr) = gains(chans, &**s);
            let dest = s.dest();
            s.run(n, gl, gr, |o, a, b| add(&mut mix, dest, o, a, b));
        }
    }
}
