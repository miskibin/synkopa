//! A two-tap splice pitch shifter: two read heads half a cycle apart sweep through a short delay
//! line faster (pitch up) or slower (pitch down) than it is written, each faded in and out with a
//! sine-squared window so the splices never click. The two windows always add up to one.
//!
//! It is the simple, cheap kind: right for effects that move the whole sound (Build's Pitch
//! glide, risers, octave tricks), not for clean vocal tuning. Its delay averages half a window
//! (about 20 ms). The line is sized in `prepare`; `tick` never allocates.

use super::super::flush;

/// Window length, seconds.
pub const WINDOW_S: f32 = 0.04;

#[derive(Clone, Debug, Default)]
pub struct PitchShifter {
    buf: Vec<[f32; 2]>,
    mask: usize,
    /// window, samples
    w: f32,
    wpos: usize,
    /// 0..1: where head A is in its sweep (head B is half a cycle on)
    phase: f32,
}

impl PitchShifter {
    /// Sizes the delay line for `sr` (the only allocation).
    pub fn prepare(&mut self, sr: f32) {
        let w = (WINDOW_S * sr.max(1.0)).max(64.0);
        let size = (w as usize + 8).next_power_of_two();
        self.buf = vec![[0.0; 2]; size];
        self.mask = size - 1;
        self.w = w;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = [0.0; 2]);
        self.wpos = 0;
        self.phase = 0.0;
    }

    /// Average delay of the shifted sound, samples.
    pub fn delay_samples(&self) -> f32 {
        0.5 * self.w + 1.0
    }

    #[inline]
    fn read(&self, d: f32) -> [f32; 2] {
        let pos = self.wpos as f32 + self.buf.len() as f32 - d;
        let i = pos.floor();
        let f = pos - i;
        let a = self.buf[i as usize & self.mask];
        let b = self.buf[(i as usize + 1) & self.mask];
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }

    /// One stereo frame in, shifted by `ratio` (2 = an octave up, 1 = unchanged in pitch).
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], ratio: f32) -> [f32; 2] {
        if self.buf.is_empty() {
            return x;
        }
        self.buf[self.wpos] = x;
        // the heads read `ratio` samples per written sample: their delay shrinks by ratio - 1
        self.phase += (ratio - 1.0) / self.w;
        self.phase -= self.phase.floor();
        let mut y = [0.0; 2];
        for k in 0..2 {
            let p = (self.phase + 0.5 * k as f32).fract();
            // the delay runs from a full window down to one sample (pitch up), or back (down)
            let d = 1.0 + (1.0 - p) * self.w;
            let s = (std::f32::consts::PI * p).sin();
            let g = s * s;
            let r = self.read(d);
            y[0] += r[0] * g;
            y[1] += r[1] * g;
        }
        self.wpos = (self.wpos + 1) & self.mask;
        [flush(y[0]), flush(y[1])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Amplitude of frequency `f` in `x`, by a single-bin DFT.
    fn amp_at(x: &[f32], f: f32, sr: f32) -> f32 {
        let (mut re, mut im) = (0f64, 0f64);
        for (k, v) in x.iter().enumerate() {
            let ph = std::f64::consts::TAU * f as f64 * k as f64 / sr as f64;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn an_octave_up_doubles_the_pitch_and_keeps_the_level() {
        let sr = 48_000.0;
        for (ratio, want) in [(1.0f32, 220.0f32), (2.0, 440.0), (2f32.powf(7.0 / 12.0), 220.0 * 2f32.powf(7.0 / 12.0))] {
            let mut ps = PitchShifter::default();
            ps.prepare(sr);
            let out: Vec<f32> =
                (0..48_000).map(|i| ps.tick([(std::f32::consts::TAU * 220.0 * i as f32 / sr).sin() * 0.5; 2], ratio)[0]).collect();
            let tail = &out[24_000..];
            // the sound moves to the new pitch (a splice shifter spreads it over lines the window
            // rate, 25 Hz, apart around it); little is left at the old one
            let band = |lo: f32, hi: f32| (lo as i32..=hi as i32).map(|f| amp_at(tail, f as f32, sr)).fold(0f32, f32::max);
            let new = band(want * 0.92, want * 1.08);
            assert!(new > 0.15, "ratio {ratio}: {new} near {want} Hz");
            if ratio > 1.0 {
                let old = band(210.0, 230.0);
                assert!(old < 0.3 * new, "ratio {ratio}: {old} left near 220 Hz, {new} near {want}");
            }
            let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
            assert!(rms > 0.25 && rms < 0.45, "ratio {ratio}: rms {rms}");
            assert!(tail.iter().all(|v| v.abs() <= 0.75), "no overshoot");
        }
    }
}
