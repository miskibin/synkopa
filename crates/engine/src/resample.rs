//! Band-limited reading of a recording at a speed that may change on every sample: what sampler
//! and Synkopa Instruments voices play a transposed, bent or sliding note with.
//!
//! A windowed sinc whose cutoff follows the speed. Played faster than recorded, whatever would
//! pass Nyquist is filtered out before it can fold back into the audible band (on a slide a
//! folded partial moves *against* the note, a whistle); played slower, the images above the
//! recording's own band are suppressed. Four-point interpolation does neither.
//!
//! The kernels are tabulated by phase and, above unity speed, by cutoff ([`PER_OCTAVE`] steps);
//! both are interpolated, so a glide changes the filter without steps.

use std::sync::OnceLock;

use wide::f32x4;

/// Taps at unity speed and below; a faster speed needs that many times more.
const BASE: usize = 24;
/// Octaves of speed above unity the cutoff follows (8×); faster still keeps the last cutoff.
const OCTAVES: usize = 3;
const PER_OCTAVE: usize = 8;
/// Phases tabulated between two frames, at unity speed and in each octave above.
const PHASES: [usize; OCTAVES + 1] = [128, 128, 64, 32];
/// Middle of the transition band at unity speed, in cycles per frame, and the Kaiser window's β
/// (stop band about −65 dB): flat to about 0.37, stopped from about 0.53.
const CUTOFF: f64 = 0.45;
const BETA: f64 = 6.2;
/// At unity the whole band passes: on a whole frame this kernel is that frame alone, so a note
/// at its own pitch goes into a slide without its top octave's edge dropping out at once.
const OPEN: f64 = 0.5;
/// How far below unity the cutoff reaches [`CUTOFF`] (above, over the first step).
const EASE: f64 = 1.0 / PER_OCTAVE as f64;

/// The kernels between two neighbouring cutoffs. For each phase: `taps` weights of the first,
/// then `taps` of the second (only one when the cutoff no longer moves).
struct Step {
    taps: usize,
    phases: usize,
    rows: Vec<f32x4>,
}

struct Tables {
    /// Above unity, [`PER_OCTAVE`] an octave. The first starts from the whole band ([`OPEN`]).
    up: Vec<Step>,
    /// From unity down to 1 − [`EASE`], and everything slower.
    ease: Step,
    slow: Step,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1.0, 1.0, x * x / 4.0);
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

/// One kernel: `taps` weights for a point `x` (0..1) past frame `taps / 2 - 1`, for `speed` ≥ 1
/// and the cutoff `fc` (cycles per frame).
fn kernel(taps: usize, x: f64, speed: f64, fc: f64, out: &mut Vec<f32x4>) {
    let half = BASE as f64 / 2.0 * speed;
    let w: Vec<f64> = (0..taps)
        .map(|k| {
            let d = k as f64 - (taps / 2 - 1) as f64 - x;
            let r = d / half;
            if r.abs() >= 1.0 {
                return 0.0;
            }
            let p = std::f64::consts::TAU * fc * d;
            let sinc = if p.abs() < 1e-9 { 1.0 } else { p.sin() / p };
            sinc * bessel_i0(BETA * (1.0 - r * r).sqrt())
        })
        .collect();
    // unity gain at DC for every phase, so a held level has no ripple
    let sum: f64 = w.iter().sum();
    out.extend(w.as_chunks::<4>().0.iter().map(|w| f32x4::from(w.map(|v| (v / sum) as f32))));
}

impl Tables {
    fn new() -> Self {
        // (the cutoffs of an octave are evenly spaced in speed, which makes finding one free)
        let speed = |c: usize| (1 << (c / PER_OCTAVE)) as f64 * (1.0 + (c % PER_OCTAVE) as f64 / PER_OCTAVE as f64);
        let step = |taps: usize, phases: usize, kernels: &[(f64, f64)]| {
            let mut rows = Vec::with_capacity(taps / 4 * (phases + 1) * kernels.len());
            for p in 0..=phases {
                for (speed, fc) in kernels {
                    kernel(taps, p as f64 / phases as f64, *speed, *fc, &mut rows);
                }
            }
            Step { taps, phases, rows }
        };
        let at = |c: usize| (speed(c), if c == 0 { OPEN } else { CUTOFF / speed(c) });
        let up = (0..OCTAVES * PER_OCTAVE)
            .map(|c| {
                let taps = ((BASE as f64 * speed(c + 1)).ceil() as usize).next_multiple_of(8);
                step(taps, PHASES[1 + c / PER_OCTAVE], &[at(c), at(c + 1)])
            })
            .collect();
        Self { up, ease: step(BASE, PHASES[0], &[(1.0, OPEN), (1.0, CUTOFF)]), slow: step(BASE, PHASES[0], &[(1.0, CUTOFF)]) }
    }
}

