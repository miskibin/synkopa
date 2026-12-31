//! What a real hand sounds like on a real guitar: short pieces between two notes (skin, nails, the
//! hand on the wood), cut from Mark Bodino's recording of Tárrega's "Lágrima" (CC BY 3.0) with the
//! strings' partials taken out (`scripts/guitar-fit/touch.py`). They are the only recording in the
//! instrument: each leads up to a stroke and ends just past it, so it is heard where a hand moves.

use super::noise::Rng;

const RATE: f32 = 24_000.0;
/// Level against the strings, as in the recording.
const GAIN: f32 = 4.85 * 0.125;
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

pub struct Hands {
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
        self.play = [Play::default(); 3];
        self.due = [u64::MAX; 2];
    }

    fn pick(&mut self, shift: bool) -> usize {
        let n = self.pieces.len();
        let mut i = self.rng.bits() as usize % n;
        for _ in 0..n {
            if self.pieces[i].shift == shift && (shift || !self.recent.contains(&i)) {
                break;
            }
            i = (i + 1) % n;
        }
        self.recent[self.next] = i;
        self.next = (self.next + 1) % RECENT;
        i
    }

    fn begin(&mut self, shift: bool, lead: Option<f32>, gain: f32) -> bool {
        let Some(slot) = self.play.iter().position(|p| !p.on) else { return false };
        let piece = self.pick(shift);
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
    pub fn lead(&mut self, when: u64, samples: u32, shift: bool, gain: f32) {
        if samples as f32 <= 0.29 * self.sr && self.begin(shift, Some(samples as f32), gain) {
            self.due = [when, self.due[0]];
        }
    }

    /// Whether the stroke at `when` (give or take a rounded tempo) has its piece already.
    pub fn led(&self, when: u64) -> bool {
        self.due.iter().any(|d| d.abs_diff(when) < 96)
    }

    /// A stroke nobody saw coming (played live): only the touch itself.
    pub fn touch(&mut self, gain: f32) {
        self.begin(false, None, gain);
    }

    pub fn run(&mut self, amount: f32, l: &mut [f32], r: &mut [f32]) {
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
