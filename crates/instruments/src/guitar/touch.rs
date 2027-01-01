//! What a real hand sounds like on a real guitar: short pieces between two notes (skin, nails, the
//! hand on the wood), cut from Mark Bodino's recording of Tárrega's "Lágrima" (CC BY 3.0) with the
//! strings' partials taken out (`scripts/guitar-fit/touch.py`). Each piece leads up to a stroke and ends
//! just past it. Slides and position changes use a separate set of short scrapes.

use super::noise::Rng;

const RATE: f32 = 24_000.0;
/// Level of the recorded hand relative to the modelled strings.
const GAIN: f32 = 1.14;
const TABLE: &[u8] = include_bytes!("touch.bin");
/// Pieces remembered so that none comes back soon.
const RECENT: usize = 8;

#[derive(Clone, Copy)]
struct Piece {
    from: usize,
    len: usize,
    stroke: usize,
    shift: bool,
}

#[derive(Clone, Copy, Default)]
struct Play {
    on: bool,
    piece: usize,
    at: f32,
    step: f32,
    gain: f32,
    pan: [f32; 2],
    /// Fades in from wherever it was entered.
    rise: f32,
}

// Seven 120 ms scrapes without the string partials, from Mark Bodino's
// Romance and Lágrima (CC BY 3.0). See scripts/guitar-fit/travel.mjs.
const SAMPLES: usize = 2880;
const RUB: &[u8; 7 * SAMPLES * 2] = include_bytes!("travel.bin");

#[derive(Clone, Copy, Default)]
pub(super) struct Rub {
    piece: usize,
    pos: f32,
    amp: f32,
    low: f32,
}

impl Rub {
    pub fn new(piece: usize) -> Self {
        Self { piece, ..Self::default() }
    }

    fn sample(piece: usize, pos: f32) -> f32 {
        let i = pos as usize;
        let at = |i: usize| {
            let k = 2 * (piece * SAMPLES + i.min(SAMPLES - 1));
            i16::from_le_bytes([RUB[k], RUB[k + 1]]) as f32 * (1.0 / 32768.0)
        };
        let a = at(i);
        a + (at(i + 1) - a) * (pos - i as f32)
    }

    /// The motion supplies both the envelope and the rate. Overlap the
    /// next piece for long moves instead of stretching one into a whistle.
    pub fn run(&mut self, speed: f32, gain: f32, sr: f32, out: &mut [f32]) {
        const STRIDE: f32 = 2160.0;
        let speed = speed.min(2.4);
        let step = (RATE / sr * (0.63 + 0.21 * speed)).min(1.14);
        let goal = gain * (speed / (speed + 0.78));
        let rise = (goal - self.amp) / out.len() as f32;
        let cut = 1.0 - (-30000.0 / sr).exp();
        for x in out {
            let mut v = Self::sample(self.piece, self.pos);
            if self.pos >= STRIDE {
                let next = (self.piece + 1) % 4;
                let b = Self::sample(next, self.pos - STRIDE);
                v += (b - v) * ((self.pos - STRIDE) / (SAMPLES as f32 - STRIDE));
            }
            self.low += cut * (v - self.low);
            self.amp += rise;
            *x += self.amp * self.low;
            self.pos += step;
            if self.pos >= SAMPLES as f32 {
                self.pos -= STRIDE;
                self.piece = (self.piece + 1) % 4;
            }
        }
    }
}

#[derive(Default)]
struct Shift {
    rub: Rub,
    length: u32,
    left: u32,
    distance: f32,
    gain: f32,
}

pub struct Hands {
    shift: Shift,
    pieces: Vec<Piece>,
    data: &'static [u8],
    curve: [f32; 256],
    play: [Play; 3],
    recent: [usize; RECENT],
    next: usize,
    /// The strokes the last two pieces lead up to: the next one is prepared while this one is played.
    due: [u64; 2],
    rng: Rng,
    sr: f32,
}

impl Hands {
    pub fn new(sr: f32, seed: u32) -> Self {
        let word = |i: usize| u32::from_le_bytes([TABLE[i], TABLE[i + 1], TABLE[i + 2], TABLE[i + 3]]) as usize;
        let n = word(0);
        Self {
            shift: Shift::default(),
            pieces: (0..n)
                .map(|i| {
                    let w = |k: usize| word(4 + 16 * i + 4 * k);
                    Piece { from: w(0), len: w(1), stroke: w(2), shift: w(3) == 1 }
                })
                .collect(),
            data: &TABLE[4 + 16 * n..],
            // the bytes are mu-law
            curve: std::array::from_fn(|b| {
                let q = b as u8 as i8 as f32 / 127.0;
                q.signum() * (256f32.powf(q.abs()) - 1.0) / 255.0
            }),
            play: [Play::default(); 3],
            recent: [usize::MAX; RECENT],
            next: 0,
            due: [u64::MAX; 2],
            rng: Rng(seed | 1),
            sr,
        }
    }

