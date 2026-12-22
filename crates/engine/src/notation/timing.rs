//! From played times to written ones. A pattern holds two kinds of rhythm: notes put on the
//! grid (drawn, stepped, imported), whose positions mean exactly what they say, and notes
//! played by hand, which sit a few milliseconds off every line. The first kind is copied; the
//! second is read beat by beat, each beat taking the simplest grid that explains its attacks.

use super::{Heard, InNote, UNITS_PER_STEP};

/// Units a position may be off a grid line and still count as put there.
const ON_LINE: f64 = 0.35;
/// Share of the attacks that must sit on grid lines for the part to count as written.
const WRITTEN_SHARE: f64 = 0.7;
/// Fewer attacks than this are taken as written: too few to tell.
const MIN_PLAYED: usize = 4;
/// Spread of hand timing around the beat, in units (≈ 23 ms at 120 BPM).
const HAND_SPREAD: f64 = 2.2;
/// A strum: members at most a 16th apart, the last at most three quarters of a beat in.
const STRUM_GAP: f64 = 12.0;
const STRUM_SPREAD: f64 = 36.0;

/// Whether a position lies on a line of the roll: 32nds and their triplets, and the lines
/// twice as fine for a note short enough to need them.
fn on_line(u: f64, len: f64) -> bool {
    let r = u.round();
    let i = r as i64;
    (u - r).abs() <= ON_LINE && (i % 6 == 0 || i % 8 == 0 || (len <= 9.0 && (i % 3 == 0 || i % 4 == 0)))
}

/// Marks the attacks of even runs: five, seven … equal notes from one beat to a later one, each
/// within what rounding to whole units and then to the grid can move it.
fn mark_runs(starts: &[f64], lined: &mut [bool]) {
    for i in 0..starts.len() {
        let from = starts[i].round();
        if from as i64 % 48 != 0 {
            continue;
        }
        for span in [48.0, 96.0] {
            let n = starts[i..].iter().take_while(|&&s| s < from + span - 1.5).count();
            let share = span / n as f64;
            if n >= 5 && (0..n).all(|k| (starts[i + k] - from - k as f64 * share).abs() <= 1.3) {
                lined[i..i + n].fill(true);
            }
        }
    }
}

/// The nearest whole unit for an attack or an end. A half-way point of the 64th grid that is
/// neither a 64th nor a triplet goes up, so two notes meeting there still meet.
fn to_units(u: f64) -> u32 {
    let r = u.max(0.0).round() as u32;
    if r.is_multiple_of(3) || r.is_multiple_of(4) {
        r
    } else {
        r.div_ceil(2) * 2
    }
}

pub struct Timing {
    pub notes: Vec<Heard>,
    /// The notes let go around their ends rather than on them.
    pub loose: bool,
    /// Notes written elsewhere than they sound, by their index.
    pub moved: std::collections::BTreeSet<u32>,
}

