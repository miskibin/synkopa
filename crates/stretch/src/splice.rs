//! For small timing corrections, crossfades between matching waveform
//! periods keep the attack and decay on both sides sample-for-sample intact.
//! Uncorrelated or heavily stretched segments keep the spectral render.
use crate::WarpAnchor;

struct Splice {
    input: usize,
    output: usize,
    end: usize,
    delta: isize,
    join: Option<usize>,
}

// Zero slope at each end avoids a sudden change in the waveform derivative
// when switching between the two recordings or between dry and spectral audio.
fn smooth_fade(frame: usize, duration: usize) -> f32 {
    let t = frame.min(duration) as f32 / duration as f32;
    t * t * (3.0 - 2.0 * t)
}

/// A timing edit can end on a nonzero sample (e.g. a held vowel). The
/// timeline declicks trims, but the ends of a whole source also meet silence.
/// Treat those two exposed edges only, never individual warp pins.
pub(super) fn soften_cut_edges(out: &mut [f32], sr: u32) {
    let frames = out.len() / 2;
    let ramp = (sr as usize * 4 / 1000).min(frames / 2);
    if ramp == 0 {
        return;
    }
    let cut = |i: usize| out[2 * i].abs().max(out[2 * i + 1].abs()) > 1e-5;
    let (head, tail) = (cut(0), cut(frames - 1));
    for i in 0..ramp {
        let gain = smooth_fade(i, ramp);
        for ch in 0..2 {
            if head {
                out[2 * i + ch] *= gain;
            }
            if tail {
                out[2 * (frames - 1 - i) + ch] *= gain;
            }
        }
    }
}

fn plan(input: &[f32], sr: u32, pair: &[WarpAnchor], fade: usize) -> Option<Splice> {
    let start = pair[0].at.round() as usize;
    let stop = pair[1].at.round() as usize;
    let output = pair[0].to.round() as usize;
    let end = pair[1].to.round() as usize;
    let n = end - output;
    if stop > input.len() / 2 || n == 0 {
        return None;
    }
    let delta = (stop - start) as isize - n as isize;
    let mut splice = Splice { input: start, output, end, delta, join: Some(0) };
    if delta == 0 {
        return Some(splice);
    }
    if delta.unsigned_abs() > (sr as usize * 75 / 1000).min(n / 3) {
        return None;
    }
    // At less than two cents of speed change, following the original waveform
    // avoids a spectral transition for a correction of a few samples.
    if delta.unsigned_abs() as f64 <= n as f64 * 0.001 {
        splice.join = None;
        return Some(splice);
    }
    // Both windows must fit between pins, including an untouched attack on
    // either side. Search the stereo waveform jointly to keep the image stable.
    let margin = fade + delta.unsigned_abs();
    let last = n.checked_sub(margin + fade)?;
    let mut best = 0.0;
    let stride = (sr as usize / 1000).max(n.div_ceil(1024));
    for pos in (margin..=last).step_by(stride) {
        let a = 2 * (start + pos);
        let b = 2 * (start + pos).checked_add_signed(delta)?;
        let (mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0);
        // Score at about 8 kHz per channel. Loudness mismatch penalizes a
        // candidate too, so a fading tail cannot be spliced onto a loud attack.
        for i in (0..fade).step_by((sr as usize / 8000).max(1)) {
            for ch in 0..2 {
                let x = input[a + 2 * i + ch];
                let y = input[b + 2 * i + ch];
                aa += x * x;
                bb += y * y;
                ab += x * y;
            }
        }
        let score = if aa + bb < 1e-10 { 1.0 } else { 2.0 * ab / (aa + bb) };
        if score > best && score >= 0.92 {
            // A glottal pulse or a consonant can fall between the coarse
            // samples. Check the full-band slopes before accepting the join:
            // mixing two mismatched sharp edges produces a little double hit.
            if !matching_attacks(&input[a..a + 2 * fade], &input[b..b + 2 * fade]) {
                continue;
            }
            // Matching silence on either side of a hit must not erase (or
            // repeat) that hit. Check the intervening energy in short blocks.
            let block = (sr as usize / 1000).max(1);
            let power = (aa + bb) / (4 * fade.div_ceil((sr as usize / 8000).max(1))) as f32;
            let middle = &input[a.min(b)..a.max(b)];
            if middle.chunks(2 * block).any(|chunk| {
                let mean = chunk.iter().map(|x| x * x).sum::<f32>() / chunk.len() as f32;
                mean > 4.0 * power + 1e-8
            }) {
                continue;
            }
            best = score;
            splice.join = Some(pos);
            if best >= 0.999 {
                break;
            }
        }
    }
    (best >= 0.92).then_some(splice)
}

