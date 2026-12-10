//! Staff notation: turning the Piano roll's step notes into notated measures — durations,
//! ties, rests, accidentals and the grand-staff split — for the MusicXML exporter and the
//! staff view to share.
//!
//! Pure data: no project, no engine. Input times are 1/16 steps (the roll's unit), output
//! times are divisions (see [`DIVISIONS`]). This is deliberately not an engraving engine:
//! one part, two staves split at [`STAFF_SPLIT_MIDI`], two voices per staff at most (deeper
//! overlaps merge away — see [`Score::dropped`]), and spellings follow the key signature
//! rather than per-note choice.
//!
//! How a note becomes notation: quantize onto the division grid, chop at bar lines, split
//! the grand staff, assign voices (chords share one voice), chop at beat lines, merge
//! neighboring pieces that read as one longer value without hiding a strong beat, spell
//! each piece (longest single notehead first, ties for the rest), infer rests from the
//! gaps, then hang accidentals where the spelling leaves the measure's sounding state.

use std::collections::HashMap;

use serde::Serialize;

/// MusicXML divisions per quarter note. 48 makes every roll snap exact: a 1/16 step is 12
/// units, a 1/64 is 3, a 1/16 triplet is 8, a 1/48 triplet is 4.
pub const DIVISIONS: u32 = 48;
/// Units per 1/16 step: `DIVISIONS / 4`.
pub const UNITS_PER_STEP: f64 = 12.0;
/// Notes at and above this MIDI key sit on the treble staff, the rest on the bass staff.
pub const STAFF_SPLIT_MIDI: u8 = 60;

/// One input note: a [`crate::model::Note`] without the fields notation ignores
/// (channel, velocity, pan, …). `step`/`len` are 1/16 steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InNote {
    pub midi: u8,
    pub step: f32,
    pub len: f32,
}

/// An accidental glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Acc {
    Sharp,
    Flat,
    Natural,
}

/// One notated event: a note or a rest on a staff, laid out inside one measure.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotEvent {
    /// 0-based measure index.
    pub measure: u32,
    /// 1 = treble, 2 = bass.
    pub staff: u8,
    /// 1 or 2 within its staff.
    pub voice: u8,
    pub rest: bool,
    /// A rest spanning the whole measure (`<rest measure="yes"/>`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub measure_rest: bool,
    /// Letter 0 = C … 6 = B, `alter` -1..=1, `octave` in MusicXML's sense (C4 = 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alter: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave: Option<i8>,
    /// The accidental glyph to draw, when this event leaves the measure's sounding state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accidental: Option<Acc>,
    /// Sounding length including dots, in units (the MusicXML `<duration>`).
    pub units: u32,
    /// The notehead/stem glyph: "breve", "whole", "half", "quarter", "eighth", "16th" …
    pub note_type: String,
    pub dots: u8,
    /// The tuplet the value belongs to, as (notes played, notes replaced): `(3, 2)` a
    /// triplet, `(5, 4)` a quintuplet. `None` for a straight value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuplet: Option<(u8, u8)>,
    pub tie_start: bool,
    pub tie_stop: bool,
    /// Pattern steps, quantized to the division grid: where this starts in the roll, for
    /// hit-testing and editing.
    pub onset: f32,
    /// Pattern steps, quantized.
    pub len_steps: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<u8>,
    /// Index into the caller's input slice, so a notated event traces back to the note it
    /// came from (tie pieces share one index). `None` for rests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_ix: Option<u32>,
    /// The stored pattern step this note started at, before strum grouping or grid
    /// rounding moved the drawn onset: a drawn head matches selection against this, not
    /// against `onset`. `None` for rests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_step: Option<f32>,
    /// The head absorbed a near-miss remainder (see `emit_span`): it is written under a
    /// tuplet's glyph but not played under its ratio, so the file carries its `units`
    /// instead of the ratio's share.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub absorbed: bool,
}

/// One measure of the layout.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotMeasure {
    pub index: u32,
    pub units: u32,
}

/// The notation of one pattern's notes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub divisions: u32,
    pub time_num: u8,
    pub time_den: u8,
    /// Key signature: -7..=7, 0 = no sharps or flats.
    pub fifths: i8,
    /// The MusicXML `<mode>` text, when the scale maps to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub measures: Vec<NotMeasure>,
    /// Ordered by measure, staff, voice, onset.
    pub events: Vec<NotEvent>,
    /// Notes merged away because two voices were already sounding past each other.
    pub dropped: usize,
    /// Notes whose notation onset or end sits between the roll's 1/16 steps (they were
    /// rounded onto the division grid).
    pub quantized: usize,
}

// -------------------------------------------------------------- pitches and keys

const LETTER_PC: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// Letter/alter/octave for a MIDI key: `prefer_flats` picks the spelling side for the
/// chromatic notes outside the key signature. The octave follows MusicXML (C4 = 60), so
/// MIDI keys 0..11 read as octave -1.
pub fn spell(midi: u8, prefer_flats: bool) -> (u8, i8, i8) {
    let pc = midi % 12;
    // A sharp respells the natural a semitone below (pc 3 = D#); a flat respells the
    // natural a semitone above (pc 3 = Eb) — different staff positions, same key.
    const SHARP_LETTER: [u8; 12] = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6];
    const SHARP_ALTER: [i8; 12] = [0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 1, 0];
    const FLAT_LETTER: [u8; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    const FLAT_ALTER: [i8; 12] = [0, -1, 0, -1, 0, 0, -1, 0, -1, 0, -1, 0];
    let (letter, alter) = if prefer_flats {
        (FLAT_LETTER[pc as usize], FLAT_ALTER[pc as usize])
    } else {
        (SHARP_LETTER[pc as usize], SHARP_ALTER[pc as usize])
    };
    (letter, alter, midi as i8 / 12 - 1)
}

/// The MIDI key of a spelled note (the inverse of [`spell`]); `None` outside 0..=127.
pub fn letter_midi(letter: u8, alter: i8, octave: i8) -> Option<u8> {
    let k = (octave as i32 + 1) * 12 + LETTER_PC[letter as usize % 7] as i32 + alter as i32;
    u8::try_from(k).ok().filter(|&k| k <= 127)
}

/// Major-key tonic pitch class → signature position (Gb doubles as pc 6, the flat side,
/// matching the engine's flats-first note names).
const TONIC_FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, -6, 1, -4, 3, -2, 5];

fn tonic_pc_of_fifths(f: i8) -> u8 {
    TONIC_FIFTHS.iter().position(|&t| t == f).expect("fifths within the table") as u8
}

/// The key signature a project key + scale reads as: fifths and the MusicXML `<mode>`
/// text. `None` (no key set) or the chromatic scale give no signature. The signature is
/// the parent major/minor key's (D dorian reads as C major: no accidentals).
pub fn key_fifths(key: Option<u8>, scale: u32) -> (i8, Option<&'static str>) {
    let Some(k) = key else { return (0, None) };
    if scale == 0 {
        return (0, None);
    }
    let (tonic, mode) = match scale {
        1 | 3 => (k, if scale == 1 { "major" } else { "major pentatonic" }),
        2 | 4 | 5 | 6 => (
            (k + 3) % 12, // the relative major
            match scale {
                2 => "minor",
                4 => "minor pentatonic",
                5 => "harmonic minor",
                _ => "blues",
            },
        ),
        7 => ((k + 10) % 12, "dorian"),
        8 => ((k + 8) % 12, "phrygian"),
        9 => ((k + 8) % 12, "phrygian dominant"),
        10 => ((k + 7) % 12, "lydian"),
        11 => ((k + 5) % 12, "mixolydian"),
        _ => return (0, None),
    };
    (TONIC_FIFTHS[tonic as usize], Some(mode))
}

/// The reverse of [`key_fifths`]: a signature reads back as a project key + scale id,
/// best-effort for the scales no signature distinguishes.
pub fn key_scale_from_fifths(fifths: i8, mode: Option<&str>) -> (Option<u8>, u32) {
    let f = fifths.clamp(-6, 6);
    let major = tonic_pc_of_fifths(f);
    let down = |n: u8| (major + 24 - n) % 12;
    match mode {
        None | Some("major") | Some("ionian") => (Some(major), 1),
        Some("minor") | Some("aeolian") => (Some(down(3)), 2),
        Some("harmonic minor") => (Some(down(3)), 5),
        Some("dorian") => (Some(down(10)), 7),
        Some("phrygian") => (Some(down(8)), 8),
        Some("lydian") => (Some(down(7)), 10),
        Some("mixolydian") => (Some(down(5)), 11),
        _ => (Some(major), 1),
    }
}

/// The pattern bar length (beats) as a time signature, smallest sensible unit first.
pub fn bar_to_time_sig(bar_beats: f64) -> (u8, u8) {
    for den in [4u8, 2, 8, 16, 1] {
        let num = bar_beats * den as f64 / 4.0;
        let n = num.round();
        if n >= 1.0 && n <= crate::model::MAX_SIG_NUM as f64 && (num - n).abs() < 1e-6 {
            return (n as u8, den);
        }
    }
    // Off-grid bar: the nearest whole count in quarters.
    (bar_beats.round().clamp(1.0, crate::model::MAX_SIG_NUM as f64) as u8, 4)
}

/// Time signature → bar length in beats (the inverse of [`bar_to_time_sig`]).
pub fn time_sig_to_bar(num: u8, den: u8) -> f64 {
    num as f64 * 4.0 / den as f64
}

/// The per-letter alteration a key signature puts in effect.
fn key_alter_of_letter(fifths: i8, letter: u8) -> i8 {
    const SHARP_ORDER: [u8; 7] = [3, 0, 4, 1, 5, 2, 6]; // F C G D A E B
    const FLAT_ORDER: [u8; 7] = [6, 2, 5, 1, 4, 0, 3]; // B E A D G C F
    if fifths > 0 {
        if SHARP_ORDER[..(fifths as usize).min(7)].contains(&letter) {
            1
        } else {
            0
        }
    } else if fifths < 0 {
        if FLAT_ORDER[..((-fifths) as usize).min(7)].contains(&letter) {
            -1
        } else {
            0
        }
    } else {
        0
    }
}

// -------------------------------------------------------------- durations

