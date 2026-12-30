//! The audio thread's pianos, by channel id, and what each shows of its strings.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

use super::{hall::Ir, PianoInst, KEYS, OUT_CAP};
use crate::model::Id;
use crate::rt::{ChanRt, InsertRt};
use crate::synth::{pan_gains, Dest};

/// Piano channels the audio thread can hold.
pub const MAX_PIANOS: usize = 128;

pub struct PianoBank {
    // the box is what arrives from, and goes back to, the threads that may allocate and free
    #[allow(clippy::vec_box)]
    insts: Vec<Box<PianoInst>>,
}

impl Default for PianoBank {
    fn default() -> Self {
        Self { insts: Vec::with_capacity(MAX_PIANOS) }
    }
}

type Mix<'a> = (&'a mut [(Vec<f32>, Vec<f32>)], &'a mut [InsertRt], &'a mut [bool]);

fn gains(chans: &[ChanRt], s: &PianoInst) -> (f32, f32) {
    let Some(c) = chans.iter().find(|c| c.id == s.chan).filter(|c| c.on && s.dest.is_some()) else { return (0.0, 0.0) };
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

impl PianoBank {
    /// Takes an instance; returns what has to be thrown away (a replaced one, or this one when
    /// the bank is full).
    pub fn add(&mut self, inst: Box<PianoInst>) -> Option<Box<PianoInst>> {
        if let Some(i) = self.insts.iter().position(|x| x.chan == inst.chan) {
            return Some(std::mem::replace(&mut self.insts[i], inst));
        }
        if self.insts.len() == self.insts.capacity() {
            return Some(inst);
        }
        self.insts.push(inst);
        None
    }

    pub fn remove(&mut self, chan: Id) -> Option<Box<PianoInst>> {
        let i = self.insts.iter().position(|x| x.chan == chan)?;
        Some(self.insts.swap_remove(i))
    }

    pub fn get(&mut self, chan: Id) -> Option<&mut PianoInst> {
        self.insts.iter_mut().find(|x| x.chan == chan).map(|b| &mut **b)
    }

    /// Another room for channel `chan`; returns responses to be dropped off the audio thread.
    pub fn set_hall(&mut self, chan: Id, ir: Arc<Ir>) -> [Option<Arc<Ir>>; 2] {
        match self.get(chan) {
            Some(s) => s.set_hall(ir),
            None => [Some(ir), None],
        }
    }

    pub fn each(&mut self, f: impl FnMut(&mut Box<PianoInst>)) {
        self.insts.iter_mut().for_each(f);
    }

    /// Adds every piano to where its notes were played, scaled by its channel's gain and pan.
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
                let (gl, gr) = gains(chans, s);
                let mut out = std::mem::take(&mut s.out);
                let mut wrote = false;
                s.process(n, gl, gr, |o, a, b| {
                    if !wrote {
                        out.0[..n].fill(0.0);
                        out.1[..n].fill(0.0);
                        wrote = true;
                    }
                    out.0[o..o + a.len()].copy_from_slice(a);
                    out.1[o..o + b.len()].copy_from_slice(b);
                });
                s.out = out;
                s.wrote = wrote;
            });
            for s in self.insts.iter().filter(|s| s.wrote) {
                add(&mut mix, s.dest, 0, &s.out.0[..n], &s.out.1[..n]);
            }
            return;
        }
        for s in &mut self.insts {
            let (gl, gr) = gains(chans, s);
            let dest = s.dest;
            s.process(n, gl, gr, |o, a, b| add(&mut mix, dest, o, a, b));
        }
    }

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
        let byte = |x: f32| (255.0 + 20.0 * x.max(1e-9).log10() / 0.35).clamp(0.0, 255.0) as u8;
        self.0
            .iter()
            .filter_map(|v| {
                let chan = Some(v.chan.load(Relaxed)).filter(|c| *c != NONE)?;
                Some((
                    chan,
                    f32::from_bits(v.pedal.load(Relaxed)),
                    std::array::from_fn(|i| byte(f32::from_bits(v.levels[i].load(Relaxed)))),
                ))
            })
            .collect()
    }
}
