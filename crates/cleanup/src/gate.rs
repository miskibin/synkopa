//! The denoiser for singing and instruments: a spectral gate against the take's own noise profile,
//! the method of FL Studio's Edison *Denoise* and Audacity's *Noise Reduction*, with the profile
//! learnt automatically (see [`crate::analysis`]) instead of from a hand-picked selection.
//!
//! Each frequency bin of each 43 ms frame is compared with the noise profile in that bin. Where it
//! stands clearly above the noise (a harmonic of the voice, a breath, a string) it passes
//! **untouched**; where it is no louder than the noise it is turned down by `reduction_db`. So the
//! wanted sound keeps its body, air and breath, and the hiss left over is equally quiet under the
//! voice and in the pauses (no pumping).
//!
//! What keeps a gate from sounding gated:
//! * the decision is taken on power averaged over neighbouring bins and frames, so the noise's own
//!   random peaks rarely open it (the "twinkling" musical noise of naive gates);
//! * an open bin opens a little before (attack, 20 ms) and closes slowly after (release, 150 ms),
//!   so note onsets and decays, consonants and breath tails pass whole;
//! * the gains are smoothed across frequency, so a harmonic's skirts follow it.
//!
//! Where nothing but the background sounds ([`crate::activity`]: no voice, no breath), the whole
//! spectrum goes down to the floor, so a distant car or the room moving goes too; the take fades
//! into and out of those pauses over a few hundred ms.

use crate::analysis::NoiseProfile;
use crate::stft::{fft_size, Stft};
use crate::Error;

/// How far above the noise (dB, on the averaged power) a bin must be to pass untouched.
const THRESHOLD_DB: f32 = 3.0;
/// Neighbours averaged for the decision: ± bins and ± frames.
const AVG_BINS: usize = 2;
const AVG_FRAMES: usize = 1;
/// How long an open bin opens early and stays open late, s.
const ATTACK_S: f32 = 0.02;
const RELEASE_S: f32 = 0.15;
/// Gain smoothing across frequency, ± bins.
const SMOOTH_BINS: usize = 2;

