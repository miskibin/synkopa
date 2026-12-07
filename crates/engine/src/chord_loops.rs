//! The chord loops of a song: most songs cycle one progression for a verse, another for the
//! chorus. Finding it saves reading 96 bars of chords to copy out four, and voting over every
//! repetition corrects the bars the chord model got wrong.
//!
//! The detected chords are sampled on a half-beat grid of the song's bars. A period of P bars
//! (1, 2, 3, 4, 6 or 8) holds wherever bar k sounds like bar k + P (one wrong bar is bridged
//! by comparing two periods apart). Each stretch where a period holds for at least two full
//! repetitions is a candidate; its loop is the most common chord on every cell over all the
//! repetitions. The shortest period that explains a stretch wins (four bars of Am F C G also
//! repeat every eight), unless a longer one fits clearly better (an eight-bar progression whose
//! second half differs in one chord). Stretches that play the same loop are one loop with
//! several spans (the verse coming back after the chorus).

use serde::Serialize;

use crate::chords::{chord_name, class, ChordSegment, NO_CHORD, QUALITIES};

/// The periods tried, in bars.
const PERIODS: [usize; 6] = [1, 2, 3, 4, 6, 8];
/// Grid cells per beat.
const CELLS_PER_BEAT: f64 = 2.0;
/// Two bars "sound alike" at this share of their chord cells equal.
const BAR_MATCH: f32 = 0.75;
/// A longer period replaces a shorter one that divides it only when it agrees this much better.
const LONGER_MARGIN: f32 = 0.05;
/// Loops reported at most.
const MAX_LOOPS: usize = 4;

/// A repeating chord progression of an audio clip.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChordLoop {
    /// Project beat where its first full repetition starts (a bar line).
    pub start: f64,
    /// Length in beats (whole bars).
    pub len: f64,
    pub bars: u32,
    /// The loop's chords, in beats from its start (`0..len`): on every cell the chord heard most
    /// often over the repetitions. `confidence` is the share of repetitions that agree.
    pub chords: Vec<ChordSegment>,
    /// Where the loop plays, project beats `[from, to)`, in song order.
    pub spans: Vec<[f64; 2]>,
    /// Full repetitions over all spans.
    pub repeats: u32,
    /// 0..1: share of the heard cells that agree with the loop.
    pub agreement: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Names loops in display order by total coverage across all their occurrences.
pub fn name_loops(loops: &mut [ChordLoop], sections: &[crate::structure::Section]) {
    let mut counts = std::collections::BTreeMap::new();
    for chord_loop in loops {
        let duration: f64 = chord_loop.spans.iter().map(|[a, b]| b - a).sum();
        let mut coverage = std::collections::BTreeMap::<_, f64>::new();
        for section in sections {
            let overlap: f64 = chord_loop.spans.iter().map(|[a, b]| (b.min(section.end) - a.max(section.start)).max(0.0)).sum();
            *coverage.entry(section.label).or_default() += overlap;
        }
        let mut winners = coverage.into_iter().filter(|(_, span)| duration > 0.0 && *span >= 0.6 * duration);
        chord_loop.name = match (winners.next(), winners.next()) {
            (Some((label, _)), None) => {
                let count = counts.entry(label).or_insert(0);
                *count += 1;
                let title = label.title();
                Some(if *count == 1 { title.to_owned() } else { format!("{title} {count}") })
            }
            _ => None,
        };
    }
}

/// One bar of the grid: where it starts and how long it is (beats), and its cells (a chord
/// class or [`NO_CHORD`]).
struct Bar {
    start: f64,
    len: f64,
    cells: Vec<usize>,
}

struct Candidate {
    period: usize,
    /// Bars `[from, to)` of the stretch.
    from: usize,
    to: usize,
    /// The bar the loop starts on (a full repetition starts here).
    phase: usize,
    /// Per bar of the loop, its cells.
    cells: Vec<Vec<usize>>,
    /// Per bar of the loop, per cell, the share of repetitions agreeing.
    support: Vec<Vec<f32>>,
    agreement: f32,
}

impl Candidate {
    fn repeats(&self) -> u32 {
        ((self.to - self.phase) / self.period) as u32
    }
    fn distinct_chords(&self) -> usize {
        let mut seen: Vec<usize> = self.cells.iter().flatten().copied().filter(|&c| c != NO_CHORD).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    }
}

