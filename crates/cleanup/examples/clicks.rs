//! Lists what the click detector finds in a WAV: `clicks in.wav [amount]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut r = hound::WavReader::open(&a[1]).unwrap();
    let s = r.spec();
    let x: Vec<f32> = r.samples::<f32>().map(Result::unwrap).collect();
    let ch = s.channels as usize;
    let mono: Vec<f32> = x.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    let amt = a.get(2).map_or(0.5, |v| v.parse().unwrap());
    let found = wave_cleanup::declick::detect(&mono, s.sample_rate, amt);
    println!("{} found", found.len());
    for r in found.iter().take(40) {
        println!("{:7.3}s {:3} samples", r.start as f32 / s.sample_rate as f32, r.len());
    }
}
