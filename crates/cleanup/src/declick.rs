//! Clicks, pops and mouth clicks (Vaseghi & Rayner 1990; Godsill & Rayner, *Digital Audio
//! Restoration*, 1998).
//!
//! **Detection.** Audio is predictable from its recent past: a linear-prediction (AR) model fitted
//! to every 20 ms leaves a small residual on music and speech, and a spike where a click breaks
//! the waveform. The residual is read on the signal above 700 Hz (where clicks live and voiced
//! harmonics are weak) and compared with its own local spread (median absolute deviation), so a
//! loud passage needs a louder click. A spike counts only when it is short (at most 4 ms) and the
//! level right after it is back to the level before it: a drum hit, a plosive or a plucked note
//! also spikes the residual, but what follows it stays loud.
//!
//! **Repair.** The damaged samples are rebuilt by least-squares AR interpolation (LSAR): the
//! values that make the prediction error over the gap and its surroundings as small as possible,
//! with an AR model fitted to the clean audio around it. Nearly transparent up to a few ms.

use std::ops::Range;

/// AR order of the detector.
const P_DETECT: usize = 24;
/// AR order of the interpolation.
const P_REPAIR: usize = 32;
/// The longest damage that is still a click, ms.
const MAX_MS: f32 = 4.0;
/// High-pass of the detection signal, Hz.
const DETECT_HP: f32 = 700.0;

/// The residual threshold, in local spreads, at `amount`: more amount finds fainter clicks.
fn threshold(amount: f32) -> f32 {
    11.0 - 5.0 * amount.clamp(0.0, 1.0)
}

/// The damaged stretches of `x` (sample ranges), in order.
pub fn detect(x: &[f32], sr: u32, amount: f32) -> Vec<Range<usize>> {
    let len = x.len();
    let frame = ((sr as f32 * 0.02) as usize).max(4 * P_DETECT);
    let hop = frame / 2;
    if len < frame {
        return Vec::new();
    }
    let d = preemphasis(x, sr, DETECT_HP);
    // residual: each sample predicted forward and backward by the frame's AR model.
    // Taking min(|fwd|, |bwd|) cancels the P_DETECT-sample pre/post ringing around clicks,
    // while `mad` is measured on |fwd| so the Gaussian scale factor 1.4826 remains exact.
    let mut e = vec![0f32; len];
    let mut efwd = vec![0f32; len];
    let win: Vec<f32> = (0..frame).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / frame as f32).cos()).collect();
    let mut buf = vec![0f64; frame];
    let mut abs_tmp = vec![0f32; frame];
    let mut start = 0usize;
    loop {
        let fs = start.min(len - frame);
        // Winsorize clicks out of the AR-estimation buffer so a loud click doesn't corrupt its own frame's model.
        for (a, &x) in abs_tmp.iter_mut().zip(&d[fs..fs + frame]) {
            *a = x.abs();
        }
        let mid = frame / 2;
        let scale = *abs_tmp.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1 * 1.4826;
        let clip = (4.0 * scale).max(1e-5);
        for i in 0..frame {
            buf[i] = f64::from(d[fs + i].clamp(-clip, clip) * win[i]);
        }
        let a = levinson(&autocorr(&buf, P_DETECT), P_DETECT);
        // the middle half of the frame (the whole of it at the edges of the take)
        let lo = if fs == 0 { 0 } else { fs + hop / 2 };
        let hi = if fs + frame >= len { len } else { fs + hop / 2 + hop };
        for n in lo.max(P_DETECT)..hi.min(len.saturating_sub(P_DETECT)) {
            let mut fwd = f64::from(d[n]);
            let mut bwd = f64::from(d[n]);
            for k in 1..=P_DETECT {
                fwd += a[k] * f64::from(d[n - k]);
                bwd += a[k] * f64::from(d[n + k]);
            }
            efwd[n] = fwd.abs() as f32;
            e[n] = (fwd.abs().min(bwd.abs())) as f32;
        }
        if fs + frame >= len {
            break;
        }
        start += hop;
    }
    // local spread of the residual: a robust scale per 10 ms block, the largest of its neighbours
    let block = (sr as usize / 100).max(64);
    let blocks = len.div_ceil(block);
    let mut mad: Vec<f32> = (0..blocks)
        .map(|b| {
            let mut v: Vec<f32> = efwd[b * block..((b + 1) * block).min(len)].to_vec();
            let m = v.len() / 2;
            *v.select_nth_unstable_by(m, |a, b| a.total_cmp(b)).1 * 1.4826
        })
        .collect();
    let raw = mad.clone();
    for b in 0..blocks {
        mad[b] = raw[b.saturating_sub(1)].max(raw[b]).max(raw[(b + 1).min(blocks - 1)]).max(1e-6);
    }
    let k = threshold(amount);
    let max_len = (MAX_MS * sr as f32 / 1000.0) as usize;
    let near = (sr as usize / 100).max(P_DETECT * 4);
    let merge = P_DETECT;
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut n = 0;
    while n < len {
        if e[n].abs() <= k * mad[n / block] {
            n += 1;
            continue;
        }
        // one event: flagged samples no more than `merge` apart
        let first = n;
        let mut last = n;
        let mut m = n + 1;
        while m < len && m <= last + merge {
            if e[m].abs() > k * mad[m / block] {
                last = m;
            }
            m += 1;
        }
        n = m;
        let s = first.saturating_sub(2);
        let t = (last + 4).min(len);
        if t - s > max_len || s < near || t + near > len {
            continue;
        }
        // an onset stays loud after the spike; a click does not
        let energy = |r: Range<usize>| d[r.clone()].iter().map(|v| v * v).sum::<f32>() / r.len().max(1) as f32;
        let before = energy(s - near..s);
        let after = energy(t + near / 4..t + near);
        if after > 4.0 * before.max(1e-12) {
            continue;
        }
        out.push(s..t);
    }
    out
}

