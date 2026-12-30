//! The left hand: which string and fret a note is played on. A chord is laid out as a whole, one
//! note to a string; a single note goes where the hand already is.

use super::STRINGS;

/// Highest fret, and how far under the open sixth string a note may retune it.
pub const FRETS: i32 = 19;
const DROP: i32 = 4;
pub const LOWEST: u8 = 36;

/// A string as the hand finds it.
#[derive(Clone, Copy, Default)]
pub struct Seen {
    pub open: u8,
    /// Its note is still held, and which key it was.
    pub held: bool,
    pub ringing: bool,
    pub key: u8,
}

/// A note to place: its key and, when the player wrote a tablature, its string (0 = lowest).
#[derive(Clone, Copy, Default)]
pub struct Want {
    pub key: u8,
    pub string: Option<u8>,
}

/// Where the first finger is and which frets are fretted now.
#[derive(Clone, Copy)]
pub struct Hand {
    pub at: f32,
}

fn cost(w: Want, s: usize, seen: &[Seen; STRINGS], hand: f32) -> Option<f32> {
    let f = w.key as i32 - seen[s].open as i32;
    if f > FRETS || f < if s == 0 { -DROP } else { 0 } {
        return None;
    }
    let mut c = 0.0;
    if f > 0 {
        let f = f as f32;
        // four fingers, a fret each; beyond them the hand moves
        c += (hand - f).max(0.0) * 0.8 + (f - hand - 3.0).max(0.0) * 0.8 + f * 0.09;
        // thick strings high up sound tubby: the thinner one is better if it has the note
        c += (f - 9.0).max(0.0) * 0.25;
    } else if f < 0 {
        c += 3.0;
    }
    if w.string == Some(s as u8) {
        c -= 1000.0;
    }
    // a string whose note is held is taken last, one that still rings only if it is worth it
    if seen[s].held {
        c += if seen[s].key == w.key {
            -0.5
        } else if (seen[s].key as i32 - w.key as i32).abs() <= 4 {
            1.65
        } else {
            4.8
        };
    } else if seen[s].ringing {
        c += if seen[s].key == w.key { -0.8 } else { 1.0 };
    }
    Some(c)
}

/// Lays out up to six notes, highest key first in `want`; `out` gets a string for each or `None`
/// when no string is left. Bounded: strings keep the order of the notes, so at most a few
/// hundred ways exist.
pub fn place(want: &[Want], seen: &[Seen; STRINGS], hand: Hand) -> [Option<u8>; STRINGS] {
    place_free(want, seen, hand, 0)
}
// Protect strings still being picked as part of a roll. The written
// string, when present, still takes priority.
pub(super) fn place_free(want: &[Want], seen: &[Seen; STRINGS], hand: Hand, busy: u8) -> [Option<u8>; STRINGS] {
    struct Try<'a> {
        busy: u8,
        want: &'a [Want],
        seen: &'a [Seen; STRINGS],
        hand: f32,
        best: f32,
        out: [Option<u8>; STRINGS],
    }
    fn go(t: &mut Try, i: usize, top: usize, used: u8, c: f32, lo: i32, hi: i32, now: &mut [Option<u8>; STRINGS]) {
        if c >= t.best {
            return;
        }
        if i == t.want.len() {
            let wide = (hi - lo - 3).max(0) as f32;
            let c = c + if hi > 0 { wide * wide * 2.5 } else { 0.0 };
            if c < t.best {
                (t.best, t.out) = (c, *now);
            }
            return;
        }
        for s in (0..STRINGS).rev() {
            // the order of keys and strings is the same unless the player says otherwise
            if used >> s & 1 == 1 || (s >= top && t.want[i].string != Some(s as u8)) {
                continue;
            }
            if let Some(k) = cost(t.want[i], s, t.seen, t.hand) {
                let f = t.want[i].key as i32 - t.seen[s].open as i32;
                let (lo, hi) = if f > 0 { (lo.min(f), hi.max(f)) } else { (lo, hi) };
                let k = k + if t.busy >> s & 1 == 1 && t.seen[s].key != t.want[i].key {
                    12.0
                } else {
                    0.0
                };
                now[i] = Some(s as u8);
                go(t, i + 1, s, used | 1 << s, c + k + 1000.0, lo, hi, now);
                now[i] = None;
            }
        }
        go(t, i + 1, top, used, c + 5000.0, lo, hi, now);
    }
    let want = &want[..want.len().min(STRINGS)];
    let mut t = Try {
        want,
        seen,
        busy,
        hand: hand.at,
        best: f32::INFINITY,
        out: [None; STRINGS],
    };
    go(&mut t, 0, STRINGS, 0, 0.0, 99, 0, &mut [None; STRINGS]);
    t.out
}

impl Hand {
    /// The hand goes where the fretted notes need it, no further.
    pub fn follow(&mut self, frets: impl Iterator<Item = i32>) {
        let (lo, hi) = frets.filter(|f| *f > 0).fold((99, 0), |(a, b), f| (a.min(f), b.max(f)));
        if hi > 0 {
            self.at = self.at.min(lo as f32).max(hi as f32 - 3.0).max(1.0);
        }
    }
}