/// A representable single notehead: straight, dotted, or a triplet.
#[derive(Clone, Copy, Debug)]
struct Value {
    units: u32,
    /// Index into `TYPE_NAMES` (shared with triplets: a t-16th draws "16th").
    type_ix: u8,
    dots: u8,
    tuplet: bool,
}

const TYPE_NAMES: [&str; 8] = ["breve", "whole", "half", "quarter", "eighth", "16th", "32nd", "64th"];
/// Units per note type, longest first (`divisions` = 48).
const TYPE_UNITS: [u32; 8] = [384, 192, 96, 48, 24, 12, 6, 3];
/// Triplet (2/3) units per note type, longest first.
const TRIPLET_UNITS: [u32; 8] = [256, 128, 64, 32, 16, 8, 4, 2];

fn representable() -> Vec<Value> {
    let mut out = Vec::new();
    for (ix, &base) in TYPE_UNITS.iter().enumerate() {
        out.push(Value { units: base, type_ix: ix as u8, dots: 0, tuplet: false });
        if base % 2 == 0 {
            out.push(Value { units: base * 3 / 2, type_ix: ix as u8, dots: 1, tuplet: false });
        }
        if base % 4 == 0 {
            out.push(Value { units: base * 7 / 4, type_ix: ix as u8, dots: 2, tuplet: false });
        }
    }
    for (ix, &base) in TRIPLET_UNITS.iter().enumerate() {
        out.push(Value { units: base, type_ix: ix as u8, dots: 0, tuplet: true });
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.units));
    out
}

fn exact_value(units: u32, table: &[Value]) -> Option<Value> {
    table.iter().copied().find(|v| v.units == units)
}

/// The straight units of the note type an event is written as (the reverse of its name).
pub fn type_units(name: &str) -> Option<u32> {
    TYPE_NAMES.iter().position(|n| *n == name).map(|ix| TYPE_UNITS[ix])
}

// -------------------------------------------------------------- chopping and spelling

/// A piece of an input note (or a rest span while filling), measure-relative.
#[derive(Clone, Copy, Debug)]
struct Seg {
    start: u32,
    end: u32,
    midi: u8,
    note_ix: u32,
    /// The input note's raw step: where the note began before any notation normalization
    /// moved the drawn onset, so a drawn head still traces to its note.
    src: f32,
    tie_stop: bool,
    tie_start: bool,
}

/// The strongest boundaries two neighboring pieces must not merge across: the downbeat,
/// and the halfway point of even meters.
fn strong_boundaries(measure_units: u32, num: u8) -> Vec<u32> {
    let mut out = vec![0];
    if num.is_multiple_of(2) {
        out.push(measure_units / 2);
    }
    out
}

/// The meter's beat groups: the regions a value's spelling stays inside. Compound meters
/// (6/8, 9/8 …) group three small beats into one dotted region.
fn region_units(den: u8, num: u8) -> u32 {
    let beat = 192 / den as u32;
    if num.is_multiple_of(3) && den >= 8 {
        beat * 3
    } else {
        beat
    }
}

fn chop_regions(s: Seg, region: u32) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut cur = s.start;
    while cur < s.end {
        let cut = ((cur / region + 1) * region).min(s.end);
        out.push(Seg { start: cur, end: cut, ..s });
        cur = cut;
    }
    out
}

/// Merge each input note's pieces into the longest values the strong beats allow, then
/// restore the timeline order. Chord members' pieces interleave in the voice (same onsets),
/// so the merge runs per note — adjacent-piece merging would see another note's piece in
/// between and stop.
fn merge_by_note(pieces: Vec<Seg>, strong: &[u32], table: &[Value]) -> Vec<Seg> {
    let mut pieces = pieces;
    pieces.sort_by_key(|s| (s.note_ix, s.start));
    let mut out: Vec<Seg> = Vec::with_capacity(pieces.len());
    let mut i = 0;
    while i < pieces.len() {
        let ix = pieces[i].note_ix;
        let run = pieces[i..].iter().take_while(|s| s.note_ix == ix).count();
        out.extend(merge_spans(pieces[i..i + run].to_vec(), strong, table));
        i += run;
    }
    // Ties chain in note order: chord members' pieces interleave in the timeline, so the
    // flags are set while grouped by note, before the timeline order returns.
    relink_ties(&mut out);
    out.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end)));
    out
}

/// Claim a group for one voice: the voice's cursor moves to the group's far end and every
/// member records the voice, so a tie over the next barline finds it again.
fn put_group(group: &[Seg], vi: usize, voices: &mut [Vec<Seg>; 2], end_of: &mut [u32; 2], voice_of: &mut HashMap<u32, u8>) {
    let longest = group.iter().map(|s| s.end).max().unwrap_or(0);
    voices[vi].extend(group.iter().copied());
    end_of[vi] = end_of[vi].max(longest);
    for s in group {
        voice_of.insert(s.note_ix, vi as u8);
    }
}

/// Merge neighboring pieces of one voice into longer values where that does not hide a
/// strong beat. Notes merge only within one input note; rests merge freely. A piece below
/// a 32nd — the smallest values plus their triplet siblings — is absorbed by its neighbour
/// wherever it falls: it would read as a stub with a flag stack, below notation's
/// resolution. And pieces whose joined length nearly spells one value read as that value —
/// one clean head where the chopped spelling would shatter (the same near-miss the length
/// snap forgives, here for pieces a beat line forced apart).
fn merge_spans(spans: Vec<Seg>, strong: &[u32], table: &[Value]) -> Vec<Seg> {
    let spells =
        |units: u32| exact_value(units, table).is_some() || table.iter().copied().any(|v| v.units <= units && units - v.units <= 6);
    let mut out: Vec<Seg> = Vec::with_capacity(spans.len());
    for s in spans {
        if let Some(last) = out.last_mut() {
            let tiny = (s.end - s.start) < 5 || (last.end - last.start) < 5;
            if last.note_ix == s.note_ix
                && last.end == s.start
                && (tiny || ((!strong.contains(&s.start) || last.start == 0) && spells(last.end - last.start + (s.end - s.start))))
            {
                last.end = s.end;
                last.tie_start = s.tie_start;
                continue;
            }
        }
        out.push(s);
    }
    out
}

/// Tie the neighboring pieces of one input note back together: after merging, the pieces
/// of a note that couldn't merge (they hide a strong beat) still read as one note, so the
/// chain gets start/stop flags. Flags the measure chop already set (across barlines) stay.
fn relink_ties(segs: &mut [Seg]) {
    let mut i = 0;
    while i < segs.len() {
        let ix = segs[i].note_ix;
        let run = segs[i..].iter().take_while(|s| s.note_ix == ix).count();
        for (k, s) in segs[i..i + run].iter_mut().enumerate() {
            s.tie_stop = k > 0 || s.tie_stop;
            s.tie_start = k + 1 < run || s.tie_start;
        }
        i += run;
    }
}

/// A tuplet member as [`tuplet_runs`] finds it: the ratio it plays under and the value it is
/// written as.
#[derive(Clone, Copy)]
struct Member {
    actual: u8,
    normal: u8,
    type_ix: u8,
}

/// The tuplets the value table cannot spell a note at a time — five, six or seven to the
/// beat — read as runs: notes of one staff that follow one another without a gap, fill one
/// straight value and each lie within a 64th of the span's equal share. A run the table
/// spells anyway (three exact triplets) is left to it. Returns each member by note index;
/// where more than one run could start at the same note, the one whose notes sit nearest
/// the equal share wins, the shorter of two equal ones.
fn tuplet_runs(list: &[Seg], table: &[Value]) -> HashMap<u32, Member> {
    // the notes sounding together: (first index, common end, every note a whole one)
    let mut groups: Vec<(usize, u32, bool)> = Vec::new();
    let mut i = 0;
    while i < list.len() {
        let n = 1 + list[i + 1..].iter().take_while(|s| s.start == list[i].start).count();
        let end = list[i..i + n].iter().map(|s| s.end).max().unwrap();
        groups.push((i, end, list[i..i + n].iter().all(|s| s.end == end && !s.tie_start && !s.tie_stop)));
        i += n;
    }
    let group_end = |g: usize| groups.get(g + 1).map_or(list.len(), |x| x.0);
    let len_of = |g: usize| groups[g].1 - list[groups[g].0].start;
    let straight = |units: u32| table.iter().copied().find(|v| !v.tuplet && v.units == units);
    let mut out = HashMap::new();
    let mut a = 0;
    while groups[a..].iter().take(3).count() == 3 {
        let mut best: Option<(usize, Member, f32)> = None;
        if groups[a].2 {
            let start = list[groups[a].0].start;
            // every group the run takes must be whole and touch the one before it; the loop
            // starts at a + 2, so the group right after `a` gets its check here too
            let mut upto = a;
            for j in a + 2..groups.len() {
                let (_, end, _) = groups[j];
                let mut chain = true;
                while upto < j {
                    if !groups[upto + 1].2 || list[groups[upto + 1].0].start != groups[upto].1 {
                        chain = false;
                        break;
                    }
                    upto += 1;
                }
                // a gap, a tied note or a chord of uneven lengths ends the run
                if !chain {
                    break;
                }
                let (span, k) = (end - start, (j - a + 1) as u32);
                if straight(span).is_none() {
                    continue;
                }
                let ideal = span as f32 / k as f32;
                // the written value: the shortest straight one the notes are at least as long
                // as (the table runs longest first, so it is scanned from its short end)
                let Some(written) = table.iter().rev().copied().find(|v| !v.tuplet && v.dots == 0 && v.units as f32 >= ideal) else {
                    break;
                };
                if span % written.units != 0 {
                    continue;
                }
                let normal = span / written.units;
                if normal == k {
                    // straight notes of that value fill the span: no tuplet starts at `a`
                    break;
                }
                let cost = (a..=j).map(|g| (len_of(g) as f32 - ideal).abs()).fold(0f32, f32::max);
                let unspellable = list[groups[a].0..group_end(j)].iter().any(|s| exact_value(s.end - s.start, table).is_none());
                if cost > 2.0 || !unspellable {
                    continue;
                }
                if best.is_none_or(|(_, _, c)| cost < c) {
                    best = Some((j, Member { actual: k as u8, normal: normal as u8, type_ix: written.type_ix }, cost));
                }
            }
        }
        match best {
            Some((j, member, _)) => {
                for s in &list[groups[a].0..group_end(j)] {
                    out.insert(s.note_ix, member);
                }
                a = j + 1;
            }
            None => a += 1,
        }
    }
    out
}

