//! Offline short-time Fourier transform of a whole take: sqrt-Hann analysis and synthesis
//! windows, 75 % overlap, so analysis followed by synthesis gives the input back exactly
//! (no delay). Frame `t` starts at sample `t * hop - (n - hop)`, so every sample is under
//! exactly four windows, the first and last ones included.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// FFT size for a sample rate: about 43 ms, like the live Denoise effect.
pub fn fft_size(sr: u32) -> usize {
    if sr > 64_000 {
        4096
    } else {
        2048
    }
}

pub struct Stft {
    pub n: usize,
    pub hop: usize,
    pub bins: usize,
    win: Vec<f32>,
    /// Scales the spectra [`Stft::analyze`] returns.
    ascale: f32,
    /// Scales what [`Stft::synthesize`] overlap-adds.
    snorm: f32,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

impl Stft {
    pub fn new(n: usize) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        // periodic sqrt-Hann: sums to a constant at hop n/4 once squared
        let win = (0..n).map(|i| (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).sqrt()).collect();
        let hop = n / 4;
        // sqrt-Hann twice is Hann, which sums to n/(2·hop) = 2 at 75 % overlap; realfft's
        // inverse is unnormalised (× n)
        let snorm = 2.0 * hop as f32 / (n as f32 * n as f32);
        Self { n, hop, bins: n / 2 + 1, win, ascale: 1.0, snorm, fwd: planner.plan_fft_forward(n), inv: planner.plan_fft_inverse(n) }
    }

    /// DeepFilterNet's transform: a Vorbis window at 50 % overlap, the spectra scaled by
    /// `2·hop/n²` (libDF's `wnorm`), which its networks were trained on.
    pub fn vorbis(n: usize) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let h = n / 2;
        let win = (0..n)
            .map(|i| {
                let s = (0.5 * std::f64::consts::PI * (i as f64 + 0.5) / h as f64).sin();
                (0.5 * std::f64::consts::PI * s * s).sin() as f32
            })
            .collect();
        let ascale = 2.0 * h as f32 / (n as f32 * n as f32);
        Self { n, hop: h, bins: n / 2 + 1, win, ascale, snorm: 1.0, fwd: planner.plan_fft_forward(n), inv: planner.plan_fft_inverse(n) }
    }

    /// Frames covering `len` samples.
    pub fn frames(&self, len: usize) -> usize {
        (len + self.n - self.hop).div_ceil(self.hop)
    }

    /// The first sample frame `t` covers (negative before the take starts).
    pub fn start(&self, t: usize) -> isize {
        (t * self.hop) as isize - (self.n - self.hop) as isize
    }

    /// The spectrum of every frame, `bins` values per frame.
    pub fn analyze(&self, x: &[f32]) -> Vec<Complex32> {
        let frames = self.frames(x.len());
        let mut out = vec![Complex32::default(); frames * self.bins];
        let mut buf = self.fwd.make_input_vec();
        let mut scratch = self.fwd.make_scratch_vec();
        for t in 0..frames {
            let spec = &mut out[t * self.bins..(t + 1) * self.bins];
            self.analyze_frame(x, t, &mut buf, spec, &mut scratch);
        }
        out
    }

    /// Computes a single STFT frame `t` into `spec` using caller-supplied scratch buffers.
    pub fn analyze_frame(&self, x: &[f32], t: usize, buf: &mut [f32], spec: &mut [Complex32], scratch: &mut [Complex32]) {
        let start = self.start(t);
        for (i, b) in buf.iter_mut().enumerate() {
            let j = start + i as isize;
            *b = if j >= 0 && (j as usize) < x.len() { x[j as usize] * self.win[i] } else { 0.0 };
        }
        let _ = self.fwd.process_with_scratch(buf, spec, scratch);
        if self.ascale != 1.0 {
            spec.iter_mut().for_each(|c| *c *= self.ascale);
        }
    }

    pub fn make_fwd_scratch(&self) -> (Vec<f32>, Vec<Complex32>, Vec<Complex32>) {
        (self.fwd.make_input_vec(), vec![Complex32::default(); self.bins], self.fwd.make_scratch_vec())
    }

    /// Overlap-adds `spec` (as made by [`Stft::analyze`]) back into `len` samples.
    pub fn synthesize(&self, spec: &[Complex32], len: usize) -> Vec<f32> {
        let frames = spec.len() / self.bins;
        let mut out = vec![0f32; len];
        let mut buf = self.inv.make_output_vec();
        let mut tmp = vec![Complex32::default(); self.bins];
        let mut scratch = self.inv.make_scratch_vec();
        let norm = self.snorm;
        for t in 0..frames {
            tmp.copy_from_slice(&spec[t * self.bins..(t + 1) * self.bins]);
            // a real signal's DC and Nyquist bins are real; rounding may leave a tiny imaginary part
            tmp[0].im = 0.0;
            tmp[self.bins - 1].im = 0.0;
            let _ = self.inv.process_with_scratch(&mut tmp, &mut buf, &mut scratch);
            let start = self.start(t);
            for (i, &v) in buf.iter().enumerate() {
                let j = start + i as isize;
                if j >= 0 && (j as usize) < len {
                    out[j as usize] += v * self.win[i] * norm;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_then_synthesis_gives_the_input_back_in_place() {
        let s = Stft::new(2048);
        let x: Vec<f32> = (0..20_000).map(|i| ((i as f32 * 0.013).sin() + (i as f32 * 0.31).cos() * 0.3) * 0.5).collect();
        let y = s.synthesize(&s.analyze(&x), x.len());
        let err = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-4, "max error {err}");
        let v = Stft::vorbis(960);
        let y = v.synthesize(&v.analyze(&x), x.len());
        let err = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-4, "vorbis max error {err}");
    }
}
