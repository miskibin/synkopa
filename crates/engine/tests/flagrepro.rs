//! The flag-tails regression: a length the value table cannot spell exactly used to
//! shatter into a chopped piece plus a sliver below the smallest value, written as a 64th
//! with its whole flag stack and a tie -- the unreadable multi-tail stubs from the review
//! screenshot. A drag length now snaps to the nearest plain (undotted) spellable value
//! within a 16th: one clean notehead. Run verbose with `-- --nocapture`.
use wave_engine::notation::{notate_split, InNote};

fn n(midi: u8, at: f32, len: f32) -> InNote {
    InNote { midi, step: at, len }
}

fn heads(score: &wave_engine::notation::Score) -> Vec<&wave_engine::notation::NotEvent> {
    score.events.iter().filter(|e| !e.rest).collect()
}

#[test]
fn awkward_lengths_spell_as_single_clean_values() {
    // a voice of 2.75-step notes: each drawn length is 34 grid units -- unspellable, and
    // two units past the nearest value (a triplet quarter)
    let mut notes = Vec::new();
    let mut at = 0f32;
    while at + 2.75 <= 16.0 {
        notes.push(n(69, at, 2.75));
        at += 2.75;
    }
    let score = notate_split(&notes, 4.0, 16.0, Some(0), 1, 60);
    let hs = heads(&score);
    assert!(!hs.is_empty(), "the voice notates");
    for e in &hs {
        assert_eq!(e.note_type, "quarter", "no stub values, one clean head per note: {}", e.note_type);
        assert_eq!(e.tuplet, Some((3, 2)), "the nearest plain value is a triplet quarter");
        assert!(!e.tie_start && !e.tie_stop, "no tie chains on an awkward length");
        assert!(e.units >= 3, "no sliver pieces below the smallest value");
    }
    // sliver rests (the 2-unit gaps the snap leaves) stay in the timeline — they carry
    // the timing through the file — and the renderer leaves them undrawn
    assert!(score.events.iter().filter(|e| e.rest).all(|e| e.units != 34));
}

#[test]
fn half_bar_drags_read_as_halves_and_whole_bar_drags_as_wholes() {
    // the reported roll: a strummed D-minor progression, each chord drawn at ~7.25 steps
    // (88 grid units) on half-bar boundaries -- the nearest plain value is the half (96),
    // which lands exactly on the next chord. Whole-bar holds (184 units) snap to wholes.
    let mut notes = Vec::new();
    for bar in 0..2u32 {
        let base = (bar * 16) as f32;
        let mid = base + 8.0;
        notes.push(n(62, base, 7.25));
        notes.push(n(65, base, 7.25));
        notes.push(n(69, base, 7.25));
        notes.push(n(67, mid, 7.25));
        notes.push(n(60, mid, 7.25));
        notes.push(n(64, mid, 7.25));
        notes.push(n((50 - bar * 2) as u8, base, 15.25));
    }
    let score = notate_split(&notes, 4.0, 32.0, Some(0), 1, 60);
    let hs = heads(&score);
    assert!(!hs.is_empty());
    for e in &hs {
        assert!(e.units >= 6, "no slivers below a 32nd: {} units", e.units);
        assert_ne!(e.note_type, "64th", "no fake 64th stubs");
        // the melody chords sit on half-bar boundaries: one clean untied head each
        if matches!(e.midi, Some(62 | 65 | 69 | 67 | 60 | 64)) {
            assert!(
                ["half", "whole"].contains(&e.note_type.as_str()) && !e.tie_start && !e.tie_stop,
                "one clean head per chord note, got {} ({} units, tie {}->{})",
                e.note_type,
                e.units,
                e.tie_stop,
                e.tie_start,
            );
        }
    }
    // the long overlapping bass may tie (nothing plain fits between the chords), but it
    // spells big: no 32nd/64th pieces, and at most a head and one tied tail per hold
    let long: Vec<_> = hs.iter().filter(|e| matches!(e.midi, Some(50) | Some(48))).collect();
    assert!(!long.is_empty());
    for e in &long {
        assert!(e.units >= 24, "the long hold spells big: {} {} units", e.note_type, e.units);
    }
    let mut per_hold: std::collections::HashMap<(u8, u32), usize> = std::collections::HashMap::new();
    for e in &long {
        *per_hold.entry((e.midi.unwrap_or(0), e.measure)).or_insert(0) += 1;
    }
    for ((p, m), count) in per_hold {
        assert!(count <= 2, "hold {} in measure {} writes {} pieces", p, m, count);
    }
}