fn matching_attacks(a: &[f32], b: &[f32]) -> bool {
    let mut power = 0.0;
    let mut residual = 0.0;
    let mut peak: f32 = 0.0;
    for i in 2..a.len() {
        let da = a[i] - a[i - 2];
        let db = b[i] - b[i - 2];
        power += da * da + db * db;
        let difference = (da - db) * (da - db);
        residual += difference;
        peak = peak.max(difference);
    }
    // Both distributed phase disagreement and a single unmatched spike matter.
    // The absolute floor avoids rejecting equivalent near-silent windows.
    let n = a.len() as f32;
    residual <= 0.5 * power + 1e-8 * n && peak <= 16.0 * power / n + 1e-8
}

fn interpolated_frame(input: &[f32], frame: f64, ch: usize) -> f32 {
    let i = frame as usize;
    let last = input.len() / 2 - 1;
    let t = (frame - i as f64) as f32;
    let sample = |j: usize| input[2 * j.min(last) + ch];
    let (a, b, c, d) = (sample(i.saturating_sub(1)), sample(i), sample(i + 1), sample(i + 2));
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// A fixed edit length can fall between vocal periods. Try two smaller edits
/// whose lengths add up to the exact pin displacement. Each join must pass
/// the same waveform and transient checks as a single edit.
fn plan_span(input: &[f32], sr: u32, pair: &[WarpAnchor], fade: usize, spans: &mut Vec<Option<Splice>>) {
    if let Some(splice) = plan(input, sr, pair, fade) {
        spans.push(Some(splice));
        return;
    }
    let [a, b] = [pair[0], pair[1]];
    let len = b.to.round() - a.to.round();
    let delta = b.at.round() - a.at.round() - len;
    if len >= (8 * fade) as f64 && delta.abs() <= (sr as f64 * 0.075).min(len / 3.0) {
        let half = (len * 0.5).round();
        // Keep the search bounded even on long recordings.
        for fraction in [0.5, 0.25, 0.75, 0.375, 0.625, 0.125, 0.875] {
            let mid = WarpAnchor { at: a.at.round() + half + (fraction * delta).round(), to: a.to.round() + half };
            let Some(first) = plan(input, sr, &[a, mid], fade) else { continue };
            if let Some(second) = plan(input, sr, &[mid, b], fade) {
                spans.extend([Some(first), Some(second)]);
                return;
            }
        }
    }
    spans.push(None);
}
pub(super) fn preserve_waveform(input: &[f32], out: &mut [f32], sr: u32, anchors: &[WarpAnchor]) {
    let fade = (sr as usize * 12 / 1000).max(1);
    let mut spans = Vec::with_capacity(anchors.len());
    for pair in anchors.windows(2) {
        plan_span(input, sr, pair, fade, &mut spans);
    }
    for (i, span) in spans.iter().enumerate() {
        let Some(s) = span else { continue };
        let blend_in = i > 0 && spans[i - 1].is_none();
        let blend_out = i + 1 < spans.len() && spans[i + 1].is_none();
        let n = s.end - s.output;
        for pos in 0..n {
            let a = s.input + pos;
            let mix = smooth_fade(pos.saturating_sub(s.join.unwrap_or(0)), fade);
            let edge = (if blend_in { pos } else { fade }).min(if blend_out { n - 1 - pos } else { fade });
            let wet = smooth_fade(edge, fade);
            for ch in 0..2 {
                let sample = if s.join.is_none() {
                    let frame = a as f64 + pos as f64 * s.delta as f64 / n as f64;
                    interpolated_frame(input, frame, ch)
                } else if s.delta == 0 || mix == 0.0 {
                    input[2 * a + ch]
                } else {
                    let b = a.checked_add_signed(s.delta).unwrap();
                    let y = input[2 * b + ch];
                    if mix == 1.0 {
                        y
                    } else {
                        input[2 * a + ch] * (1.0 - mix) + y * mix
                    }
                };
                let dst = &mut out[2 * (s.output + pos) + ch];
                if sample.is_finite() {
                    *dst = if wet == 1.0 { sample } else { *dst + wet * (sample - *dst) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_different_periods_can_make_one_exact_edit() {
        let input: Vec<f32> = (0..4160)
            .flat_map(|i| {
                let period = if i < 2060 { 60 } else { 100 };
                let x = if i % period < period / 3 { 0.8 } else { -0.05 };
                [x, -x]
            })
            .collect();
        let pair = [WarpAnchor { at: 0.0, to: 0.0 }, WarpAnchor { at: 4160.0, to: 4000.0 }];
        let fade = 120;
        assert!(plan(&input, 10000, &pair, fade).is_none());
        let mut spans = Vec::new();
        plan_span(&input, 10000, &pair, fade, &mut spans);
        let edits: Vec<_> = spans.into_iter().map(|s| s.unwrap().delta).collect();
        assert_eq!(edits, [60, 100]);
    }

    #[test]
    fn tiny_corrections_follow_both_channels_through_the_last_sample() {
        for frames in [4001, 3999] {
            let input: Vec<f32> = (0..frames).flat_map(|i| [i as f32 * 0.001, -(i as f32) * 0.001]).collect();
            let pair = [WarpAnchor { at: 0.0, to: 0.0 }, WarpAnchor { at: frames as f64, to: 4000.0 }];
            let mut out = vec![0.0; 8000];
            preserve_waveform(&input, &mut out, 44100, &pair);
            for (i, sample) in out.as_chunks::<2>().0.iter().enumerate() {
                let expected = i as f32 * frames as f32 / 4000.0 * 0.001;
                assert!((sample[0] - expected).abs() < 0.00001);
                assert_eq!(sample[1], -sample[0]);
            }
        }
    }
    #[test]
    fn a_narrow_unmatched_pulse_rules_out_a_coarse_waveform_match() {
        let a = vec![0.1; 1024];
        let mut b = a.clone();
        b[133] += 0.09;
        assert!(!matching_attacks(&a, &b));
        assert!(matching_attacks(&b, &b));
    }

    #[test]
    fn cut_vowel_edges_meet_silence_without_changing_the_body_or_an_intact_attack() {
        for sr in [44_100, 48_000, 96_000] {
            let ramp = sr as usize * 4 / 1000;
            let frames = ramp * 8;
            let input: Vec<f32> = (0..frames)
                .flat_map(|i| {
                    let phase = i as f32 * 220.0 * std::f32::consts::TAU / sr as f32;
                    [phase.cos() * 0.3, phase.sin() * 0.2]
                })
                .collect();
            let mut out = input.clone();
            soften_cut_edges(&mut out, sr);
            assert_eq!(out[..2], [0.0; 2]);
            assert_eq!(out[2 * frames - 2..], [0.0; 2]);
            assert_eq!(out[2 * ramp..2 * (frames - ramp)], input[2 * ramp..2 * (frames - ramp)]);
            assert!(out[2].abs() < 0.001 && out[2 * frames - 4].abs() < 0.001);
            out[..2 * ramp].copy_from_slice(&input[..2 * ramp]);
            out[..2].fill(0.0);
            let intact = out.clone();
            soften_cut_edges(&mut out, sr);
            assert_eq!(out, intact);
        }
    }

    #[test]
    fn gentle_periodic_corrections_preserve_stereo_attacks_and_decay() {
        let sr = 48_000;
        let mut input: Vec<f32> = (0..24_000)
            .flat_map(|i| {
                let phase = (i % 240) as f32 * std::f32::consts::TAU / 240.0;
                [phase.sin(), phase.cos() * 0.6]
            })
            .collect();
        input[24_000] = 0.84;
        let anchors =
            [WarpAnchor { at: 0.0, to: 0.0 }, WarpAnchor { at: 12_000.0, to: 12_480.0 }, WarpAnchor { at: 24_000.0, to: 24_000.0 }];
        let mut out = vec![0.0; input.len()];
        preserve_waveform(&input, &mut out, sr, &anchors);
        assert_eq!(&out[2 * 12_480..2 * 12_500], &input[2 * 12_000..2 * 12_020]);
        assert_eq!(&out[47_000..], &input[47_000..]);
    }

    #[test]
    fn matching_quiet_windows_cannot_swallow_an_isolated_hit() {
        let input: Vec<f32> = (0..160).flat_map(|i| if i == 85 { [1.0, -0.5] } else { [0.0; 2] }).collect();
        let anchors = [WarpAnchor { at: 0.0, to: 0.0 }, WarpAnchor { at: 160.0, to: 130.0 }];
        let mut out = vec![0.0; 260];
        preserve_waveform(&input, &mut out, 1_000, &anchors);
        assert_eq!(out.iter().filter(|&&s| s == 1.0).count(), 1);
    }
}
