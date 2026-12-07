use realfft::{num_complex::Complex32, RealFftPlanner};

pub const BINS: usize = 81;
const FRAME: usize = 2048;
const HOP: usize = 441;

fn filters() -> Vec<(usize, Vec<f32>)> {
    let mut centers = (-48..=64)
        .map(|band| 440.0 * 2f64.powf(f64::from(band) / 12.0))
        .filter(|f| (30.0..=17_000.0).contains(f))
        .map(|f| (f * FRAME as f64 / 44_100.0).round() as usize)
        .collect::<Vec<_>>();
    centers.dedup();
    centers
        .windows(3)
        .map(|p| {
            let (start, center, end) = (p[0], p[1], p[2]);
            let mut weights = (start..end)
                .map(|i| if i < center { (i - start) as f32 / (center - start) as f32 } else { (end - i) as f32 / (end - center) as f32 })
                .collect::<Vec<_>>();
            let sum = weights.iter().sum::<f32>();
            for w in &mut weights {
                *w /= sum;
            }
            (start, weights)
        })
        .collect()
}

/// Matches madmom's centred, zero-padded Hann frames, unscaled FFT magnitude,
/// area-normalised triangular filters and log10(1 + x) compression.
pub fn spectrogram(mono: &[f32]) -> Vec<f32> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FRAME);
    let mut frame = fft.make_input_vec();
    let mut bins = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let window: Vec<_> = (0..FRAME).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (FRAME - 1) as f64).cos()) as f32).collect();
    let filters = filters();
    debug_assert_eq!(filters.len(), BINS);
    let mut mags = [0.0; FRAME / 2];
    let mut out = Vec::with_capacity(mono.len().div_ceil(HOP) * BINS);
    for center in (0..mono.len()).step_by(HOP) {
        frame.fill(0.0);
        let from = center.saturating_sub(FRAME / 2);
        let to = (center + FRAME / 2).min(mono.len());
        let pad = (FRAME / 2).saturating_sub(center);
        for (i, &sample) in mono[from..to].iter().enumerate() {
            frame[pad + i] = sample * window[pad + i];
        }
        fft.process_with_scratch(&mut frame, &mut bins, &mut scratch).expect("fixed FFT buffers");
        for (mag, bin) in mags.iter_mut().zip(bins.iter().copied()) {
            *mag = Complex32::norm(bin);
        }
        out.extend(filters.iter().map(|(start, weights)| {
            let weighted = weights.iter().zip(&mags[*start..]).map(|(w, m)| w * m).sum::<f32>();
            weighted.ln_1p() * std::f32::consts::LOG10_E
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_reference() {
        let mono: Vec<_> = (0..2205).map(|i| ((i * 73 % 193) - 96) as f32 / 128.0).collect();
        let actual = spectrogram(&mono);
        let expected = include_str!("spectrogram-reference.txt").split_whitespace().map(|x| x.parse::<f32>().unwrap());
        assert_eq!(actual.len(), 5 * BINS);
        assert_eq!(actual.len(), expected.clone().count());
        for (i, (a, b)) in actual.into_iter().zip(expected).enumerate() {
            assert!((a - b).abs() < 3e-6, "feature {i}: {a} versus {b}");
        }
    }
}