impl Tables {
    /// Which cutoffs `speed` (not negative) lies between, and how far.
    #[inline]
    fn at(&self, speed: f64) -> (&Step, f32) {
        if speed > 1.0 {
            // the float's own exponent and mantissa
            let s = (speed as f32).clamp(1.0, (1 << OCTAVES) as f32 - 1e-3);
            let octave = (s.to_bits() >> 23) as usize - 127;
            let along = (s / (1 << octave) as f32 - 1.0) * PER_OCTAVE as f32;
            (&self.up[octave * PER_OCTAVE + along as usize], along.fract())
        } else if speed > 1.0 - EASE {
            (&self.ease, ((1.0 - speed) / EASE) as f32)
        } else {
            (&self.slow, 0.0)
        }
    }
}

static TABLES: OnceLock<Tables> = OnceLock::new();

/// Builds the kernels. Called when a voice pool is made, off the audio thread, so that reading
/// never does it.
pub fn prepare() {
    TABLES.get_or_init(Tables::new);
}

/// How the frames around a loop's seam follow each other, for a loop without a crossfade.
#[derive(Clone, Copy, Debug)]
pub struct Seam {
    /// First frame of the loop and one past its last.
    pub start: i64,
    pub end: i64,
    pub pingpong: bool,
    /// Which neighbours are the loop's own: past its end, and before its start.
    pub after: bool,
    pub before: bool,
}

impl Seam {
    fn map(&self, i: i64) -> i64 {
        let len = self.end - self.start;
        if len < 2 || !(self.after && i >= self.end || self.before && i < self.start) {
            return i;
        }
        let k = i - self.start;
        if self.pingpong {
            let k = k.rem_euclid(2 * (len - 1));
            self.start + k.min(2 * (len - 1) - k)
        } else {
            self.start + k.rem_euclid(len)
        }
    }
}

/// Interleaved frames to read from.
pub trait Frames {
    fn frames(&self) -> usize;
    /// Frame `i`, which exists.
    fn one(&self, i: usize) -> (f32, f32);
    /// The left and right sides of the four frames from `i` on, which all exist.
    fn four(&self, i: usize) -> (f32x4, f32x4);
    /// The samples of the `n` frames from `i` on, which all exist, as they are stored.
    fn run(&self, i: usize, n: usize) -> Run<'_>;
}