    pub fn reset(&mut self) {
        self.shift = Shift::default();
        self.play = [Play::default(); 3];
        self.due = [u64::MAX; 2];
    }

    fn pick(&mut self) -> usize {
        let n = self.pieces.len();
        let mut i = self.rng.bits() as usize % n;
        for _ in 0..n {
            if !self.pieces[i].shift && !self.recent.contains(&i) {
                break;
            }
            i = (i + 1) % n;
        }
        self.recent[self.next] = i;
        self.next = (self.next + 1) % RECENT;
        i
    }

    fn begin(&mut self, lead: Option<f32>, gain: f32) -> bool {
        let Some(slot) = self.play.iter().position(|p| !p.on) else { return false };
        let piece = self.pick();
        let p = self.pieces[piece];
        let step = RATE / self.sr * (1.0 + 0.05 * self.rng.signed());
        // too early for this piece: another time
        let at = p.stroke as f32 - lead.map_or(0.002 * RATE, |s| s * step);
        if at < 0.0 {
            return false;
        }
        let side = 0.22 * self.rng.signed();
        self.play[slot] = Play {
            on: true,
            piece,
            at,
            step,
            gain: gain * GAIN * (1.0 + 0.2 * self.rng.signed()),
            pan: [1.0 - side, 1.0 + side],
            rise: if lead.is_some() { 0.0 } else { 1.0 },
        };
        true
    }

    /// A stroke comes `samples` from now, at time `when`: the hand is on its way.
    pub fn lead(&mut self, when: u64, samples: u32, gain: f32) {
        if samples as f32 <= 0.29 * self.sr && self.begin(Some(samples as f32), gain) {
            self.due = [when, self.due[0]];
        }
    }

    /// One move per position change, ending just before the new attack.
    pub fn shift(&mut self, when: u64, samples: u32, distance: f32, wound: bool, gain: f32) {
        let left = samples.saturating_sub((0.012 * self.sr) as u32);
        let duration = (0.054 + 0.53 * distance.abs()).min(0.19);
        if left < (0.018 * self.sr) as u32 || left > (duration * self.sr) as u32 {
            return;
        }
        let piece = if wound {
            if distance < 0.0 {
                5
            } else if distance > 0.15 {
                6
            } else {
                2
            }
        } else {
            4
        };
        self.shift =
            Shift { rub: Rub::new(piece), length: left, left, distance: distance.abs(), gain: gain * if wound { 0.54 } else { 0.17 } };
        self.due = [when, self.due[0]];
    }

    /// Whether the stroke at `when` (give or take a rounded tempo) has its piece already.
    pub fn led(&self, when: u64) -> bool {
        self.due.iter().any(|d| d.abs_diff(when) < 96)
    }

    /// A stroke nobody saw coming (played live): only the touch itself.
    pub fn touch(&mut self, gain: f32) {
        self.begin(None, gain);
    }

    pub fn run(&mut self, amount: f32, l: &mut [f32], r: &mut [f32]) {
        let s = &mut self.shift;
        if s.left > 0 {
            let n = (s.left as usize).min(l.len());
            s.left -= n as u32;
            let x = s.left as f32 / s.length as f32;
            let speed = s.distance * self.sr / s.length as f32 * (6.0 * x * (1.0 - x));
            let mut rub = [0.0; super::CHUNK];
            s.rub.run(speed, amount * s.gain, self.sr, &mut rub[..n]);
            for i in 0..n {
                l[i] += rub[i];
                r[i] += rub[i] * 0.93;
            }
        }
        let k = 1.0 / (0.025 * self.sr);
        for p in self.play.iter_mut().filter(|p| p.on) {
            let piece = self.pieces[p.piece];
            let bytes = &self.data[piece.from..piece.from + piece.len];
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let i = p.at as usize;
                if i + 1 >= bytes.len() {
                    p.on = false;
                    break;
                }
                let (a, b) = (self.curve[bytes[i] as usize], self.curve[bytes[i + 1] as usize]);
                p.rise = (p.rise + k).min(1.0);
                let x = (a + (b - a) * (p.at - i as f32)) * p.gain * p.rise * amount;
                *l += x * p.pan[0];
                *r += x * p.pan[1];
                p.at += p.step;
            }
        }
    }
}