/// Finds the clicks in `x` and rebuilds them (in place).
pub fn repair(x: &mut [f32], sr: u32, amount: f32) -> usize {
    let found = detect(x, sr, amount);
    for r in &found {
        interpolate(x, r.clone(), P_REPAIR);
    }
    found.len()
}

/// Rebuilds `x[gap]` by least-squares AR interpolation of order `p`.
pub fn interpolate(x: &mut [f32], gap: Range<usize>, p: usize) {
    let m = gap.len();
    if m == 0 {
        return;
    }
    // scale the AR order with longer gaps so it can span a full pitch period (Godsill & Rayner)
    let p = p.max(2 * m).min(256);
    // the AR model of the clean audio on both sides
    let ctx = (4 * p).max(4 * m);
    let left = &x[gap.start.saturating_sub(ctx)..gap.start];
    let right = &x[gap.end..(gap.end + ctx).min(x.len())];
    let p = p.min(left.len().min(right.len()).saturating_sub(1));
    if p < 4 {
        return;
    }
    let a = burg_ar(&[left, right], p);
    // prediction error e[n] = Σₖ a[k]·x[n−k] (a[0] = 1) for n in gap.start .. gap.end + p:
    // e = A_u·x_u + y, where y is the part from the known samples
    let s = gap.start;
    let span = m + p;
    let mut y = vec![0f64; span];
    for (j, yj) in y.iter_mut().enumerate() {
        let n = s + j;
        for (k, &ak) in a.iter().enumerate() {
            if k > n {
                break;
            }
            let idx = n - k;
            if !gap.contains(&idx) && idx < x.len() {
                *yj += ak * f64::from(x[idx]);
            }
        }
    }
    // normal equations: (A_uᵀA_u)·x_u = −A_uᵀ·y; A_uᵀA_u is Toeplitz from the autocorrelation of a
    let ra: Vec<f64> = (0..m).map(|l| (0..=p).filter(|&i| i + l <= p).map(|i| a[i] * a[i + l]).sum()).collect();
    let mut g = vec![0f64; m * m];
    for i in 0..m {
        for j in 0..m {
            g[i * m + j] = ra[i.abs_diff(j)];
        }
    }
    let rhs: Vec<f64> = (0..m)
        .map(|i| {
            // column i of A_u: a[n − (s + i)] at row n − s
            -(0..=p).map(|k| a[k] * y[i + k]).sum::<f64>()
        })
        .collect();
    if let Some(sol) = cholesky_solve(&mut g, rhs, m) {
        for (i, v) in sol.into_iter().enumerate() {
            x[s + i] = v as f32;
        }
    }
}