/// The chord loops in `segments` (project beats), on the whole bars `bars` (`(start, len)` in
/// beats, consecutive, in song order; the first is song bar `first_bar`, 0-based). `cut`: the clip starts inside its audio (not where the
/// recording begins), so a loop running from the clip's start is started on the song's bar grid
/// instead. `flats` spells the names. Longest-playing first.
pub fn find_loops(segments: &[ChordSegment], bars: &[(f64, f64)], first_bar: usize, cut: bool, flats: bool) -> Vec<ChordLoop> {
    let grid: Vec<Bar> = bars.iter().map(|&(start, len)| sample_bar(segments, start, len)).collect();
    let n = grid.len();
    let mut cands: Vec<Candidate> = vec![];
    for &p in &PERIODS {
        if 2 * p > n {
            break;
        }
        // bar k repeats one period later, or one of the two is a lone misheard bar: it matches
        // neither neighbour a period away while those agree with each other
        let m = |a: usize, b: usize| a < n && b < n && bar_match(&grid[a], &grid[b]) >= BAR_MATCH;
        let misheard: Vec<bool> = (0..n)
            .map(|j| {
                let fits = (j >= p && m(j - p, j)) || m(j, j + p);
                let around =
                    (j >= p && m(j - p, j + p)) || (j < p && m(j + p, j + 2 * p)) || (j >= 2 * p && j + p >= n && m(j - 2 * p, j - p));
                !fits && around
            })
            .collect();
        let lone = |j: usize| misheard[j] && !(j > 0 && misheard[j - 1]) && !(j + 1 < n && misheard[j + 1]);
        let good: Vec<bool> = (0..n - p).map(|k| m(k, k + p) || lone(k) || lone(k + p)).collect();
        let mut k = 0;
        while k < good.len() {
            if !good[k] {
                k += 1;
                continue;
            }
            let from = k;
            while k < good.len() && good[k] {
                k += 1;
            }
            let to = k + p;
            if to - from < 2 * p {
                continue;
            }
            // the loop starts where the song entered it; a clip cut mid-loop starts on the song's grid
            let phase =
                if from == 0 && cut { (0..p).map(|o| from + o).find(|&b| (first_bar + b).is_multiple_of(p)).unwrap_or(from) } else { from };
            if to - phase < 2 * p {
                continue;
            }
            if let Some(c) = consensus(&grid, p, from, to, phase) {
                if c.distinct_chords() >= 2 {
                    cands.push(c);
                }
            }
        }
    }
    // a longer period that only repeats a shorter one (or fits barely better) gives way to it
    let keep: Vec<bool> = (0..cands.len())
        .map(|i| {
            let x = &cands[i];
            !cands.iter().any(|y| {
                y.period < x.period
                    && x.period.is_multiple_of(y.period)
                    && overlap(x, y) * 2 >= x.to - x.from
                    && (tiles(x, y) || x.agreement < y.agreement + LONGER_MARGIN)
            })
        })
        .collect();
    let mut cands: Vec<Candidate> = cands.into_iter().zip(keep).filter(|(_, k)| *k).map(|(c, _)| c).collect();
    cands.sort_by(|a, b| {
        let score = |c: &Candidate| (c.to - c.from) as f32 * c.agreement;
        score(b).total_cmp(&score(a)).then(a.period.cmp(&b.period)).then(a.from.cmp(&b.from))
    });
    // greedy: a stretch mostly covered by a better loop is that loop
    let mut chosen: Vec<Candidate> = vec![];
    for c in cands {
        if chosen.iter().all(|y| overlap(&c, y) * 2 < c.to - c.from) {
            chosen.push(c);
        }
    }
    // the same loop in several stretches is one loop, voted over all of them, starting where it first plays
    chosen.sort_by_key(|c| c.from);
    let mut groups: Vec<Vec<(Candidate, usize)>> = vec![];
    for c in chosen {
        let rot = groups.iter().position(|g| g[0].0.period == c.period && same_loop(&g[0].0.cells, &c.cells).is_some());
        match rot {
            Some(i) => {
                let r = same_loop(&groups[i][0].0.cells, &c.cells).unwrap_or(0);
                groups[i].push((c, r));
            }
            None => groups.push(vec![(c, 0)]),
        }
    }
    let mut out: Vec<ChordLoop> = groups
        .into_iter()
        .filter_map(|g| {
            let p = g[0].0.period;
            let members: Vec<(usize, usize, usize, usize)> = g.iter().map(|(c, r)| (c.from, c.to, c.phase, *r)).collect();
            let joint = vote(&grid, p, &members)?;
            let spans: Vec<(usize, usize)> = g.iter().map(|(c, _)| (c.from, c.to)).collect();
            let repeats = g.iter().map(|(c, _)| c.repeats()).sum();
            Some(to_loop(&grid, &joint, &spans, repeats, flats))
        })
        .collect();
    out.sort_by(|a, b| {
        let cover = |l: &ChordLoop| l.spans.iter().map(|s| s[1] - s[0]).sum::<f64>();
        cover(b).total_cmp(&cover(a)).then(a.start.total_cmp(&b.start))
    });
    out.truncate(MAX_LOOPS);
    out
}