/// Consecutive frames as a recording stores them.
pub enum Run<'a> {
    /// Interleaved stereo.
    Stereo(&'a [f32]),
    /// Interleaved stereo and mono, 16-bit (full scale 32768).
    Stereo16(&'a [i16]),
    Mono16(&'a [i16]),
}

/// The left sides of four interleaved frames, and the right ones.
#[inline(always)]
pub fn sides(f: &[f32; 8]) -> (f32x4, f32x4) {
    (f32x4::from([f[0], f[2], f[4], f[6]]), f32x4::from([f[1], f[3], f[5], f[7]]))
}

/// The recording at frame `pos` (fractional) for a voice moving `speed` frames a sample.
/// Silent outside the recording; at unity speed on a whole frame, exactly that frame.
/// RT-safe: no allocation, at most `BASE << OCTAVES` frames read.
#[inline]
pub fn read<F: Frames>(src: &F, pos: f64, speed: f64, seam: Option<Seam>) -> (f32, f32) {
    let frames = src.frames();
    if !(pos >= 0.0 && pos < frames as f64) {
        return (0.0, 0.0);
    }
    let i = pos as usize;
    let x = (pos - i as f64) as f32;
    let speed = speed.abs();
    if x == 0.0 && speed == 1.0 {
        return src.one(i);
    }
    let (step, g) = TABLES.get_or_init(Tables::new).at(speed);
    let p = x * step.phases as f32;
    // (`x` can round up to 1 just short of a frame: the last row's end)
    let row = (p as usize).min(step.phases - 1);
    let blend = (f32x4::splat(p - row as f32), f32x4::splat(g));
    let first = i as i64 - (step.taps / 2 - 1) as i64;
    let last = first + step.taps as i64;
    if first >= 0 && last <= frames as i64 && seam.is_none_or(|s| !(s.after && last > s.end || s.before && first < s.start)) {
        #[cfg(target_arch = "x86_64")]
        if avx::available() {
            // SAFETY: the processor has AVX2 and FMA
            return unsafe { avx::convolve(step, row, (p - row as f32, g), src.run(first as usize, step.taps)) };
        }
        convolve(step, row, blend, |k| src.four(first as usize + k * 4))
    } else {
        at_an_edge(src, step, row, blend, first, seam)
    }
}

/// [`read`] at `pos`, `pos + speed`, … into `l` and `r`: the same samples, but what depends only on
/// the speed is found once. Returns the position after them. For a forward note whose speed does
/// not change. RT-safe.
pub fn read_run<F: Frames>(src: &F, mut pos: f64, speed: f64, l: &mut [f32], r: &mut [f32]) -> f64 {
    #[cfg(target_arch = "x86_64")]
    if speed > 0.0 && speed != 1.0 && avx::available() {
        let (step, g) = TABLES.get_or_init(Tables::new).at(speed);
        // the first and the last kernel lie inside the recording, with a frame to spare for the
        // rounding of the sum: so do those between
        let (before, n) = (step.taps as f64 / 2.0, l.len().min(r.len()));
        if pos >= before && pos + n as f64 * speed + before + 1.0 < src.frames() as f64 {
            // SAFETY: the processor has AVX2 and FMA
            return unsafe { avx::run(src, step, g, pos, speed, l, r) };
        }
    }
    for (l, r) in l.iter_mut().zip(r) {
        (*l, *r) = read(src, pos, speed, None);
        pos += speed;
    }
    pos
}

/// [`read`] where the kernel reaches over the recording's or the loop's ends.
#[cold]
fn at_an_edge<F: Frames>(src: &F, step: &Step, row: usize, blend: (f32x4, f32x4), first: i64, seam: Option<Seam>) -> (f32, f32) {
    convolve(step, row, blend, |k| {
        let (mut l, mut r) = ([0f32; 4], [0f32; 4]);
        for j in 0..4 {
            let at = first + (k * 4 + j) as i64;
            let at = seam.map_or(at, |s| s.map(at));
            if at >= 0 && at < src.frames() as i64 {
                (l[j], r[j]) = src.one(at as usize);
            }
        }
        (l.into(), r.into())
    })
}

/// The kernel at phase `row`, blended by `(f, g)` towards the next phase and the next cutoff,
/// over the frames `four` gives.
#[inline(always)]
fn convolve(step: &Step, row: usize, (f, g): (f32x4, f32x4), four: impl Fn(usize) -> (f32x4, f32x4)) -> (f32, f32) {
    let n = step.taps / 4;
    let (mut l, mut r) = (f32x4::ZERO, f32x4::ZERO);
    if step.rows.len() == n * (step.phases + 1) {
        let (a, b) = step.rows[row * n..(row + 2) * n].split_at(n);
        for (k, (a, b)) in a.iter().zip(b).enumerate() {
            let w = *a + (*b - *a) * f;
            let (x, y) = four(k);
            l += w * x;
            r += w * y;
        }
    } else {
        let (a, b) = step.rows[row * 2 * n..(row + 2) * 2 * n].split_at(2 * n);
        let ((a, a2), (b, b2)) = (a.split_at(n), b.split_at(n));
        for (k, ((a, a2), (b, b2))) in a.iter().zip(a2).zip(b.iter().zip(b2)).enumerate() {
            let (lo, hi) = (*a + (*b - *a) * f, *a2 + (*b2 - *a2) * f);
            let w = lo + (hi - lo) * g;
            let (x, y) = four(k);
            l += w * x;
            r += w * y;
        }
    }
    (l.reduce_add(), r.reduce_add())
}

/// [`convolve`] eight taps at a time: the same kernel over the same frames, equal to it but for
/// the rounding of the last bits.
#[cfg(target_arch = "x86_64")]
mod avx {
    use super::{Frames, Run, Step};
    use std::arch::x86_64::*;

    /// Whether this processor has what [`convolve`] needs (asked once, then an atomic read).
    #[inline(always)]
    pub fn available() -> bool {
        std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
    }

    /// # Safety
    /// The processor must have AVX2 and FMA.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn convolve(step: &Step, row: usize, (f, g): (f32, f32), run: Run) -> (f32, f32) {
        let taps = step.taps;
        // one kernel a phase, or two (the cutoffs `g` lies between)
        let two = step.rows.len() != taps / 4 * (step.phases + 1);
        let stride = if two { 2 * taps } else { taps };
        // SAFETY: an `f32x4` is four `f32`s and nothing else
        let rows = unsafe { std::slice::from_raw_parts(step.rows.as_ptr().cast::<f32>(), step.rows.len() * 4) };
        let rows = &rows[row * stride..(row + 2) * stride];
        assert!(taps.is_multiple_of(8));
        let (f, g) = (_mm256_set1_ps(f), _mm256_set1_ps(g));
        // (macros, not closures: a closure here may stay a call, which costs more than the filter)
        macro_rules! mix {
            ($a:expr, $b:expr, $t:expr) => {{
                let a = $a;
                _mm256_fmadd_ps(_mm256_sub_ps($b, a), $t, a)
            }};
        }
        macro_rules! weights {
            ($k:expr) => {{
                // SAFETY: `$k + 8 <= taps`, and `rows` holds two phases of `stride` weights
                let at = unsafe { rows.as_ptr().add($k) };
                if two {
                    let (a, b, a2, b2) = unsafe {
                        (
                            _mm256_loadu_ps(at),
                            _mm256_loadu_ps(at.add(stride)),
                            _mm256_loadu_ps(at.add(taps)),
                            _mm256_loadu_ps(at.add(stride + taps)),
                        )
                    };
                    mix!(mix!(a, b, f), mix!(a2, b2, f), g)
                } else {
                    let (a, b) = unsafe { (_mm256_loadu_ps(at), _mm256_loadu_ps(at.add(stride))) };
                    mix!(a, b, f)
                }
            }};
        }
        let mut sum = (_mm256_setzero_ps(), _mm256_setzero_ps());
        // each weight twice, for the left and the right side of its frame
        let (first, last) = (_mm256_setr_epi32(0, 0, 1, 1, 2, 2, 3, 3), _mm256_setr_epi32(4, 4, 5, 5, 6, 6, 7, 7));
        match run {
            Run::Stereo(x) => {
                let x = &x[..taps * 2];
                for k in (0..taps).step_by(8) {
                    let w = weights!(k);
                    // SAFETY: `x` holds `taps` frames of two samples
                    let (a, b) = unsafe { (_mm256_loadu_ps(x.as_ptr().add(k * 2)), _mm256_loadu_ps(x.as_ptr().add(k * 2 + 8))) };
                    sum.0 = _mm256_fmadd_ps(_mm256_permutevar8x32_ps(w, first), a, sum.0);
                    sum.1 = _mm256_fmadd_ps(_mm256_permutevar8x32_ps(w, last), b, sum.1);
                }
                sides(_mm256_add_ps(sum.0, sum.1), 1.0)
            }
            Run::Stereo16(x) => {
                let x = &x[..taps * 2];
                for k in (0..taps).step_by(8) {
                    let w = weights!(k);
                    // SAFETY: `x` holds `taps` frames of two samples
                    let (a, b) = unsafe { (wide16(x.as_ptr().add(k * 2)), wide16(x.as_ptr().add(k * 2 + 8))) };
                    sum.0 = _mm256_fmadd_ps(_mm256_permutevar8x32_ps(w, first), a, sum.0);
                    sum.1 = _mm256_fmadd_ps(_mm256_permutevar8x32_ps(w, last), b, sum.1);
                }
                sides(_mm256_add_ps(sum.0, sum.1), 1.0 / 32768.0)
            }
            Run::Mono16(x) => {
                let x = &x[..taps];
                for k in (0..taps).step_by(8) {
                    // SAFETY: `x` holds `taps` samples
                    sum.0 = _mm256_fmadd_ps(weights!(k), unsafe { wide16(x.as_ptr().add(k)) }, sum.0);
                }
                let (a, b) = sides(sum.0, 1.0 / 32768.0);
                (a + b, a + b)
            }
        }
    }

    /// [`super::read_run`] where every kernel lies inside the recording (checked again, by the
    /// slices, for each).
    ///
    /// # Safety
    /// The processor must have AVX2 and FMA.
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn run<F: Frames>(src: &F, step: &Step, g: f32, mut pos: f64, speed: f64, l: &mut [f32], r: &mut [f32]) -> f64 {
        for (l, r) in l.iter_mut().zip(r) {
            let i = pos as usize;
            let p = (pos - i as f64) as f32 * step.phases as f32;
            let row = (p as usize).min(step.phases - 1);
            // SAFETY: as this function's
            (*l, *r) = unsafe { convolve(step, row, (p - row as f32, g), src.run(i - (step.taps / 2 - 1), step.taps)) };
            pos += speed;
        }
        pos
    }

    /// Eight 16-bit samples as floats.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn wide16(x: *const i16) -> __m256 {
        // SAFETY: the caller has eight samples there
        _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(unsafe { _mm_loadu_si128(x.cast()) }))
    }

    /// The sums of the even and of the odd lanes, times `gain`.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    fn sides(x: __m256, gain: f32) -> (f32, f32) {
        let x = _mm_add_ps(_mm256_castps256_ps128(x), _mm256_extractf128_ps::<1>(x));
        let x = _mm_add_ps(x, _mm_movehl_ps(x, x));
        (_mm_cvtss_f32(x) * gain, _mm_cvtss_f32(_mm_movehdup_ps(x)) * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One signal on both sides, with the stored form beside it.
    struct Mono(Vec<f32>, Vec<f32>);
    impl Frames for Mono {
        fn frames(&self) -> usize {
            self.0.len()
        }
        fn one(&self, i: usize) -> (f32, f32) {
            (self.0[i], self.0[i])
        }
        fn four(&self, i: usize) -> (f32x4, f32x4) {
            let x = f32x4::from([0, 1, 2, 3].map(|k| self.0[i + k]));
            (x, x)
        }
        fn run(&self, i: usize, n: usize) -> Run<'_> {
            Run::Stereo(&self.1[i * 2..(i + n) * 2])
        }
    }

    fn sine(cycles_per_frame: f64, n: usize) -> Mono {
        let x: Vec<f32> = (0..n).map(|i| (std::f64::consts::TAU * cycles_per_frame * i as f64).sin() as f32).collect();
        let both = x.iter().flat_map(|&x| [x, x]).collect();
        Mono(x, both)
    }

    /// The wide path must be the portable filter, not another one: every storage, every cutoff.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_wide_filter_is_the_portable_one() {
        if !avx::available() {
            return;
        }
        prepare();
        let t = TABLES.get().unwrap();
        let mut seed = 1u32;
        let x: Vec<i16> = (0..4096)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as i16
            })
            .collect();
        let f: Vec<f32> = x.iter().map(|&s| s as f32 / 32768.0).collect();
        let mut worst = 0f32;
        for step in t.up.iter().chain([&t.ease, &t.slow]) {
            for k in 0..200 {
                let (row, a, g, at) = (k * 7 % step.phases, (k as f32 * 0.37).fract(), (k as f32 * 0.61).fract(), k * 5);
                let blend = (f32x4::splat(a), f32x4::splat(g));
                let n = step.taps;
                let stereo = convolve(step, row, blend, |k| sides(&f[(at + k * 4) * 2..][..8].try_into().unwrap()));
                let mono = convolve(step, row, blend, |k| {
                    let v = f32x4::from([0, 1, 2, 3].map(|j| f[at + k * 4 + j]));
                    (v, v)
                });
                // SAFETY: checked above
                let wide = |run: Run| unsafe { avx::convolve(step, row, (a, g), run) };
                for (got, want) in [
                    (wide(Run::Stereo(&f[at * 2..(at + n) * 2])), stereo),
                    (wide(Run::Stereo16(&x[at * 2..(at + n) * 2])), stereo),
                    (wide(Run::Mono16(&x[at..at + n])), mono),
                ] {
                    worst = worst.max((got.0 - want.0).abs()).max((got.1 - want.1).abs());
                }
            }
        }
        // full-scale noise in, so this is dB below full scale: under a 20-bit converter's last bit
        assert!(worst < 1e-6, "{worst}");
    }

    /// Largest output while playing 2000 samples at `speed` from the middle of the recording.
    fn level(src: &Mono, speed: f64) -> f32 {
        (0..2000).map(|k| read(src, 500.0 + k as f64 * speed, speed, None).0.abs()).fold(0.0, f32::max)
    }

    #[test]
    fn keeps_what_fits_and_stops_what_would_fold() {
        for speed in [1.3, 1.5, 2.0, 2.9, 4.0, 7.5] {
            // (cycles per output sample: 0.2973 fits, 0.6 is past Nyquist)
            let (keep, fold) = (level(&sine(0.2973 / speed, 20000), speed), level(&sine(0.6 / speed, 20000), speed));
            assert!((keep - 1.0).abs() < 0.02, "{speed}: {keep}");
            assert!(fold < 2e-3, "{speed}: {fold}");
        }
    }

    #[test]
    fn a_run_is_its_samples_one_by_one() {
        let s = sine(0.031, 3000);
        for speed in [0.3, 0.92, 1.0, 1.0595, 1.4983, 2.0, 5.3, 11.0] {
            // from the start, from inside, and over the end
            for from in [0.0, 0.4, 700.3, 2990.6] {
                let (mut l, mut r) = ([9f32; 100], [9f32; 100]);
                let end = read_run(&s, from, speed, &mut l, &mut r);
                let mut pos = from;
                for k in 0..100 {
                    assert_eq!((l[k], r[k]), read(&s, pos, speed, None), "{speed} from {from}, sample {k}");
                    pos += speed;
                }
                assert_eq!(end, pos);
            }
        }
    }

    #[test]
    fn a_whole_frame_at_unity_is_exact_and_outside_is_silent() {
        let s = sine(0.123, 100);
        assert!((0..100).all(|i| read(&s, i as f64, 1.0, None).0 == s.0[i]));
        assert_eq!(read(&s, -0.5, 1.3, None), (0.0, 0.0));
        assert_eq!(read(&s, 100.0, 1.3, None), (0.0, 0.0));
        assert_eq!(read(&s, f64::NAN, 1.3, None), (0.0, 0.0));
    }

    #[test]
    fn leaving_unity_does_not_switch_the_filter_in_at_once() {
        // 22.5 kHz at 48 kHz, on a whole frame: the note's own pitch, then a slide's first samples
        let s = sine(0.47, 2000);
        for i in 1000..1040 {
            let at = |speed: f64| read(&s, i as f64, speed, None).0;
            let exact = at(1.0);
            assert_eq!(exact, s.0[i]);
            for near in [1.0 - 1e-4, 1.0 + 1e-4] {
                assert!((at(near) - exact).abs() < 0.002, "{near}: {} for {exact}", at(near));
            }
            let mut last = at(0.8);
            for k in 1..=500 {
                let v = at(0.8 + k as f64 * 0.001);
                assert!((v - last).abs() < 0.02, "{k}: {last} to {v}");
                last = v;
            }
        }
    }

    #[test]
    fn the_filter_moves_without_steps_as_the_speed_does() {
        // a partial near the cutoff, read at one place while the speed sweeps three octaves up
        let s = sine(0.2, 2000);
        let mut last = read(&s, 1000.3, 0.9, None).0;
        for k in 1..=4000 {
            let v = read(&s, 1000.3, 0.9 * (k as f64 / 1000.0).exp2(), None).0;
            assert!((v - last).abs() < 0.01, "{k}: {last} to {v}");
            last = v;
        }
    }

    #[test]
    fn a_one_cycle_loop_plays_as_an_endless_wave() {
        // 32 frames, one cycle: the loop must sound like the same sine going on for ever
        let one = sine(1.0 / 32.0, 32);
        let endless = sine(1.0 / 32.0, 4000);
        let seam = Seam { start: 0, end: 32, pingpong: false, after: true, before: true };
        for speed in [0.7, 1.7, 3.1] {
            for k in 0..200 {
                let pos = k as f64 * speed;
                let (got, want) = (read(&one, pos % 32.0, speed, Some(seam)).0, read(&endless, 1600.0 + pos, speed, None).0);
                assert!((got - want).abs() < 1e-3, "{speed} at {pos}: {got} for {want}");
            }
        }
    }

    #[test]
    fn a_ping_pong_seam_turns_back_at_its_last_frame() {
        let s = Seam { start: 10, end: 20, pingpong: true, after: true, before: true };
        assert_eq!([19, 20, 21, 28, 29, 10, 9, 8].map(|i| s.map(i)), [19, 18, 17, 10, 11, 10, 11, 12]);
        // the first pass comes from the recording before the loop
        assert_eq!(Seam { before: false, ..s }.map(9), 9);
    }
}
