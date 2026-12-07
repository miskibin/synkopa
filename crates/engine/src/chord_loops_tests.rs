use super::*;
use crate::chords::Quality;

/// Bars of 4/4 from beat 0.
fn bars(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| (i as f64 * 4.0, 4.0)).collect()
}

/// One chord per bar from `(root, quality)` names, merged like the decoder does.
fn song(per_bar: &[(u8, Quality)]) -> Vec<ChordSegment> {
    let mut out: Vec<ChordSegment> = vec![];
    for (i, &(root, quality)) in per_bar.iter().enumerate() {
        let start = i as f64 * 4.0;
        if let Some(l) = out.last_mut() {
            if l.root == root && l.quality == quality {
                l.end = start + 4.0;
                continue;
            }
        }
        out.push(ChordSegment { start, end: start + 4.0, root, quality, name: chord_name(root, quality, false), confidence: 0.8 });
    }
    out
}

const AM: (u8, Quality) = (9, Quality::Min);
const F: (u8, Quality) = (5, Quality::Maj);
const C: (u8, Quality) = (0, Quality::Maj);
const G: (u8, Quality) = (7, Quality::Maj);
const E: (u8, Quality) = (4, Quality::Maj);
const DM: (u8, Quality) = (2, Quality::Min);

fn names(l: &ChordLoop) -> Vec<&str> {
    l.chords.iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn a_four_bar_loop_over_the_whole_song() {
    let prog: Vec<_> = (0..24).map(|i| [AM, F, C, G][i % 4]).collect();
    let loops = find_loops(&song(&prog), &bars(24), 0, false, false, None);
    assert_eq!(loops.len(), 1, "{loops:?}");
    let l = &loops[0];
    assert_eq!(names(l), ["Am", "F", "C", "G"]);
    assert_eq!((l.start, l.len, l.bars, l.repeats), (0.0, 16.0, 4, 6));
    assert_eq!(l.spans, vec![[0.0, 96.0]]);
    assert!(l.agreement > 0.99);
    assert_eq!(l.chords[1].start, 4.0);
    assert_eq!(l.chords[3].end, 16.0);
}

#[test]
fn wrong_bars_are_outvoted() {
    let mut prog: Vec<_> = (0..32).map(|i| [AM, F, C, G][i % 4]).collect();
    // the model hears E instead of C twice, and Dm instead of F once
    prog[6] = E;
    prog[18] = E;
    prog[13] = DM;
    let loops = find_loops(&song(&prog), &bars(32), 0, false, false, None);
    let l = &loops[0];
    assert_eq!(names(l), ["Am", "F", "C", "G"]);
    assert_eq!(l.spans, vec![[0.0, 128.0]]);
    assert_eq!(l.repeats, 8);
    assert!(l.agreement < 1.0 && l.agreement > 0.85, "{}", l.agreement);
    // the corrected chords say how sure the vote was
    assert!(l.chords[2].confidence < 1.0);
}

#[test]
fn an_eight_bar_progression_is_not_cut_to_four() {
    let eight = [AM, F, C, G, AM, F, C, E];
    let prog: Vec<_> = (0..32).map(|i| eight[i % 8]).collect();
    let loops = find_loops(&song(&prog), &bars(32), 0, false, false, None);
    assert_eq!(loops[0].bars, 8, "{loops:?}");
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G", "Am", "F", "C", "E"]);
}

#[test]
fn two_chords_per_bar_and_held_chords() {
    // Am for two bars, then F C in one bar, then G: a three-bar... no, four-bar loop
    let mut segs = vec![];
    for r in 0..6 {
        let o = r as f64 * 16.0;
        for (a, b, (root, q)) in [(0.0, 8.0, AM), (8.0, 10.0, F), (10.0, 12.0, C), (12.0, 16.0, G)] {
            segs.push(ChordSegment { start: o + a, end: o + b, root, quality: q, name: chord_name(root, q, false), confidence: 0.7 });
        }
    }
    let loops = find_loops(&segs, &bars(24), 0, false, false, None);
    let l = &loops[0];
    assert_eq!(l.bars, 4);
    assert_eq!(names(l), ["Am", "F", "C", "G"]);
    assert_eq!(l.chords.iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(), vec![(0.0, 8.0), (8.0, 10.0), (10.0, 12.0), (12.0, 16.0)]);
}

#[test]
fn verse_and_chorus_are_two_loops_and_a_returning_verse_joins_its_loop() {
    let verse = [AM, F, C, G];
    let chorus = [F, G, C, AM];
    let mut prog = vec![];
    for _ in 0..4 {
        prog.extend(verse);
    }
    for _ in 0..2 {
        prog.extend(chorus);
    }
    for _ in 0..4 {
        prog.extend(verse);
    }
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false, None);
    assert_eq!(loops.len(), 2, "{loops:?}");
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G"]);
    assert_eq!(loops[0].spans, vec![[0.0, 64.0], [96.0, 160.0]]);
    assert_eq!(loops[0].repeats, 8);
    assert_eq!(names(&loops[1]), ["F", "G", "C", "Am"]);
    assert_eq!(loops[1].spans, vec![[64.0, 96.0]]);
}