fn sample_bar(segments: &[ChordSegment], start: f64, len: f64) -> Bar {
    let count = ((len * CELLS_PER_BEAT).round() as usize).max(1);
    let w = len / count as f64;
    let cells = (0..count)
        .map(|i| {
            let mid = start + (i as f64 + 0.5) * w;
            segments.iter().find(|s| s.start <= mid && mid < s.end).map_or(NO_CHORD, |s| class(s.root, s.quality))
        })
        .collect();
    Bar { start, len, cells }
}

/// Share of two bars' heard cells that are the same chord (0 for bars of another length or with
/// no chord at all).
fn bar_match(a: &Bar, b: &Bar) -> f32 {
    if a.cells.len() != b.cells.len() {
        return 0.0;
    }
    let (mut heard, mut same) = (0, 0);
    for (x, y) in a.cells.iter().zip(&b.cells) {
        if *x == NO_CHORD && *y == NO_CHORD {
            continue;
        }
        heard += 1;
        if x == y {
            same += 1;
        }
    }
    if heard == 0 {
        0.0
    } else {
        same as f32 / heard as f32
    }
}

/// The loop of period `p` over bars `from..to`, starting on bar `phase` (see [`vote`]).
fn consensus(grid: &[Bar], p: usize, from: usize, to: usize, phase: usize) -> Option<Candidate> {
    vote(grid, p, &[(from, to, phase, 0)])
}

/// The loop of period `p` heard over stretches `(from, to, phase, rot)`: bar `b` of a stretch is
/// place `(b - phase - rot) mod p` of the loop (a stretch that plays it from another bar has its
/// `rot`); per cell, the chord most of those bars play (a tie goes to a chord over silence, then
/// to the first heard). The loop starts on the first stretch's `phase`. None when the bars at
/// one place differ in length (a signature change).
fn vote(grid: &[Bar], p: usize, stretches: &[(usize, usize, usize, usize)]) -> Option<Candidate> {
    let (from, to, phase, _) = *stretches.first()?;
    let mut cells = Vec::with_capacity(p);
    let mut support = Vec::with_capacity(p);
    let (mut agree, mut heard) = (0usize, 0usize);
    for o in 0..p {
        let at: Vec<&Bar> = stretches
            .iter()
            .flat_map(|&(f, t, ph, rot)| (f..t).filter(move |b| (b + 2 * p - ph % p - rot) % p == o))
            .map(|b| &grid[b])
            .collect();
        let count = grid[phase + o].cells.len();
        if at.iter().any(|b| b.cells.len() != count) {
            return None;
        }
        let mut row = Vec::with_capacity(count);
        let mut sup = Vec::with_capacity(count);
        for i in 0..count {
            let mut votes: Vec<(usize, usize)> = vec![];
            for b in &at {
                let c = b.cells[i];
                match votes.iter_mut().find(|v| v.0 == c) {
                    Some(v) => v.1 += 1,
                    None => votes.push((c, 1)),
                }
            }
            let best = votes.iter().fold((NO_CHORD, 0usize), |m, v| if v.1 > m.1 || (v.1 == m.1 && m.0 == NO_CHORD) { *v } else { m });
            row.push(best.0);
            sup.push(best.1 as f32 / at.len().max(1) as f32);
            let silent = votes.iter().find(|v| v.0 == NO_CHORD).map_or(0, |v| v.1);
            if best.0 != NO_CHORD {
                agree += best.1;
            }
            heard += at.len() - silent;
        }
        cells.push(row);
        support.push(sup);
    }
    let agreement = if heard == 0 { 0.0 } else { agree as f32 / heard as f32 };
    Some(Candidate { period: p, from, to, phase, cells, support, agreement })
}

/// Bars both stretches cover.
fn overlap(a: &Candidate, b: &Candidate) -> usize {
    a.to.min(b.to).saturating_sub(a.from.max(b.from))
}

/// Whether the longer loop `x` is the shorter `y` played over and over (90 % of cells).
fn tiles(x: &Candidate, y: &Candidate) -> bool {
    let shift = (x.phase + y.period - y.phase % y.period) % y.period;
    let (mut same, mut all) = (0, 0);
    for (o, row) in x.cells.iter().enumerate() {
        let yrow = &y.cells[(o + shift) % y.period];
        if yrow.len() != row.len() {
            return false;
        }
        for (a, b) in row.iter().zip(yrow) {
            all += 1;
            if a == b {
                same += 1;
            }
        }
    }
    all > 0 && same * 10 >= all * 9
}