/// Burg AR estimator of order `p` fitted jointly to clean `segments`, returning `a` (`a[0] = 1`).
fn burg_ar(segments: &[&[f32]], p: usize) -> Vec<f64> {
    let mut f: Vec<Vec<f64>> = segments.iter().map(|s| s.iter().map(|&v| f64::from(v)).collect()).collect();
    let mut b = f.clone();
    let mut a = vec![0f64; p + 1];
    a[0] = 1.0;
    let mut tmp = vec![0f64; p + 1];
    let total_energy: f64 = f.iter().flat_map(|s| s.iter()).map(|v| v * v).sum();
    if total_energy <= 0.0 {
        return a;
    }
    let reg = 1e-12 * total_energy;
    for m in 1..=p {
        let (mut num, mut den) = (0f64, reg);
        for (fs, bs) in f.iter().zip(&b) {
            for i in m..fs.len() {
                num += fs[i] * bs[i - 1];
                den += fs[i] * fs[i] + bs[i - 1] * bs[i - 1];
            }
        }
        if den <= reg {
            break;
        }
        let k = (-2.0 * num / den).clamp(-0.9999, 0.9999);
        tmp[..=m].copy_from_slice(&a[..=m]);
        for j in 1..m {
            a[j] = tmp[j] + k * tmp[m - j];
        }
        a[m] = k;
        for (fs, bs) in f.iter_mut().zip(&mut b) {
            for i in (m..fs.len()).rev() {
                let fi = fs[i];
                let bi = bs[i - 1];
                fs[i] = fi + k * bi;
                bs[i] = bi + k * fi;
            }
        }
    }
    a
}

/// Autocorrelation lags 0..=p.
fn autocorr(x: &[f64], p: usize) -> Vec<f64> {
    (0..=p).map(|l| x.iter().zip(x.iter().skip(l)).map(|(a, b)| a * b).sum()).collect()
}

/// Levinson–Durbin: the prediction-error filter `a` (a[0] = 1) of order `p`.
fn levinson(r: &[f64], p: usize) -> Vec<f64> {
    let mut a = vec![0f64; p + 1];
    a[0] = 1.0;
    let mut err = r[0];
    if err <= 0.0 {
        return a;
    }
    let mut tmp = vec![0f64; p + 1];
    for i in 1..=p {
        let mut acc = r[i];
        for j in 1..i {
            acc += a[j] * r[i - j];
        }
        let k = -acc / err;
        tmp[..=i].copy_from_slice(&a[..=i]);
        for j in 1..i {
            a[j] = tmp[j] + k * tmp[i - j];
        }
        a[i] = k;
        err *= 1.0 - k * k;
        if err <= 1e-12 * r[0] {
            break;
        }
    }
    a
}

/// Solves `g·x = b` for symmetric positive-definite `g` (m×m, overwritten).
fn cholesky_solve(g: &mut [f64], mut b: Vec<f64>, m: usize) -> Option<Vec<f64>> {
    for j in 0..m {
        let mut d = g[j * m + j];
        for k in 0..j {
            d -= g[j * m + k] * g[j * m + k];
        }
        if d <= 0.0 {
            return None;
        }
        let d = d.sqrt();
        g[j * m + j] = d;
        for i in j + 1..m {
            let mut s = g[i * m + j];
            for k in 0..j {
                s -= g[i * m + k] * g[j * m + k];
            }
            g[i * m + j] = s / d;
        }
    }
    for i in 0..m {
        let mut s = b[i];
        for k in 0..i {
            s -= g[i * m + k] * b[k];
        }
        b[i] = s / g[i * m + i];
    }
    for i in (0..m).rev() {
        let mut s = b[i];
        for k in i + 1..m {
            s -= g[k * m + i] * b[k];
        }
        b[i] = s / g[i * m + i];
    }
    Some(b)
}

