//! Listening demos for Pump: `cargo run -p wave-engine --release --example pump_demo -- <out.wav> [sync|audio|split] [curve 0-15] [mix %]`
//! 128 bpm, a bass and a kick: 4 bars dry, then 4 bars with Pump on the bass.
//! * `sync`: four-on-the-floor kick, the curve repeats every beat.
//! * `audio`: an irregular kick (off-grid hits, a fill, a break), Pump triggered by it.
//! * `split`: a bright bass (sub + saw), the kick triggers Pump with Bands: Split, the lows duck
//!   and the highs stay.

use wave_engine::catalog::{new_fx, param_block_in};
use wave_engine::dsp::create;
use wave_engine::{FxKind, ProcessCtx};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).expect("out.wav");
    let mode = a.get(2).map(String::as_str).unwrap_or("sync");
    let curve: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let mix: f64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(80.0);
    let (sr, bpm) = (48000.0f32, 128.0f64);
    let spb = (sr as f64 * 60.0 / bpm) as usize;
    let n = spb * 4 * 8;
    // bass: A1, two detuned saws through a one-pole low-pass (dark) or open (bright, for split)
    let bright = mode == "split";
    let (mut ph1, mut ph2, mut ph3, mut lp) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut bass = vec![0.0f32; n];
    for x in bass.iter_mut() {
        ph1 = (ph1 + 55.0 / sr).fract();
        ph2 = (ph2 + 55.4 / sr).fract();
        ph3 = (ph3 + 55.0 / sr).fract();
        let s = (ph1 * 2.0 - 1.0) + (ph2 * 2.0 - 1.0);
        lp += (s - lp) * if bright { 0.35 } else { 0.04 };
        *x = if bright { lp * 0.12 + (ph3 * std::f32::consts::TAU).sin() * 0.3 } else { lp * 0.35 };
    }
    // kick hits, in beats: every beat, or an irregular pattern (off-grid hits, a fill, a break)
    let hits: Vec<f64> = if mode == "audio" {
        let bar = [0.0, 1.5, 2.25, 3.0];
        let mut h = vec![];
        for b in 0..8 {
            if b == 5 {
                continue; // a break
            }
            let pat: &[f64] = if b == 3 || b == 7 { &[0.0, 1.0, 2.0, 2.5, 3.0, 3.25, 3.5, 3.75] } else { &bar };
            h.extend(pat.iter().map(|x| b as f64 * 4.0 + x));
        }
        h
    } else {
        (0..32).map(|b| b as f64).collect()
    };
    let mut kick = vec![0.0f32; n];
    for &hb in &hits {
        let at = (hb * spb as f64) as usize;
        let mut ph = 0.0f32;
        for i in 0..(spb / 2).min(n.saturating_sub(at)) {
            let t = i as f32 / sr;
            ph += (50.0 + 120.0 * (-t * 30.0).exp()) / sr;
            kick[at + i] += (ph * std::f32::consts::TAU).sin() * (-t * 9.0).exp() * 0.8;
        }
    }
    let mut fx = new_fx(1, FxKind::Pump, bpm);
    fx.params.insert("curve".into(), curve);
    fx.params.insert("mix".into(), mix);
    if mode != "sync" {
        fx.params.insert("trig".into(), 1.0);
        fx.params.insert("thr".into(), -20.0);
    }
    if mode == "split" {
        fx.params.insert("split".into(), 1.0);
        fx.params.insert("mix".into(), 100.0);
    }
    let mut p = create(FxKind::Pump).unwrap();
    p.prepare(sr, 256);
    p.set_params(&param_block_in(&fx, None, 0));
    let half = n / 2;
    let (mut l, mut r) = (bass[half..].to_vec(), bass[half..].to_vec());
    let mut at = half;
    for (x, y) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        let ctx = ProcessCtx { sample_rate: sr, bpm, beat: at as f64 / spb as f64, playing: true };
        if mode == "sync" {
            p.process(x, y, &ctx);
        } else {
            p.process_keyed(x, y, &kick[at..at + x.len()], &ctx);
        }
        at += x.len();
    }
    let spec = hound::WavSpec { channels: 1, sample_rate: sr as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(out, spec).unwrap();
    for i in 0..n {
        let b = if i < half { bass[i] } else { l[i - half] };
        w.write_sample(((b + kick[i]).clamp(-1.0, 1.0) * 32000.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}
