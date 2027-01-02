//! Normal bridge force drives the concert guitar fit (body.bin, `docs/guitar.md`).
//! The rocking and high-string paths use modal fits to Robert Mores, CC BY 4.0,
//! rows 16 and 0 respectively. See scripts/guitar-fit.
//! These are different voicings. The hammer measured one direction only.
use std::f32::consts::{PI, TAU};

use wide::f32x4;

use super::CHUNK;

const N: usize = 192;
const Q: usize = N / 4;
type Table = [u8; N * 6 * 4];
fn at(table: &Table, i: usize, k: usize) -> f32 {
    let o = (i * 6 + k) * 4;
    f32::from_le_bytes(table[o..o + 4].try_into().unwrap())
}

pub struct Body {
    re: [f32x4; Q],
    im: [f32x4; Q],
    cr: [f32x4; Q],
    ci: [f32x4; Q],
    /// Output of each mode, left then right (real, imaginary).
    c: [[f32x4; Q]; 4],
}

impl Body {
    pub fn new(sr: f32, side: bool) -> Self {
        let table = if side { include_bytes!("g16.bin") } else { include_bytes!("body.bin") };
        Self::fitted(sr, table)
    }
    pub fn upper(sr: f32) -> Self {
        Self::fitted(sr, include_bytes!("g0.bin"))
    }
    fn fitted(sr: f32, table: &Table) -> Self {
        let mut b =
            Self { re: [f32x4::ZERO; Q], im: [f32x4::ZERO; Q], cr: [f32x4::ZERO; Q], ci: [f32x4::ZERO; Q], c: [[f32x4::ZERO; Q]; 4] };
        for q in 0..Q {
            // Voice each measured resonance once, before rendering. Keep the
            // low plate modes ringing, without exaggerating the air peak.
            let modes: [[f32; 6]; 4] = std::array::from_fn(|j| {
                let i = q * 4 + j;
                let (hz, qf) = (at(table, i, 0), at(table, i, 1));
                if hz <= 0.0 || hz > sr * 0.45 {
                    return [0.0; 6];
                }
                let plate = 1.0 / (1.0 + ((hz - 236.0) / 92.0).powi(2));
                let middle = 1.0 / (1.0 + ((hz - 1050.0) / 330.0).powi(2));
                let air = 1.0 / (1.0 + (hz / 147.0).powi(6));
                let rolloff = 1.0 / (1.0 + (hz / 1900.0).powi(4));
                let gain = 0.64 + 0.25 * rolloff + 0.37 * plate + 0.42 * middle - 0.23 * air;
                let qf = qf * (1.0 + 0.39 * plate + 0.11 * middle);
                let r = (-PI * hz / qf / sr).exp();
                let phase = TAU * hz / sr;
                // The fitted microphone gains are tabulated at 48 kHz.
                let mic = |k| at(table, i, k) * gain * 48_000.0 / sr;
                [r * phase.cos(), r * phase.sin(), mic(2), mic(3), mic(4), mic(5)]
            });
            let lane = |k: usize| f32x4::from_array(modes.map(|m| m[k]));
            b.cr[q] = lane(0);
            b.ci[q] = lane(1);
            for (k, c) in b.c.iter_mut().enumerate() {
                c[q] = lane(k + 2);
            }
        }
        b
    }

    pub fn reset(&mut self) {
        (self.re, self.im) = ([f32x4::ZERO; Q], [f32x4::ZERO; Q]);
    }

    /// Adds what the microphones hear of the force `x`; returns how strongly the body still moves.
    pub fn run(&mut self, x: &[f32], l: &mut [f32; CHUNK], r: &mut [f32; CHUNK]) -> f32 {
        let (mut a, mut b) = ([f32x4::ZERO; CHUNK], [f32x4::ZERO; CHUNK]);
        let mut e = f32x4::ZERO;
        for q in 0..Q {
            let (mut re, mut im, cr, ci) = (self.re[q], self.im[q], self.cr[q], self.ci[q]);
            let [lr, li, rr, ri] = [self.c[0][q], self.c[1][q], self.c[2][q], self.c[3][q]];
            for (i, x) in x.iter().enumerate() {
                (re, im) = (re * cr - im * ci + *x, re * ci + im * cr);
                a[i] += re * lr - im * li;
                b[i] += re * rr - im * ri;
            }
            (self.re[q], self.im[q]) = (re, im);
            e += re * re + im * im;
        }
        for i in 0..x.len() {
            l[i] += a[i].reduce_add();
            r[i] += b[i].reduce_add();
        }
        e.reduce_add().sqrt()
    }
}