/// Reads the attacks of a part. `beat` is the meter's beat in units (72 in compound meters).
pub fn read(notes: &[InNote], beat: u32) -> Timing {
    struct Raw {
        start: f64,
        end: f64,
        ix: usize,
    }
    let mut raw: Vec<Raw> = notes
        .iter()
        .enumerate()
        .map(|(ix, n)| {
            let start = n.step.max(0.0) as f64 * UNITS_PER_STEP;
            Raw { start, end: start + (n.len.max(0.25) as f64) * UNITS_PER_STEP, ix }
        })
        .collect();
    raw.sort_by(|a, b| a.start.total_cmp(&b.start).then(notes[a.ix].midi.cmp(&notes[b.ix].midi)));
    let mut struck: Vec<f64> = raw.iter().map(|r| r.start).collect();
    struck.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let mut lined: Vec<bool> = struck.iter().enumerate().map(|(i, &s)| on_line(s, struck.get(i + 1).map_or(99.0, |n| n - s))).collect();
    mark_runs(&struck, &mut lined);
    let most = |hits: usize, of: usize| hits as f64 >= WRITTEN_SHARE * of as f64;
    let played = struck.len() >= MIN_PLAYED && !most(lined.iter().filter(|l| **l).count(), struck.len());
    let ends_lined = raw.iter().filter(|r| on_line(r.end, r.end - r.start) || struck.iter().any(|s| (s - r.end).abs() <= ON_LINE)).count();
    let loose = played || !most(ends_lined, raw.len());

    // chords: notes struck together, or strummed one after another and then held together
    let mut chords: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let mut j = i + 1;
        while j < raw.len() && joins(&raw[i..j], &raw[j], notes, played) {
            j += 1;
        }
        chords.push((i, j));
        i = j;
        // the closures above only read; a chord's shared time is set below
        fn joins(chord: &[Raw], next: &Raw, notes: &[InNote], played: bool) -> bool {
            let (first, last) = (&chord[0], &chord[chord.len() - 1]);
            if next.start - last.start < 0.01 && next.start - first.start < 0.01 {
                return true;
            }
            if chord.iter().any(|c| notes[c.ix].midi == notes[next.ix].midi) {
                return false; // a second attack on one key
            }
            if played && next.start - last.start <= HAND_SPREAD * 1.5 && next.start - first.start <= HAND_SPREAD * 3.0 {
                return true;
            }
            if next.start - last.start > STRUM_GAP || next.start - first.start > STRUM_SPREAD {
                return false;
            }
            // held together: every member still sounds for most of its length after the last
            // attack, and all of them let go at about the same time
            let len = |r: &Raw| r.end - r.start;
            let all = || chord.iter().chain(std::iter::once(next));
            let short = all().map(len).fold(f64::MAX, f64::min);
            let ends = all().map(|r| r.end).fold((f64::MAX, f64::MIN), |(l, h), e| (l.min(e), h.max(e)));
            let same_len = all().map(len).fold(0.0, f64::max) - short < 1.0;
            all().all(|r| r.end - next.start >= 0.6 * len(r))
                && (ends.1 - ends.0 <= 3.0 || same_len)
                && short >= 1.5 * (next.start - last.start)
        }
    }

    let mut starts: Vec<f64> = chords.iter().map(|&(a, b)| if played { raw[(a + b - 1) / 2].start } else { raw[a].start }).collect();
    if played {
        starts = by_beat(&starts, beat as f64);
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut moved = std::collections::BTreeSet::new();
    for (&(a, b), &at) in chords.iter().zip(&starts) {
        let start = to_units(at);
        // a strummed chord is written with one length: up to where its last note ends
        let strummed = !played && raw[b - 1].start - raw[a].start > 0.5;
        let end = raw[a..b].iter().map(|r| r.end).fold(0.0, f64::max);
        for r in &raw[a..b] {
            let e = if strummed { end } else { r.end };
            let firm = !loose && on_line(e, r.end - r.start);
            let mut units = to_units(e);
            if units <= start {
                units = start + 3;
            }
            let shift = (r.start - start as f64).abs().max((r.end - units as f64).abs());
            if shift > 0.5 {
                moved.insert(r.ix as u32);
            }
            out.push(Heard { start, end: units, firm, midi: notes[r.ix].midi, note_ix: r.ix as u32 });
        }
    }
    out.sort_by_key(|s| (s.start, s.end, s.midi));
    out.dedup_by(|a, b| a.midi == b.midi && a.start == b.start && a.end == b.end);
    Timing { notes: out, loose, moved }
}

/// Snaps hand-played attacks: every beat picks the grid with the least error, where a finer
/// grid has to earn its complexity and two attacks may not land on one line.
fn by_beat(starts: &[f64], beat: f64) -> Vec<f64> {
    // (line distance, complexity)
    let grids: &[(f64, f64)] = if beat > 60.0 {
        &[(72.0, 0.0), (24.0, 0.6), (12.0, 2.2), (6.0, 7.0), (8.0, 9.0), (36.0, 3.0)]
    } else {
        &[(48.0, 0.0), (24.0, 0.6), (12.0, 2.0), (6.0, 7.0), (16.0, 2.6), (8.0, 5.5)]
    };
    let mut out = starts.to_vec();
    let mut i = 0;
    while i < starts.len() {
        let from = ((starts[i] + 0.5 * HAND_SPREAD) / beat).floor() * beat;
        let n = starts[i..].iter().take_while(|&&s| s + 0.5 * HAND_SPREAD < from + beat).count().max(1);
        let mut best = (f64::MAX, grids[0].0);
        for &(line, cost) in grids {
            let mut total = cost;
            let mut last = if i > 0 { out[i - 1] } else { -1.0 };
            for &s in &starts[i..i + n] {
                let at = from + ((s - from) / line).round() * line;
                let err = (s - at) / HAND_SPREAD;
                total += (err * err).min(30.0);
                if at <= last {
                    total += 8.0;
                }
                last = at;
            }
            if total < best.0 {
                best = (total, line);
            }
        }
        for k in i..i + n {
            out[k] = from + ((starts[k] - from) / best.1).round() * best.1;
        }
        i += n;
    }
    out
}
