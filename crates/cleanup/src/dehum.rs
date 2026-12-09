//! Mains hum: narrow notches at the fundamental the analysis measured and at each harmonic that
//! stood out, run forwards and backwards so nothing is delayed or phase-shifted. Each notch is
//! about 1 Hz wide (a little wider up the series, where the mains' slow drift moves a harmonic
//! further): Brandt & Bitzer (AES 2012) measure comb filters that notch every harmonic up to
//! Nyquist cutting far more of the wanted signal than notches on the harmonics that are there.
//! A bass note a semitone off 50 Hz keeps its level.

use crate::analysis::Hum;

/// Removes `hum` from `x` (in place). `amount` 0..1 sets how much (all of it from 0.4 up).
pub fn remove(x: &mut [f32], sr: u32, hum: &Hum, amount: f32) {
    let depth = (amount / 0.4).clamp(0.0, 1.0);
    if depth == 0.0 || x.is_empty() {
        return;
    }
    // reflect 1.5 seconds either side, so the narrow filters' ringing starts and ends outside the take
    let pad = ((sr as f32 * 1.5) as usize).min(x.len() - 1);
    let mut v: Vec<f32> = Vec::with_capacity(x.len() + 2 * pad);
    v.extend((1..=pad).rev().map(|i| 2.0 * x[0] - x[i]));
    v.extend_from_slice(x);
    let last = x.len() - 1;
    v.extend((1..=pad).map(|i| 2.0 * x[last] - x[last - i]));
    let nyq = sr as f32 / 2.0;
    for &k in &hum.harmonics {
        let f = hum.f0 * k as f32;
        if f >= nyq * 0.95 {
            continue;
        }
        let bw = 0.7 + 0.12 * k as f32;
        notch(&mut v, sr, f, f / bw);
        v.reverse();
        notch(&mut v, sr, f, f / bw);
        v.reverse();
    }
    let n_len = x.len();
    for (o, n) in x.iter_mut().zip(&v[pad..pad + n_len]) {
        *o += depth * (n - *o);
    }
}

/// RBJ notch at `hz` with quality `q`, in place (64-bit state: a narrow notch at 50 Hz sits very
/// close to the unit circle).
fn notch(x: &mut [f32], sr: u32, hz: f32, q: f32) {
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
    let (sn, cs) = w.sin_cos();
    let alpha = sn / (2.0 * f64::from(q));
    let a0 = 1.0 + alpha;
    let (b0, b1, b2) = (1.0 / a0, -2.0 * cs / a0, 1.0 / a0);
    let (a1, a2) = (-2.0 * cs / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0f64, 0f64, 0f64, 0f64);
    for s in x.iter_mut() {
        let x0 = f64::from(*s);
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, x0, y1, y0);
        *s = y0 as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sr: u32, hz: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin()).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn removes_the_hum_and_keeps_what_is_beside_it() {
        let sr = 48_000;
        let n = sr as usize * 4;
        let hum: Vec<f32> = tone(sr, 50.0, 0.05, n).iter().zip(tone(sr, 150.0, 0.03, n)).map(|(a, b)| a + b).collect();
        // a voice-range tone and a bass note a semitone below the hum
        let keep: Vec<f32> = tone(sr, 440.0, 0.2, n).iter().zip(tone(sr, 46.25, 0.2, n)).map(|(a, b)| a + b).collect();
        let mut x: Vec<f32> = hum.iter().zip(&keep).map(|(a, b)| a + b).collect();
        remove(&mut x, sr, &Hum { f0: 50.0, harmonics: vec![1, 3], level_db: -25.0 }, 0.5);
        let mid = sr as usize..n - sr as usize;
        let left: Vec<f32> = x[mid.clone()].iter().zip(&keep[mid.clone()]).map(|(a, b)| a - b).collect();
        let reduction = 20.0 * (rms(&hum[mid.clone()]) / rms(&left)).log10();
        assert!(reduction > 20.0, "hum down {reduction} dB");
        // the kept tones lose less than 0.5 dB
        let kept = 20.0 * (rms(&x[mid.clone()]) / rms(&keep[mid])).log10();
        assert!(kept.abs() < 0.5, "kept tones moved {kept} dB");
    }

    #[test]
    fn nothing_moves_in_time() {
        let sr = 44_100;
        let mut x = vec![0f32; sr as usize];
        x[20_000] = 1.0;
        remove(&mut x, sr, &Hum { f0: 60.0, harmonics: vec![1, 2, 3], level_db: -40.0 }, 1.0);
        let peak = x.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert_eq!(peak, 20_000);
    }
}
