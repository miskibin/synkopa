//! Headless *Clean up recording*: `cargo run -p wave-cleanup --release --example clean --
//! in.wav out.wav [amount 0..1] [speech|music] [model-dir]`. Prints the analysis, writes the
//! cleaned take (float WAV at the input's rate). The speech path needs the DeepFilterNet3 model
//! folder (default: the app's).

use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: clean in.wav out.wav [amount] [speech|music] [model-dir]");
        std::process::exit(2);
    }
    let mut r = hound::WavReader::open(&args[1]).expect("input wav");
    let spec = r.spec();
    let ch = spec.channels as usize;
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let s = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|v| v.unwrap() as f32 * s).collect()
        }
    };
    let mut chans: Vec<Vec<f32>> = (0..ch).map(|c| data.iter().skip(c).step_by(ch).copied().collect()).collect();
    let t = std::time::Instant::now();
    let a = wave_cleanup::analyze(&chans, spec.sample_rate);
    println!(
        "analysis {:.2}s: noise {:.1} dBFS, signal {:.1} dBFS, SNR {:.1} dB, kind {:?}, hum {:?}, clicks {}",
        t.elapsed().as_secs_f32(),
        a.noise_db,
        a.signal_db,
        a.snr_db(),
        a.kind,
        a.hum,
        a.click_count
    );
    let mut s = wave_cleanup::Settings::suggested(&a);
    if let Some(v) = args.get(3) {
        s.amount = v.parse().expect("amount");
    }
    s.kind = args.get(4).and_then(|k| wave_cleanup::SourceKind::parse(k));
    let dir = args.get(5).map(std::path::PathBuf::from).unwrap_or_else(wave_cleanup::dfn::model_dir);
    let model = if s.denoise && s.amount > 0.0 && s.kind.unwrap_or(a.kind) == wave_cleanup::SourceKind::Speech {
        Some(wave_cleanup::dfn::DeepFilter::load(&dir, 4).expect("model"))
    } else {
        None
    };
    println!("settings {s:?}");
    let t = std::time::Instant::now();
    wave_cleanup::process(
        &mut chans,
        spec.sample_rate,
        &a,
        &s,
        model.as_ref().map(|m| m as &dyn wave_cleanup::SpeechDenoiser),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .expect("process");
    println!("processed in {:.2}s ({:.1}× real time)", t.elapsed().as_secs_f32(), a.dur_s as f32 / t.elapsed().as_secs_f32());
    let out = hound::WavSpec {
        channels: ch as u16,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&args[2], out).expect("output");
    for i in 0..chans[0].len() {
        for c in &chans {
            w.write_sample(c[i]).unwrap();
        }
    }
    w.finalize().unwrap();
}