/// Denoises `channels` (equal lengths, at `sr`) in place.
pub fn denoise(
    channels: &mut [Vec<f32>],
    sr: u32,
    noise: &NoiseProfile,
    reduction_db: f32,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<(), Error> {
    let n = fft_size(sr);
    if noise.n != n || noise.psd.len() != n / 2 + 1 {
        return Err(Error::Failed("the noise profile was measured at another sample rate".into()));
    }
    let st = Stft::new(n);
    let floor_db = -reduction_db.max(0.0);
    let fps = sr as f32 / st.hop as f32;
    let threshold: Vec<f32> = noise.psd.iter().map(|p| (p * 10f32.powf(THRESHOLD_DB / 10.0)).max(1e-20)).collect();
    crate::chunked(channels, sr, progress, |chunk| {
        let specs: Vec<Vec<realfft::num_complex::Complex32>> = chunk.iter().map(|c| st.analyze(c)).collect();
        let bins = st.bins;
        let frames = specs[0].len() / bins;
        let inv = 1.0 / specs.len() as f32;
        let power: Vec<f32> = (0..frames * bins).map(|i| specs.iter().map(|s| s[i].norm_sqr()).sum::<f32>() * inv).collect();
        let mut gain = gains(&power, &threshold, frames, bins, floor_db, fps);
        // where neither voice nor breath sounds, everything goes down to the floor: background
        // sounds a little above the profile (distant traffic, the room moving) included
        let act = crate::activity::activity(&power, &noise.psd, frames, bins, sr, st.hop);
        let floor = 10f32.powf(floor_db / 20.0);
        for (t, &a) in act.iter().enumerate() {
            for g in &mut gain[t * bins..(t + 1) * bins] {
                *g = a * *g + (1.0 - a) * floor;
            }
        }
        Ok(specs
            .into_iter()
            .zip(chunk)
            .map(|(mut s, c)| {
                for (v, g) in s.iter_mut().zip(&gain) {
                    *v *= *g;
                }
                st.synthesize(&s, c.len())
            })
            .collect())
    })
}

/// The gate's gain (linear) per frame and bin.
fn gains(power: &[f32], threshold: &[f32], frames: usize, bins: usize, floor_db: f32, fps: f32) -> Vec<f32> {
    // the decision, on power averaged over a small time-frequency neighbourhood
    let mut open = vec![floor_db; frames * bins];
    let mut acc = vec![0f32; bins + 1];
    let mut col = vec![0f32; bins];
    for t in 0..frames {
        col.fill(0.0);
        let (a, b) = (t.saturating_sub(AVG_FRAMES), (t + AVG_FRAMES + 1).min(frames));
        for u in a..b {
            for (c, p) in col.iter_mut().zip(&power[u * bins..(u + 1) * bins]) {
                *c += p;
            }
        }
        for k in 0..bins {
            acc[k + 1] = acc[k] + col[k];
        }
        for k in 0..bins {
            let (lo, hi) = (k.saturating_sub(AVG_BINS), (k + AVG_BINS + 1).min(bins));
            let avg = (acc[hi] - acc[lo]) / ((hi - lo) * (b - a)) as f32;
            if avg > threshold[k] {
                open[t * bins + k] = 0.0;
            }
        }
    }
    // attack and release: an open bin's 0 dB spreads before and after it, falling linearly to the floor
    let depth = -floor_db;
    let (att, rel) = (depth / (ATTACK_S * fps).max(1.0), depth / (RELEASE_S * fps).max(1.0));
    let mut env = vec![floor_db; frames * bins];
    for k in 0..bins {
        let mut cur = floor_db;
        for t in 0..frames {
            cur = open[t * bins + k].max(cur - rel);
            env[t * bins + k] = cur;
        }
        cur = floor_db;
        for t in (0..frames).rev() {
            cur = open[t * bins + k].max(cur - att);
            env[t * bins + k] = env[t * bins + k].max(cur);
        }
    }
    // smoothing across frequency (in dB), then to linear
    let mut out = vec![1f32; frames * bins];
    for t in 0..frames {
        let row = &env[t * bins..(t + 1) * bins];
        for k in 0..bins {
            acc[k + 1] = acc[k] + row[k];
        }
        for k in 0..bins {
            let (lo, hi) = (k.saturating_sub(SMOOTH_BINS), (k + SMOOTH_BINS + 1).min(bins));
            let db = (acc[hi] - acc[lo]) / (hi - lo) as f32;
            out[t * bins + k] = 10f32.powf(db.min(0.0) / 20.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::analyze;

    fn noise(len: usize, seed: u32, amp: f32) -> Vec<f32> {
        let mut s = seed;
        (0..len)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    /// Held notes with vibrato and a slow release, with pauses.
    fn notes(sr: u32, secs: f32) -> Vec<f32> {
        let mut ph = 0f32;
        (0..(sr as f32 * secs) as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let f = [220.0f32, 262.0, 330.0][(t / 2.0) as usize % 3] * 2f32.powf(0.25 / 12.0 * (t * 5.5 * std::f32::consts::TAU).sin());
                ph += f / sr as f32;
                let local = t % 2.0;
                let env = if local < 1.3 { 1.0 } else { (-(local - 1.3) * 8.0).exp() };
                env * (1..10).map(|k| (std::f32::consts::TAU * ph * k as f32).sin() / k as f32).sum::<f32>() * 0.15
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn run(x: &[f32], sr: u32, db: f32) -> Vec<f32> {
        let a = analyze(&[x.to_vec()], sr);
        let mut out = vec![x.to_vec()];
        denoise(&mut out, sr, &a.noise, db, &mut |_| true).unwrap();
        out.pop().unwrap()
    }

    #[test]
    fn removes_hiss_everywhere_and_keeps_held_notes() {
        let sr = 48_000;
        let clean = notes(sr, 8.0);
        let hiss = noise(clean.len(), 21, 0.02);
        let noisy: Vec<f32> = clean.iter().zip(&hiss).map(|(a, b)| a + b).collect();
        let y = run(&noisy, sr, 18.0);
        let err = |x: &[f32]| clean.iter().zip(x).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        let gain_db = 10.0 * (err(&noisy) / err(&y)).log10();
        assert!(gain_db > 8.0, "noise down only {gain_db:.1} dB");
        // the noise under a held note is reduced too, not only in the pauses
        let under = sr as usize / 2..sr as usize;
        let left: Vec<f32> = y[under.clone()].iter().zip(&clean[under.clone()]).map(|(a, b)| a - b).collect();
        assert!(rms(&left) < 0.5 * rms(&hiss[under.clone()]), "noise under the note {} vs {}", rms(&left), rms(&hiss[under.clone()]));
        // the held note keeps its level
        let drop = 20.0 * (rms(&y[under.clone()]) / rms(&clean[under])).log10();
        assert!(drop.abs() < 0.5, "held note moved {drop:.2} dB");
    }

    #[test]
    fn a_clean_take_passes_nearly_untouched() {
        let sr = 44_100;
        let clean: Vec<f32> = notes(sr, 6.0).iter().zip(noise(6 * sr as usize, 4, 1e-4)).map(|(a, b)| a + b).collect();
        let y = run(&clean, sr, 15.0);
        let err: f32 = clean.iter().zip(&y).map(|(a, b)| (a - b).powi(2)).sum();
        let snr = 10.0 * (clean.iter().map(|v| v * v).sum::<f32>() / err).log10();
        assert!(snr > 35.0, "clean take changed: {snr:.1} dB SNR");
    }

    #[test]
    fn bass_note_below_150_hz_is_not_treated_as_a_pause() {
        let sr = 48_000;
        let len = sr as usize * 6;
        let hiss = noise(len, 9, 0.005);
        // Pure 80 Hz sub-bass note in the middle (2..4 s), silent pauses on either side.
        let mut x = hiss.clone();
        for (i, v) in x.iter_mut().enumerate().take(sr as usize * 4).skip(sr as usize * 2) {
            let t = i as f32 / sr as f32;
            *v += 0.12 * (std::f32::consts::TAU * 80.0 * t).sin();
        }
        let y = run(&x, sr, 15.0);
        let mid = sr as usize * 2 + sr as usize / 2..sr as usize * 3 + sr as usize / 2;
        let drop_db = 20.0 * (rms(&y[mid.clone()]) / rms(&x[mid])).log10();
        assert!(drop_db > -1.5, "80 Hz bass note was attenuated as a pause: {drop_db:.2} dB");
    }
}