/// An event being laid out, plus its measure-relative position for ordering and the
/// accidental pass.
struct Temp {
    start: u32,
    ev: NotEvent,
}

/// Greedy-fill `[start, end)` with the longest representable values, tied when the span is
/// one note. Span bounds are even and the smallest value is 2 units, so this always
/// covers the span.
fn emit_span(out: &mut Vec<Temp>, start: u32, end: u32, seg: Option<&Seg>, prefer_flats: bool, table: &[Value], measure: u32) {
    let mut p = start;
    while p < end {
        let rem = end - p;
        let mut v = table.iter().copied().find(|v| v.units <= rem).unwrap_or_else(|| {
            let last = table.last().expect("value table never empty");
            // shorter than any value: a plain 64th of what is left, not a tuplet's
            Value { units: rem, type_ix: last.type_ix, dots: 0, tuplet: false }
        });
        // A remainder of a 32nd or less would come out as a stub — a 32nd or a fake 64th
        // with its flag stack tied to the head before it. The head absorbs it instead:
        // one note at its spelled value, holding a hair longer. The file keeps the true
        // duration: `absorbed` tells the exporter the glyph's ratio is not the played one.
        let mut absorbed = false;
        if rem - v.units <= 6 && p + v.units < end {
            v.units = rem;
            absorbed = true;
        }
        // Pieces past the first continue the note; pieces before the end continue into
        // the next piece (the last piece's start flag comes from the caller below).
        let tie_stop = p > start || (p == start && seg.is_some_and(|s| s.tie_stop));
        let tie_start = p + v.units < end;
        let mut t = if let Some(s) = seg {
            note_event(s, v, v.tuplet.then_some((3, 2)), p, (tie_start, tie_stop), prefer_flats, measure)
        } else {
            Temp::rest(measure, p, v)
        };
        t.ev.absorbed = absorbed;
        out.push(t);
        p += v.units;
    }
    if seg.is_some() {
        if let Some(last) = out.last_mut() {
            last.ev.tie_start = seg.is_some_and(|s| s.tie_start) && last.start + last.ev.units == end;
        }
    }
}

/// One notehead of the input note `s`: the spelled pitch carrying the value `v`, a tuplet's
/// under `ratio`; `ties` says whether the piece starts and whether it stops a tie.
fn note_event(s: &Seg, v: Value, ratio: Option<(u8, u8)>, start: u32, ties: (bool, bool), prefer_flats: bool, measure: u32) -> Temp {
    let (letter, alter, octave) = spell(s.midi, prefer_flats);
    Temp {
        start,
        ev: NotEvent {
            measure,
            staff: 0, // the caller fills staff and voice
            voice: 0,
            rest: false,
            measure_rest: false,
            step: Some(letter),
            alter: Some(alter),
            octave: Some(octave),
            accidental: None,
            units: v.units,
            note_type: TYPE_NAMES[v.type_ix as usize].into(),
            dots: v.dots,
            tuplet: ratio,
            tie_start: ties.0,
            tie_stop: ties.1,
            onset: 0.0,
            len_steps: v.units as f32 / UNITS_PER_STEP as f32,
            midi: Some(s.midi),
            note_ix: Some(s.note_ix),
            src_step: Some(s.src),
            absorbed: false,
        },
    }
}

impl Temp {
    fn rest(measure: u32, start: u32, v: Value) -> Self {
        Temp {
            start,
            ev: NotEvent {
                measure,
                staff: 0,
                voice: 0,
                rest: true,
                measure_rest: false,
                step: None,
                alter: None,
                octave: None,
                accidental: None,
                units: v.units,
                note_type: TYPE_NAMES[v.type_ix as usize].into(),
                dots: v.dots,
                tuplet: v.tuplet.then_some((3, 2)),
                tie_start: false,
                tie_stop: false,
                onset: 0.0,
                len_steps: v.units as f32 / UNITS_PER_STEP as f32,
                midi: None,
                note_ix: None,
                src_step: None,
                absorbed: false,
            },
        }
    }
}

/// What the spelling pass needs, shared by the fill helpers: the meter's beat regions,
/// the strong boundaries, the spelling side and the representable values.
struct Layout<'a> {
    region: u32,
    strong: &'a [u32],
    prefer_flats: bool,
    table: &'a [Value],
}

/// Fill a voiceless gap with rests: chop at beat regions, merge what reads as one longer
/// rest without hiding a strong beat, spell the rest.
fn fill_rests(out: &mut Vec<Temp>, start: u32, end: u32, lay: &Layout, measure: u32) {
    if end <= start {
        return;
    }
    let mut spans: Vec<Seg> = Vec::new();
    let mut cur = start;
    while cur < end {
        let cut = ((cur / lay.region + 1) * lay.region).min(end);
        spans.push(Seg { start: cur, end: cut, midi: 0, note_ix: u32::MAX, src: 0.0, tie_stop: false, tie_start: false });
        cur = cut;
    }
    for s in merge_spans(spans, lay.strong, lay.table) {
        emit_span(out, s.start, s.end, None, lay.prefer_flats, lay.table, measure);
    }
}

/// The measure rest of a staff with no notes in this measure (drawn centered, whatever the
/// meter calls the full-measure value).
fn push_measure_rest(out: &mut Vec<Temp>, measure: u32, staff: u8, mu: u32) {
    let mut t = Temp::rest(measure, 0, Value { units: mu, type_ix: 2, dots: 0, tuplet: false });
    t.start = 0;
    t.ev.measure_rest = true;
    t.ev.note_type = "whole".into();
    t.ev.staff = staff;
    t.ev.voice = 1;
    out.push(t);
}

// -------------------------------------------------------------- notate

/// Notate a pattern's notes. `bar_beats` is the pattern's bar length (its time signature),
/// `key`/`scale` the project key the spellings follow.
/// `total_steps` is the span the score covers (the pattern's fitted length in steps, for the
/// exporter and the staff view): measures are laid out through it, not just through the last
/// note, so trailing silent measures survive the round trip.
pub fn notate(notes: &[InNote], bar_beats: f64, total_steps: f64, key: Option<u8>, scale: u32) -> Score {
    notate_split(notes, bar_beats, total_steps, key, scale, STAFF_SPLIT_MIDI)
}

