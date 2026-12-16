//! Test helpers every suite plugin's tests share: signals, block-wise rendering for effects and
//! instruments, level and click measures, and random settings.

use super::kit::ParamDef;
use crate::processor::{InstEvent, InstMsg, Instrument, ProcessCtx, Processor, MAX_INST_EVENTS};

pub const SR: f32 = 48_000.0;
pub const BPM: f64 = 128.0;
/// The sample rates and block sizes every plugin is tested at.
pub const RATES: [f32; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];
pub const BLOCKS: [usize; 6] = [16, 64, 128, 512, 1000, 2048];

pub fn ctx(sr: f32, beat: f64) -> ProcessCtx {
    ProcessCtx { sample_rate: sr, bpm: BPM, beat, playing: true }
}

/// A deterministic random source for tests.
#[derive(Clone, Copy, Debug)]
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        self.next_u32() as f32 / (1u64 << 31) as f32
    }
    /// -1..1
    pub fn bi(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

pub fn sine(freq: f32, sr: f32, n: usize, amp: f32) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / sr).sin()).collect()
}

pub fn noise(seed: u64, n: usize, amp: f32) -> Vec<f32> {
    let mut g = Lcg(seed);
    (0..n).map(|_| amp * g.bi()).collect()
}

/// A drum-like test loop: a decaying 55 Hz thump every beat plus noise hats, for dynamics,
/// drive and space tests.
pub fn beat_loop(sr: f32, n: usize) -> Vec<f32> {
    let spb = (60.0 / BPM as f32 * sr) as usize;
    let mut g = Lcg(7);
    (0..n)
        .map(|i| {
            let t = (i % spb) as f32 / sr;
            let kick = (std::f32::consts::TAU * 55.0 * t).sin() * (-t * 18.0).exp() * 0.8;
            let h = ((i + spb / 2) % spb) as f32 / sr;
            kick + g.bi() * 0.15 * (-h * 60.0).exp()
        })
        .collect()
}

/// Runs an effect over `l`/`r` in blocks of `bs`, advancing the beat.
pub fn render_fx(p: &mut dyn Processor, l: &[f32], r: &[f32], bs: usize, sr: f32) -> (Vec<f32>, Vec<f32>) {
    let mut ol = l.to_vec();
    let mut or = r.to_vec();
    let mut at = 0;
    while at < ol.len() {
        let end = (at + bs).min(ol.len());
        let beat = at as f64 / sr as f64 * BPM / 60.0;
        p.process(&mut ol[at..end], &mut or[at..end], &ctx(sr, beat));
        at = end;
    }
    (ol, or)
}

/// Runs an instrument for `frames` frames in blocks of `bs`, delivering `events` (frame, msg)
/// in the block they fall in.
pub fn render_inst(i: &mut dyn Instrument, events: &[(usize, InstMsg)], frames: usize, bs: usize, sr: f32) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; frames];
    let mut r = vec![0.0; frames];
    let mut evs: Vec<(usize, InstMsg)> = events.to_vec();
    evs.sort_by_key(|e| e.0);
    let mut buf: Vec<InstEvent> = Vec::with_capacity(MAX_INST_EVENTS);
    let mut at = 0;
    let mut k = 0;
    while at < frames {
        let end = (at + bs).min(frames);
        buf.clear();
        while k < evs.len() && evs[k].0 < end {
            buf.push(InstEvent { offset: (evs[k].0.max(at) - at) as u32, msg: evs[k].1 });
            k += 1;
        }
        let beat = at as f64 / sr as f64 * BPM / 60.0;
        i.process(&buf, &mut l[at..end], &mut r[at..end], &ctx(sr, beat));
        at = end;
    }
    (l, r)
}

pub fn note_on(key: u8, vel: f32, id: i32) -> InstMsg {
    InstMsg::NoteOn { key, vel, id, tuning: 0.0 }
}

pub fn note_off(key: u8, id: i32) -> InstMsg {
    InstMsg::NoteOff { key, id }
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() as f32
}

pub fn db(g: f32) -> f32 {
    20.0 * g.max(1e-12).log10()
}

pub fn all_finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite())
}

/// The largest second difference: a click shows as a spike far above what the signal's own
/// curvature gives. Compare against the same measure of a clean reference.
pub fn click_score(x: &[f32]) -> f32 {
    x.windows(3).fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
}

/// Largest absolute difference between two signals.
pub fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
}

/// A random value set across every row's full range (choices included).
pub fn random_values(defs: &[ParamDef], g: &mut Lcg, out: &mut [f32]) {
    for (d, x) in defs.iter().zip(out.iter_mut()) {
        let n = g.unit();
        *x = if d.options.is_some() { (n * (d.max as f32 + 1.0)).floor().min(d.max as f32) } else { super::kit::from_normalized(d, n) };
    }
}

/// Each row at its minimum, then its maximum, one row at a time (the rest at defaults): the
/// sets a "full range of every parameter" test runs.
pub fn extremes(defs: &[ParamDef]) -> Vec<(usize, f32)> {
    defs.iter().enumerate().flat_map(|(i, d)| [(i, d.min as f32), (i, d.max as f32)]).collect()
}
