//! The two hands of a grand staff: which staff each note is written on. A fixed split at
//! middle C tears melodies and accompaniments apart, so the split follows the music: at every
//! attack the notes divide into a lower and an upper group, chosen over the whole part so
//! that each hand stays within reach, near its own register and close to where it just was.
//! The weights are fitted to printed piano music (Mozart, Schubert, the Schumanns, Joplin):
//! nine notes in ten land on the staff the publisher chose.

/// One attack: the notes starting together, low to high, as (key, index), and when
/// each of them ends.
pub struct Attack {
    pub start: u32,
    pub keys: Vec<(u8, usize)>,
    pub ends: Vec<u32>,
}

/// A hand's comfortable reach in semitones; past it every semitone costs.
const REACH: f32 = 12.0;

/// A hand falling silent just where its next note would come.
const BREAK: f32 = 0.3;

/// How many of each attack's lowest notes the left hand takes. `split` is the key the two
/// staves meet at (60 = middle C).
pub fn divide(attacks: &[Attack], split: u8) -> Vec<usize> {
    let split = split as f32;
    // per attack and choice: best cost so far, the choice before it, and where each hand is
    #[derive(Clone, Copy)]
    struct State {
        cost: f32,
        from: usize,
        left: f32,
        right: f32,
        /// When each hand lets go of what it holds.
        left_end: u32,
        right_end: u32,
    }
    let mut table: Vec<Vec<State>> = Vec::with_capacity(attacks.len());
    for a in attacks {
        let n = a.keys.len();
        let mut row = Vec::with_capacity(n + 1);
        for k in 0..=n {
            let (lo, hi) = a.keys.split_at(k);
            let span = |h: &[(u8, usize)]| h.last().map_or(0.0, |l| (l.0 - h[0].0) as f32);
            let mean = |h: &[(u8, usize)]| h.iter().map(|x| x.0 as f32).sum::<f32>() / h.len() as f32;
            let mut own = 0.0;
            for h in [lo, hi] {
                own += (span(h) - REACH).max(0.0) * 1.5;
            }
            // notes on the far side of the split need ledger lines
            for x in lo {
                own += ledger(x.0 as f32 - split);
            }
            for x in hi {
                own += ledger(split - x.0 as f32);
            }
            // a cut between two neighbouring notes should fall in a gap, not inside a chord
            if k > 0 && k < n {
                let gap = (a.keys[k].0 - a.keys[k - 1].0) as f32;
                own += (1.7 - gap).max(0.0) * 0.45;
            }
            let prev = table.last();
            let mut best = State { cost: f32::MAX, from: 0, left: split - 12.0, right: split + 12.0, left_end: 0, right_end: 0 };
            let sources = prev.map_or(1, |p| p.len());
            for j in 0..sources {
                let mut s = match prev {
                    Some(p) => State { from: j, ..p[j] },
                    None => State { cost: 0.0, ..best },
                };
                for (at, held, h, ends) in
                    [(&mut s.left, &mut s.left_end, lo, &a.ends[..k]), (&mut s.right, &mut s.right_end, hi, &a.ends[k..])]
                {
                    if h.is_empty() {
                        // a hand in the middle of a line does not stop for one note
                        if *held > 0 && *held <= a.start && *held + 6 > a.start {
                            s.cost += BREAK;
                        }
                        continue;
                    }
                    s.cost += (mean(h) - *at).abs() * 0.15;
                    // a hand holding a note is the wrong one for the next
                    if *held > a.start + 6 {
                        s.cost += 0.8;
                    }
                    *at = mean(h);
                    *held = (*held).max(ends.iter().copied().max().unwrap_or(0));
                }
                s.cost += own;
                if s.cost < best.cost {
                    best = s;
                }
            }
            row.push(best);
        }
        table.push(row);
    }
    let mut out = vec![0; attacks.len()];
    let mut k = match table.last() {
        Some(row) => (0..row.len()).min_by(|&a, &b| row[a].cost.total_cmp(&row[b].cost)).unwrap(),
        None => return out,
    };
    for i in (0..table.len()).rev() {
        out[i] = k;
        k = table[i][k].from;
    }
    out
}

/// What a note `past` semitones over the split costs: a note or two over is ordinary.
fn ledger(past: f32) -> f32 {
    if past <= 0.0 {
        0.0
    } else {
        0.005 * past + 0.0275 * (past - 4.4).max(0.0).powi(2)
    }
}
