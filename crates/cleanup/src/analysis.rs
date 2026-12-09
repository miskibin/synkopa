//! The whole-take measurement *Clean up recording* starts with: the noise under the take (its
//! level and spectrum, learnt from the quietest moments of the whole file, not the first half
//! second), the signal-to-noise ratio, mains hum, clicks, and whether it is speech or singing /
//! an instrument. The dialog shows it and turns on the repairs it found a reason for; the
//! repairs reuse it, so the preview and the final render hear the same profile.

use realfft::RealFftPlanner;

use crate::declick;
use crate::kind::{self, SourceKind};
use crate::stft::{fft_size, Stft};

#[derive(Clone, Debug)]
pub struct Analysis {
    pub sr: u32,
    pub dur_s: f64,
    /// RMS level of the noise under the take, dBFS.
    pub noise_db: f32,
    /// RMS level of the take where it plays (its louder half), dBFS.
    pub signal_db: f32,
    pub noise: NoiseProfile,
    pub hum: Option<Hum>,
    /// Clicks found (at most [`MAX_CLICKS`] listed; `click_count` has them all).
    pub clicks: Vec<Click>,
    pub click_count: usize,
    pub kind: SourceKind,
}

pub const MAX_CLICKS: usize = 500;

impl Analysis {
    pub fn snr_db(&self) -> f32 {
        self.signal_db - self.noise_db
    }

    /// Whether the noise floor is worth removing: audible under the take (above −72 dBFS, well
    /// above a good interface's own noise) and less than 50 dB below it.
    pub fn noisy(&self) -> bool {
        self.noise_db > -72.0 && self.snr_db() < 50.0
    }
}