/// The bar rotation `r` that makes loop `b` loop `a` (`a[o]` ≈ `b[(o + r) % p]`, 90 % of cells),
/// if they are the same progression.
fn same_loop(a: &[Vec<usize>], b: &[Vec<usize>]) -> Option<usize> {
    let p = a.len();
    (0..p).find(|&r| {
        let (mut same, mut all) = (0, 0);
        for o in 0..p {
            let (x, y) = (&a[o], &b[(o + r) % p]);
            if x.len() != y.len() {
                return false;
            }
            for (u, v) in x.iter().zip(y) {
                all += 1;
                if u == v {
                    same += 1;
                }
            }
        }
        all > 0 && same * 10 >= all * 9
    })
}

fn to_loop(grid: &[Bar], c: &Candidate, spans: &[(usize, usize)], repeats: u32, flats: bool) -> ChordLoop {
    let mut chords: Vec<ChordSegment> = vec![];
    let mut at = 0.0;
    for (o, row) in c.cells.iter().enumerate() {
        let len = grid[c.phase + o].len;
        let w = len / row.len() as f64;
        for (i, &cls) in row.iter().enumerate() {
            let (a, b, s) = (at + i as f64 * w, at + (i + 1) as f64 * w, c.support[o][i]);
            match chords.last_mut() {
                Some(last) if cls != NO_CHORD && class(last.root, last.quality) == cls && (last.end - a).abs() < 1e-9 => {
                    let (la, lb) = ((last.end - last.start) as f32, (b - a) as f32);
                    last.confidence = (last.confidence * la + s * lb) / (la + lb);
                    last.end = b;
                }
                _ if cls == NO_CHORD => {}
                _ => {
                    let (root, quality) = ((cls / QUALITIES.len()) as u8, QUALITIES[cls % QUALITIES.len()]);
                    chords.push(ChordSegment { start: a, end: b, root, quality, name: chord_name(root, quality, flats), confidence: s });
                }
            }
        }
        at += len;
    }
    let beat_end = |b: usize| grid[b - 1].start + grid[b - 1].len;
    ChordLoop {
        name: None,
        start: grid[c.phase].start,
        len: at,
        bars: c.period as u32,
        chords,
        spans: spans.iter().map(|&(f, t)| [grid[f].start, beat_end(t)]).collect(),
        repeats,
        agreement: c.agreement,
    }
}

#[cfg(test)]
#[path = "chord_loops_tests.rs"]
mod tests;

#[cfg(test)]
mod structure_name_tests {
    use super::*;
    use crate::structure::{Section, SectionLabel};

    fn loop_at(spans: Vec<[f64; 2]>) -> ChordLoop {
        ChordLoop { start: 0.0, len: 4.0, bars: 1, chords: vec![], spans, repeats: 2, agreement: 1.0, name: None }
    }

    fn section(start: f64, end: f64, label: SectionLabel) -> Section {
        Section { start, end, label, confidence: 1.0 }
    }

    #[test]
    fn sums_disjoint_occurrences_and_numbers_shared_labels() {
        let mut loops = [loop_at(vec![[0.0, 5.0], [20.0, 25.0]]), loop_at(vec![[30.0, 40.0]])];
        let sections =
            [section(0.0, 3.0, SectionLabel::Verse), section(22.0, 25.0, SectionLabel::Verse), section(30.0, 40.0, SectionLabel::Verse)];
        name_loops(&mut loops, &sections);
        assert_eq!(loops.map(|l| l.name), [Some("Verse".into()), Some("Verse 2".into())]);
    }

    #[test]
    fn tied_or_missing_coverage_has_no_name() {
        let mut loops = [loop_at(vec![[0.0, 10.0]])];
        name_loops(&mut loops, &[section(0.0, 5.0, SectionLabel::Verse), section(5.0, 10.0, SectionLabel::Chorus)]);
        assert_eq!(loops[0].name, None);
        name_loops(&mut loops, &[section(0.0, 8.0, SectionLabel::Verse), section(0.0, 8.0, SectionLabel::Chorus)]);
        assert_eq!(loops[0].name, None);
        name_loops(&mut loops, &[section(0.0, 10.0, SectionLabel::Chorus)]);
        assert_eq!(loops[0].name.as_deref(), Some("Chorus"));
        name_loops(&mut loops, &[]);
        assert_eq!(loops[0].name, None);
    }
}
