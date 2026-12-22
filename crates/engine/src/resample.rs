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

/// The kernels between two neighbouring cutoffs. For each phase: `taps` weights at the slower
/// speed, then `taps` at the faster one (at unity and below, only the first).
struct Step {
    taps: usize,
    phases: usize,
    rows: Vec<f32x4>,
}

struct Tables {
    /// `[0]` for unity and below, then [`PER_OCTAVE`] an octave.
    steps: Vec<Step>,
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

/// One kernel: `taps` weights for a point `x` (0..1) past frame `taps / 2 - 1`, for `speed` ≥ 1.
fn kernel(taps: usize, x: f64, speed: f64, out: &mut Vec<f32x4>) {
    let fc = CUTOFF / speed;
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
        let step = |taps: usize, phases: usize, speeds: &[f64]| {
            let mut rows = Vec::with_capacity(taps / 4 * (phases + 1) * speeds.len());
            for p in 0..=phases {
                for s in speeds {
                    kernel(taps, p as f64 / phases as f64, *s, &mut rows);
                }
            }
            Step { taps, phases, rows }
        };
        let mut steps = vec![step(BASE, PHASES[0], &[1.0])];
        for c in 0..OCTAVES * PER_OCTAVE {
            let taps = ((BASE as f64 * speed(c + 1)).ceil() as usize).next_multiple_of(8);
            steps.push(step(taps, PHASES[1 + c / PER_OCTAVE], &[speed(c), speed(c + 1)]));
        }
        Self { steps }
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
    // which cutoffs the speed lies between, and how far: the float's own exponent and mantissa
    let (at, g) = if speed > 1.0 {
        let s = (speed as f32).clamp(1.0, (1 << OCTAVES) as f32 - 1e-3);
        let octave = (s.to_bits() >> 23) as usize - 127;
        let along = (s / (1 << octave) as f32 - 1.0) * PER_OCTAVE as f32;
        (1 + octave * PER_OCTAVE + along as usize, along.fract())
    } else {
        (0, 0.0)
    };
    let step = &TABLES.get_or_init(Tables::new).steps[at];
    let p = x * step.phases as f32;
    // (`x` can round up to 1 just short of a frame: the last row's end)
    let row = (p as usize).min(step.phases - 1);
    let blend = (f32x4::splat(p - row as f32), f32x4::splat(g));
    let first = i as i64 - (step.taps / 2 - 1) as i64;
    let last = first + step.taps as i64;
    if first >= 0 && last <= frames as i64 && seam.is_none_or(|s| !(s.after && last > s.end || s.before && first < s.start)) {
        convolve(step, row, blend, |k| src.four(first as usize + k * 4))
    } else {
        at_an_edge(src, step, row, blend, first, seam)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Mono(Vec<f32>);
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
    }

    fn sine(cycles_per_frame: f64, n: usize) -> Mono {
        Mono((0..n).map(|i| (std::f64::consts::TAU * cycles_per_frame * i as f64).sin() as f32).collect())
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
    fn a_whole_frame_at_unity_is_exact_and_outside_is_silent() {
        let s = sine(0.123, 100);
        assert!((0..100).all(|i| read(&s, i as f64, 1.0, None).0 == s.0[i]));
        assert_eq!(read(&s, -0.5, 1.3, None), (0.0, 0.0));
        assert_eq!(read(&s, 100.0, 1.3, None), (0.0, 0.0));
        assert_eq!(read(&s, f64::NAN, 1.3, None), (0.0, 0.0));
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