/// [`notate`] with the grand-staff split point chosen: `60` (C4) is the standard split,
/// `0` puts every note on the treble staff and `128` every note on the bass staff (the
/// staff view's single-staff layouts). Values in between follow the grand staff's rule:
/// a note at or above the split is treble, below it bass — except that notes sounding
/// together within one hand's reach read as one group, on the staff of the group's lowest
/// note, so a chord straddling the split stays whole.
pub fn notate_split(notes: &[InNote], bar_beats: f64, total_steps: f64, key: Option<u8>, scale: u32, split: u8) -> Score {
    let (num, den) = bar_to_time_sig(bar_beats);
    let mu = num as u32 * 192 / den as u32;
    let region = region_units(den, num);
    let strong = strong_boundaries(mu, num);
    let (fifths, mode) = key_fifths(key, scale);
    let prefer_flats = fifths < 0;
    let table = representable();
    let mut score = Score {
        divisions: DIVISIONS,
        time_num: num,
        time_den: den,
        fifths,
        mode: mode.map(str::to_string),
        measures: Vec::new(),
        events: Vec::new(),
        dropped: 0,
        quantized: 0,
    };

    // 1. Quantize onto the division grid (even units, so every span decomposes) and drop
    //    exact duplicates. The pattern's f32 steps wobble by a thousandth of a unit, so a
    //    position snaps to its whole unit first; a half-way point of the grid (an odd unit)
    //    then always goes up — rounded on its own, either side of one boundary could wobble
    //    the other way, and two notes touching there would overlap.
    let on_grid = |steps: f32| {
        let units = (steps as f64 * UNITS_PER_STEP).round() as u32;
        units.div_ceil(2) * 2
    };
    let mut segs: Vec<InputSeg> = Vec::with_capacity(notes.len());
    for (ix, n) in notes.iter().enumerate() {
        let start = on_grid(n.step);
        let end = on_grid(n.step + n.len.max(0.25)).max(start + 2);
        if start % 12 != 0 || end % 12 != 0 {
            score.quantized += 1;
        }
        segs.push(InputSeg { start, end, midi: n.midi, note_ix: ix as u32, src: n.step });
    }
    segs.sort_by_key(|s| (s.start, s.end, s.midi));
    segs.dedup_by(|a, b| a.midi == b.midi && a.start == b.start && a.end == b.end);
    // A strum (or a recorded performance) spreads one chord across a few units — the
    // Strum verb by half a 16th per pitch — and the score would show each member as its
    // own stub-riddled line. Notes that sound together (their spans overlap), start
    // within a 16th of the previous member, stay within three quarters of a beat of the
    // first (36 units, the spread cap), and
    // hold roughly the same length (no long pad swallowing a late melody note) read as
    // one chord: the earliest onset and the longest sustain carry them all. Three things
    // stay out by hand: notes that do not overlap (a deliberate arpeggio, a melody keep
    // their own times), a second attack on a pitch already in the group (an overlap of
    // one pitch is a retrigger — two attacks the score and the file must both keep), and
    // members whose lengths both spell exactly but differ (a chord voiced as a quarter
    // against a dotted quarter is written rhythm, not drift).
    const STRUM_GAP: u32 = 12;
    const STRUM_SPREAD: u32 = 36;
    let mut i = 0;
    while i < segs.len() {
        let (mut start, mut end) = (segs[i].start, segs[i].end);
        let mut pitches = vec![segs[i].midi];
        let mut j = i + 1;
        while j < segs.len()
            && segs[j].start <= start + STRUM_SPREAD
            && segs[j].start - segs[j - 1].start <= STRUM_GAP
            && segs[j].start < end
            && !pitches.contains(&segs[j].midi)
            && !(exact_value(segs[j].end - segs[j].start, &table).is_some()
                && exact_value(end - start, &table).is_some()
                && segs[j].end - segs[j].start != end - start)
            && (segs[j].end - segs[j].start).max(end - start) * 2 <= (segs[j].end - segs[j].start).min(end - start) * 3
        {
            start = start.min(segs[j].start);
            end = end.max(segs[j].end);
            pitches.push(segs[j].midi);
            j += 1;
        }
        if j > i + 1 {
            for s in &mut segs[i..j] {
                if s.start != start || s.end != end {
                    score.quantized += 1;
                }
                (s.start, s.end) = (start, end);
            }
        }
        i = j;
    }
    segs.sort_by_key(|s| (s.start, s.end, s.midi));
    segs.dedup_by(|a, b| a.midi == b.midi && a.start == b.start && a.end == b.end);
    // A note that practically ends on a barline — a hair past it or a hair short — reads
    // as ending on it. The alternatives are a stub with a flag stack dangling alone across
    // the line, or a chopped sliver filling the last stretch before it. Only when no value
    // spells the length exactly (an exact length is intent, not drift), never back past
    // the note's own start, and never over a later note's start.
    for k in 0..segs.len() {
        let into = segs[k].end % mu;
        if into == 0 || exact_value(segs[k].end - segs[k].start, &table).is_some() {
            continue;
        }
        let next = segs[k + 1..].iter().map(|s| s.start).find(|&st| st > segs[k].start).unwrap_or(u32::MAX);
        let bar = segs[k].end - into + mu;
        if into <= 8 && segs[k].end - into > segs[k].start {
            segs[k].end -= into;
            score.quantized += 1;
        } else if mu - into <= 8 && next >= bar {
            segs[k].end += mu - into;
            score.quantized += 1;
        }
    }
    if segs.is_empty() {
        // An empty channel keeps the requested span: measure rests across it, on the
        // staves the layout draws (a one-sided split leaves its staff out entirely).
        let total_units = (total_steps.max(0.0) * UNITS_PER_STEP).round() as u32;
        let count = (total_units / mu).max(1);
        score.measures = (0..count).map(|i| NotMeasure { index: i, units: mu }).collect();
        let mut all = Vec::new();
        for m in 0..count {
            let mut events = Vec::new();
            if split != 128 {
                push_measure_rest(&mut events, m, 1, mu);
            }
            if split != 0 {
                push_measure_rest(&mut events, m, 2, mu);
            }
            all.extend(finish_measure(events, m, mu, fifths));
        }
        score.events = all;
        return score;
    }

    // 2. Chop at measure boundaries, through the requested span.
    let total_units = (total_steps.max(0.0) * UNITS_PER_STEP).round() as u32;
    let last_end = segs.iter().map(|s| s.end).chain(std::iter::once(total_units)).max().unwrap_or(mu);
    let n_measures = last_end.div_ceil(mu);
    let mut chopped: Vec<Vec<Seg>> = vec![Vec::new(); n_measures as usize];
    for s in &segs {
        let mut cur = s.start;
        while cur < s.end {
            let m = cur / mu;
            let cut = ((m + 1) * mu).min(s.end);
            chopped[m as usize].push(Seg {
                start: cur - m * mu,
                end: cut - m * mu,
                midi: s.midi,
                note_ix: s.note_ix,
                src: s.src,
                tie_stop: cur > s.start,
                tie_start: cut < s.end,
            });
            cur = cut;
        }
    }

    // 2.5 Which staff each note reads on. Notes sounding together are one hand's group while
    //    they stay within a hand's reach (an octave) of the group's lowest note and each sits
    //    at most a fifth above the one below it — a sixth for a bare pair, since thirds and
    //    sixths are dyads. A chord straddling the split so keeps its shape instead of tearing
    //    at C4, while a melody more than a fifth above the chord's top, or beyond the reach
    //    of its bass, forms its own group and keeps its own side. A group goes where its
    //    LOWEST note belongs (below the split = bass). The assignment is per sounding onset
    //    and a note's LAST onset wins the map, so a long held note reads whole on one staff
    //    (its final group's side) instead of flipping mid-note — its tie chain stays in one
    //    voice and reads across the barline either way.
    const HAND_SPAN: u8 = 12;
    const CHORD_GAP: u8 = 7;
    const DYAD_GAP: u8 = 9;
    let staff_for = |midi: u8| if midi < split { 2u8 } else { 1 };
    let mut staff_of: HashMap<u32, u8> = HashMap::new();
    {
        let mut i = 0;
        while i < segs.len() {
            let n = 1 + segs[i + 1..].iter().take_while(|s| s.start == segs[i].start).count();
            let mut sorted: Vec<(u8, u32)> = segs[i..i + n].iter().map(|s| (s.midi, s.note_ix)).collect();
            sorted.sort_unstable();
            let (mut low, mut staff) = (sorted[0].0, staff_for(sorted[0].0));
            staff_of.insert(sorted[0].1, staff);
            let mut in_group = 0usize; // members of the current group, so a fresh group starts at the dyad reach
            for (i, &(midi, ix)) in sorted[1..].iter().enumerate() {
                // no lower note in this group yet: the pair is a dyad and may sit a sixth apart
                let reach = if in_group == 0 { DYAD_GAP } else { CHORD_GAP };
                if midi - sorted[i].0 > reach || midi - low > HAND_SPAN {
                    low = midi;
                    staff = staff_for(midi);
                    in_group = 0;
                } else {
                    in_group += 1;
                }
                staff_of.insert(ix, staff);
            }
            i += n;
        }
    }

    // 3. Per measure: grand-staff split, voices (on whole spans), then durations and rests.
    // Which voice a note lives in survives the barline: the importer re-joins a tie only
    // when the whole chain stays in one voice.
    let mut voice_of: HashMap<u32, u8> = HashMap::new();
    for m in 0..n_measures {
        let mut events: Vec<Temp> = Vec::new();
        let lay = Layout { region, strong: &strong, prefer_flats, table: &table };
        for staff in 1..=2 {
            // A single-staff split (0 = all treble, >127 = all bass) leaves the other staff
            // out entirely: no notes can live there, so it emits nothing, rests included.
            if (split == 0 && staff == 2) || (split > 127 && staff == 1) {
                continue;
            }
            let on_this = |s: &Seg| staff_of.get(&s.note_ix).copied().unwrap_or(if s.midi >= split { 1 } else { 2 }) == staff;
            let mut list: Vec<Seg> = chopped[m as usize].iter().copied().filter(|s| on_this(s)).collect();
            if list.is_empty() {
                push_measure_rest(&mut events, m, staff, mu);
                continue;
            }
            // At a shared onset the longest note claims the voice first: the chord reads
            // as one voice and a later overlapping note falls to voice 2.
            list.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end)));
            // Tuplets read as runs over the staff's whole measure, before the voices split
            // the notes: the run is what makes each member one notehead, whatever the grid
            // made of its length.
            let tuplets = tuplet_runs(&list, &table);
            // Two voices per staff. A group (one onset, maybe a chord) can share a voice
            // only when every member is one notehead or spans the group: a member that
            // needs tied continuations re-enters the voice timeline after the cursor has
            // moved past its first head, so it takes the other voice alone (a second
            // re-entering line, or no free voice, merges it away).
            let mut voices: [Vec<Seg>; 2] = [Vec::new(), Vec::new()];
            let mut end_of = [0u32; 2];
            let mut i = 0;
            while i < list.len() {
                let onset = list[i].start;
                let n = 1 + list[i + 1..].iter().take_while(|s| s.start == onset).count();
                let (done, tail) = list.split_at_mut(i + n);
                let group: Vec<Seg> = done[i..].to_vec();
                let _ = tail;
                i += n;
                let mut continuing: Vec<(Seg, u8)> = Vec::new();
                let group: Vec<Seg> = group
                    .into_iter()
                    .filter(|s| match voice_of.get(&s.note_ix) {
                        Some(&v) if s.tie_stop => {
                            continuing.push((*s, v));
                            false
                        }
                        _ => true,
                    })
                    .collect();
                for (s, v) in &continuing {
                    voices[*v as usize].push(*s);
                    end_of[*v as usize] = end_of[*v as usize].max(s.end);
                }
                if group.is_empty() {
                    continue;
                }
                let longest = group.iter().map(|s| s.end).max().unwrap_or(onset);
                let one_head = |s: &Seg| s.end == longest || exact_value(s.end - s.start, &table).is_some();
                let mut plain: Vec<Seg> = Vec::new();
                let mut split: Vec<Seg> = Vec::new();
                for s in &group {
                    if one_head(s) {
                        plain.push(*s);
                    } else {
                        split.push(*s);
                    }
                }
                let free = [onset >= end_of[0], onset >= end_of[1]];
                if split.is_empty() {
                    let vi = if free[0] {
                        0
                    } else if free[1] {
                        1
                    } else {
                        score.dropped += group.len();
                        continue;
                    };
                    put_group(&group, vi, &mut voices, &mut end_of, &mut voice_of);
                } else if free[0] && free[1] {
                    // the plain chord takes the voice its longest member outranks; ONE
                    // re-entering line fits in the other voice (a sequential timeline holds
                    // a single line), the rest merge away
                    let plain_end = plain.iter().map(|s| s.end).max().unwrap_or(0);
                    let split_end = split.iter().map(|s| s.end).max().unwrap_or(0);
                    let (a, b) = if plain_end >= split_end { (0, 1) } else { (1, 0) };
                    if !plain.is_empty() {
                        put_group(&plain, a, &mut voices, &mut end_of, &mut voice_of);
                    }
                    // the other voice takes the split line reaching furthest (it owns the
                    // group's tail); the shorter re-entering lines cannot share a
                    // sequential voice and merge away
                    if let Some(t) = split.iter().max_by_key(|s| (s.end, s.start)) {
                        put_group(std::slice::from_ref(t), b, &mut voices, &mut end_of, &mut voice_of);
                    }
                    score.dropped += split.len() - 1;
                } else {
                    let vi = if free[0] {
                        0
                    } else if free[1] {
                        1
                    } else {
                        score.dropped += group.len();
                        continue;
                    };
                    put_group(&plain, vi, &mut voices, &mut end_of, &mut voice_of);
                    score.dropped += split.len();
                }
            }
            for (vi, voice) in voices.iter_mut().enumerate() {
                let mut voice = std::mem::take(voice);
                if voice.is_empty() {
                    continue;
                }
                voice.sort_by_key(|s| (s.start, s.end));
                // A drawn length that no value spells exactly, but that reaches nearly to
                // the next plain one — a drag at 7.25 steps under a chord a half-bar later
                // — reads as that value: one clean notehead where the spelling would
                // otherwise shatter into a chopped piece plus a sliver written as a 64th
                // with its whole flag stack. Only upward, only to a straight undotted
                // value, only within a sixth of a beat, and never across a following
                // note's start in this voice or past the measure's end — a piece pushed
                // over the barline would overlap the note's own continuation there. A
                // deliberate gap, a syncopation, a length whose nearest plain value is a
                // triplet stay exactly as drawn. The same quantization the onsets take;
                // the notes themselves never move.
                for k in 0..voice.len() {
                    if tuplets.contains_key(&voice[k].note_ix) {
                        continue;
                    }
                    let len = voice[k].end - voice[k].start;
                    if exact_value(len, &table).is_some() {
                        continue;
                    }
                    let Some(nearest) = table
                        .iter()
                        .copied()
                        .filter(|v| v.dots == 0 && !v.tuplet && v.units > len)
                        .min_by_key(|v| v.units - len)
                        .filter(|&v| v.units - len <= 8)
                    else {
                        continue;
                    };
                    let limit = voice[k + 1..].iter().map(|s| s.start).find(|&s| s > voice[k].start).unwrap_or(mu);
                    let snapped = voice[k].start + nearest.units;
                    if snapped != voice[k].end && snapped <= limit {
                        voice[k].end = snapped;
                        score.quantized += 1;
                    }
                }
                // Chop at beat lines, then merge back into the longest values the strong
                // beats allow.
                let mut pieces = Vec::new();
                for s in voice {
                    // a tuplet member keeps its whole length: it is written as one value
                    if tuplets.contains_key(&s.note_ix) {
                        pieces.push(s);
                    } else {
                        pieces.extend(chop_regions(s, region));
                    }
                }
                let merged = merge_by_note(pieces, &strong, &table);
                let mut pos = 0;
                let mut i = 0;
                while i < merged.len() {
                    let start = merged[i].start;
                    let group: Vec<Seg> = merged[i..].iter().take_while(|s| s.start == start).copied().collect();
                    i += group.len();
                    if start > pos {
                        fill_rests(&mut events, pos, start, &lay, m);
                    }
                    // Chord members share the onset; the longest carries the voice cursor.
                    let mut ordered = group;
                    ordered.sort_by_key(|s| std::cmp::Reverse(s.end));
                    for piece in &ordered {
                        match tuplets.get(&piece.note_ix) {
                            Some(&Member { actual, normal, type_ix }) => {
                                let v = Value { units: piece.end - piece.start, type_ix, dots: 0, tuplet: true };
                                events.push(note_event(piece, v, Some((actual, normal)), piece.start, (false, false), prefer_flats, m));
                            }
                            None => emit_span(&mut events, piece.start, piece.end, Some(piece), prefer_flats, &table, m),
                        }
                    }
                    pos = ordered.iter().map(|s| s.end).max().unwrap_or(start);
                }
                if pos < mu {
                    fill_rests(&mut events, pos, mu, &lay, m);
                }
                for t in &mut events {
                    if t.ev.staff == 0 {
                        t.ev.staff = staff;
                        t.ev.voice = vi as u8 + 1;
                    }
                }
            }
        }
        score.measures.push(NotMeasure { index: m, units: mu });
        score.events.extend(finish_measure(events, m, mu, fifths));
    }
    score
}

