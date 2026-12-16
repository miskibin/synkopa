//! The Classic engine: StinStudio's existing built-in synth ([`crate::poly::SynthInst`], the
//! Synth and Hybrid channels' engine), hosted unchanged inside Vertex.
//!
//! Vertex calls the very same engine with the very same calls the built-in synth gets for live
//! playing: a note-on is `key_down`, a note-off `key_up`, CC 64 the pedal, CC 1 the wheel, the
//! bend its semitones within [`crate::midi::BEND_RANGE`]; a block is rendered in the pieces the
//! events cut it into. So a Classic patch sounds bit-for-bit as it does on a Synth channel (the
//! tests prove it over every factory synth and hybrid preset).
//!
//! Its sound comes from a poly [`Patch`] (a Synth channel's resolved values) and, for hybrids,
//! the sample layer's [`KeysBank`]; both arrive through [`super::Vertex::swap_data`] as
//! [`ClassicPatch`] and [`ClassicLayer`]. Its parameters are automated as Vertex plugin
//! parameters [`CLASSIC_PARAM_BASE`]` + index` (the poly table's own order).

use std::sync::Arc;

use crate::keys::KeysBank;
use crate::poly::{Patch, SynthInst, PARAMS};
use crate::processor::{InstEvent, InstMsg};
use crate::synth::Dest;

/// Plugin parameter ids from here on address the Classic patch (`id - base` = its index).
pub const CLASSIC_PARAM_BASE: u32 = 100_000;

/// A Classic patch for the audio thread.
pub struct ClassicPatch(pub Patch);

/// The Classic sample layer (a hybrid's recordings), or none.
pub struct ClassicLayer(pub Option<Arc<KeysBank>>);

pub struct Classic {
    chan: crate::model::Id,
    patch: Patch,
    inst: Option<Box<SynthInst>>,
    keys: Option<Arc<KeysBank>>,
    /// The note id each live key was started by (0 = up).
    live: [i32; 128],
    live_on: [bool; 128],
}

impl Classic {
    pub fn new(chan: crate::model::Id) -> Self {
        Classic { chan, patch: crate::poly::params::defaults(), inst: None, keys: None, live: [0; 128], live_on: [false; 128] }
    }

    /// The channel id the built-in synth seeds its randomness from (its sound depends on it):
    /// a channel moving to Vertex keeps its id, so it keeps its sound. Before `prepare`.
    pub fn set_chan(&mut self, chan: crate::model::Id) {
        self.chan = chan;
    }

    /// Allocates the engine (off the audio thread).
    pub fn prepare(&mut self, sr: f32) {
        self.inst = Some(Box::new(SynthInst::new(self.chan, self.patch, sr)));
        self.live_on = [false; 128];
    }

    pub fn patch(&self) -> &Patch {
        &self.patch
    }

    /// A new patch (move only). Returns the old one to drop off the audio thread.
    pub fn swap_patch(&mut self, mut p: Box<ClassicPatch>) -> Box<ClassicPatch> {
        std::mem::swap(&mut self.patch, &mut p.0);
        if let Some(i) = self.inst.as_mut() {
            i.set_patch(&self.patch);
        }
        p
    }

    pub fn swap_layer(&mut self, mut l: Box<ClassicLayer>) -> Box<ClassicLayer> {
        std::mem::swap(&mut self.keys, &mut l.0);
        l
    }

    /// Before `prepare`: the patch and layer to start with.
    pub fn set(&mut self, patch: Patch, keys: Option<Arc<KeysBank>>) {
        self.patch = patch;
        self.keys = keys;
        if let Some(i) = self.inst.as_mut() {
            i.set_patch(&self.patch);
        }
    }

    /// One Classic parameter, normalized 0..1.
    pub fn set_param(&mut self, idx: usize, normalized: f32) {
        let Some(d) = PARAMS.get(idx) else { return };
        let v = super::super::kit::from_normalized(d, normalized);
        self.patch[idx] = v;
        if let Some(i) = self.inst.as_mut() {
            i.set_param(idx, v);
        }
    }

    pub fn handle(&mut self, msg: &InstMsg) {
        let Some(i) = self.inst.as_mut() else { return };
        match *msg {
            InstMsg::NoteOn { key, vel, id, .. } => {
                let k = key as usize & 127;
                i.key_down(key & 127, vel.clamp(0.0, 1.0), Dest::Insert(0));
                self.live[k] = id;
                self.live_on[k] = true;
            }
            InstMsg::NoteOff { key, id } => {
                let k = key as usize & 127;
                if self.live_on[k] && self.live[k] == id {
                    self.live_on[k] = false;
                    i.key_up(key & 127);
                }
            }
            InstMsg::Control { cc, value } => match cc {
                64 => i.sustain(value >= 0.5),
                1 => i.set_wheel(value),
                120 | 123 => {
                    i.all_notes_off();
                    self.live_on = [false; 128];
                }
                _ => {}
            },
            InstMsg::Bend(v) => {
                let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
                i.set_bend((v - 0.5) * 2.0 * crate::midi::BEND_RANGE);
            }
        }
    }

    /// Releases every note (an engine switch).
    pub fn release_all(&mut self) {
        if let Some(i) = self.inst.as_mut() {
            i.all_notes_off();
        }
        self.live_on = [false; 128];
    }

    /// Stops everything at once (the end of an engine switch's fade).
    pub fn silence(&mut self) {
        if let Some(i) = self.inst.as_mut() {
            i.silence();
        }
        self.live_on = [false; 128];
    }

    /// Adds `l.len()` samples.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], bpm: f64) {
        if let Some(i) = self.inst.as_mut() {
            i.render_layered(l, r, bpm, self.keys.as_deref());
        }
    }

    /// A whole block as the host would drive the built-in synth: events applied at their
    /// offsets, rendering in between. Adds into `l`/`r`.
    pub fn process(&mut self, events: &[InstEvent], l: &mut [f32], r: &mut [f32], bpm: f64) {
        let n = l.len();
        let mut at = 0;
        let mut k = 0;
        while at < n || k < events.len() {
            while k < events.len() && (events[k].offset as usize).min(n) <= at {
                self.handle(&events[k].msg);
                k += 1;
            }
            if at >= n {
                break;
            }
            let end = events.get(k).map_or(n, |e| (e.offset as usize).min(n));
            self.render(&mut l[at..end], &mut r[at..end], bpm);
            at = end;
        }
    }

    pub fn active(&self) -> bool {
        self.inst.as_ref().is_some_and(|i| i.active_voices() > 0)
    }
}