#[test]
fn a_loop_after_an_intro_starts_where_the_song_enters_it() {
    let mut prog = vec![DM, DM];
    for _ in 0..6 {
        prog.extend([C, G, AM, F]);
    }
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false, None);
    assert_eq!(names(&loops[0]), ["C", "G", "Am", "F"]);
    assert_eq!(loops[0].start, 8.0);
}

#[test]
fn a_clip_cut_mid_loop_starts_on_the_songs_grid() {
    // bars 1..: the clip starts on song bar 1 of an Am F C G loop
    let prog: Vec<_> = (1..25).map(|i| [AM, F, C, G][i % 4]).collect();
    let segs: Vec<ChordSegment> = song(&prog).into_iter().map(|s| ChordSegment { start: s.start + 4.0, end: s.end + 4.0, ..s }).collect();
    let b: Vec<(f64, f64)> = (1..25).map(|i| (i as f64 * 4.0, 4.0)).collect();
    // the same bars starting where the recording does: the loop starts with the clip
    let loops = find_loops(&segs, &b, 1, false, false, None);
    assert_eq!(names(&loops[0]), ["F", "C", "G", "Am"]);
    assert_eq!(loops[0].start, 4.0);
    let loops = find_loops(&segs, &b, 1, true, false, None);
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G"]);
    assert_eq!(loops[0].start, 16.0);
}

#[test]
fn no_loop_in_a_through_composed_part_or_one_held_chord() {
    let prog = [AM, F, C, G, E, DM, C, AM, F, G, E, AM];
    assert!(find_loops(&song(&prog), &bars(prog.len()), 0, false, false, None).is_empty());
    assert!(find_loops(&song(&[AM; 16]), &bars(16), 0, false, false, None).is_empty());
    assert!(find_loops(&[], &bars(16), 0, false, false, None).is_empty());
    // too short to repeat twice
    assert!(find_loops(&song(&[AM, F, C, G, AM, F]), &bars(6), 0, false, false, None).is_empty());
}

#[test]
fn flats_spell_the_loop() {
    let prog: Vec<_> = (0..16).map(|i| [(10, Quality::Maj), (3, Quality::Maj)][i % 2]).collect();
    let l = &find_loops(&song(&prog), &bars(16), 0, false, true, None)[0];
    assert_eq!(names(l), ["Bb", "Eb"]);
    assert_eq!(l.bars, 2);
}

#[test]
fn a_loop_starts_where_it_first_plays_and_votes_over_every_stretch() {
    // a short first verse, the chorus, then a long verse with a misheard bar: the loop still starts at bar 1
    let (verse, chorus) = ([AM, F, C, G], [F, G, C, AM]);
    let mut prog = vec![];
    prog.extend(verse);
    prog.extend(verse);
    prog.extend(chorus);
    prog.extend(chorus);
    for _ in 0..6 {
        prog.extend(verse);
    }
    prog[30] = E;
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false, None);
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G"]);
    assert_eq!(loops[0].start, 0.0);
    assert_eq!(loops[0].spans, vec![[0.0, 32.0], [64.0, 160.0]]);
    assert_eq!(loops[0].repeats, 8);
}

#[test]
fn the_song_grid_counts_bars_of_another_signature() {
    // after four 3/4 bars, 4/4 bars from beat 12 are song bars 4, 5, …: a cut clip of C G C G there keeps both
    // repetitions (by beats alone, beat 12 would read as bar 3 and shift the loop a bar)
    let segs = song(&[C, G, C, G]).into_iter().map(|s| ChordSegment { start: s.start + 12.0, end: s.end + 12.0, ..s }).collect::<Vec<_>>();
    let b: Vec<(f64, f64)> = (0..4).map(|i| (12.0 + i as f64 * 4.0, 4.0)).collect();
    let loops = find_loops(&segs, &b, 4, true, false, None);
    assert_eq!(names(&loops[0]), ["C", "G"]);
    assert_eq!((loops[0].start, loops[0].repeats), (12.0, 2));
}