/// First-order FIR pre-emphasis (zero IIR ringing around sharp clicks).
fn preemphasis(x: &[f32], sr: u32, hz: f32) -> Vec<f32> {
    let a = (-std::f32::consts::TAU * hz / sr as f32).exp();
    let mut v = vec![0f32; x.len()];
    for i in 1..x.len() {
        v[i] = x[i] - a * x[i - 1];
    }
    v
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

    /// A voiced, vowel-like signal (harmonics of a gliding pitch) over a little noise.
    fn voice(sr: u32, secs: f32) -> Vec<f32> {
        let n = (sr as f32 * secs) as usize;
        let hiss = noise(n, 11, 0.002);
        let mut ph = 0f32;
        (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                ph += (180.0 + 30.0 * (t * 2.0).sin()) / sr as f32;
                let v: f32 = (1..14).map(|k| (std::f32::consts::TAU * ph * k as f32).sin() / (k * k) as f32).sum();
                0.3 * v * (0.6 + 0.4 * (t * 3.1).sin()) + hiss[i]
            })
            .collect()
    }

    /// Clicks of 1–60 samples at known places; returns where.
    fn add_clicks(x: &mut [f32], sr: u32) -> Vec<usize> {
        let mut at = Vec::new();
        let mut s = 99u32;
        let mut pos = sr as usize / 4;
        while pos + 200 < x.len() - sr as usize / 4 {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let len = 1 + (s >> 26) as usize; // 1..64
            let amp = 0.15 + 0.3 * ((s >> 8) & 0xff) as f32 / 255.0;
            for j in 0..len {
                let sign = if (s >> (j & 31)) & 1 == 0 { 1.0 } else { -1.0 };
                x[pos + j] += sign * amp * (1.0 - j as f32 / len as f32);
            }
            at.push(pos);
            pos += sr as usize / 7 + (s as usize % 997);
        }
        at
    }

    #[test]
    fn finds_injected_clicks_and_little_else() {
        let sr = 48_000;
        let mut x = voice(sr, 8.0);
        let at = add_clicks(&mut x, sr);
        let found = detect(&x, sr, 0.5);
        let hit = |p: usize| found.iter().any(|r| r.start <= p + 4 && p < r.end + 4);
        let recall = at.iter().filter(|&&p| hit(p)).count() as f32 / at.len() as f32;
        let true_pos = found.iter().filter(|r| at.iter().any(|&p| r.start <= p + 70 && p < r.end + 4)).count();
        let precision = true_pos as f32 / found.len().max(1) as f32;
        assert!(recall >= 0.85, "recall {recall} ({} of {})", at.len(), found.len());
        assert!(precision >= 0.9, "precision {precision}");
    }

    #[test]
    fn a_clean_voice_and_drum_hits_are_left_alone() {
        let sr = 44_100;
        let mut x = voice(sr, 6.0);
        // decaying noise bursts every half second: hi-hats and snares
        let burst = noise(sr as usize / 5, 5, 0.6);
        for start in (sr as usize / 2..x.len() - sr as usize / 4).step_by(sr as usize / 2) {
            for (j, b) in burst.iter().enumerate() {
                x[start + j] += b * (-(j as f32) / (sr as f32 * 0.03)).exp();
            }
        }
        let found = detect(&x, sr, 0.5);
        assert!(found.len() <= 1, "{} false clicks: {:?}", found.len(), &found[..found.len().min(5)]);
    }

    #[test]
    fn interpolation_rebuilds_a_gap_closely() {
        let sr = 48_000;
        let clean = voice(sr, 1.0);
        for len in [8usize, 40, 120] {
            let mut x = clean.clone();
            let gap = 20_000..20_000 + len;
            for v in &mut x[gap.clone()] {
                *v = 0.9;
            }
            interpolate(&mut x, gap.clone(), P_REPAIR);
            let err: f32 = gap.clone().map(|i| (x[i] - clean[i]).powi(2)).sum::<f32>();
            let sig: f32 = gap.clone().map(|i| clean[i].powi(2)).sum::<f32>();
            let snr = 10.0 * (sig / err.max(1e-12)).log10();
            assert!(snr > 15.0, "{len}-sample gap rebuilt at {snr} dB");
        }
    }

    #[test]
    fn repair_removes_most_of_the_clicks_energy() {
        let sr = 48_000;
        let clean = voice(sr, 4.0);
        let mut x = clean.clone();
        add_clicks(&mut x, sr);
        let before: f32 = x.iter().zip(&clean).map(|(a, b)| (a - b).powi(2)).sum();
        repair(&mut x, sr, 0.5);
        let after: f32 = x.iter().zip(&clean).map(|(a, b)| (a - b).powi(2)).sum();
        assert!(after < before * 0.05, "error energy {before} → {after}");
    }
}
