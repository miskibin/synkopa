//! Staff notation: turning the Piano roll's step notes into notated measures — durations,
//! ties, rests, accidentals and the grand-staff split — for the MusicXML exporter and the
//! staff view to share.
//!
//! Pure data: no project, no engine. Input times are 1/16 steps (the roll's unit), output
//! times are divisions (see [`DIVISIONS`]). It decides what is written, not where it stands
//! on the page: the view engraves it, and so does whatever opens the exported file.
//!
//! How notes become notation, a module per question: what rhythm was meant ([`timing`]),
//! what each pitch is called ([`spelling`]), which hand plays it ([`hands`]), which voice of
//! the staff it belongs to ([`voices`]), which values and rests say it ([`values`]), and
//! which clef it is read in ([`clefs`]). Accidentals are hung last, bar by bar. All of it is
//! tuned against published scores: their notes in, the publisher's notation compared.

mod clefs;
mod hands;
mod sections;
mod spelling;
mod timing;
mod values;
mod voices;

pub use sections::{notate_sections, Section};

use std::collections::HashMap;

use serde::Serialize;

use values::{Meter, Piece};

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
    /// The name the user chose ([`crate::model::Note::spell`]).
    pub spell: Option<i8>,
}

/// An accidental glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Acc {
    Sharp,
    Flat,
    Natural,
    /// MusicXML's names for the two double accidentals.
    DoubleSharp,
    #[serde(rename = "flat-flat")]
    DoubleFlat,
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
    /// Letter 0 = C … 6 = B, `alter` -2..=2, `octave` in MusicXML's sense (C4 = 60).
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
    /// The head absorbed a near-miss remainder (see `emit_span`): it is written under a
    /// tuplet's glyph but not played under its ratio, so the file carries its `units`
    /// instead of the ratio's share.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub absorbed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Clef {
    Treble,
    Bass,
}

impl Clef {
    /// The staff's bottom line as `octave * 7 + letter`: E4 and G2.
    pub fn bottom_line(self) -> i32 {
        match self {
            Clef::Treble => 30,
            Clef::Bass => 18,
        }
    }
}

/// One measure of the layout.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotMeasure {
    pub index: u32,
    pub units: u32,
    /// The clefs of staff 1 and staff 2 in this measure.
    pub clefs: [Clef; 2],
    /// The meter, on a measure where it changes (a song's score; a pattern has one meter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<(u8, u8)>,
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
    /// Notes written clearly shorter than they sound: two voices were already sounding.
    pub shortened: usize,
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
    u8::try_from(written_midi(letter, alter, octave)).ok().filter(|&k| k <= 127)
}

/// The same before the range check: a transposing part may write a pitch outside MIDI that
/// sounds inside it.
pub(crate) fn written_midi(letter: u8, alter: i8, octave: i8) -> i32 {
    (octave as i32 + 1) * 12 + LETTER_PC[letter as usize % 7] as i32 + alter as i32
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

// -------------------------------------------------------------- notate

const TYPE_NAMES: [&str; 8] = ["breve", "whole", "half", "quarter", "eighth", "16th", "32nd", "64th"];

/// The straight units of the note type an event is written as (the reverse of its name).
pub fn type_units(name: &str) -> Option<u32> {
    TYPE_NAMES.iter().position(|n| *n == name).map(|ix| values::TYPE_UNITS[ix])
}

/// An input note as the score hears it, in units from the pattern's start.
#[derive(Clone, Copy, Debug)]
struct Heard {
    start: u32,
    end: u32,
    /// The end was put where it is, rather than let go around there.
    firm: bool,
    midi: u8,
    note_ix: u32,
}

/// What the score is laid out on.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    /// The pattern's bar length.
    pub bar_beats: f64,
    /// How that bar is counted, where the project says so (3 beats are 3/4 or 6/8); without
    /// it the music decides.
    pub meter: Option<(u8, u8)>,
    /// The span the score covers, in steps (the pattern's fitted length): measures are laid
    /// out through it, not just through the last note, so trailing silent measures survive
    /// the round trip.
    pub total_steps: f64,
    /// The key the signature and the spellings follow.
    pub key: Option<u8>,
    pub scale: u32,
    /// `0` puts every note on the treble staff, `128` every note on the bass staff (the
    /// staff view's single-staff layouts), and anything between is a grand staff whose hands
    /// part around that key (see [`hands`]).
    pub split: u8,
}