const BB: (u8, Quality) = (10, Quality::Maj);
const GM: (u8, Quality) = (7, Quality::Min);
const A: (u8, Quality) = (9, Quality::Maj);

/// A played song as a chord model hears it: per bar, its chords in equal parts; bar `i` starts at
/// `offset + i * bar` project beats (a tempo off the project's); a change in `early` bars is
/// heard half a beat before its place.
fn played(bars: &[Vec<(u8, Quality)>], offset: f64, bar: f64, early: impl Fn(usize) -> bool) -> Vec<ChordSegment> {
    let mut out: Vec<ChordSegment> = vec![];
    for (i, chords) in bars.iter().enumerate() {
        let start = offset + i as f64 * bar;
        for (j, &(root, quality)) in chords.iter().enumerate() {
            let at = start + j as f64 * bar / chords.len() as f64 - if early(i) { 0.5 } else { 0.0 };
            let end = start + (j + 1) as f64 * bar / chords.len() as f64;
            match out.last_mut() {
                Some(l) if l.root == root && l.quality == quality => l.end = end,
                Some(l) => {
                    l.end = at;
                    out.push(ChordSegment { start: at, end, root, quality, name: chord_name(root, quality, true), confidence: 0.8 });
                }
                None => out.push(ChordSegment { start: at, end, root, quality, name: chord_name(root, quality, true), confidence: 0.8 }),
            }
        }
    }
    out
}

/// Dm C | Bb F | Gm | A, `n` bars of it.
fn d_minor_loop(n: usize) -> Vec<Vec<(u8, Quality)>> {
    let lp = [vec![DM, (0, Quality::Maj)], vec![BB, F], vec![GM], vec![A]];
    (0..n).map(|i| lp[i % 4].clone()).collect()
}

#[test]
fn a_song_off_the_projects_grid_is_read_on_its_own_bar_lines() {
    // recorded at 98.5 BPM in a 100 BPM project, its first bar 1.35 beats in, a few changes strummed
    // early, and one repetition hears its Gm bar as Dm: the project's bar lines cut the loop
    // anywhere, a bar later and later
    let mut bars = d_minor_loop(40);
    bars[22] = vec![DM];
    let bar = 4.0 * 100.0 / 98.5;
    let segs = played(&bars, 1.35, bar, |i| i % 3 == 1);
    let grid: Vec<(f64, f64)> = (0..41).map(|i| (i as f64 * 4.0, 4.0)).collect();
    let fitted = fit_bars(&segs, &grid);
    // the fitted bar lines follow the song's within half a beat, to its end
    for (i, &(start, _)) in fitted.iter().enumerate().skip(1) {
        let nearest = (0..40).map(|k| (1.35 + k as f64 * bar - start).abs()).fold(f64::MAX, f64::min);
        assert!(nearest <= 0.5, "bar line {i} at {start}");
    }
    assert!(fitted.len() >= 38, "{}", fitted.len());
    let loops = find_loops(&segs, &fitted, 0, false, true, Some(2));
    assert_eq!(names(&loops[0]), ["Dm", "C", "Bb", "F", "Gm", "A"], "{loops:?}");
    assert_eq!(loops[0].bars, 4);
    assert!(loops[0].repeats >= 8, "{loops:?}");
}

#[test]
fn downbeats_a_little_apart_still_compare() {
    // a downbeat model's bars of 3.9 to 4.5 beats (a drifting tempo): every bar has the cells of a
    // four-beat bar, so the repetitions match
    let lens: Vec<f64> = (0..24).map(|i| [4.0, 4.47, 3.93, 4.1][i % 4]).collect();
    let mut grid = vec![];
    let mut at = 0.0;
    for &len in &lens {
        grid.push((at, len));
        at += len;
    }
    let bars = d_minor_loop(24);
    let mut segs: Vec<ChordSegment> = vec![];
    for (i, chords) in bars.iter().enumerate() {
        let (start, len) = grid[i];
        for (j, &(root, quality)) in chords.iter().enumerate() {
            let (a, b) = (start + j as f64 * len / chords.len() as f64, start + (j + 1) as f64 * len / chords.len() as f64);
            segs.push(ChordSegment { start: a, end: b, root, quality, name: chord_name(root, quality, true), confidence: 0.8 });
        }
    }
    let loops = find_loops(&segs, &grid, 0, false, true, Some(2));
    assert_eq!(names(&loops[0]), ["Dm", "C", "Bb", "F", "Gm", "A"], "{loops:?}");
    assert_eq!(loops[0].repeats, 6);
}

