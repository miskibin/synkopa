//! Evaluation with a known answer: `shadow in.wav out.wav amount...` where `in.wav` holds the
//! clean take in channel 0 and the noise alone in channel 1. The analysis and the gate see their
//! mean power (the mix's, up to a constant), and the gains land on each channel separately, so
//! `out` channel 0 is what the denoiser does to the wanted sound and channel 1 what is left of
//! the noise. With several amounts, writes `out` with `_<amount>` before the extension.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: shadow in.wav out.wav amount...");
        std::process::exit(2);
    }
    let mut r = hound::WavReader::open(&args[1]).expect("input wav");
    let spec = r.spec();
    assert_eq!(spec.channels, 2);
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let s = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|v| v.unwrap() as f32 * s).collect()
        }
    };
    let chans: Vec<Vec<f32>> = (0..2).map(|c| data.iter().skip(c).step_by(2).copied().collect()).collect();
    let a = wave_cleanup::analyze(&chans, spec.sample_rate);
    let out_spec =
        hound::WavSpec { channels: 2, sample_rate: spec.sample_rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    for amt in &args[3..] {
        let amount: f32 = amt.parse().expect("amount");
        let mut out = chans.clone();
        wave_cleanup::gate::denoise(&mut out, spec.sample_rate, &a.noise, wave_cleanup::max_reduction_db(amount), &mut |_| true).unwrap();
        let base = std::path::Path::new(&args[2]);
        let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
        let ext = base.extension().and_then(|s| s.to_str()).unwrap_or("wav");
        let path = base.with_file_name(format!("{stem}_{amt}.{ext}"));
        let mut w = hound::WavWriter::create(&path, out_spec).unwrap();
        for i in 0..out[0].len() {
            w.write_sample(out[0][i]).unwrap();
            w.write_sample(out[1][i]).unwrap();
        }
        w.finalize().unwrap();
    }
}