/// The noise's power spectrum, per bin of an [`Stft`] of `n` points (`|X|²` of a frame).
#[derive(Clone, Debug, Default)]
pub struct NoiseProfile {
    pub n: usize,
    pub psd: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hum {
    /// The fundamental, Hz (near 50 or 60).
    pub f0: f32,
    /// The harmonics that stand out (1 = the fundamental), ascending.
    pub harmonics: Vec<u32>,
    /// RMS level of all of them together, dBFS.
    pub level_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    /// Seconds into the take.
    pub at: f64,
    /// Length of the damaged stretch, ms.
    pub ms: f32,
}

/// Measures the take (`channels` of equal length at `sr`).
pub fn analyze(channels: &[Vec<f32>], sr: u32) -> Analysis {
    let len = channels.first().map_or(0, Vec::len);
    let mono: Vec<f32> = (0..len).map(|i| channels.iter().map(|c| c[i]).sum::<f32>() / channels.len().max(1) as f32).collect();
    let (noise, noise_db, signal_db) = noise_profile(channels, sr);
    let hum = detect_hum_channels(channels, sr);
    let found = detect_clicks_channels(channels, sr);
    let click_count = found.len();
    let clicks = found
        .iter()
        .take(MAX_CLICKS)
        .map(|r| Click { at: r.start as f64 / f64::from(sr), ms: (r.end - r.start) as f32 * 1000.0 / sr as f32 })
        .collect();
    Analysis {
        sr,
        dur_s: len as f64 / f64::from(sr),
        noise_db,
        signal_db,
        noise,
        hum,
        clicks,
        click_count,
        kind: kind::classify(&mono, sr),
    }
}

fn detect_hum_channels(channels: &[Vec<f32>], sr: u32) -> Option<Hum> {
    let mut best: Option<Hum> = None;
    for ch in channels {
        let Some(h) = detect_hum(ch, sr) else { continue };
        match &mut best {
            None => best = Some(h),
            Some(b) => {
                if (b.f0 - h.f0).abs() <= 1.0 {
                    for &k in &h.harmonics {
                        if !b.harmonics.contains(&k) {
                            b.harmonics.push(k);
                        }
                    }
                    b.harmonics.sort_unstable();
                    if h.level_db > b.level_db {
                        b.f0 = h.f0;
                        b.level_db = h.level_db;
                    }
                } else if h.level_db > b.level_db {
                    *b = h;
                }
            }
        }
    }
    best
}

fn detect_clicks_channels(channels: &[Vec<f32>], sr: u32) -> Vec<std::ops::Range<usize>> {
    let mut all: Vec<std::ops::Range<usize>> = Vec::new();
    for ch in channels {
        all.extend(declick::detect(ch, sr, crate::DEFAULT_AMOUNT));
    }
    if all.len() <= 1 {
        return all;
    }
    all.sort_unstable_by_key(|r| r.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(all.len());
    for r in all {
        if let Some(last) = merged.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

/// Frames whose level is below this are digital silence (edits, a muted input), not room noise.
const SILENCE_POWER: f64 = 1e-14;
/// Upper bound on STFT frames retained during whole-take noise profiling (~16 MB at 48 kHz).
const MAX_PROFILE_FRAMES: usize = 4096;

/// The noise profile, the noise's level and the signal's, in dBFS. Power is the mean over the
/// channels (what the denoiser measures too), not the mono sum's.
fn noise_profile(channels: &[Vec<f32>], sr: u32) -> (NoiseProfile, f32, f32) {
    let st = Stft::new(fft_size(sr));
    let len = channels.first().map_or(0, Vec::len);
    let total_frames = st.frames(len);
    if total_frames == 0 || channels.is_empty() {
        return (NoiseProfile { n: st.n, psd: vec![0.0; st.bins] }, -150.0, -150.0);
    }
    let stride = total_frames.div_ceil(MAX_PROFILE_FRAMES).max(1);
    let frames = total_frames.div_ceil(stride);
    let inv = 1.0 / channels.len() as f32;
    let mut spec = vec![0f32; frames * st.bins];
    let (mut buf, mut frame_spec, mut scratch) = st.make_fwd_scratch();
    for (ti, t) in (0..total_frames).step_by(stride).enumerate() {
        let dst = &mut spec[ti * st.bins..(ti + 1) * st.bins];
        for c in channels {
            st.analyze_frame(c, t, &mut buf, &mut frame_spec, &mut scratch);
            for (d, s) in dst.iter_mut().zip(&frame_spec) {
                *d += s.norm_sqr() * inv;
            }
        }
    }
    // mean power of a frame, as the RMS² of the signal under it (sqrt-Hann: Σw² = n/2)
    let scale = 4.0 / (st.n as f64 * st.n as f64);
    let power: Vec<f64> =
        (0..frames).map(|t| spec[t * st.bins..(t + 1) * st.bins].iter().map(|&p| p as f64).sum::<f64>() * scale).collect();
    let mut live: Vec<usize> = (0..frames).filter(|&t| power[t] > SILENCE_POWER).collect();
    if live.is_empty() {
        return (NoiseProfile { n: st.n, psd: vec![0.0; st.bins] }, -150.0, -150.0);
    }
    live.sort_by(|&a, &b| power[a].total_cmp(&power[b]));
    // the quietest 15 % of the take, at least 0.5 s of it where it is long enough: pauses,
    // breaths, the room before the first word
    let eff_hop = st.hop * stride;
    let half_s = (0.5 * sr as f32 / eff_hop as f32).max(1.0) as usize;
    let k = (live.len() * 15 / 100).max(half_s).min(live.len());
    let mean_of = |frames: &[usize]| {
        let mut psd = vec![0f32; st.bins];
        for &t in frames {
            for (p, &c) in psd.iter_mut().zip(&spec[t * st.bins..(t + 1) * st.bins]) {
                *p += c;
            }
        }
        psd.iter_mut().for_each(|p| *p /= frames.len().max(1) as f32);
        psd
    };
    let rough = mean_of(&live[..k]);
    // then the real pauses: frames where nothing but the noise sounds (no voice, breath or
    // rustle), measured against the rough profile; at least half a second of them, else the rough
    // profile stands
    let act = crate::activity::activity(&spec, &rough, frames, st.bins, sr, eff_hop);
    let mut pauses: Vec<usize> = live.iter().copied().filter(|&t| act[t] == 0.0).collect();
    pauses.sort_unstable();
    let (quiet, psd) = if pauses.len() >= half_s {
        // the median per bin (× 1/ln 2, the mean of exponentially distributed noise power): a rustle
        // the detector let through does not lift the profile
        let mut col = vec![0f32; pauses.len()];
        let psd = (0..st.bins)
            .map(|k| {
                for (c, &t) in col.iter_mut().zip(&pauses) {
                    *c = spec[t * st.bins + k];
                }
                let m = col.len() / 2;
                *col.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1 * std::f32::consts::LOG2_E
            })
            .collect();
        (pauses, psd)
    } else {
        let q = live[..k].to_vec();
        let psd = mean_of(&q);
        (q, psd)
    };
    let mut lv: Vec<f64> = quiet.iter().map(|&t| power[t]).collect();
    let m = lv.len() / 2;
    let noise = *lv.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1;
    let loud = &live[live.len() / 2..];
    let signal = loud.iter().map(|&t| power[t]).sum::<f64>() / loud.len().max(1) as f64;
    let db = |p: f64| (10.0 * p.max(1e-15).log10()) as f32;
    (NoiseProfile { n: st.n, psd }, db(noise), db(signal))
}

/// Mains hum: a tone at 50 or 60 Hz (or its harmonics) that stays put through the whole take.
/// A held bass note on G1 (49 Hz) or B1 (61.7 Hz) comes and goes; hum is there in every part.
pub fn detect_hum(mono: &[f32], sr: u32) -> Option<Hum> {
    // ~0.7 s windows: 1.5 Hz bins at 48 kHz, fine enough to tell 50 Hz from a bass note
    let n = (sr as f32 * 0.68).round().max(1024.0) as usize;
    let n = n.next_power_of_two();
    if mono.len() < n {
        return None;
    }
    let bin_hz = sr as f32 / n as f32;
    let hop = n / 2;
    let win: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut buf = fft.make_input_vec();
    let mut out = fft.make_output_vec();
    let bins = n / 2 + 1;
    let mut segs: Vec<Vec<f32>> = Vec::new();
    let mut start = 0;
    while start + n <= mono.len() {
        let seg = &mono[start..start + n];
        if seg.iter().any(|&x| x != 0.0) {
            for ((b, &x), &w) in buf.iter_mut().zip(seg).zip(&win) {
                *b = x * w;
            }
            let _ = fft.process(&mut buf, &mut out);
            segs.push(out.iter().map(|c| c.norm_sqr()).collect());
        }
        start += hop;
    }
    if segs.is_empty() {
        return None;
    }
    // per-bin lower quartile across segments: steady hum stays put while intermittent voice/bass
    // bursts and note-onset leakage drop out
    let mut avg = vec![0f32; bins];
    let mut col = vec![0f32; segs.len()];
    let q = segs.len() / 4;
    for k in 0..bins {
        for (c, s) in col.iter_mut().zip(&segs) {
            *c = s[k];
        }
        avg[k] = *col.select_nth_unstable_by(q, |a, b| a.total_cmp(b)).1;
    }
    // the strongest of the two mains families, measured on the median spectrum
    let nyq = sr as f32 / 2.0;
    let best = [50.0f32, 60.0]
        .iter()
        .map(|&base| {
            let found: Vec<(u32, f32, f32)> = (1..=16u32)
                .filter(|&k| base * k as f32 <= 2000.0_f32.min(nyq - 50.0))
                .filter_map(|k| peak_near(&avg, bin_hz, base * k as f32, 1.0 + 0.1 * k as f32).map(|(f, p)| (k, f, p)))
                .collect();
            let score: f32 = found.iter().map(|&(_, _, p)| (p - 6.0).max(0.0)).sum();
            (base, found, score)
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    let (base, found, _) = best;
    let strong: Vec<&(u32, f32, f32)> = found.iter().filter(|h| h.2 >= 10.0).collect();
    if !strong.iter().any(|h| h.0 == 1) && strong.len() < 2 {
        return None;
    }
    // stability: hum stands out in most parts of the take, not just on average
    let anchor = strong.iter().max_by(|a, b| a.2.total_cmp(&b.2))?;
    let steady = segs.iter().filter(|s| peak_near(s, bin_hz, anchor.1, 1.0).is_some_and(|(_, p)| p >= 6.0)).count();
    if (steady as f32) < 0.6 * segs.len() as f32 {
        return None;
    }
    // the fundamental from the harmonics, weighted by how clearly each stands out
    let (mut num, mut den) = (0f32, 0f32);
    for &&(k, f, p) in &strong {
        num += f / k as f32 * p;
        den += p;
    }
    let f0 = if den > 0.0 { num / den } else { base };
    if (f0 - base).abs() > 1.5 {
        return None;
    }
    // re-scan harmonics around the measured f0 so slight mains drift doesn't miss upper harmonics
    let harmonics: Vec<u32> = (1..=16u32)
        .filter(|&k| f0 * k as f32 <= 2000.0_f32.min(nyq - 50.0))
        .filter(|&k| peak_near(&avg, bin_hz, f0 * k as f32, 1.0 + 0.05 * k as f32).is_some_and(|(_, p)| p >= 6.0))
        .collect();
    // the tones' power over the noise around them: Hann has Σw² = 3n/8
    let tone_power: f32 = harmonics
        .iter()
        .map(|&k| {
            let c = (f0 * k as f32 / bin_hz).round() as usize;
            let lo = c.saturating_sub(2);
            let hi = (c + 2).min(bins - 1);
            let floor = local_floor(&avg, c, (8.0 / bin_hz).ceil() as usize, 2);
            (lo..=hi).map(|i| (avg[i] - floor).max(0.0)).sum::<f32>()
        })
        .sum::<f32>()
        * 2.0
        / (n as f32 * n as f32 * 3.0 / 8.0);
    Some(Hum { f0, harmonics, level_db: 10.0 * tone_power.max(1e-15).log10() })
}

/// The peak within `tol` Hz of `hz`: its interpolated frequency and how far (dB) it stands
/// above the spectrum's median ±8 Hz around it. `None` when there is no local maximum there.
fn peak_near(psd: &[f32], bin_hz: f32, hz: f32, tol: f32) -> Option<(f32, f32)> {
    if psd.len() < 3 {
        return None;
    }
    let lo = ((hz - tol) / bin_hz).floor().max(1.0) as usize;
    let hi = (((hz + tol) / bin_hz).ceil() as usize).min(psd.len() - 2);
    if lo > hi {
        return None;
    }
    let c = (lo..=hi).max_by(|&a, &b| psd[a].total_cmp(&psd[b]))?;
    if psd[c] <= psd[c - 1] || psd[c] < psd[c + 1] {
        return None;
    }
    let floor = local_floor(psd, c, (8.0 / bin_hz).ceil() as usize, 2);
    let prom = 10.0 * (psd[c] / floor.max(1e-30)).log10();
    // parabolic interpolation on the log spectrum
    let (a, b, g) = (psd[c - 1].max(1e-30).ln(), psd[c].max(1e-30).ln(), psd[c + 1].max(1e-30).ln());
    let d = a - 2.0 * b + g;
    let off = if d.abs() > 1e-12 { 0.5 * (a - g) / d } else { 0.0 };
    Some(((c as f32 + off.clamp(-0.5, 0.5)) * bin_hz, prom))
}

/// The median of `psd` within `reach` bins of `c`, leaving out `gap` bins either side of it.
fn local_floor(psd: &[f32], c: usize, reach: usize, gap: usize) -> f32 {
    let mut v: Vec<f32> =
        (c.saturating_sub(reach)..=(c + reach).min(psd.len() - 1)).filter(|&i| i.abs_diff(c) > gap).map(|i| psd[i]).collect();
    if v.is_empty() {
        return psd[c];
    }
    let m = v.len() / 2;
    *v.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize, seed: u32, amp: f32) -> Vec<f32> {
        let mut s = seed;
        (0..len)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    /// A tone that plays in bursts with pauses, over noise.
    fn take(sr: u32, secs: f32, hum: Option<f32>) -> Vec<f32> {
        let len = (sr as f32 * secs) as usize;
        let mut x = noise(len, 7, 0.003);
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            if (t % 2.0) < 1.2 {
                *v += 0.3 * (std::f32::consts::TAU * 220.0 * t).sin();
            }
            if let Some(f) = hum {
                *v += 0.004 * (std::f32::consts::TAU * f * t).sin() + 0.002 * (std::f32::consts::TAU * 3.0 * f * t).sin();
            }
        }
        x
    }

    #[test]
    fn finds_the_noise_floor_and_the_signal_level() {
        let sr = 48_000;
        let a = analyze(&[take(sr, 10.0, None)], sr);
        // uniform noise of amplitude 0.003 has an RMS of 0.003/√3: −55.2 dBFS
        assert!((a.noise_db + 55.2).abs() < 2.0, "noise {}", a.noise_db);
        assert!(a.signal_db > -15.0 && a.signal_db < -10.0, "signal {}", a.signal_db);
        assert!(a.noisy());
        assert!(a.hum.is_none(), "{:?}", a.hum);
    }

    #[test]
    fn finds_mains_hum_and_its_frequency() {
        let sr = 44_100;
        for f in [50.0f32, 60.0, 50.3] {
            let a = analyze(&[take(sr, 10.0, Some(f))], sr);
            let h = a.hum.unwrap_or_else(|| panic!("no hum found at {f} Hz"));
            assert!((h.f0 - f).abs() < 0.15, "{f} Hz read as {}", h.f0);
            assert!(h.harmonics.contains(&1) && h.harmonics.contains(&3), "{:?}", h.harmonics);
        }
    }

    #[test]
    fn a_bass_note_that_comes_and_goes_is_not_hum() {
        let sr = 48_000;
        let len = sr as usize * 10;
        let mut x = noise(len, 3, 0.002);
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            // G1 for a second, then other notes
            let f = if t < 1.0 { 49.0 } else { [55.0, 65.4, 73.4][(t as usize) % 3] };
            *v += 0.2 * (std::f32::consts::TAU * f * t).sin();
        }
        assert!(detect_hum(&x, sr).is_none());
    }

    #[test]
    fn digital_silence_is_not_the_noise_floor() {
        let sr = 48_000;
        let mut x = take(sr, 6.0, None);
        // a muted second in the middle
        x[sr as usize * 2..sr as usize * 3].fill(0.0);
        let a = analyze(&[x], sr);
        assert!((a.noise_db + 55.2).abs() < 2.0, "noise {}", a.noise_db);
    }

    #[test]
    fn opposite_polarity_stereo_hum_is_still_detected() {
        let sr = 48_000;
        let left = take(sr, 6.0, Some(50.0));
        let right: Vec<f32> = left.iter().map(|v| -*v).collect();
        let a = analyze(&[left, right], sr);
        let h = a.hum.expect("opposite-polarity stereo hum should still be detected");
        assert!((h.f0 - 50.0).abs() < 0.5, "got {}", h.f0);
    }
}
