//! Clefs: the one each staff of a grand staff reads in, bar by bar. The upper staff starts in
//! treble and the lower in bass, and a staff changes when its hand settles in the other's
//! register — the left hand of a Mozart sonata high up, both hands low in a prelude — where
//! staying would mean bar after bar of ledger lines. A change costs the reader something, so
//! it has to pay for itself over the passage.

use super::{Clef, NotEvent};

/// A change of clef, in ledger lines.
const CHANGE: f32 = 18.0;
/// Each bar away from the staff's own clef.
const AWAY: f32 = 1.0;

/// The clef of both staves in each of `count` bars.
pub fn choose(events: &[NotEvent], count: usize) -> Vec<[Clef; 2]> {
    // the ledger lines each bar needs, by staff and clef
    let mut need = vec![[[0f32; 2]; 2]; count];
    for e in events {
        let (Some(letter), Some(octave)) = (e.step, e.octave) else { continue };
        let d = octave as i32 * 7 + letter as i32;
        for (c, clef) in [Clef::Treble, Clef::Bass].into_iter().enumerate() {
            let low = clef.bottom_line();
            let lines = ((low - d) / 2).max((d - low - 8) / 2).max(0) as f32;
            need[e.measure as usize][(e.staff == 2) as usize][c] += lines + 0.5 * (lines - 2.0).max(0.0);
        }
    }
    let mut out = vec![[Clef::Treble, Clef::Bass]; count];
    for staff in 0..2 {
        let away = |c: usize| if c == staff { 0.0 } else { AWAY };
        // the opening clef is free to choose, but leans to the staff's own
        let mut cost = [away(0) * 6.0, away(1) * 6.0];
        let mut from: Vec<[usize; 2]> = Vec::with_capacity(count);
        for bar in &need {
            let was = cost;
            let mut link = [0, 1];
            for c in 0..2 {
                let stay = was[c];
                let turn = was[1 - c] + CHANGE;
                if turn < stay {
                    link[c] = 1 - c;
                }
                cost[c] = stay.min(turn) + bar[staff][c] + away(c);
            }
            from.push(link);
        }
        let mut c = (cost[1] < cost[0]) as usize;
        for m in (0..count).rev() {
            out[m][staff] = if c == 0 { Clef::Treble } else { Clef::Bass };
            c = from[m][c];
        }
    }
    out
}
