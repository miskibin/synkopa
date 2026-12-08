//! Per-video-frame spectrum bands and waveform data for the visualizer. The FFT frames follow
//! the same centered, zero-padded Hann shape as the structure spectrogram (`crates/structure`),
//! over log-spaced triangular bands; everything is normalized to 0..1 against the whole render
//! so the visuals keep one consistent scale across a song.

use realfft::{num_complex::Complex32, RealFftPlanner};

/// FFT size; matching the structure spectrogram keeps the math comparable and the bin count small.
const FFT: usize = 2048;
/// Oscilloscope min/max pairs per video frame.
pub const SEGMENTS: usize = 256;
/// The spectrum's display range in decades of magnitude (of log10(1 + x)): anything below the
/// render's loudest moment by this much maps to 0, like a fixed 50 dB analyzer scale.
const RANGE: f32 = 2.5;

/// Analysis of one mixdown at a video frame rate. `spectrum` is `frames * bands` row-major,
/// `scope` is `frames * SEGMENTS` min/max sample pairs, all normalized to 0..1 (the scope to -1..1).
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub fps: u32,
    pub bands: usize,
    pub frames: usize,
    pub spectrum: Vec<f32>,
    /// Peak |sample| per video frame, 0..1.
    pub wave: Vec<f32>,
    /// `SEGMENTS` min/max pairs per video frame, -1..1, for the oscilloscope line.
    pub scope: Vec<f32>,
}

/// The bands' center frequencies in Hz, ascending — for tests and future band labels.
pub fn band_centers(rate: u32) -> Vec<f64> {
    let mut centers =
        (-48..=64).map(|band| 440.0 * 2f64.powf(f64::from(band) / 12.0)).filter(|f| (30.0..=17_000.0).contains(f)).collect::<Vec<_>>();
    // bands whose FFT bins collapse into one (below ~100 Hz at this FFT size) share a band
    centers.dedup_by(|a, b| bin(*a, rate) == bin(*b, rate));
    centers
}

/// The FFT bin a frequency lands in at `rate`.
fn bin(freq: f64, rate: u32) -> usize {
    (freq * FFT as f64 / f64::from(rate)).round() as usize
}

/// Overlapping triangular filters over the band centers, area-normalized, as `(first bin,
/// weights)`: sum the weights over `mags[first..]` for a band's magnitude.
fn filters(rate: u32) -> Vec<(usize, Vec<f32>)> {
    let centers = band_centers(rate);
    let mut bins = centers.iter().map(|f| bin(*f, rate)).collect::<Vec<_>>();
    bins.dedup();
    // a low sample rate squeezes the scale against Nyquist: drop the bands whose center bin
    // (or its +2-bin triangle) would reach past the FFT's bins
    bins.retain(|&b| b + 2 < FFT / 2);
    let mut bands = Vec::with_capacity(bins.len());
    for i in 0..bins.len() {
        let (start, end) = (if i == 0 { bins[i].saturating_sub(2) } else { bins[i - 1] }, bins.get(i + 1).copied().unwrap_or(bins[i] + 2));
        let mut weights = (start..end)
            .map(|b| if b < bins[i] { (b - start) as f32 / (bins[i] - start) as f32 } else { (end - b) as f32 / (end - bins[i]) as f32 })
            .collect::<Vec<_>>();
        let sum = weights.iter().sum::<f32>();
        for w in &mut weights {
            *w /= sum;
        }
        bands.push((start, weights));
    }
    bands
}

