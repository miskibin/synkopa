//! For small timing corrections, a single crossfade between matching waveform
//! periods keeps the attack and decay on both sides sample-for-sample intact.
//! Uncorrelated or heavily stretched segments keep the spectral render.
use crate::WarpAnchor;

struct Splice {
    input: usize,
    output: usize,
    end: usize,
    delta: isize,
    join: usize,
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
    let mut splice = Splice { input: start, output, end, delta, join: 0 };
    if delta == 0 {
        return Some(splice);
    }
    if delta.unsigned_abs() > (sr as usize * 75 / 1000).min(n / 3) {
        return None;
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
            splice.join = pos;
            if best >= 0.999 {
                break;
            }
        }
    }
    (best >= 0.92).then_some(splice)
}

pub(super) fn preserve_waveform(input: &[f32], out: &mut [f32], sr: u32, anchors: &[WarpAnchor]) {
    let fade = (sr as usize * 12 / 1000).max(1);
    let spans: Vec<_> = anchors.windows(2).map(|p| plan(input, sr, p, fade)).collect();
    for (i, span) in spans.iter().enumerate() {
        let Some(s) = span else { continue };
        let blend_in = i > 0 && spans[i - 1].is_none();
        let blend_out = i + 1 < spans.len() && spans[i + 1].is_none();
        let n = s.end - s.output;
        for pos in 0..n {
            let a = s.input + pos;
            let mix = (pos.saturating_sub(s.join) as f32 / fade as f32).min(1.0);
            let edge = (if blend_in { pos } else { fade }).min(if blend_out { n - 1 - pos } else { fade });
            let wet = edge.min(fade) as f32 / fade as f32;
            for ch in 0..2 {
                let sample = if s.delta == 0 || mix == 0.0 {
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