/// The staves a part reads best on: one, where its notes need hardly a ledger line there, else
/// the grand staff. "treble", "bass" or "grand".
pub fn fitting_layout(notes: &[InNote]) -> &'static str {
    // ledger lines a note needs on average on the side where a second staff would save them
    let need = |past: fn(i32) -> i32| {
        let lines = |n: &InNote| (past(n.midi as i32).max(0) + 2) / 3;
        let share = |sum: i32| sum as f32 / notes.len().max(1) as f32;
        // a few notes far off the staff are another hand's, however many are on it
        let far = share(notes.iter().filter(|n| lines(n) >= 3).count() as i32);
        share(notes.iter().map(lines).sum()) + if far > 0.03 { 1.0 } else { 0.0 }
    };
    let (treble, bass) = (need(|m| 60 - m), need(|m| m - 62));
    match () {
        _ if treble <= bass && treble < 0.4 => "treble",
        _ if bass < 0.4 => "bass",
        _ => "grand",
    }
}

/// Notate a pattern's notes on a grand staff, its meter read from the music.
pub fn notate(notes: &[InNote], bar_beats: f64, total_steps: f64, key: Option<u8>, scale: u32) -> Score {
    notate_split(notes, bar_beats, total_steps, key, scale, STAFF_SPLIT_MIDI)
}

/// [`notate`] with the staves chosen (see [`Sheet::split`]).
pub fn notate_split(notes: &[InNote], bar_beats: f64, total_steps: f64, key: Option<u8>, scale: u32, split: u8) -> Score {
    notate_on(notes, &Sheet { bar_beats, meter: None, total_steps, key, scale, split })
}

/// The time signature notes are written in: the sheet's own, else what its bar length and the
/// music say.
pub fn written_meter(notes: &[InNote], sheet: &Sheet) -> (u8, u8) {
    let (mut num, mut den) = sheet
        .meter
        .filter(|m| m.1 > 0 && (time_sig_to_bar(m.0, m.1) - sheet.bar_beats).abs() < 1e-6)
        .unwrap_or(bar_to_time_sig(sheet.bar_beats));
    if sheet.meter.is_none() && den == 4 && num.is_multiple_of(3) {
        // three plain beats or two dotted ones
        let heard = timing::read(notes, 24).notes;
        let mut spans: Vec<(u32, u32)> = heard.iter().map(|n| (n.start, n.end)).collect();
        for i in 0..spans.len() {
            // a note let go early still stands for the time up to the next one
            let (start, end) = spans[i];
            let next = heard[i..].iter().map(|n| n.start).find(|&s| s > start).unwrap_or(end);
            if !heard[i].firm && next > end && (end - start) * 5 >= (next - start) * 3 {
                spans[i].1 = next;
            }
        }
        if values::dotted_beats(&spans, num as u32 * 48) {
            (num, den) = (num * 2, 8);
        }
    }
    (num, den)
}

