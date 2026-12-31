//! How the engine mixes the instruments that are one thing per channel (a piano, a choir).

pub use wave_instruments::instbank::*;
use wave_instruments::{pan_gains, Dest};

use crate::rt::{ChanRt, InsertRt};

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

/// The engine's side of an [`InstBank`].
pub trait RenderBank {
    /// Adds every instrument to where its notes were played, scaled by its channel's gain and pan.
    /// Two or more at work render side by side in the `pool`, with the same result.
    fn render(
        &mut self,
        n: usize,
        tracks: &mut [(Vec<f32>, Vec<f32>)],
        inserts: &mut [InsertRt],
        track_dirty: &mut [bool],
        chans: &[ChanRt],
        pool: Option<&crate::pool::RtPool>,
    );
}

impl<T: Inst> RenderBank for InstBank<T> {
    fn render(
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
        let _no_denormals = wave_instruments::NoDenormals::new();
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