#[test]
fn stretches_of_one_loop_heard_differently_are_one_loop_read_from_the_tonic() {
    // the song enters on the Gm bar, plays the loop, leaves for 6 bars of something else, and comes
    // back with a misheard bar: one loop over both stretches, read from Dm
    let lp = d_minor_loop(4);
    let mut bars: Vec<Vec<(u8, Quality)>> = (2..14).map(|i| lp[i % 4].clone()).collect();
    bars.extend([vec![C], vec![G], vec![C], vec![G], vec![E], vec![E]]);
    let mut back = d_minor_loop(12);
    back[6] = vec![DM, DM];
    bars.extend(back);
    let segs = played(&bars, 0.0, 4.0, |i| i % 5 == 3);
    let loops = find_loops(&segs, &self::bars(bars.len()), 0, false, true, Some(2));
    assert_eq!(names(&loops[0]), ["Dm", "C", "Bb", "F", "Gm", "A"], "{loops:?}");
    assert_eq!(loops[0].spans.len(), 2, "{loops:?}");
    assert_eq!(loops[0].start, 8.0, "starts on the first Dm bar");
}

#[test]
fn a_seventh_heard_now_and_then_is_one_chord() {
    let g7m = (7, Quality::Min7);
    let bars: Vec<Vec<(u8, Quality)>> =
        d_minor_loop(24).into_iter().enumerate().map(|(i, b)| if i % 12 == 2 { vec![g7m] } else { b }).collect();
    let segs = played(&bars, 0.0, 4.0, |_| false);
    let loops = find_loops(&segs, &self::bars(24), 0, false, true, Some(2));
    assert_eq!(loops.len(), 1, "{loops:?}");
    assert_eq!(names(&loops[0]), ["Dm", "C", "Bb", "F", "Gm", "A"]);
}

#[test]
fn bars_of_unequal_length_are_not_fitted() {
    let grid = vec![(0.0, 4.0), (4.0, 3.0), (7.0, 4.0)];
    assert_eq!(fit_bars(&song(&[AM, F, C]), &grid), grid);
}

#[test]
fn a_chord_changed_late_does_not_hide_the_tonic_bar() {
    // F | Am G, the Am heard half a beat late: the second bar opens on F's last half beat until
    // that is given back, and the loop still starts on Am (A minor)
    let mut segs = vec![];
    for r in 0..8 {
        let at = r as f64 * 8.0;
        for (a, b, (root, quality)) in [(0.0, 4.5, F), (4.5, 6.0, AM), (6.0, 8.0, G)] {
            segs.push(ChordSegment { start: at + a, end: at + b, root, quality, name: chord_name(root, quality, false), confidence: 0.8 });
        }
    }
    let loops = find_loops(&segs, &bars(16), 0, false, false, Some(9));
    assert_eq!(names(&loops[0]), ["Am", "G", "F"], "{loops:?}");
    assert_eq!(loops[0].start, 4.0);
}

#[test]
fn a_turned_loop_counts_the_repetitions_that_fit() {
    // F | Am | G twice: started on Am, only one full repetition fits after it
    let prog = [F, AM, G, F, AM, G];
    let loops = find_loops(&song(&prog), &bars(6), 0, false, false, Some(9));
    assert_eq!(names(&loops[0]), ["Am", "G", "F"], "{loops:?}");
    assert_eq!(loops[0].start, 4.0);
    assert_eq!(loops[0].repeats, 1);
}

#[test]
fn a_missed_downbeat_does_not_wipe_out_the_loop() {
    let prog: Vec<_> = (0..32).map(|i| [AM, F, C, G][i % 4]).collect();
    // the section model misses the downbeat of bar 14: bar 13 reads 8 beats long
    let mut lines = bars(32);
    lines[13].1 = 8.0;
    lines.remove(14);
    let loops = find_loops(&song(&prog), &lines, 0, false, false, None);
    assert!(!loops.is_empty(), "the loop survives one bad bar");
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G"]);
}