/// The notation of `notes` on `sheet`.
pub fn notate_on(notes: &[InNote], sheet: &Sheet) -> Score {
    let Sheet { total_steps, key, scale, split, .. } = *sheet;
    let (num, den) = written_meter(notes, sheet);
    let meter = Meter::new(num, den);
    let mu = meter.bar;
    let (fifths, mode) = key_fifths(key, scale);
    let read = timing::read(notes, meter.beat);
    let mut heard = read.notes;

    // each note's name, from the whole part in playing order
    let order: Vec<u8> = heard.iter().map(|n| n.midi).collect();
    let minor = matches!(scale, 2 | 4 | 5 | 6) && key.is_some();
    let mut names: HashMap<u32, (u8, i8, i8)> = heard.iter().map(|n| n.note_ix).zip(spelling::spell_all(&order, fifths, minor)).collect();
    for n in &heard {
        // a name the user chose stands, whatever the notes around it say
        if let Some(name) = notes[n.note_ix as usize].spell.and_then(|s| spelling::chosen(n.midi, s)) {
            names.insert(n.note_ix, name);
        }
    }

    let mut staves: [Vec<Heard>; 2] = [Vec::new(), Vec::new()];
    match split {
        0 => staves[0] = std::mem::take(&mut heard),
        128.. => staves[1] = std::mem::take(&mut heard),
        _ => {
            let mut attacks: Vec<hands::Attack> = Vec::new();
            for (i, n) in heard.iter().enumerate() {
                match attacks.last_mut() {
                    Some(a) if a.start == n.start => a.keys.push((n.midi, i)),
                    _ => attacks.push(hands::Attack { start: n.start, keys: vec![(n.midi, i)], ends: Vec::new() }),
                }
            }
            for a in &mut attacks {
                a.keys.sort_unstable();
                a.ends = a.keys.iter().map(|&(_, i)| heard[i].end).collect();
            }
            for (a, left) in attacks.iter().zip(hands::divide(&attacks, split)) {
                for (k, &(_, i)) in a.keys.iter().enumerate() {
                    staves[(k < left) as usize].push(heard[i]);
                }
            }
        }
    }

    let total_units = (total_steps.max(0.0) * UNITS_PER_STEP).round() as u32;
    let last_end = staves.iter().flatten().map(|n| n.start + 1).max().unwrap_or(0);
    let mut score = Score {
        divisions: DIVISIONS,
        time_num: num,
        time_den: den,
        fifths,
        mode: mode.map(str::to_string),
        measures: Vec::new(),
        events: Vec::new(),
        shortened: 0,
        quantized: 0,
    };
    let mut moved = read.moved;
    let mut laid: Vec<(u8, Vec<[Vec<Heard>; 2]>)> = Vec::new();
    let mut count = total_units.max(last_end).div_ceil(mu).max(1);
    for (si, mut list) in staves.into_iter().enumerate() {
        if (split == 0 && si == 1) || (split >= 128 && si == 0) {
            continue;
        }
        list.sort_by_key(|n| (n.start, n.end, n.midi));
        let (voice_of, cut) = voices::assign(&mut list, read.loose);
        score.shortened += cut;
        let mut lines: [Vec<Heard>; 2] = [Vec::new(), Vec::new()];
        for (n, v) in list.iter().zip(voice_of) {
            lines[v as usize].push(*n);
        }
        for line in &mut lines {
            settle_ends(line, &meter, &mut moved);
        }
        count = count.max(lines.iter().flatten().map(|n| n.end).max().unwrap_or(0).div_ceil(mu));
        laid.push((si as u8 + 1, vec![lines]));
    }
    score.quantized = moved.len();

    for m in 0..count {
        let mut events: Vec<Temp> = Vec::new();
        for (staff, lines) in &laid {
            let before = events.len();
            for (vi, line) in lines[0].iter().enumerate() {
                write_bar(&mut events, line, m, *staff, vi as u8 + 1, &meter, &names);
            }
            if events.len() == before {
                push_measure_rest(&mut events, m, *staff, mu);
            }
        }
        score.measures.push(NotMeasure { index: m, units: mu, clefs: [Clef::Treble, Clef::Bass], time: None });
        score.events.extend(finish_measure(events, m, mu, fifths));
    }
    if (1..128).contains(&split) {
        // a part on one staff keeps the clef it was asked for
        for (m, clefs) in score.measures.iter_mut().zip(clefs::choose(&score.events, count as usize)) {
            m.clefs = clefs;
        }
    }
    score
}