/// Compute onset/len in pattern steps, hang accidentals (measure state per staff, seeded
/// from the key signature), and order the measure's events.
fn finish_measure(mut events: Vec<Temp>, m: u32, mu: u32, fifths: i8) -> Vec<NotEvent> {
    events.sort_by_key(|t| (t.ev.staff, t.ev.voice, t.start));
    let mut state: HashMap<(u8, u8, i8), i8> = HashMap::new(); // (staff, letter, octave)
    for t in &mut events {
        t.ev.onset = (m * mu + t.start) as f32 / UNITS_PER_STEP as f32;
        if t.ev.rest {
            continue;
        }
        let (letter, alter, octave) = (t.ev.step.unwrap(), t.ev.alter.unwrap(), t.ev.octave.unwrap());
        let key_alter = key_alter_of_letter(fifths, letter);
        let cur = state.get(&(t.ev.staff, letter, octave)).copied().unwrap_or(key_alter);
        if alter != cur {
            t.ev.accidental = Some(match alter {
                1 => Acc::Sharp,
                -1 => Acc::Flat,
                _ => Acc::Natural,
            });
            state.insert((t.ev.staff, letter, octave), alter);
        }
    }
    events.into_iter().map(|t| t.ev).collect()
}

struct InputSeg {
    start: u32, // absolute units from the pattern start
    end: u32,
    midi: u8,
    note_ix: u32,
    src: f32, // the input note's raw step
}

