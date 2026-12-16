//! Vertex's Main bus: the effects a Vertex patch owns (drive, dimension, chorus, delay, reverb,
//! air), then stereo width.
//!
//! The effects are the built-in synth's own chain ([`crate::poly::fx::Fx`], built on the
//! engine's saturator and reverb), reused as the doc's "reuse, don't rebuild" asks: Vertex
//! patches and Classic patches share one sound for these. Buses A/B and the rest of the
//! effect rack (Forge, Expanse, Gyre modules in slots) are later waves'.

use crate::poly::fx::Fx;
use crate::poly::params::{defaults, ix, Patch};

use super::params::{b, BUS};

/// Effects on/off crossfade.
const FADE_S: f32 = 0.02;

pub struct Bus {
    fx: Option<Box<Fx>>,
    patch: Box<Patch>,
    /// Effects level: 1 on, 0 off, in between while switching.
    g: f32,
    width: f32,
    width_d: f32,
    sr: f32,
}

impl Default for Bus {
    fn default() -> Self {
        Bus { fx: None, patch: Box::new(defaults()), g: 1.0, width: 1.0, width_d: 0.0, sr: 48_000.0 }
    }
}

/// Instrument-wide modulation of the bus (the matrix's bus destinations, 0..1 fractions).
#[derive(Clone, Copy, Debug, Default)]
pub struct BusMods {
    pub drive: f32,
    pub dim: f32,
    pub chorus: f32,
    pub delay: f32,
    pub reverb: f32,
    pub width: f32,
}

impl Bus {
    /// Allocates for `sr`; it is then fed chunks of at most `max_chunk` samples.
    pub fn prepare(&mut self, sr: f32, max_chunk: usize, p: &[f32]) {
        self.fx = Some(Box::new(Fx::new(sr, max_chunk)));
        self.sr = sr;
        self.g = if p[BUS + b::ON] >= 0.5 { 1.0 } else { 0.0 };
        self.width = p[BUS + b::WIDTH] * 0.01;
        self.width_d = 0.0;
    }

    pub fn reset(&mut self) {
        if let Some(f) = self.fx.as_mut() {
            f.reset();
        }
    }

    /// New settings for the next `len` samples (`p`: Vertex's smoothed values).
    pub fn set(&mut self, p: &[f32], m: &BusMods, len: u32) {
        let pt = &mut self.patch;
        let pct = |v: f32| v.clamp(0.0, 100.0);
        pt[ix::FX_DRIVE] = pct(p[BUS + b::DRIVE] + 100.0 * m.drive);
        pt[ix::FX_DIM] = pct(p[BUS + b::DIM] + 100.0 * m.dim);
        pt[ix::FX_CHORUS] = pct(p[BUS + b::CHORUS] + 100.0 * m.chorus);
        pt[ix::FX_CMODE] = p[BUS + b::CTYPE];
        pt[ix::FX_DELAY] = pct(p[BUS + b::DELAY] + 100.0 * m.delay);
        pt[ix::FX_DTIME] = p[BUS + b::DTIME];
        pt[ix::FX_DFB] = p[BUS + b::DFB];
        pt[ix::FX_REVERB] = pct(p[BUS + b::REVERB] + 100.0 * m.reverb);
        pt[ix::FX_RSIZE] = p[BUS + b::RSIZE];
        pt[ix::FX_RTONE] = p[BUS + b::RTONE];
        pt[ix::FX_AIR] = p[BUS + b::AIR];
        let w = (p[BUS + b::WIDTH] * 0.01 + 2.0 * m.width).clamp(0.0, 2.0);
        self.width_d = (w - self.width) / len.max(1) as f32;
    }

    /// The bus over one chunk in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], on: bool, bpm: f64) {
        let n = l.len();
        let want = if on { 1.0 } else { 0.0 };
        if let Some(fx) = self.fx.as_mut() {
            if self.g > 0.0 || on {
                if self.g == 1.0 && on {
                    fx.process(l, r, &self.patch, bpm);
                } else {
                    let mut dl = [0f32; 256];
                    let mut dr = [0f32; 256];
                    let m = n.min(256);
                    dl[..m].copy_from_slice(&l[..m]);
                    dr[..m].copy_from_slice(&r[..m]);
                    fx.process(l, r, &self.patch, bpm);
                    let step = 1.0 / (FADE_S * self.sr);
                    for i in 0..m {
                        self.g = if want > self.g { (self.g + step).min(1.0) } else { (self.g - step).max(0.0) };
                        l[i] = dl[i] + (l[i] - dl[i]) * self.g;
                        r[i] = dr[i] + (r[i] - dr[i]) * self.g;
                    }
                    if self.g == 0.0 {
                        fx.reset();
                    }
                }
            }
        }
        // width: mid/side
        for i in 0..n {
            let w = self.width;
            self.width += self.width_d;
            if (w - 1.0).abs() > 1e-6 {
                let m = 0.5 * (l[i] + r[i]);
                let s = 0.5 * (l[i] - r[i]) * w;
                l[i] = m + s;
                r[i] = m - s;
            }
        }
    }

    /// How long the effects ring after the voices stop, in samples.
    pub fn tail(&self, bpm: f64) -> usize {
        self.fx.as_ref().map_or(0, |f| f.tail(&self.patch, bpm))
    }
}
