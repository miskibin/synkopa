//! Listening demo for Pump: `cargo run -p wave-engine --release --example pump_demo -- <out.wav> [curve 0-15] [mix %]`
//! 128 bpm, a sustained bass and a four-on-the-floor kick: 4 bars dry, then 4 bars with Pump
//! on the bass.

use wave_engine::catalog::{new_fx, param_block_in};
use wave_engine::dsp::create;
use wave_engine::{FxKind, ProcessCtx};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).expect("out.wav");
    let curve: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let mix: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(80.0);
    let (sr, bpm) = (48000.0f32, 128.0f64);
    let spb = (sr as f64 * 60.0 / bpm) as usize;
    let n = spb * 4 * 8;
    // bass: two detuned saws through a one-pole low-pass, A1
    let (mut ph1, mut ph2, mut lp) = (0.0f32, 0.0f32, 0.0f32);
    let mut bass = vec![0.0f32; n];
    for x in bass.iter_mut() {
        ph1 = (ph1 + 55.0 / sr).fract();
        ph2 = (ph2 + 55.4 / sr).fract();
        let s = (ph1 * 2.0 - 1.0) + (ph2 * 2.0 - 1.0);
        lp += (s - lp) * 0.04;
        *x = lp * 0.35;
    }
    // kick: a pitch-swept sine on every beat
    let mut kick = vec![0.0f32; n];
    for b in 0..n / spb {
        let mut ph = 0.0f32;
        for i in 0..(spb / 2).min(n - b * spb) {
            let t = i as f32 / sr;
            ph += (50.0 + 120.0 * (-t * 30.0).exp()) / sr;
            kick[b * spb + i] = (ph * std::f32::consts::TAU).sin() * (-t * 9.0).exp() * 0.8;
        }
    }
    let mut fx = new_fx(1, FxKind::Pump, bpm);
    fx.params.insert("curve".into(), curve);
    fx.params.insert("mix".into(), mix);
    let mut p = create(FxKind::Pump).unwrap();
    p.prepare(sr, 256);
    p.set_params(&param_block_in(&fx, None, 0));
    let half = n / 2;
    let (mut l, mut r) = (bass[half..].to_vec(), bass[half..].to_vec());
    let mut at = half;
    for (x, y) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        p.process(x, y, &ProcessCtx { sample_rate: sr, bpm, beat: at as f64 / spb as f64, playing: true });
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