#[test]
fn exact_lengths_are_never_snapped() {
    // straight eighths stay eighths; an exact dotted value stays dotted
    let notes: Vec<_> = (0..8).map(|k| n(69, k as f32 * 2.0, 2.0)).collect();
    let score = notate_split(&notes, 4.0, 16.0, Some(0), 1, 60);
    for e in heads(&score) {
        assert_eq!(e.note_type, "eighth", "exact lengths keep their value");
        assert_eq!(e.tuplet, None);
    }
    let dotted: Vec<_> = (0..4).map(|k| n(69, k as f32 * 3.0, 1.5)).collect();
    let score = notate_split(&dotted, 4.0, 16.0, Some(0), 1, 60);
    for e in heads(&score) {
        assert_eq!((e.note_type.as_str(), e.dots), ("16th", 1), "an exact dotted length stays dotted");
    }
    // a chord voiced as a quarter against a dotted quarter: the strum ratio passes at
    // exactly 2:3, but two exact written durations are written rhythm — each keeps its
    // own length (and its own MusicXML duration), on a half-step offset ...
    let mixed = [n(60, 0.0, 4.0), n(64, 0.5, 6.0)];
    let score = notate_split(&mixed, 4.0, 16.0, Some(0), 1, 60);
    for (midi, units) in [(60u8, 48u32), (64, 72)] {
        let total: u32 = heads(&score).iter().filter(|e| e.midi == Some(midi)).map(|e| e.units).sum();
        assert_eq!(total, units, "midi {midi} keeps its exact written duration");
    }
    // ... and at a truly shared onset
    let shared = [n(60, 0.0, 4.0), n(64, 0.0, 6.0)];
    let score = notate_split(&shared, 4.0, 16.0, Some(0), 1, 60);
    for (midi, units) in [(60u8, 48u32), (64, 72)] {
        let total: u32 = heads(&score).iter().filter(|e| e.midi == Some(midi)).map(|e| e.units).sum();
        assert_eq!(total, units, "shared onset: midi {midi} keeps its exact written duration");
    }
}

#[test]
fn retriggers_of_one_pitch_stay_two_attacks() {
    // two C4s a 16th apart, the second overlapping the first: an overlap of one pitch is
    // a retrigger, not a strum — both attacks keep a head at their own onset, and nothing
    // is silently dropped
    let notes = [n(60, 0.0, 2.0), n(60, 1.0, 2.0)];
    let score = notate_split(&notes, 4.0, 8.0, Some(0), 1, 60);
    assert_eq!(score.dropped, 0, "no attack is silently dropped");
    let hs = heads(&score);
    assert_eq!(hs.len(), 2, "both attacks keep a head: {}", hs.len());
    assert!(
        (hs[0].onset - 0.0).abs() < 0.1 && (hs[1].onset - 1.0).abs() < 0.2,
        "each attack at its own onset: {} {}",
        hs[0].onset,
        hs[1].onset
    );
}

#[test]
fn prints_the_spelling_of_the_reported_roll() {
    // the reported roll's own lengths, verbose for the record
    let mut notes = Vec::new();
    for bar in 0..2u32 {
        let base = (bar * 16) as f32;
        notes.push(n(62, base, 7.25));
        notes.push(n(65, base, 7.25));
        notes.push(n(69, base, 7.25));
        notes.push(n(67, base + 7.5, 7.25));
        notes.push(n(60, base + 7.5, 7.25));
        notes.push(n(64, base + 7.5, 7.25));
        notes.push(n((50 - bar * 2) as u8, base, 15.25));
    }
    let score = notate_split(&notes, 4.0, 32.0, Some(0), 1, 60);
    for ev in &score.events {
        println!(
            "  midi {:3} onset {:6.2} units {:3} type {:>7} dots {} tuplet {:?} tie {}->{}",
            ev.midi.unwrap_or(0),
            ev.onset,
            ev.units,
            ev.note_type,
            ev.dots,
            ev.tuplet,
            ev.tie_stop,
            ev.tie_start,
        );
    }
    let mut notes = Vec::new();
    let mut at = 0f32;
    while at < 16.0 {
        notes.push(n(69, at, 2.75));
        at += 2.75;
    }
    let score = notate_split(&notes, 4.0, 16.0, Some(0), 1, 60);
    println!("--- voice of 2.75-step notes (spaced 2.75)");
    for ev in &score.events {
        println!(
            "  midi {:3} onset {:6.2} units {:3} type {:>7} dots {} tuplet {:?} tie {}->{}",
            ev.midi.unwrap_or(0),
            ev.onset,
            ev.units,
            ev.note_type,
            ev.dots,
            ev.tuplet,
            ev.tie_stop,
            ev.tie_start,
        );
    }
}