/// Where the loose ends of a voice are written: a held note lets go somewhere before the next
/// one, and the score says the simplest thing that is true to it — up to the next note where
/// it nearly gets there, a plain value and a rest where it does not. The notes whose end that
/// changes join `moved`.
fn settle_ends(line: &mut [Heard], meter: &Meter, moved: &mut std::collections::BTreeSet<u32>) {
    let mut i = 0;
    while i < line.len() {
        let start = line[i].start;
        let n = line[i..].iter().take_while(|x| x.start == start).count();
        let next = line.get(i + n).map_or((line[i].end.max(start + 1)).div_ceil(meter.bar) * meter.bar, |x| x.start);
        if line[i..i + n].iter().any(|x| !x.firm) {
            let end = line[i].end;
            let len = (end - start).max(6) as f32;
            // triplet beats end on their own lines
            let triplet = !start.is_multiple_of(3) || (!next.is_multiple_of(3) && next - start <= meter.beat);
            let line_len = if triplet {
                8
            } else if end - start < 9 && !start.is_multiple_of(12) {
                6
            } else {
                12
            };
            let mut best = (f32::MAX, end);
            let mut consider = |c: u32| {
                if c <= start || c > next {
                    return;
                }
                let signs = |a: u32, b: u32, rest: bool| if triplet { 1 } else { values::signs(a, b, meter, rest) } as f32;
                let mut cost = 2.2 * (c as f32 - end as f32).abs() / len + 0.5 * signs(start, c, false);
                if c < next {
                    cost += 0.6 * signs(c, next.min((c / meter.bar + 1) * meter.bar), true);
                }
                if cost < best.0 {
                    best = (cost, c);
                }
            };
            consider(next);
            let near = end / line_len * line_len;
            for c in [near.saturating_sub(line_len), near, near + line_len, near + 2 * line_len] {
                consider(c);
            }
            for unit in [meter.beat / 2, meter.beat, meter.beat * 2] {
                consider(end / unit * unit);
                consider((end / unit + 1) * unit);
            }
            for x in &mut line[i..i + n] {
                if x.end != best.1 {
                    moved.insert(x.note_ix);
                }
                x.end = best.1;
            }
        }
        i += n;
    }
}

/// One voice's share of a bar: its notes as written values, tied where one is not enough, and
/// rests between them.
fn write_bar(out: &mut Vec<Temp>, line: &[Heard], m: u32, staff: u8, voice: u8, meter: &Meter, names: &HashMap<u32, (u8, i8, i8)>) {
    let (from, to) = (m * meter.bar, (m + 1) * meter.bar);
    let first = line.partition_point(|n| n.end <= from);
    // the attacks sounding in this bar, chord by chord
    let mut chords: Vec<&[Heard]> = Vec::new();
    let mut rest = &line[first..];
    while let Some(n) = rest.first().filter(|n| n.start < to) {
        let k = rest.iter().take_while(|x| x.start == n.start).count();
        chords.push(&rest[..k]);
        rest = &rest[k..];
    }
    if chords.is_empty() {
        return;
    }
    let spans: Vec<(u32, u32, bool)> =
        chords.iter().map(|c| (c[0].start.max(from) - from, c[0].end.min(to) - from, c[0].start >= from && c[0].end <= to)).collect();
    let runs = values::runs(&spans);
    let in_run = |i: usize| runs.iter().find(|r| r.0 == i).map(|r| r.1);
    let mut edges: Vec<u32> = Vec::with_capacity(spans.len() * 2);
    for (i, s) in spans.iter().enumerate() {
        if in_run(i).is_none() {
            edges.extend([s.0, s.1]);
        }
    }
    edges.sort_unstable();
    edges.dedup();
    let groups = values::triplets(&edges, meter);
    let mut pieces: Vec<Piece> = Vec::new();
    let mut at = 0;
    for (i, (chord, s)) in chords.iter().zip(&spans).enumerate() {
        pieces.clear();
        if s.0 > at {
            values::write(at, s.0, meter, &groups, true, &mut pieces);
            out.extend(pieces.drain(..).map(|p| Temp::new(&p, m, staff, voice)));
        }
        match in_run(i) {
            Some(p) => pieces.push(p),
            None => values::write(s.0, s.1, meter, &groups, false, &mut pieces),
        }
        for (k, p) in pieces.iter().enumerate() {
            for n in *chord {
                let mut t = Temp::new(p, m, staff, voice);
                let (letter, alter, octave) = names[&n.note_ix];
                (t.ev.rest, t.ev.step, t.ev.alter, t.ev.octave) = (false, Some(letter), Some(alter), Some(octave));
                (t.ev.midi, t.ev.note_ix) = (Some(n.midi), Some(n.note_ix));
                t.ev.tie_stop = k > 0 || n.start < from;
                t.ev.tie_start = k + 1 < pieces.len() || n.end > to;
                out.push(t);
            }
        }
        at = s.1;
    }
    if at < meter.bar {
        pieces.clear();
        values::write(at, meter.bar, meter, &groups, true, &mut pieces);
        out.extend(pieces.drain(..).map(|p| Temp::new(&p, m, staff, voice)));
    }
}

