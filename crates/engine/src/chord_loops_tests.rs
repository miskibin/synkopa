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
    let loops = find_loops(&song(&prog), &bars(24), 0, false, false);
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
    let loops = find_loops(&song(&prog), &bars(32), 0, false, false);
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
    let loops = find_loops(&song(&prog), &bars(32), 0, false, false);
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
    let loops = find_loops(&segs, &bars(24), 0, false, false);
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
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false);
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
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false);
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
    let loops = find_loops(&segs, &b, 1, false, false);
    assert_eq!(names(&loops[0]), ["F", "C", "G", "Am"]);
    assert_eq!(loops[0].start, 4.0);
    let loops = find_loops(&segs, &b, 1, true, false);
    assert_eq!(names(&loops[0]), ["Am", "F", "C", "G"]);
    assert_eq!(loops[0].start, 16.0);
}

#[test]
fn no_loop_in_a_through_composed_part_or_one_held_chord() {
    let prog = [AM, F, C, G, E, DM, C, AM, F, G, E, AM];
    assert!(find_loops(&song(&prog), &bars(prog.len()), 0, false, false).is_empty());
    assert!(find_loops(&song(&[AM; 16]), &bars(16), 0, false, false).is_empty());
    assert!(find_loops(&[], &bars(16), 0, false, false).is_empty());
    // too short to repeat twice
    assert!(find_loops(&song(&[AM, F, C, G, AM, F]), &bars(6), 0, false, false).is_empty());
}

#[test]
fn flats_spell_the_loop() {
    let prog: Vec<_> = (0..16).map(|i| [(10, Quality::Maj), (3, Quality::Maj)][i % 2]).collect();
    let l = &find_loops(&song(&prog), &bars(16), 0, false, true)[0];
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
    let loops = find_loops(&song(&prog), &bars(prog.len()), 0, false, false);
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
    let loops = find_loops(&segs, &b, 4, true, false);
    assert_eq!(names(&loops[0]), ["C", "G"]);
    assert_eq!((loops[0].start, loops[0].repeats), (12.0, 2));
}