/// Analyze an interleaved stereo mixdown for a video of `fps` frames per second.
pub fn analyze(interleaved: &[f32], rate: u32, fps: u32) -> Analysis {
    let mono = interleaved.as_chunks::<2>().0.iter().map(|s| (s[0] + s[1]) * 0.5).collect::<Vec<_>>();
    let frame_len = ((rate as f64 / f64::from(fps)).round() as usize).max(1);
    let frames = mono.len().div_ceil(frame_len).max(1);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
    let mut input = fft.make_input_vec();
    let mut bins = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let window: Vec<_> = (0..FFT).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (FFT - 1) as f64).cos()) as f32).collect();
    let filters = filters(rate);
    let bands = filters.len();
    let mut spectrum = vec![0f32; frames * bands];
    let mut wave = vec![0f32; frames];
    let mut scope = vec![0f32; frames * SEGMENTS * 2];
    let mut mags = vec![0f32; FFT / 2];
    let mut peak = 0f32;
    for (frame, raw) in spectrum.chunks_exact_mut(bands).enumerate() {
        let from = frame * frame_len;
        let to = ((frame + 1) * frame_len).min(mono.len());
        let slice = &mono[from..to];
        // a Hann-windowed FFT frame centered in the video frame, zero-padded at the edges —
        // a short bounce's center can sit past the audio, so the window is clamped to what exists
        let center = from + frame_len / 2;
        input.fill(0.0);
        let lo = center.saturating_sub(FFT / 2).min(mono.len());
        let hi = (center + FFT / 2).min(mono.len());
        let pad = (FFT / 2).saturating_sub(center);
        for (i, &s) in mono[lo..hi].iter().enumerate() {
            input[pad + i] = s * window[pad + i];
        }
        fft.process_with_scratch(&mut input, &mut bins, &mut scratch).expect("fixed FFT buffers");
        for (mag, bin) in mags.iter_mut().zip(bins.iter().copied()) {
            *mag = Complex32::norm(bin);
        }
        for (band, (start, weights)) in filters.iter().enumerate() {
            raw[band] = weights.iter().zip(&mags[*start..]).map(|(w, m)| w * m).sum::<f32>().ln_1p() * std::f32::consts::LOG10_E;
        }
        let frame_peak = slice.iter().fold(0f32, |m, s| m.max(s.abs()));
        wave[frame] = frame_peak;
        peak = peak.max(frame_peak);
        // proportional boundaries: every segment describes its share of the frame (a ceil step
        // would leave the last segments empty, reading as a flat scope tail in every frame)
        for seg in 0..SEGMENTS {
            let (from, to) = (seg * slice.len() / SEGMENTS, (seg + 1) * slice.len() / SEGMENTS);
            if from >= to {
                continue;
            }
            let (mut lo, mut hi) = (0f32, 0f32);
            for &s in &slice[from..to] {
                lo = lo.min(s);
                hi = hi.max(s);
            }
            let pair = &mut scope[frame * SEGMENTS * 2 + seg * 2..frame * SEGMENTS * 2 + seg * 2 + 2];
            pair[0] = lo;
            pair[1] = hi;
        }
    }
    // one consistent scale for the whole video: the spectrum as a fixed range under the loudest
    // moment, waveform and scope against the render's peak sample
    let spec_peak = spectrum.iter().copied().fold(0f32, f32::max);
    let floor = (spec_peak - RANGE).max(0.0);
    let scale = (spec_peak - floor).max(1e-9);
    for v in &mut spectrum {
        *v = ((*v - floor) / scale).clamp(0.0, 1.0);
    }
    let inv = 1.0 / peak.max(1e-9);
    for v in &mut wave {
        *v = (*v * inv).clamp(0.0, 1.0);
    }
    for v in &mut scope {
        *v = (*v * inv).clamp(-1.0, 1.0);
    }
    Analysis { fps, bands, frames, spectrum, wave, scope }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, amp: f32, seconds: f64, rate: u32) -> Vec<f32> {
        (0..(seconds * f64::from(rate)) as usize)
            .flat_map(|i| {
                let s = amp * (std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin() as f32;
                [s, s]
            })
            .collect()
    }

    #[test]
    fn bands_cover_the_scale_ascending() {
        let centers = band_centers(48_000);
        assert!((60..=90).contains(&centers.len()), "{} bands", centers.len());
        assert!(centers[0] < 60.0 && *centers.last().unwrap() > 12_000.0);
        assert!(centers.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_tone_lights_its_own_band() {
        let a = analyze(&tone(2_000.0, 0.5, 3.0, 48_000), 48_000, 30);
        assert_eq!(a.frames, 90);
        let centers = band_centers(48_000);
        let band = centers.iter().enumerate().min_by(|a, b| (a.1 - 2_000.0).abs().total_cmp(&(b.1 - 2_000.0).abs())).unwrap().0;
        for f in 20..a.frames {
            let v = a.spectrum[f * a.bands + band];
            assert!(v > 0.85, "frame {f} band {band} = {v}");
            // every band a semitone or more away stays clearly below the tone's band
            for (other, _) in centers.iter().enumerate() {
                if other.abs_diff(band) > 1 {
                    assert!(a.spectrum[f * a.bands + other] < 0.35, "frame {f}: band {other} lit by a 2 kHz tone");
                }
            }
        }
        assert!(a.wave.iter().all(|w| (w - 1.0).abs() < 0.01), "a constant tone fills every frame");
    }

    #[test]
    fn silence_stays_flat_and_clipping_clamps() {
        let a = analyze(&vec![0.0; 48_000 * 2], 48_000, 30);
        assert_eq!(a.frames, 30);
        assert!(a.spectrum.iter().all(|v| *v == 0.0));
        assert!(a.wave.iter().all(|v| *v == 0.0));
        assert!(a.scope.iter().all(|v| *v == 0.0));
        let square = (0..48_000 * 2).map(|i| if (i / 48) % 2 == 0 { 4.0f32 } else { -4.0 }).collect::<Vec<_>>();
        let a = analyze(&square, 48_000, 30);
        assert!(a.wave.iter().all(|w| (w - 1.0).abs() < 0.01));
        assert!(a.spectrum.iter().all(|v| (0.0..=1.0).contains(v)), "clipped audio must stay in range");
    }

    #[test]
    fn frame_count_rounds_up_and_short_audio_is_one_frame() {
        let a = analyze(&tone(440.0, 0.5, 3.2, 48_000), 48_000, 30);
        assert_eq!(a.frames, 96);
        let a = analyze(&tone(440.0, 0.5, 0.01, 48_000), 48_000, 30);
        assert_eq!(a.frames, 1);
        let empty = analyze(&[], 48_000, 30);
        assert_eq!(empty.frames, 1);
        assert_eq!(empty.spectrum.len(), empty.bands);
    }

    #[test]
    fn analysis_is_deterministic() {
        let mix = tone(2_000.0, 0.5, 1.0, 48_000).into_iter().chain(tone(120.0, 0.4, 1.0, 48_000)).collect::<Vec<_>>();
        assert_eq!(analyze(&mix, 48_000, 30), analyze(&mix, 48_000, 30));
    }
}
// The tests above live in the module body; these regression cases pin the review fixes.
#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn a_short_bounce_at_96k_does_not_panic() {
        // 480 samples at 96000 Hz: the frame center lands past the audio, the FFT window
        // clamps to nothing but must not slice out of range
        let mix = vec![0.5f32; 480 * 2];
        let a = analyze(&mix, 96_000, 30);
        assert_eq!(a.frames, 1);
        assert_eq!(a.spectrum.len(), a.bands);
        assert!(a.spectrum.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_low_sample_rate_keeps_the_bands_inside_the_fft() {
        // 22050 Hz squeezes 17 kHz to bin 1578, past the 1024 bins the FFT yields
        let filters = filters(22_050);
        assert!(!filters.is_empty());
        for (start, weights) in &filters {
            assert!(start + weights.len() <= FFT / 2, "band at {start}.. reaches past the bins");
            assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        }
        let mix = vec![0.4f32; 22050];
        let a = analyze(&mix, 22_050, 30);
        assert!(a.spectrum.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn every_scope_segment_describes_its_frame() {
        // a full second of tone: 1600 samples per frame, so every one of the 256 segments
        // owns samples and none stays at zero
        let mix: Vec<f32> =
            (0..48_000 * 2).map(|i| 0.5 * (std::f64::consts::TAU * 440.0 * (i / 2) as f64 / 48_000.0).sin() as f32).collect();
        let a = analyze(&mix, 48_000, 30);
        for frame in 0..a.frames {
            let pairs = &a.scope[frame * SEGMENTS * 2..][..SEGMENTS * 2];
            for seg in 0..SEGMENTS {
                let (lo, hi) = (pairs[seg * 2], pairs[seg * 2 + 1]);
                assert!(lo < 0.0 || hi > 0.0, "frame {frame} segment {seg} is flat");
            }
        }
    }
}