// -------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn n(midi: u8, step: f32, len: f32) -> InNote {
        InNote { midi, step, len }
    }

    /// Notate through the notes' own extent (what most of these tests check).
    fn nt(notes: &[InNote], bar: f64, key: Option<u8>, scale: u32) -> Score {
        let total = notes.iter().map(|n| f64::from(n.step) + f64::from(n.len.max(0.25))).fold(0.0, f64::max);
        notate(notes, bar, total, key, scale)
    }

    fn notes_of(score: &Score) -> Vec<&NotEvent> {
        score.events.iter().filter(|e| !e.rest).collect()
    }

    fn rests_of(score: &Score) -> Vec<&NotEvent> {
        // Staff 1 only: an empty staff 2 adds its own measure rest.
        score.events.iter().filter(|e| e.rest && e.staff == 1).collect()
    }

    #[test]
    fn quarters_in_c_major() {
        // Eight quarters over two clean 4/4 measures, no accidentals, no ties.
        let pc = [60, 62, 64, 65, 67, 69, 71, 72];
        let notes: Vec<InNote> = pc.iter().enumerate().map(|(i, &m)| n(m, i as f32 * 4.0, 4.0)).collect();
        let s = nt(&notes, 4.0, Some(0), 1);
        assert_eq!((s.time_num, s.time_den), (4, 4));
        assert_eq!(s.measures.len(), 2);
        assert_eq!(notes_of(&s).len(), 8);
        assert_eq!((s.dropped, s.quantized), (0, 0));
        for (i, e) in notes_of(&s).iter().enumerate() {
            assert_eq!((e.staff, e.voice), (1, 1));
            assert_eq!((e.units, e.note_type.as_str(), e.dots), (48, "quarter", 0));
            assert!(!e.tie_start && !e.tie_stop && e.accidental.is_none());
            assert_eq!(e.onset, i as f32 * 4.0);
            assert_eq!(e.note_ix, Some(i as u32));
        }
        let first = notes_of(&s)[0];
        assert_eq!((first.step, first.alter, first.octave), (Some(0), Some(0), Some(4)));
    }

    #[test]
    fn single_staff_layouts_move_every_note_to_one_staff() {
        // The staff view's Treble/Bass layouts: a split of 0 puts even the low notes on the
        // treble staff, 128 even the high ones on the bass staff — no note is ever dropped.
        let notes = [n(55, 0.0, 4.0), n(64, 4.0, 4.0)];
        let grand = nt(&notes, 4.0, Some(0), 1);
        assert_eq!(notes_of(&grand).iter().map(|e| e.staff).collect::<Vec<_>>(), [1, 2]);
        let treble = notate_split(&notes, 4.0, 8.0, Some(0), 1, 0);
        assert_eq!(notes_of(&treble).iter().map(|e| e.staff).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(treble.events.iter().filter(|e| e.staff == 2).count(), 0, "the second staff does not exist, rests included");
        let bass = notate_split(&notes, 4.0, 8.0, Some(0), 1, 128);
        assert_eq!(notes_of(&bass).iter().map(|e| e.staff).collect::<Vec<_>>(), [2, 2]);
    }

    #[test]
    fn a_whole_note_is_one_value() {
        // A whole note spans the measure from the downbeat: one notehead, no ties.
        let s = nt(&[n(60, 0.0, 16.0)], 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 1);
        assert_eq!((ns[0].units, ns[0].note_type.as_str()), (192, "whole"));
        assert!(!ns[0].tie_start && !ns[0].tie_stop);
    }

    #[test]
    fn a_note_across_the_barline_ties() {
        // Beats 4–5 (units 144–240): chopped at the barline into two tied quarters.
        let s = nt(&[n(60, 12.0, 8.0)], 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 2);
        assert_eq!((ns[0].measure, ns[1].measure), (0, 1));
        assert_eq!((ns[0].units, ns[1].units), (48, 48));
        assert!(ns[0].tie_start && !ns[0].tie_stop);
        assert!(ns[1].tie_stop && !ns[1].tie_start);
        assert_eq!(ns[0].note_ix, ns[1].note_ix);
    }

    #[test]
    fn syncopation_ties_across_the_half_bar() {
        // Beats 2.5–3.5 (units 72–120) crosses the strong halfway point: two tied eighths.
        let s = nt(&[n(67, 6.0, 4.0)], 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 2);
        for e in &ns {
            assert_eq!((e.units, e.note_type.as_str()), (24, "eighth"));
        }
        assert!(ns[0].tie_start && ns[1].tie_stop);
        assert_eq!((ns[0].onset, ns[1].onset), (6.0, 8.0));
    }

    #[test]
    fn a_shared_boundary_rounds_the_same_way_both_sides() {
        // A quintuplet of 16ths as a MusicXML import lays it out: bar 2 of 3/4, the five
        // starting at units 48, 58, 67, 77, 86 — two of their shared boundaries sit on odd
        // units, the half-way points of notation's 64th grid. The pattern's f32 steps wobble
        // around them, and rounding each side on its own sent one note's end up and the next
        // note's start down: the two overlapped by a 64th and the later one fell into voice 2.
        let steps = |units: u32| (units as f64 / 12.0) as f32;
        let notes = [(76u8, 48u32, 10u32), (80, 58, 9), (83, 67, 10), (88, 77, 9), (92, 86, 10)];
        let notes = notes.map(|(midi, start, len)| InNote { midi, step: steps(144 + start), len: steps(len) });
        let s = nt(&notes, 3.0, Some(4), 1);
        assert_eq!(s.dropped, 0);
        let ns = notes_of(&s);
        assert!(ns.iter().all(|e| e.voice == 1), "one line of five follows in one voice");
        // where each note starts and ends, in units of its bar: each starts where the last ended
        let spans: Vec<(i32, i32)> = (0..5)
            .map(|ix| {
                let pieces: Vec<&NotEvent> = ns.iter().copied().filter(|e| e.note_ix == Some(ix)).collect();
                let first = pieces.first().expect("the note is notated");
                let last = pieces.last().unwrap();
                ((first.onset * 12.0).round() as i32 - 144, ((last.onset + last.units as f32 / 12.0) * 12.0).round() as i32 - 144)
            })
            .collect();
        assert_eq!(spans, [(48, 58), (58, 68), (68, 78), (78, 86), (86, 96)]);
    }

    /// A note laid on the unit grid the way a MusicXML import does it: `units` from the bar's
    /// start, `len` units long, as the pattern's f32 steps.
    fn laid(midi: u8, units: u32, len: u32) -> InNote {
        let steps = |u: u32| (u as f64 / 12.0) as f32;
        InNote { midi, step: steps(144 + units), len: steps(len) }
    }

    /// (onset, end) of each notated note in units of its bar, in note order.
    fn spans_of(s: &Score, bar_units: u32) -> Vec<(u32, u32)> {
        notes_of(s)
            .iter()
            .filter(|e| !e.tie_stop)
            .map(|e| ((e.onset * 12.0).round() as u32 % bar_units, (e.onset * 12.0).round() as u32 % bar_units + e.units))
            .collect()
    }

    #[test]
    fn a_quintuplet_reads_as_five_written_values() {
        // The waltz's 22nd bar: an eighth triplet, then five 16ths in the beat — 9.6 units
        // each, which no single value spells. Read as a run, each is one 16th under 5:4 at
        // the length the grid gave it, where they used to be tied dotted-32nd pairs with a
        // stray "3" on the one that landed on a triplet value.
        let notes = [
            laid(64, 0, 16),
            laid(68, 16, 16),
            laid(71, 32, 16),
            laid(76, 48, 10),
            laid(80, 58, 9),
            laid(83, 67, 10),
            laid(88, 77, 9),
            laid(92, 86, 10),
            laid(95, 96, 36),
            laid(96, 132, 12),
        ];
        let s = nt(&notes, 3.0, Some(4), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 10, "one notehead each: no ties, nothing dropped");
        assert_eq!(s.dropped, 0);
        assert!(ns.iter().all(|e| e.voice == 1));
        for e in &ns[..3] {
            assert_eq!((e.units, e.note_type.as_str(), e.tuplet), (16, "eighth", Some((3, 2))), "the exact triplet reads as before");
        }
        for e in &ns[3..8] {
            assert_eq!((e.note_type.as_str(), e.tuplet, e.dots), ("16th", Some((5, 4)), 0));
        }
        assert_eq!(ns[3..8].iter().map(|e| e.units).collect::<Vec<_>>(), [10, 10, 10, 8, 10], "the grid's lengths, summing to the beat");
        assert_eq!(spans_of(&s, 144)[3..8], [(48, 58), (58, 68), (68, 78), (78, 86), (86, 96)]);
        assert_eq!((ns[8].units, ns[8].dots, ns[8].tuplet), (36, 1, None), "the dotted eighth behind it is straight again");
    }

    #[test]
    fn straight_notes_before_a_quintuplet_stay_straight() {
        // Four 16ths fill the first beat and a quintuplet the second, all from one origin:
        // the nine notes are one gapless chain — the fourth straight note ends exactly where
        // the quintuplet starts — so it opens as straight notes, no tuplet starts there, and
        // the five behind it are read on their own.
        let at = |units: u32| (units as f64 / 12.0) as f32;
        let notes = [
            n(60, 0.0, 1.0),
            n(62, 1.0, 1.0),
            n(64, 2.0, 1.0),
            n(65, 3.0, 1.0),
            n(76, at(48), at(10)),
            n(80, at(58), at(9)),
            n(83, at(67), at(10)),
            n(88, at(77), at(9)),
            n(92, at(86), at(10)),
        ];
        let s = nt(&notes, 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 9);
        assert_eq!(
            (ns[3].onset * 12.0).round() as u32 + ns[3].units,
            (ns[4].onset * 12.0).round() as u32,
            "the chain holds: the last straight note ends where the quintuplet begins"
        );
        assert!(ns[..4].iter().all(|e| e.tuplet.is_none() && e.note_type == "16th" && e.units == 12), "four plain 16ths");
        assert!(ns[4..].iter().all(|e| e.tuplet == Some((5, 4)) && e.note_type == "16th"), "then the quintuplet");
    }

    #[test]
    fn a_gap_behind_the_run_breaks_it() {
        // Three groups whose span fills a half note, but the middle one starts two units
        // late. Read as a 3:2 run, it would be re-timed to equal thirds and its retained
        // rest swallowed (the next note delayed behind it). Each note alone still spells as
        // a triplet value — what must not happen is the RUN: the middle note keeps its
        // late start. The loop starts at the second group, so the run must look back at it.
        let at = |units: u32| (units as f64 / 12.0) as f32;
        let notes = [n(60, at(0), at(32)), n(62, at(34), at(30)), n(64, at(64), at(32))];
        let s = nt(&notes, 4.0, Some(0), 1);
        let ns = notes_of(&s);
        let mid = ns.iter().find(|e| e.midi == Some(62)).expect("the middle note");
        assert_eq!((mid.onset * 12.0).round() as u32, 34, "the gap survives: it starts at 34, not re-timed to 32");
    }

    #[test]
    fn a_fresh_group_starts_at_the_dyad_reach() {
        // G3 under E4 is a bare pair and stays whole on the bass staff, even when a low C2
        // sounds with them: the new group's first member counts as a pair again, not as the
        // third note of the group before it.
        let grand = notate_split(&[n(36, 0.0, 2.0), n(55, 0.0, 2.0), n(64, 0.0, 2.0)], 3.0, 12.0, Some(0), 1, 60);
        assert!(notes_of(&grand).iter().all(|e| e.staff == 2), "the dyad holds the group together: {grand:?}");
        let pair = notate_split(&[n(55, 0.0, 2.0), n(64, 0.0, 2.0)], 3.0, 12.0, Some(0), 1, 60);
        assert!(notes_of(&pair).iter().all(|e| e.staff == 2), "and alone just the same");
    }

    #[test]
    fn an_empty_channel_keeps_the_requested_span() {
        // An empty pattern's notation is measure rests across the whole requested span —
        // all four bars of it, so the view keeps its barlines — and a one-sided layout
        // leaves its own staff's rests out.
        let s = notate(&[], 4.0, 64.0, Some(0), 1);
        assert_eq!(s.measures.len(), 4, "four bars, not one");
        assert_eq!(s.events.iter().filter(|e| e.rest && e.measure_rest).count(), 8, "both staves, every bar");
        let treble = notate_split(&[], 4.0, 64.0, Some(0), 1, 0);
        assert_eq!(treble.events.iter().filter(|e| e.rest && e.measure_rest).count(), 4, "treble only");
    }

    #[test]
    fn two_quintuplets_in_a_row_are_two() {
        // Ten gapless notes of the same lengths fill a half note, and ten of them in that span
        // is a ratio too (10:8). The two quintuplets fit the notes just as well and are
        // shorter, so they win.
        let lens = [10, 10, 10, 8, 10, 10, 10, 10, 8, 10];
        let mut notes = Vec::new();
        let mut at = 0;
        for (i, len) in lens.iter().enumerate() {
            notes.push(laid(60 + i as u8 * 2, at, *len));
            at += len;
        }
        assert_eq!(at, 96);
        let s = nt(&notes, 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 10);
        assert!(ns.iter().all(|e| e.tuplet == Some((5, 4)) && e.note_type == "16th"), "five and five, never ten in the half note");
    }

    #[test]
    fn a_quintuplet_against_a_held_note_keeps_whole() {
        // A half note holds the treble while the quintuplet plays over its second beat: the
        // five fall to voice 2, each still one notehead of its own.
        let over = [laid(76, 48, 10), laid(80, 58, 9), laid(83, 67, 10), laid(88, 77, 9), laid(92, 86, 10)]
            // `laid` counts from bar 2 of 3/4 (144 units); bar 2 of 4/4 opens at 192, so the
            // quintuplet takes its second beat, under the half note
            .map(|x| InNote { step: x.step + 4.0, ..x });
        let notes: Vec<InNote> = std::iter::once(n(72, 16.0, 8.0)).chain(over).collect();
        let s = nt(&notes, 4.0, Some(0), 1);
        assert_eq!((s.dropped, notes_of(&s).len()), (0, 6));
        let ns = notes_of(&s);
        assert_eq!((ns[0].units, ns[0].voice), (96, 1));
        assert!(ns[1..].iter().all(|e| e.voice == 2 && e.tuplet == Some((5, 4))));
    }

    #[test]
    fn a_two_quarter_note_merges_into_a_half() {
        let s = nt(&[n(60, 0.0, 8.0)], 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 1);
        assert_eq!((ns[0].units, ns[0].note_type.as_str(), ns[0].dots), (96, "half", 0));
        // Two input notes stay separate even when neighboring: merge is within one note.
        let s = nt(&[n(60, 0.0, 4.0), n(62, 4.0, 4.0)], 4.0, Some(0), 1);
        assert_eq!(notes_of(&s).len(), 2);
    }

    #[test]
    fn triplet_eighths_fill_one_beat() {
        // Three 1/12-note triplets (16 units each) on beat 1: tuplets, no ties.
        let notes = [n(60, 0.0, 4.0 / 3.0), n(62, 4.0 / 3.0, 4.0 / 3.0), n(64, 8.0 / 3.0, 4.0 / 3.0)];
        let s = nt(&notes, 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 3);
        for (i, e) in ns.iter().enumerate() {
            assert_eq!((e.units, e.tuplet, e.dots), (16, Some((3, 2)), 0));
            assert_eq!(e.note_type, "eighth");
            assert!((e.onset - i as f32 * 4.0 / 3.0).abs() < 1e-6);
            assert!(!e.tie_start && !e.tie_stop);
        }
        // Beats 2–4 rest: a quarter rest, then a half rest.
        let rs = rests_of(&s);
        assert_eq!(rs.len(), 2);
        assert_eq!((rs[0].units, rs[0].onset), (48, 4.0));
        assert_eq!((rs[1].units, rs[1].onset, rs[1].note_type.as_str()), (96, 8.0, "half"));
    }

    #[test]
    fn accidentals_follow_the_key_and_the_measure_state() {
        // Eb major: Eb needs no glyph; Db (chromatic) shows one flat, once per measure
        // and octave.
        let notes = [
            n(63, 0.0, 1.0),  // Eb4
            n(61, 1.0, 1.0),  // Db4 — accidental
            n(61, 2.0, 1.0),  // Db4 again — still in effect
            n(63, 3.0, 1.0),  // Eb4 — unaltered, no glyph
            n(61, 16.0, 1.0), // Db4 in measure 2 — accidental again
        ];
        let s = nt(&notes, 4.0, Some(3), 1);
        assert_eq!((s.fifths, s.mode.as_deref()), (-3, Some("major")));
        let ns = notes_of(&s);
        assert_eq!(ns[0].accidental, None);
        assert_eq!(ns[1].accidental, Some(Acc::Flat));
        assert_eq!(ns[2].accidental, None);
        assert_eq!(ns[3].accidental, None);
        assert_eq!(ns[4].accidental, Some(Acc::Flat));
        assert_eq!((ns[1].step, ns[1].alter, ns[1].octave), (Some(1), Some(-1), Some(4)));
    }

    #[test]
    fn naturals_cancel_within_the_measure() {
        // F# then F natural in C major: a sharp glyph, then a natural glyph.
        let s = nt(&[n(66, 0.0, 1.0), n(65, 1.0, 1.0)], 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns[0].accidental, Some(Acc::Sharp));
        assert_eq!(ns[1].accidental, Some(Acc::Natural));
        assert_eq!((ns[1].step, ns[1].alter), (Some(3), Some(0)));
    }

    #[test]
    fn grand_staff_split_at_c4() {
        let s = nt(&[n(60, 0.0, 1.0), n(59, 1.0, 1.0), n(72, 2.0, 1.0)], 4.0, Some(0), 1);
        let staff_of = |onset: f32| notes_of(&s).iter().find(|e| e.onset == onset).map(|e| e.staff).unwrap();
        assert_eq!(staff_of(0.0), 1);
        assert_eq!(staff_of(1.0), 2);
        assert_eq!(staff_of(2.0), 1);
    }

    #[test]
    fn overlapping_notes_get_two_voices() {
        // Whole-note C4 with a held E4 starting on beat 3: two voices on the treble staff,
        // each voice's timeline complete with its own rests.
        let s = nt(&[n(60, 0.0, 16.0), n(64, 8.0, 8.0)], 4.0, Some(0), 1);
        let staves: Vec<(u8, u8)> = notes_of(&s).iter().map(|e| (e.staff, e.voice)).collect();
        assert!(staves.contains(&(1, 1)));
        assert!(staves.contains(&(1, 2)));
        assert_eq!(s.dropped, 0);
    }

    #[test]
    fn third_overlapping_voice_drops() {
        let s = nt(&[n(60, 0.0, 16.0), n(64, 8.0, 8.0), n(67, 12.0, 4.0)], 4.0, Some(0), 1);
        assert_eq!(s.dropped, 1);
    }

    #[test]
    fn seven_eight_bar_and_its_measure_length() {
        assert_eq!(bar_to_time_sig(3.5), (7, 8));
        let s = nt(&[n(60, 0.0, 14.0)], 3.5, Some(0), 1);
        assert_eq!(s.measures.len(), 1);
        assert_eq!(s.measures[0].units, 168);
        let ns = notes_of(&s);
        // Merged back as far as single values allow: half + dotted quarter, tied.
        assert_eq!(ns.len(), 2);
        assert_eq!((ns[0].units, ns[0].note_type.as_str(), ns[0].dots), (96, "half", 0));
        assert_eq!((ns[1].units, ns[1].note_type.as_str(), ns[1].dots), (72, "quarter", 1));
        assert!(ns[0].tie_start && !ns[0].tie_stop);
        assert!(ns[1].tie_stop && !ns[1].tie_start);
    }

    #[test]
    fn rests_fill_the_gaps_and_read_as_one_value_where_allowed() {
        // One 16th on beat 2: quarter rest before it, dotted-eighth rest after (the beat
        // stays visible), then a half rest for beats 3–4.
        let s = nt(&[n(60, 4.0, 1.0)], 4.0, Some(0), 1);
        let rs = rests_of(&s);
        assert_eq!(rs.len(), 3);
        assert_eq!((rs[0].units, rs[0].onset), (48, 0.0));
        assert_eq!((rs[1].units, rs[1].onset, rs[1].dots), (36, 5.0, 1));
        assert_eq!((rs[2].units, rs[2].onset, rs[2].note_type.as_str()), (96, 8.0, "half"));
    }

    #[test]
    fn empty_staff_gets_a_measure_rest() {
        // Melody on the treble staff only: the bass staff shows a measure rest.
        let s = nt(&[n(72, 0.0, 16.0)], 4.0, Some(0), 1);
        let rests: Vec<&NotEvent> = s.events.iter().filter(|e| e.rest && e.measure_rest).collect();
        assert_eq!(rests.len(), 1);
        assert_eq!((rests[0].staff, rests[0].voice, rests[0].units), (2, 1, 192));
    }

    #[test]
    fn empty_pattern_is_two_measure_rests() {
        let s = nt(&[], 4.0, Some(0), 1);
        assert_eq!(s.measures.len(), 1);
        assert_eq!(s.events.len(), 2);
        assert!(s.events.iter().all(|e| e.measure_rest));
    }

    #[test]
    fn off_grid_notes_round_onto_the_grid() {
        let s = nt(&[n(60, 0.1, 1.0)], 4.0, Some(0), 1);
        assert_eq!(s.quantized, 1);
        let e = notes_of(&s)[0];
        assert!((e.onset - 2.0 / 12.0).abs() < 1e-6); // 1.2 units → 2
    }

    #[test]
    fn time_signature_round_trip() {
        for (bar, want) in [(4.0, (4, 4)), (3.0, (3, 4)), (2.0, (2, 4)), (3.5, (7, 8)), (1.5, (3, 8)), (6.0, (6, 4))] {
            assert_eq!(bar_to_time_sig(bar), want);
            assert!((time_sig_to_bar(want.0, want.1) - bar).abs() < 1e-9);
        }
    }

    #[test]
    fn key_signature_table() {
        assert_eq!(key_fifths(None, 1), (0, None));
        assert_eq!(key_fifths(Some(0), 0), (0, None)); // chromatic: no signature
        assert_eq!(key_fifths(Some(0), 1), (0, Some("major")));
        assert_eq!(key_fifths(Some(3), 1), (-3, Some("major"))); // Eb major
        assert_eq!(key_fifths(Some(9), 2), (0, Some("minor"))); // A minor
        assert_eq!(key_fifths(Some(2), 7), (0, Some("dorian"))); // D dorian = white keys
        assert_eq!(key_fifths(Some(4), 8), (0, Some("phrygian"))); // E phrygian
        assert_eq!(key_fifths(Some(7), 11), (0, Some("mixolydian"))); // G mixolydian
        assert_eq!(key_fifths(Some(2), 10), (3, Some("lydian"))); // D lydian = 3 sharps
    }

    #[test]
    fn key_signature_round_trips_through_fifths() {
        for key in 0..12u8 {
            for scale in [1u32, 2, 5, 7, 8, 10, 11] {
                let (fifths, mode) = key_fifths(Some(key), scale);
                let (back_key, back_scale) = key_scale_from_fifths(fifths, mode);
                assert_eq!(back_scale, scale, "scale for key {key} scale {scale}");
                assert_eq!(back_key, Some(key), "key for key {key} scale {scale}");
            }
        }
    }

    #[test]
    fn spelling_round_trips_every_midi_key() {
        for midi in 0..=127u8 {
            for flats in [true, false] {
                let (letter, alter, octave) = spell(midi, flats);
                assert_eq!(letter_midi(letter, alter, octave), Some(midi), "midi {midi} flats {flats}");
            }
        }
    }

    /// The Score view's editing inverse (scoreView.ts `diaToMidi`): a staff position reads as
    /// its letter's pitch altered by the key signature — the same order tables `finish_measure`
    /// seeds accidentals from — except where the pc-only spelling reads the altered pitch back
    /// as another letter (Gb major's Cb is B to `spell`): there the position's natural is the
    /// pitch. If this identity breaks, the editor would write notes the engine draws elsewhere.
    #[test]
    fn key_signature_pitch_at_every_diatonic_position_matches_the_tables() {
        let sharp_order = [3u8, 0, 4, 1, 5, 2, 6]; // F C G D A E B
        let flat_order = [6u8, 2, 5, 1, 4, 0, 3]; // B E A D G C F
        for fifths in -7i8..=7 {
            for d in 7i32..=42 {
                let letter = d.rem_euclid(7) as u8;
                let octave = d.div_euclid(7) as i8;
                let alter = if fifths > 0 && sharp_order[..(fifths as usize)].contains(&letter) {
                    1
                } else if fifths < 0 && flat_order[..((-fifths) as usize)].contains(&letter) {
                    -1
                } else {
                    0
                };
                let mut midi = letter_midi(letter, alter, octave).expect("the staff range stays in MIDI");
                if alter != 0 && spell(midi, fifths < 0).0 != letter {
                    midi = letter_midi(letter, 0, octave).expect("a natural is always in range");
                }
                let (back_letter, _, _) = spell(midi, fifths < 0);
                assert_eq!(back_letter, letter, "d {d} fifths {fifths} midi {midi}");
            }
        }
    }

    #[test]
    fn a_tie_over_the_barline_stays_in_one_voice_even_under_an_overlap() {
        // C4 holds beats 4–6 (crossing the barline); E4 sounds beats 3–5: C4's second
        // measure keeps the voice it started in, so an importer re-joins the tie.
        let notes = [n(64, 10.0, 6.0), n(60, 12.0, 8.0)];
        let s = nt(&notes, 4.0, Some(0), 1);
        let c4: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(60)).collect();
        assert_eq!(c4.len(), 2, "chopped at the barline: {c4:?}");
        assert_eq!(c4[0].voice, c4[1].voice, "the tie chain stays in one voice");
        assert!(c4[0].tie_start && c4[1].tie_stop);
    }

    #[test]
    fn a_chord_member_that_needs_tied_pieces_takes_the_other_voice() {
        // A whole-note C4 with a five-step E4: E4's continuation pieces would re-enter the
        // voice timeline after the cursor moved past them, so E4 gets voice 2 and survives
        // with its own onsets.
        let notes = [n(60, 0.0, 16.0), n(64, 0.0, 5.0)];
        let s = nt(&notes, 4.0, Some(0), 1);
        let e4: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(64)).collect();
        assert_eq!(e4.iter().map(|e| e.voice).collect::<Vec<_>>(), vec![2, 2]);
        assert_eq!((e4[0].onset, e4[1].onset), (0.0, 4.0), "the pieces keep their own onsets");
        assert!(e4.iter().all(|e| e.staff == 1));
    }

    #[test]
    fn only_one_re_entering_line_fits_the_other_voice() {
        // C4 whole plus two unequal members (E4 five steps, G4 nine): a sequential voice
        // holds a single re-entering line, so G4 (the one reaching furthest) takes voice 2
        // and E4 merges away, counted in dropped.
        let notes = [n(60, 0.0, 16.0), n(64, 0.0, 5.0), n(67, 0.0, 9.0)];
        let s = nt(&notes, 4.0, Some(0), 1);
        assert_eq!(s.dropped, 1, "the shorter re-entering line drops: {s:?}");
        let e4: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(64)).collect();
        assert!(e4.is_empty(), "E4 is gone: {e4:?}");
        let g4: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(67)).collect();
        assert_eq!(g4.iter().map(|e| e.voice).collect::<Vec<_>>(), vec![2, 2]);
        assert_eq!(g4.iter().map(|e| e.onset).collect::<Vec<_>>(), vec![0.0, 8.0]);
    }

    #[test]
    fn split_chord_pitches_relink_their_ties() {
        // C4 and G4 from beat 2.5 for a beat each: both split at the halfway strong beat,
        // and both chains must carry ties despite the pieces interleaving in the timeline.
        let notes = [n(60, 6.0, 4.0), n(67, 6.0, 4.0)];
        let s = nt(&notes, 4.0, Some(0), 1);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 4);
        assert!(ns.iter().all(|e| e.note_type == "eighth"), "{ns:?}");
        for e in ns.iter().filter(|e| e.onset < 8.0) {
            assert!(e.tie_start, "first piece ties: {e:?}");
        }
        for e in ns.iter().filter(|e| e.onset >= 8.0) {
            assert!(e.tie_stop, "second piece continues: {e:?}");
        }
    }

    #[test]
    fn trailing_silent_measures_survive_the_requested_span() {
        // An eight-beat pattern with its last note in bar 1: the score covers both bars.
        let s = notate(&[n(60, 0.0, 4.0)], 4.0, 32.0, Some(0), 1);
        assert_eq!(s.measures.len(), 2);
        let rs = s.events.iter().filter(|e| e.rest && e.staff == 1).count();
        assert!(rs >= 2, "bar 2 rests: {rs}");
    }

    #[test]
    fn a_chord_straddling_the_split_stays_whole() {
        // The waltz accompaniment: A3-C4-E4 under a C5 melody, one onset. The chord reads
        // whole on the bass staff (its lowest note decides); only the melody stays treble.
        let notes = [n(57, 0.0, 4.0), n(60, 0.0, 4.0), n(64, 0.0, 4.0), n(72, 0.0, 4.0)];
        let s = notate(&notes, 4.0, 8.0, Some(0), 1);
        for midi in [57, 60, 64] {
            let evs: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(midi)).collect();
            assert_eq!(evs.len(), 1, "midi {midi} notated once: {evs:?}");
            assert_eq!(evs[0].staff, 2, "midi {midi} reads on the bass staff with its chord");
        }
        let c5: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(72)).collect();
        assert_eq!(c5[0].staff, 1, "the melody keeps the treble staff");
    }

    #[test]
    fn a_melody_a_sixth_above_the_chord_stays_treble() {
        // E4/G4/C5 over A2: the gap from the chord's top (E4..G4) to the melody is wider
        // than a fifth, so the chord groups below the split while C5 stays on its own staff.
        let notes = [n(52, 0.0, 4.0), n(64, 0.0, 4.0), n(67, 0.0, 4.0), n(72, 0.0, 4.0)];
        let s = notate(&notes, 4.0, 8.0, Some(0), 1);
        let st = |midi: u8| notes_of(&s).iter().copied().find(|e| e.midi == Some(midi)).unwrap().staff;
        assert_eq!((st(52), st(64), st(67)), (2, 1, 1), "the split still holds without a straddle");
        assert_eq!(st(72), 1);
    }

    #[test]
    fn a_chord_wider_than_a_fifth_from_its_bass_stays_whole() {
        // Left-hand chords reach past a fifth from their bass (A3-D4-F4 spans eight semitones,
        // G3-B3-F4 ten, E3-A3-E4 an octave) while each note still sits at most a fifth above
        // the one below. They stay one hand's and read whole on the bass staff — which also
        // leaves the treble voice free for the melody sounding over them (a torn chord top
        // used to take that voice and split the melody's beam across two voices).
        for chord in [[57, 62, 65], [55, 59, 65], [52, 59, 62], [52, 57, 61], [52, 57, 64]] {
            let notes = [n(chord[0], 0.0, 4.0), n(chord[1], 0.0, 4.0), n(chord[2], 0.0, 4.0), n(74, 0.0, 2.0)];
            let s = notate(&notes, 4.0, 8.0, Some(0), 1);
            for midi in chord {
                let e = notes_of(&s).iter().copied().find(|e| e.midi == Some(midi)).unwrap();
                assert_eq!(e.staff, 2, "{chord:?}: midi {midi} stays with its chord: {:?}", s.events);
            }
            let melody: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(74)).collect();
            assert_eq!((melody[0].staff, melody[0].voice), (1, 1), "{chord:?}: the melody keeps treble voice 1");
        }
    }

    #[test]
    fn a_sixth_dyad_across_the_split_stays_whole() {
        // E3-C4, E3-C#4 and G3-E4 are left-hand dyads although their top reads past the
        // split: a bare pair may lie a sixth apart (thirds and sixths are dyads), where a
        // melody a sixth above a chord's top does not join it.
        for dyad in [[52, 60], [52, 61], [55, 64]] {
            let notes = [n(dyad[0], 0.0, 4.0), n(dyad[1], 0.0, 4.0)];
            let s = notate(&notes, 4.0, 8.0, Some(0), 1);
            assert!(notes_of(&s).iter().all(|e| e.staff == 2), "{dyad:?} reads whole on the bass staff: {:?}", s.events);
        }
        // a seventh is past a dyad's reach: the top reads where its pitch says
        let notes = [n(52, 0.0, 4.0), n(62, 0.0, 4.0)];
        let s = notate(&notes, 4.0, 8.0, Some(0), 1);
        let st = |midi: u8| notes_of(&s).iter().copied().find(|e| e.midi == Some(midi)).unwrap().staff;
        assert_eq!((st(52), st(62)), (2, 1), "a seventh is no dyad: {:?}", s.events);
    }

    #[test]
    fn a_melody_beyond_the_bass_reach_keeps_its_staff() {
        // G#4 over E3-G#3-D4 is only a tritone above the chord's top but an octave and a
        // fourth above its bass: no hand plays both, so it is a group of its own. A4 over
        // A3-C4-E4 is exactly an octave up and stays with the chord — a reachable stack of
        // thirds reads as one hand's.
        let notes = [n(52, 0.0, 4.0), n(56, 0.0, 4.0), n(62, 0.0, 4.0), n(68, 0.0, 2.0)];
        let s = notate(&notes, 4.0, 8.0, Some(0), 1);
        let gs4: Vec<&NotEvent> = notes_of(&s).iter().copied().filter(|e| e.midi == Some(68)).collect();
        assert_eq!((gs4[0].staff, gs4[0].voice), (1, 1), "past the hand's reach: {:?}", s.events);
        let notes = [n(57, 0.0, 4.0), n(60, 0.0, 4.0), n(64, 0.0, 4.0), n(69, 0.0, 4.0)];
        let s = notate(&notes, 4.0, 8.0, Some(0), 1);
        assert!(notes_of(&s).iter().all(|e| e.staff == 2), "within an octave of the bass: {:?}", s.events);
    }

    #[test]
    fn the_imported_upbeat_reads_before_bar_one() {
        // What the importer lays out for a pickup score: the upbeat quarter ends at bar 1
        // (its sheet rhythm — one beat leads into the downbeat), bar 0 fills with rests,
        // and the silent staff takes the whole-bar rest a full empty bar deserves.
        let notes = [n(64, 8.0, 4.0), n(45, 12.0, 4.0), n(57, 12.0, 4.0), n(60, 12.0, 4.0), n(72, 16.0, 4.0)];
        let s = notate(&notes, 3.0, 24.0, Some(0), 1);
        assert!(s.measures.iter().all(|m| m.units == 144), "the grid stays uniform: {:?}", s.measures);
        let m0: Vec<&NotEvent> = s.events.iter().filter(|e| e.measure == 0).collect();
        let e4 = m0.iter().find(|e| !e.rest).expect("the upbeat notates");
        assert_eq!((e4.midi, e4.onset), (Some(64), 8.0), "the upbeat keeps its pattern time");
        let treble_rests = m0.iter().filter(|e| e.rest && e.staff == 1).count();
        assert_eq!(treble_rests, 1, "a half rest fills the beats ahead of the upbeat: {m0:?}");
        let bass_rest = m0.iter().find(|e| e.rest && e.staff == 2).expect("the silent staff rests");
        assert!(bass_rest.measure_rest, "a full empty bar takes the centered rest");
        // and bar 1 carries the chord whole on the bass staff, melody on treble
        let bar1: Vec<u8> = notes_of(&s).iter().copied().filter(|e| e.measure == 1).map(|e| e.staff).collect();
        assert!(bar1.contains(&2) && bar1.contains(&1), "chord and melody split by hand, not tearing: {bar1:?}");
    }
}