// Low mechanical modes of the bridge. Frequencies and Q based on
// Mores row 16, channels 2 and 3. Radiation weights are by ear.
pub struct Top {
    z: [[f32; 2]; 5],
    poles: [[f32; 2]; 5],

    // A front and a back mode, exchanging energy through the air in the box.
    mix: (f32, f32),
    plates: [[f32; 2]; 2],
    plate_poles: [[f32; 2]; 2],
    sr: f32,
}
impl Top {
    pub fn new(sr: f32) -> Self {
        let pole = |(f, q): (f32, f32)| {
            let r = (-PI * f / (sr * q)).exp();
            let (s, c) = (TAU * f / sr).sin_cos();
            [r * c, r * s]
        };
        let poles = [(101.0, 17.0), (201.0, 15.0), (232.0, 21.0), (413.0, 35.0), (485.0, 38.0)].map(pole);
        Self {
            poles,
            z: [[0.0; 2]; 5],
            sr,
            mix: (TAU * 23.0 / sr).sin_cos(),
            plates: [[0.0; 2]; 2],
            plate_poles: [(190.0, 11.0), (251.0, 16.0)].map(pole),
        }
    }
    pub fn reset(&mut self) {
        self.z = [[0.; 2]; 5];
        self.plates = [[0.; 2]; 2];
    }
    pub fn run(&mut self, force: f32, tension: f32) -> [f32; 2] {
        let mut y = [0.0; 2];
        for i in 0..5 {
            let [a, b] = self.z[i];
            let [c, s] = self.poles[i];
            let x = force + tension * [1.8, 0.9, -1.2, 0.9, -0.7][i];
            let u = c * a - s * b + x * 48000.0 / self.sr;
            self.z[i] = [u, s * a + c * b];
            let p = (u - 0.8 * b) * [0.00155, 0.00062, -0.00082, 0.00051, -0.00073][i];
            y[0] += p;
            y[1] += p * [1.07, 0.77, 1.05, 0.34, -0.42][i];
        }
        // First let each plate ring with its own loss. Then mix in
        // quadrature, conserving their combined energy at every rate.
        // Only the front plate receives the external force.
        let [[_, front], [_, back]] = self.plates;
        let ring = |[a, b]: [f32; 2], [c, s]: [f32; 2]| [a * c - b * s, a * s + b * c];
        let [a, b] = ring(self.plates[0], self.plate_poles[0]);
        let [c, d] = ring(self.plates[1], self.plate_poles[1]);
        let (k, p) = self.mix;
        let u = a * p - k * d + force * 48000.0 / self.sr;
        self.plates = [[u, b * p + k * c], [c * p - k * b, d * p + k * a]];
        y[0] += -0.0040 * (u - 0.7 * front) - 0.0058 * back;
        y[1] += -0.0032 * (u - 0.7 * front) - 0.0078 * back;
        y
    }
}

pub fn modes() -> impl Iterator<Item = (f32, f32)> {
    let table = include_bytes!("body.bin");
    (0..N).map(move |i| (at(table, i, 0), at(table, i, 1))).filter(|m| m.0 > 0.0)
}