/// An event being laid out, plus its measure-relative position for ordering and the
/// accidental pass.
struct Temp {
    start: u32,
    ev: NotEvent,
}

impl Temp {
    /// A rest of the piece's value; a note fills in its pitch.
    fn new(p: &Piece, measure: u32, staff: u8, voice: u8) -> Self {
        Temp {
            start: p.start,
            ev: NotEvent {
                measure,
                staff,
                voice,
                rest: true,
                measure_rest: false,
                step: None,
                alter: None,
                octave: None,
                accidental: None,
                units: p.end - p.start,
                note_type: TYPE_NAMES[p.type_ix as usize].into(),
                dots: p.dots,
                tuplet: p.tuplet,
                tie_start: false,
                tie_stop: false,
                onset: 0.0,
                len_steps: (p.end - p.start) as f32 / UNITS_PER_STEP as f32,
                midi: None,
                note_ix: None,
                absorbed: p.rough,
            },
        }
    }
}

/// The measure rest of a staff with no notes in this measure (drawn centered, whatever the
/// meter calls the full-measure value).
fn push_measure_rest(out: &mut Vec<Temp>, measure: u32, staff: u8, mu: u32) {
    let mut t = Temp::new(&Piece { start: 0, end: mu, type_ix: 1, dots: 0, tuplet: None, rough: false }, measure, staff, 1);
    t.ev.measure_rest = true;
    out.push(t);
}

/// Compute onset/len in pattern steps, hang accidentals, and order the events.
fn finish_measure(mut events: Vec<Temp>, m: u32, mu: u32, fifths: i8) -> Vec<NotEvent> {
    events.sort_by_key(|t| (t.ev.staff, t.start, t.ev.voice));
    for t in &mut events {
        t.ev.onset = (m * mu + t.start) as f32 / UNITS_PER_STEP as f32;
    }
    hang_accidentals(events.iter_mut().map(|t| &mut t.ev), fifths);
    events.sort_by_key(|t| (t.ev.staff, t.ev.voice, t.start));
    events.into_iter().map(|t| t.ev).collect()
}

/// The accidentals of one measure (state per staff, seeded from the key signature), its events
/// given in reading order across the voices.
fn hang_accidentals<'a>(events: impl Iterator<Item = &'a mut NotEvent>, fifths: i8) {
    let mut state: HashMap<(u8, u8, i8), i8> = HashMap::new(); // (staff, letter, octave)
    for e in events {
        e.accidental = None;
        let (Some(letter), Some(alter), Some(octave)) = (e.step, e.alter, e.octave) else { continue };
        // a note tied over the barline keeps the accidental it was struck with
        if e.tie_stop {
            continue;
        }
        let cur = state.get(&(e.staff, letter, octave)).copied().unwrap_or(key_alter_of_letter(fifths, letter));
        if alter != cur {
            e.accidental = Some(match alter {
                2 => Acc::DoubleSharp,
                1 => Acc::Sharp,
                -1 => Acc::Flat,
                -2 => Acc::DoubleFlat,
                _ => Acc::Natural,
            });
            state.insert((e.staff, letter, octave), alter);
        }
    }
}

