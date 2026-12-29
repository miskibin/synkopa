//! The noise of a hammer's knock: one second of noise per octave band with steep edges, made
//! once off the audio thread. A strike reads every band from a random spot under its own decay.
//! (Filters of a sane order leak the strong low bands into the top, where a soft note has
//! nothing: heard as a plastic tick.)

use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;

use super::table::BANDS;

/// Samples per band (circular).
pub const LEN: usize = 1 << 15;
/// Band edges, Hz.
const EDGE: [f32; BANDS + 1] = [55.0, 150.0, 300.0, 600.0, 1200.0, 2400.0, 4800.0, 9600.0, 17000.0];

/// Interleaved left, right, each band at unit RMS.
pub struct Knock {
    pub bands: Vec<Vec<[f32; 2]>>,
}

impl Knock {
    pub fn new(sr: f32) -> Self {
        let mut fft = RealFftPlanner::<f32>::new();
        let inv = fft.plan_fft_inverse(LEN);
        let mut rng = 0x1357_9bdfu32;
        let mut rand = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let bands = (0..BANDS)
            .map(|b| {
                let mut out = vec![[0f32; 2]; LEN];
                for c in 0..2 {
                    let mut spec = inv.make_input_vec();
                    for (i, x) in spec.iter_mut().enumerate().skip(1) {
                        let hz = i as f32 * sr / LEN as f32;
                        // a sixth of an octave of cosine at each edge
                        let edge = |at: f32| ((hz / at).log2() * 3.0 + 0.5).clamp(0.0, 1.0);
                        let g = edge(EDGE[b]) * (1.0 - edge(EDGE[b + 1]));
                        if g > 0.0 && hz < sr * 0.49 {
                            // quieter towards the top of the band: the knock falls about 6 dB an octave
                            *x = Complex32::from_polar(g.sqrt() * EDGE[b] / hz, rand() * std::f32::consts::TAU);
                        }
                    }
                    let last = spec.len() - 1;
                    spec[last] = Complex32::default();
                    let mut y = inv.make_output_vec();
                    if inv.process(&mut spec, &mut y).is_err() {
                        continue;
                    }
                    let rms = (y.iter().map(|x| x * x).sum::<f32>() / LEN as f32).sqrt().max(1e-9);
                    for (o, x) in out.iter_mut().zip(&y) {
                        o[c] = x / rms;
                    }
                }
                out
            })
            .collect();
        Self { bands }
    }
}