// Typical pressure-to-sound ratio for each semitone, from the fitted
// soundboards, including the first five string modes.
// A player learns to lean less on unusually resonant notes.
pub fn effort(key: f32) -> f32 {
    const RADIATION: [f32; 51] = [
        0.525, 0.614, 0.690, 0.759, 1.129, 0.808, 0.638, 0.763, 1.229, 1.448, 1.814, 2.022, 1.157, 0.583, 0.733, 1.012, 1.049, 1.022,
        0.810, 0.872, 1.444, 1.605, 1.718, 2.310, 1.523, 0.715, 0.686, 0.948, 1.267, 1.099, 0.728, 0.740, 0.915, 1.127, 1.332, 0.708,
        0.997, 0.741, 0.708, 1.092, 0.945, 1.005, 0.612, 0.486, 0.580, 0.757, 0.706, 0.731, 0.663, 0.625, 0.640,
    ];
    let x = (key - 34.0).clamp(0.0, 49.999);
    let i = x as usize;
    let gain = RADIATION[i] + x.fract() * (RADIATION[i + 1] - RADIATION[i]);
    (1.0 / gain).powf(0.63).clamp(0.60, 1.34)
}

// A small correction to the pressure learned on a scale. Median-range
// level in dB over six isolated strokes per string and fret. Generated
// from the procedural guitar only.
pub fn response(s: usize, fret: f32) -> f32 {
    const LEVEL: [[f32; 20]; 6] = [
        [
            -27.07, -22.49, -20.07, -14.64, -13.78, -16.44, -19.18, -21.40, -22.79, -22.57, -21.83, -23.69, -23.34, -22.10, -19.26, -20.18,
            -22.88, -19.69, -21.85, -24.29,
        ],
        [
            -16.93, -18.83, -21.62, -22.11, -22.41, -21.19, -22.69, -22.89, -21.46, -18.47, -20.03, -21.51, -18.62, -20.97, -24.43, -20.53,
            -19.14, -17.30, -18.45, -19.91,
        ],
        [
            -20.03, -21.43, -22.06, -21.19, -18.34, -19.76, -20.74, -18.34, -20.08, -23.97, -20.63, -19.08, -16.36, -18.13, -19.33, -20.30,
            -21.81, -19.50, -18.24, -22.86,
        ],
        [
            -20.32, -20.99, -20.18, -21.14, -24.05, -21.03, -19.77, -17.24, -18.19, -19.64, -20.27, -21.83, -19.32, -17.63, -23.55, -20.24,
            -22.68, -22.65, -23.10, -18.35,
        ],
        [
            -23.65, -21.37, -21.12, -17.20, -18.19, -19.32, -19.71, -21.45, -19.52, -17.66, -22.77, -19.49, -21.71, -21.78, -22.58, -18.26,
            -20.98, -25.52, -22.91, -24.28,
        ],
        [
            -21.46, -21.44, -22.53, -21.38, -20.09, -23.43, -20.77, -22.65, -22.22, -23.48, -19.24, -21.56, -25.25, -23.14, -24.94, -25.14,
            -27.95, -21.60, -26.71, -25.70,
        ],
    ];
    let x = fret.clamp(0.0, 18.999);
    let i = x as usize;
    let db = LEVEL[s][i] + x.fract() * (LEVEL[s][i + 1] - LEVEL[s][i]);
    10f32.powf((-20.9 - db).clamp(-5.0, if s == 0 { 1.5 } else { 4.0 }) * 0.037)
}

#[test]
fn the_back_answers_the_front_and_both_die_away() {
    for rate in [22_050, 44_100, 48_000, 96_000, 192_000] {
        let mut top = Top::new(rate as f32);
        top.run(rate as f32 / 48000.0, 0.0);
        assert_eq!(top.plates[1], [0.0; 2]);
        let mut energy = 1.0;
        let mut peak = 0.0f32;
        for _ in 0..rate / 5 {
            top.run(0.0, 0.0);
            let power = |[a, b]: [f32; 2]| a * a + b * b;
            let back = power(top.plates[1]);
            peak = peak.max(back);
            let next = power(top.plates[0]) + back;
            assert!(next < energy);
            energy = next;
        }
        assert!((0.08..0.40).contains(&peak) && energy < 1e-7, "{rate} Hz, peak {peak}, residual {energy}");
        top.run(1.0, 0.0);
        top.run(0.0, 0.0);
        top.reset();
        assert_eq!(top.run(0.0, 0.0), [0.; 2]);
        assert_eq!(top.plates, [[0.; 2]; 2]);
    }
}