// -------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn n(midi: u8, step: f32, len: f32) -> InNote {
        InNote { midi, step, len, spell: None }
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
        assert_eq!((s.shortened, s.quantized), (0, 0));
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
        let notes = [n(48, 0.0, 4.0), n(72, 4.0, 4.0)];
        let grand = nt(&notes, 4.0, Some(0), 1);
        assert_eq!(notes_of(&grand).iter().map(|e| (e.staff, e.midi)).collect::<Vec<_>>(), [(1, Some(72)), (2, Some(48))]);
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
        let notes = notes.map(|(midi, start, len)| InNote { midi, step: steps(144 + start), len: steps(len), spell: None });
        let s = nt(&notes, 3.0, Some(4), 1);
        assert_eq!(s.shortened, 0);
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
        InNote { midi, step: steps(144 + units), len: steps(len), spell: None }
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
        assert_eq!(s.shortened, 0);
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
        let s = one_staff(&notes, 4.0);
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
        let s = one_staff(&notes, 4.0);
        let ns = notes_of(&s);
        assert_eq!(ns.len(), 10);
        assert!(ns.iter().all(|e| e.tuplet == Some((5, 4)) && e.note_type == "16th"), "five and five, never ten in the half note");
    }

    #[test]
    fn a_quintuplet_against_a_held_note_keeps_whole() {
        // A whole note is held while the quintuplet plays over its second beat: the five are the
        // upper line, each still one notehead of its own.
        let over = [laid(76, 48, 10), laid(80, 58, 9), laid(83, 67, 10), laid(88, 77, 9), laid(92, 86, 10)]
            // `laid` counts from bar 2 of 3/4 (144 units); bar 2 of 4/4 opens at 192, so the
            // quintuplet takes its second beat, over the whole note
            .map(|x| InNote { step: x.step + 4.0, ..x });
        let notes: Vec<InNote> = std::iter::once(n(72, 16.0, 16.0)).chain(over).collect();
        let s = one_staff(&notes, 4.0);
        assert_eq!((s.shortened, notes_of(&s).len()), (0, 6), "{:#?}", notes_of(&s));
        for e in notes_of(&s) {
            let want = if e.midi == Some(72) { (2, 192, None) } else { (1, e.units, Some((5, 4))) };
            assert_eq!((e.voice, e.units, e.tuplet), want);
        }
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

    /// The staff each key is written on, in the order of the notes.
    fn staves_of(s: &Score, notes: &[InNote]) -> Vec<u8> {
        (0..notes.len() as u32).map(|ix| s.events.iter().find(|e| e.note_ix == Some(ix)).expect("every note is written").staff).collect()
    }

    #[test]
    fn a_melody_keeps_its_staff_below_middle_c() {
        // A right hand walking down past middle C over held bass notes: a split at C4 would send
        // its last notes to the other staff.
        let line = [72, 71, 69, 67, 64, 62, 59, 57, 59, 60, 64, 67, 69, 71, 72, 74];
        let mut notes: Vec<InNote> = line.iter().enumerate().map(|(i, &m)| n(m, i as f32 * 2.0, 2.0)).collect();
        notes.extend([n(36, 0.0, 16.0), n(41, 16.0, 16.0)]);
        let s = nt(&notes, 4.0, Some(0), 1);
        let staves = staves_of(&s, &notes);
        assert!(staves[..16].iter().all(|&st| st == 1), "{staves:?}");
        assert_eq!(staves[16..], [2, 2]);
    }

    #[test]
    fn an_accompaniment_keeps_its_chords_whole() {
        // A waltz: bass note, chord, chord. The chords reach over middle C and stay with the
        // hand that plays them, under a melody of their own staff.
        let mut notes = Vec::new();
        for bar in 0..4 {
            let at = bar as f32 * 12.0;
            notes.push(n([45, 40, 45, 38][bar], at, 4.0));
            for beat in [4.0, 8.0] {
                for m in [[57, 60, 64], [56, 59, 62], [57, 60, 64], [57, 62, 65]][bar] {
                    notes.push(n(m, at + beat, 4.0));
                }
            }
        }
        let bass = notes.len();
        notes.extend([76, 74, 72, 77].iter().enumerate().map(|(i, &m)| n(m, i as f32 * 12.0, 12.0)));
        let s = nt(&notes, 3.0, Some(0), 1);
        let staves = staves_of(&s, &notes);
        assert!(staves[..bass].iter().all(|&st| st == 2), "{staves:?}");
        assert!(staves[bass..].iter().all(|&st| st == 1), "{staves:?}");
    }

    #[test]
    fn a_left_hand_that_climbs_changes_clef() {
        // Four bars of a left hand up around C5, under a right hand higher still: written in the
        // treble clef there, and back in the bass clef when it comes down.
        let mut notes = Vec::new();
        for i in 0..32 {
            let high = (8..24).contains(&i);
            notes.push(n(if high { [72, 76, 79, 76][i % 4] } else { [43, 47, 50, 47][i % 4] }, i as f32 * 4.0, 4.0));
            notes.push(n([96, 100][i % 2], i as f32 * 4.0, 4.0));
        }
        let s = nt(&notes, 4.0, Some(0), 1);
        let left: Vec<Clef> = s.measures.iter().map(|m| m.clefs[1]).collect();
        assert_eq!(
            left,
            [Clef::Bass, Clef::Bass, Clef::Treble, Clef::Treble, Clef::Treble, Clef::Treble, Clef::Bass, Clef::Bass],
            "{:?}",
            staves_of(&s, &notes)
        );
        assert!(s.measures.iter().all(|m| m.clefs[0] == Clef::Treble));
    }

    #[test]
    fn the_layout_follows_the_range() {
        let run = |keys: &[u8]| keys.iter().enumerate().map(|(i, &m)| n(m, i as f32, 1.0)).collect::<Vec<_>>();
        assert_eq!(fitting_layout(&run(&[60, 64, 67, 72])), "treble");
        assert_eq!(fitting_layout(&run(&[28, 33, 40, 45])), "bass");
        assert_eq!(fitting_layout(&run(&[36, 43, 72, 79])), "grand");
        // a melody over a few low chords is two hands
        let mut two = run(&[72; 60]);
        two.extend(run(&[48, 52, 55]));
        assert_eq!(fitting_layout(&two), "grand");
        assert_eq!(fitting_layout(&[]), "treble");
    }

    /// On one treble staff, where the voices have to share.
    fn one_staff(notes: &[InNote], bar: f64) -> Score {
        let total = notes.iter().map(|n| f64::from(n.step + n.len)).fold(0.0, f64::max);
        notate_split(notes, bar, total, Some(0), 1, 0)
    }

    #[test]
    fn overlapping_notes_get_two_voices() {
        // A held C4 under an E4 that enters on beat 3: the upper line is voice 1.
        let s = one_staff(&[n(60, 0.0, 16.0), n(64, 8.0, 8.0)], 4.0);
        let voices: Vec<(Option<u8>, u8, u32)> = notes_of(&s).iter().map(|e| (e.midi, e.voice, e.units)).collect();
        assert_eq!(voices, [(Some(64), 1, 96), (Some(60), 2, 192)]);
        assert_eq!(s.shortened, 0);
    }

    #[test]
    fn a_third_line_is_written_shorter_not_left_out() {
        let notes = [n(60, 0.0, 16.0), n(64, 8.0, 8.0), n(67, 12.0, 4.0)];
        let s = one_staff(&notes, 4.0);
        assert_eq!(s.shortened, 1);
        assert_eq!(staves_of(&s, &notes), [1, 1, 1], "all three are on the staff");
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
        // One 16th on beat 2: a quarter rest before it, the rest of its beat from the small rest
        // to the large one (a dotted rest would hide the half beat), a half rest for beats 3–4.
        let s = nt(&[n(60, 4.0, 1.0)], 4.0, Some(0), 1);
        let rs = rests_of(&s);
        let got: Vec<(u32, f32, &str)> = rs.iter().map(|e| (e.units, e.onset, e.note_type.as_str())).collect();
        assert_eq!(got, [(48, 0.0, "quarter"), (12, 5.0, "16th"), (24, 6.0, "eighth"), (96, 8.0, "half")]);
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
    fn a_played_rhythm_is_written_on_the_grid() {
        // Eighths as a hand plays them: early, late and shorter than they are written.
        let off = [0.12, -0.15, 0.2, -0.08, 0.16, 0.05, -0.18, 0.1];
        let notes: Vec<InNote> = off.iter().enumerate().map(|(i, d)| n(72, (i as f32 * 2.0 + d).max(0.0), 1.6)).collect();
        let s = one_staff(&notes, 4.0);
        assert!(s.quantized > 0);
        let got: Vec<(f32, u32)> = notes_of(&s).iter().map(|e| (e.onset, e.units)).collect();
        assert_eq!(got, (0..8).map(|i| (i as f32 * 2.0, 24)).collect::<Vec<_>>());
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
    fn a_chosen_name_is_written_while_it_fits_the_key() {
        let name = |midi: u8, spell: i8| {
            let s = nt(&[InNote { spell: Some(spell), ..n(midi, 0.0, 4.0) }], 4.0, Some(0), 1);
            let e = s.events.iter().find(|e| !e.rest).unwrap().clone();
            (e.step.unwrap(), e.alter.unwrap(), e.octave.unwrap(), e.accidental)
        };
        assert_eq!(name(61, 7), (0, 1, 4, Some(Acc::Sharp))); // C♯4
        assert_eq!(name(61, -5), (1, -1, 4, Some(Acc::Flat))); // D♭4
        assert_eq!(name(73, -5), (1, -1, 5, Some(Acc::Flat))); // … in any octave
        assert_eq!(name(60, 12), (6, 1, 3, Some(Acc::Sharp))); // B♯3 sounds as C4
        assert_eq!(name(71, -7), (0, -1, 5, Some(Acc::Flat))); // C♭5 sounds as B4
                                                               // moved to another key, the name is dropped: D is D, not a leftover D♭
        assert_eq!(name(62, -5), (1, 0, 4, None));
        // every name finds its way back to the key it is for
        for spell in crate::model::NOTE_SPELL {
            for midi in (0..=127u8).filter(|m| (spell as i32 * 7 - *m as i32).rem_euclid(12) == 0) {
                let (letter, alter, octave) = spelling::chosen(midi, spell).unwrap();
                assert!((-1..=1).contains(&alter));
                assert_eq!(written_midi(letter, alter, octave), midi as i32);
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

    /// The Score view's editing inverse (ui score/model.ts `diaToMidi`): a staff position reads as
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
    fn a_chord_of_two_lengths_is_two_voices() {
        // A whole-note C4 with a five-step E4 on the same beat.
        let s = one_staff(&[n(60, 0.0, 16.0), n(64, 0.0, 5.0)], 4.0);
        let of = |midi: u8| {
            notes_of(&s).iter().copied().filter(|e| e.midi == Some(midi)).map(|e| (e.voice, e.onset, e.units)).collect::<Vec<_>>()
        };
        assert_eq!(of(60), [(2, 0.0, 192)]);
        assert_eq!(of(64), [(1, 0.0, 48), (1, 4.0, 12)], "tied, each piece where it sounds");
    }

    #[test]
    fn three_lengths_in_a_chord_keep_every_note() {
        let notes = [n(60, 0.0, 16.0), n(64, 0.0, 5.0), n(67, 0.0, 9.0)];
        let s = one_staff(&notes, 4.0);
        assert_eq!(staves_of(&s, &notes), [1, 1, 1]);
        assert!(notes_of(&s).iter().filter(|e| !e.tie_stop).all(|e| e.onset == 0.0), "one attack: {s:?}");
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
        let ahead: Vec<u32> = m0.iter().filter(|e| e.rest && e.staff == 1).map(|e| e.units).collect();
        assert_eq!(ahead, [48, 48], "in a bar of three every silent beat has its own rest: {m0:?}");
        let bass_rest = m0.iter().find(|e| e.rest && e.staff == 2).expect("the silent staff rests");
        assert!(bass_rest.measure_rest, "a full empty bar takes the centered rest");
        // and bar 1 carries the chord whole on the bass staff, melody on treble
        let bar1: Vec<u8> = notes_of(&s).iter().copied().filter(|e| e.measure == 1).map(|e| e.staff).collect();
        assert!(bar1.contains(&2) && bar1.contains(&1), "chord and melody split by hand, not tearing: {bar1:?}");
    }
}
