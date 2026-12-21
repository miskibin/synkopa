//! Cost of every built-in synth preset, and a null test between two builds of the synth.
//!
//!   synth_voices bench [preset...]        ns per sample, one instance on this thread
//!   synth_voices dump FILE                every preset rendered (f32), to compare later
//!   synth_voices diff FILE                renders again: residual against FILE, dBFS
use std::io::{Read, Write};
use std::time::Instant;
use wave_engine::poly::{presets, SynthInst};
use wave_engine::synth::Dest;

const SR: f32 = 48000.0;
const N: usize = 48000 * 3;

/// A four-note chord, then a bass note over its release, then a high run.
fn render(p: &presets::Preset) -> (Vec<f32>, Vec<f32>, Vec<f64>) {
    let mut s = SynthInst::new(1, p.patch, SR);
    let ms = |x: f32| (x * SR / 1000.0) as u32;
    for (k, v) in [(60, 0.9), (64, 0.7), (67, 0.6), (71, 0.8)] {
        s.note(0, ms(1200.0), k, v, Dest::Insert(0));
    }
    s.note(ms(1300.0), ms(700.0), 36, 1.0, Dest::Insert(0));
    for i in 0..6 {
        s.note(ms(2000.0 + 120.0 * i as f32), ms(100.0), 72 + 3 * i as u8, 0.8, Dest::Insert(0));
    }
    let (mut l, mut r) = (vec![0f32; N], vec![0f32; N]);
    let ns = l
        .chunks_mut(512)
        .zip(r.chunks_mut(512))
        .map(|(a, b)| {
            let t = Instant::now();
            s.render_into(a, b, 120.0);
            t.elapsed().as_secs_f64() * 1e9
        })
        .collect();
    (l, r, ns)
}

/// ns per sample: the quickest of several runs for each block, so that another program using the
/// processor for a moment does not count.
fn cost(p: &presets::Preset) -> f64 {
    let mut best = render(p).2;
    for _ in 0..7 {
        best.iter_mut().zip(render(p).2).for_each(|(b, x)| *b = b.min(x));
    }
    best.iter().sum::<f64>() / N as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = presets::all();
    match args.first().map(String::as_str) {
        Some("dump") => {
            let mut f = std::io::BufWriter::new(std::fs::File::create(&args[1]).unwrap());
            for p in all.iter() {
                let (l, r, _) = render(p);
                l.iter().chain(&r).for_each(|x| f.write_all(&x.to_le_bytes()).unwrap());
            }
            println!("{} presets", all.len());
        }
        Some("diff") => {
            let mut f = std::io::BufReader::new(std::fs::File::open(&args[1]).unwrap());
            let mut rows = vec![];
            for p in all.iter() {
                let (l, r, _) = render(p);
                let mut raw = vec![0u8; N * 8];
                f.read_exact(&mut raw).unwrap();
                let (mut e, mut s, mut pk) = (0f64, 0f64, 0f32);
                for (x, b) in l.iter().chain(&r).zip(raw.as_chunks::<4>().0) {
                    let y = f32::from_le_bytes(b.try_into().unwrap());
                    e += ((x - y) as f64).powi(2);
                    s += (y as f64).powi(2);
                    pk = pk.max((x - y).abs());
                }
                let snr = if e == 0.0 { f64::INFINITY } else { 10.0 * (s / e).log10() };
                rows.push((snr, 20.0 * pk.max(1e-12).log10(), 10.0 * (s / N as f64 / 2.0).log10(), p.name));
            }
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            let same = rows.iter().filter(|r| r.0.is_infinite()).count();
            println!("{same} of {} identical; worst (signal over residual dB, peak residual dBFS, level dBFS):", rows.len());
            rows.iter().take(25).for_each(|r| println!("{:7.1} {:7.1} {:6.1}  {}", r.0, r.1, r.2, r.3));
            println!("median {:.1} dB", rows[rows.len() / 2].0);
        }
        _ => {
            let mut rows = vec![];
            for p in all.iter().filter(|p| args.len() < 2 || args[1..].iter().any(|a| a == p.name)) {
                rows.push((cost(p), p.name));
            }
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            let total: f64 = rows.iter().map(|r| r.0).sum();
            rows.iter().take(20).for_each(|r| println!("{:8.0} ns/sample {:6.2}% of a core  {}", r.0, r.0 * SR as f64 / 1e7, r.1));
            println!("all {} presets: {total:.0} ns, median {:.0}", rows.len(), rows[rows.len() / 2].0);
        }
    }
}
