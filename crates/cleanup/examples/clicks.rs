//! Lists what the click detector finds in a WAV: `clicks in.wav [amount]`.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: clicks in.wav [amount]");
        std::process::exit(2);
    }
    let mut r = hound::WavReader::open(&args[1]).expect("input wav");
    let spec = r.spec();
    let x: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let s = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|v| v.unwrap() as f32 * s).collect()
        }
    };
    let ch = spec.channels as usize;
    let mono: Vec<f32> = x.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    let amt = args.get(2).map_or(0.5, |v| v.parse().expect("amount"));
    let found = wave_cleanup::declick::detect(&mono, spec.sample_rate, amt);
    println!("{} found", found.len());
    for r in found.iter().take(40) {
        println!("{:7.3}s {:3} samples", r.start as f32 / spec.sample_rate as f32, r.len());
    }
}
