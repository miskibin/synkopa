//! MusicXML (`.musicxml`): writing a [`Score`](crate::notation::Score) as a score-partwise
//! document (a part per instrument, on one staff or two) and reading one back into notes, so
//! sketches move cleanly into MuseScore, Dorico and Sibelius and written parts come home.
//!
//! Pure data: no project, no engine. Times are notation units (see
//! [`crate::notation::DIVISIONS`]); the reader returns raw notated noteheads —
//! [`join_ties`] re-joins what notation chopped. Only a subset of MusicXML is written;
//! the reader walks the document streaming and skips anything it does not know (real-world
//! files carry a lot of layout an importer ignores). Compressed `.mxl` is not read yet.

use std::collections::HashMap;
use std::io;

use quick_xml::escape::unescape;
use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::Reader;
use quick_xml::Writer;
use serde::Serialize;

use crate::notation::{written_midi, Clef, Score, UNITS_PER_STEP};

/// The compressed-archive magic (`PK\x03\x04`): `.mxl` files start with it.
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

// -------------------------------------------------------------- the file model

/// One raw notated notehead the reader produced (rests included; the importer skips them).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlNote {
    /// MIDI key as it sounds (a transposing part is written at another), `None` for rests.
    pub midi: Option<u8>,
    /// Units from the part's first measure.
    pub start: u32,
    /// Units.
    pub len: u32,
    pub voice: i32,
    pub staff: u32,
    /// A `<chord/>` member: shares the previous note's onset.
    pub chord: bool,
    pub tie_start: bool,
    pub tie_stop: bool,
    pub rest: bool,
}

/// One measure as read: the attributes in effect for it plus its raw notes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlMeasure {
    /// Units from the part's first measure to this measure's first note position.
    pub notes: Vec<XmlNote>,
    /// The time signature in effect (4/4 when the file never says).
    pub num: u8,
    pub den: u8,
    /// The measure states its signature itself (not the reader's 4/4 default): an
    /// explicit opening signature travels with an adoption even when it is 4/4.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub time_explicit: bool,
    /// The key signature in effect, at sounding pitch like the notes.
    pub fifths: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// One part as read.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlPart {
    pub name: String,
    pub measures: Vec<XmlMeasure>,
}

/// A parsed `.musicxml` document, as far as the importer cares.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicXmlFile {
    pub title: Option<String>,
    pub parts: Vec<XmlPart>,
    /// `(beat, bpm)` tempo marks in part order.
    pub tempo: Vec<(f64, f64)>,
}

/// A one-screen summary for the import dialog.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlInfo {
    pub title: Option<String>,
    pub parts: Vec<XmlPartInfo>,
    pub tempo: Vec<(f64, f64)>,
    /// The first part's signature/key, for the "adopt into the song" checkboxes.
    pub num: u8,
    pub den: u8,
    pub fifths: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlPartInfo {
    pub name: String,
    pub measures: usize,
    pub notes: usize,
    pub staves: u32,
}

// -------------------------------------------------------------- writing

const LETTER_NAMES: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const ACC_NAMES: [&str; 5] = ["sharp", "flat", "natural", "double-sharp", "flat-flat"];

/// One instrument of a written document.
pub struct OutPart<'a> {
    pub name: &'a str,
    pub score: &'a Score,
    /// The one staff the part is written on (1 = the treble one, 2 = the bass one); none = both,
    /// as a piano part.
    pub staff: Option<u8>,
    /// The General MIDI program (0-based) a notation app plays the part with.
    pub program: Option<u8>,
}

/// Serialize a score as plain `.musicxml`: one part, two staves (see [`write_parts`]).
pub fn write(score: &Score, title: Option<&str>, part_name: &str, tempo: Option<f64>) -> Vec<u8> {
    write_parts(&[OutPart { name: part_name, score, staff: None, program: None }], title, tempo)
}

/// Serialize a score of several instruments as plain `.musicxml`. The parts share their barlines:
/// their scores must have the same meter and number of measures. A part on two staves has voices
/// 1/2 on the treble staff and 5/6 on the bass staff (the convention MuseScore reads as a piano
/// part). `tempo` becomes the quarter-note metronome mark of the first part's first measure.
pub fn write_parts(parts: &[OutPart], title: Option<&str>, tempo: Option<f64>) -> Vec<u8> {
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
    let _ = w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)));
    // The writer targets a Vec, which cannot fail, so io results are dropped.
    let _ = w.create_element("score-partwise").with_attribute(("version", "4.0")).write_inner_content(|w| {
        if let Some(t) = title.filter(|t| !t.is_empty()) {
            w.create_element("work").write_inner_content(|w| {
                w.create_element("work-title").write_text_content(BytesText::new(t))?;
                Ok(())
            })?;
        }
        w.create_element("part-list").write_inner_content(|w| {
            for (i, part) in parts.iter().enumerate() {
                write_part_entry(w, i, part)?;
            }
            Ok(())
        })?;
        for (i, part) in parts.iter().enumerate() {
            w.create_element("part").with_attribute(("id", format!("P{}", i + 1).as_str())).write_inner_content(|w| {
                write_part(w, part.score, part.staff, tempo.filter(|_| i == 0))?;
                Ok(())
            })?;
        }
        Ok(())
    });
    w.into_inner()
}

/// A part's entry in the part list: its name, and the sound it plays with when one is known.
fn write_part_entry(w: &mut Writer<Vec<u8>>, i: usize, part: &OutPart) -> io::Result<()> {
    let id = format!("P{}", i + 1);
    w.create_element("score-part").with_attribute(("id", id.as_str())).write_inner_content(|w| {
        w.create_element("part-name").write_text_content(BytesText::new(part.name))?;
        if let Some(program) = part.program {
            let instrument = format!("{id}-I1");
            // MIDI channels and programs count from 1 here, and channel 10 is the drums
            let channel = [1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16][i % 15].to_string();
            let program = (program as u16 + 1).to_string();
            w.create_element("score-instrument").with_attribute(("id", instrument.as_str())).write_inner_content(|w| {
                w.create_element("instrument-name").write_text_content(BytesText::new(part.name))?;
                Ok(())
            })?;
            w.create_element("midi-instrument").with_attribute(("id", instrument.as_str())).write_inner_content(|w| {
                w.create_element("midi-channel").write_text_content(BytesText::new(&channel))?;
                w.create_element("midi-program").write_text_content(BytesText::new(&program))?;
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(())
}

fn write_part(w: &mut Writer<Vec<u8>>, score: &Score, only: Option<u8>, tempo: Option<f64>) -> io::Result<()> {
    let divisions = divisions_of(score);
    let scale = divisions / score.divisions as u64;
    for (mi, measure) in score.measures.iter().enumerate() {
        let m = mi as u32;
        let mut voice_events = voice_events_of(score, m);
        // a part on one staff has nothing on the other but rests
        voice_events.retain(|(staff, ..)| only.is_none_or(|s| s == *staff));
        let number = (mi + 1).to_string();
        w.create_element("measure").with_attribute(("number", number.as_str())).write_inner_content(|w| {
            if mi == 0 {
                write_attributes(w, score, only, divisions)?;
                if let Some(bpm) = tempo {
                    write_tempo(w, bpm)?;
                }
            } else if staves(only).any(|s| measure.clefs[s] != score.measures[mi - 1].clefs[s]) {
                let was = score.measures[mi - 1].clefs;
                w.create_element("attributes").write_inner_content(|w| {
                    for staff in staves(only).filter(|&s| measure.clefs[s] != was[s]) {
                        write_clef(w, only.is_none().then_some(staff), measure.clefs[staff])?;
                    }
                    Ok(())
                })?;
            }
            let mut first_voice = true;
            let mut prev_cursor = 0u64;
            for (staff, voice, events) in &voice_events {
                if !first_voice {
                    // Rewind the previous voice's timeline to the measure start.
                    let dur = prev_cursor.to_string();
                    w.create_element("backup").write_inner_content(|w| {
                        w.create_element("duration").write_text_content(BytesText::new(dur.as_str()))?;
                        Ok(())
                    })?;
                }
                first_voice = false;
                let xml_voice = if *staff == 1 || only.is_some() { *voice } else { *voice + 4 };
                let mut last_start: Option<u64> = None;
                let mut cursor = 0u64;
                for (ei, ev) in events.iter().enumerate() {
                    let start = (ev.onset as f64 * UNITS_PER_STEP).round() as u64 - m as u64 * measure.units as u64;
                    // Chord members sit at the cursor or behind it (the cursor note
                    // that carries the voice's timeline went out first).
                    let chord = matches!(last_start, Some(s) if s >= start);
                    let duration = duration_of(ev, scale);
                    write_note(w, ev, chord, (xml_voice, only.is_none().then_some(ev.staff)), tuplet_role(events, ei), duration)?;
                    last_start = Some(start);
                    if !chord {
                        cursor += duration;
                    }
                }
                prev_cursor = cursor;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// The indices of the staves a part is written on.
fn staves(only: Option<u8>) -> impl Iterator<Item = usize> {
    (0..2).filter(move |s| only.is_none_or(|o| o as usize == s + 1))
}

/// The divisions the file states per quarter: the score's own, unless a tuplet needs finer
/// ones to spell its notes exactly — a quintuplet's 16th is 9.6 units, and 240 divisions
/// make it 48.
fn divisions_of(score: &Score) -> u64 {
    let gcd = |mut a: u64, mut b: u64| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let divisions = score.divisions as u64;
    // The scale stays where EVERY number the writer forms provably fits in a u64.
    // `write_part` accumulates one voice of one measure into a cursor — the backup between
    // voices rewinds it — so the largest value it ever reaches is a measure's whole content
    // at the scale, and the limit divides by the fullest measure's duration sum rather than
    // by the largest single event: one duration fitting is not four of them in a row. Past
    // the cap the remaining runs keep the scale so far — their members write as straight
    // values, which is what a score this exotic spells as anyway.
    let mut max_span = 1u64;
    let mut sums = std::collections::BTreeMap::<u32, u64>::new();
    for ev in &score.events {
        let (span, share) = match ev.tuplet {
            Some((actual, normal)) => {
                let (written, part) = written_units(ev);
                let run = written.saturating_mul(normal as u64);
                // each member's share of its run, rounded up so the sum keeps ahead of the
                // exact fractions `duration_of` writes at the scale
                let actual = (actual as u64).max(1) * part;
                (run, run / actual + u64::from(!run.is_multiple_of(actual)))
            }
            None => (ev.units as u64, ev.units as u64),
        };
        max_span = max_span.max(span);
        let sum = sums.entry(ev.measure).or_insert(0);
        *sum = sum.saturating_add(share);
    }
    for sum in sums.values() {
        max_span = max_span.max(*sum);
    }
    let limit = u64::MAX / divisions.max(1).max(max_span);
    let mut scale = 1u64;
    for ev in &score.events {
        if let Some((actual, normal)) = ev.tuplet {
            // the written value's units times `normal` at `scale` divisions must divide by `actual`
            let (written, part) = written_units(ev);
            let (played, actual) = (written * normal as u64, actual as u64 * part);
            let need = actual / gcd(actual, played);
            let Some(next) = scale.checked_mul(need / gcd(scale, need)) else {
                break;
            };
            if next > limit {
                break;
            }
            scale = next;
        }
    }
    divisions * scale
}

/// What an event's notehead and dots are worth, in units, as a fraction: a dotted 64th is not a
/// whole number of them.
fn written_units(ev: &crate::notation::NotEvent) -> (u64, u64) {
    let units = crate::notation::type_units(&ev.note_type).unwrap_or(ev.units) as u64;
    let part = 1u64 << ev.dots.min(3);
    (units * (2 * part - 1), part)
}

/// An event's `<duration>` at `scale` divisions per unit: its units, except a tuplet
/// member's, which is the exact share of its written value — so the tuplet sums to its
/// span. A head that absorbed a near-miss remainder keeps its `units` instead: it is
/// written under a tuplet's glyph but not played under its ratio, and its file duration
/// is the truth. The product runs in `u128`: even a bounded scale keeps a member's full
/// share far above u64.
fn duration_of(ev: &crate::notation::NotEvent, scale: u64) -> u64 {
    match ev.tuplet {
        Some((actual, normal)) if !ev.absorbed => {
            let (written, part) = written_units(ev);
            ((written as u128 * normal as u128 * scale as u128 / (actual as u128 * part as u128)) as u64).max(1)
        }
        _ => ((ev.units as u128 * scale as u128) as u64).max(1),
    }
}

/// The (staff, voice) timelines of one measure, in write order, each event list in onset
/// order with the longest notehead first at shared onsets.
fn voice_events_of(score: &Score, m: u32) -> Vec<(u8, u8, Vec<&crate::notation::NotEvent>)> {
    let mut out: Vec<(u8, u8, Vec<&crate::notation::NotEvent>)> = Vec::new();
    for ev in &score.events {
        if ev.measure != m {
            continue;
        }
        match out.iter_mut().find(|(s, v, _)| *s == ev.staff && *v == ev.voice) {
            Some((_, _, list)) => list.push(ev),
            None => out.push((ev.staff, ev.voice, vec![ev])),
        }
    }
    out.sort_by_key(|(s, v, _)| (*s, *v));
    out
}

/// Tuplet bracket role of the event within its voice timeline: whether it opens and closes a
/// bracket. A bracket holds one tuplet — neighbours under one ratio until they fill a beat or a
/// plain part of one (triplets), or until their number is reached — and sits on the first note
/// of a chord.
fn tuplet_role(events: &[&crate::notation::NotEvent], ix: usize) -> (bool, bool) {
    if events[ix].tuplet.is_none() || (ix > 0 && events[ix - 1].onset == events[ix].onset) {
        return (false, false);
    }
    let mut heads = (0..events.len()).filter(|&i| i == 0 || events[i - 1].onset != events[i].onset).peekable();
    while let Some(first) = heads.next() {
        let Some(ratio) = events[first].tuplet else { continue };
        let (mut last, mut sum, mut count) = (first, events[first].units, 1);
        while !(if ratio.0 == 3 { count > 1 && matches!(sum, 12 | 24 | 48 | 96 | 192) } else { count == ratio.0 }) {
            let Some(next) = heads.next_if(|&i| events[i].tuplet == Some(ratio)) else { break };
            (last, sum, count) = (next, sum + events[next].units, count + 1);
        }
        if ix <= last {
            return (ix == first, ix == last);
        }
    }
    (false, false)
}

fn write_attributes(w: &mut Writer<Vec<u8>>, score: &Score, only: Option<u8>, divisions: u64) -> io::Result<()> {
    let divisions = divisions.to_string();
    let fifths = score.fifths.to_string();
    let num = score.time_num.to_string();
    let den = score.time_den.to_string();
    w.create_element("attributes").write_inner_content(|w| {
        w.create_element("divisions").write_text_content(BytesText::new(divisions.as_str()))?;
        w.create_element("key").write_inner_content(|w| {
            w.create_element("fifths").write_text_content(BytesText::new(fifths.as_str()))?;
            if let Some(mode) = &score.mode {
                w.create_element("mode").write_text_content(BytesText::new(mode))?;
            }
            Ok(())
        })?;
        w.create_element("time").write_inner_content(|w| {
            w.create_element("beats").write_text_content(BytesText::new(num.as_str()))?;
            w.create_element("beat-type").write_text_content(BytesText::new(den.as_str()))?;
            Ok(())
        })?;
        if only.is_none() {
            w.create_element("staves").write_text_content(BytesText::new("2"))?;
        }
        let clefs = score.measures.first().map_or([Clef::Treble, Clef::Bass], |m| m.clefs);
        for staff in staves(only) {
            write_clef(w, only.is_none().then_some(staff), clefs[staff])?;
        }
        Ok(())
    })?;
    Ok(())
}

/// `staff`: which of the part's two staves, none when it has one.
fn write_clef(w: &mut Writer<Vec<u8>>, staff: Option<usize>, clef: Clef) -> io::Result<()> {
    let (sign, line) = match clef {
        Clef::Treble => ("G", "2"),
        Clef::Bass => ("F", "4"),
    };
    let number = staff.map(|s| ("number", if s == 0 { "1" } else { "2" }));
    w.create_element("clef").with_attributes(number).write_inner_content(|w| {
        w.create_element("sign").write_text_content(BytesText::new(sign))?;
        w.create_element("line").write_text_content(BytesText::new(line))?;
        Ok(())
    })?;
    Ok(())
}

fn write_tempo(w: &mut Writer<Vec<u8>>, bpm: f64) -> io::Result<()> {
    let bpm_s = if bpm.fract() == 0.0 { format!("{}", bpm as i64) } else { format!("{bpm}") };
    w.create_element("direction").with_attribute(("placement", "up")).write_inner_content(|w| {
        w.create_element("direction-type").write_inner_content(|w| {
            w.create_element("metronome").write_inner_content(|w| {
                w.create_element("beat-unit").write_text_content(BytesText::new("quarter"))?;
                w.create_element("per-minute").write_text_content(BytesText::new(bpm_s.as_str()))?;
                Ok(())
            })?;
            Ok(())
        })?;
        w.create_element("sound").with_attribute(("tempo", bpm_s.as_str())).write_empty()?;
        Ok(())
    })?;
    Ok(())
}

fn write_note(
    w: &mut Writer<Vec<u8>>,
    ev: &crate::notation::NotEvent,
    chord: bool,
    (xml_voice, staff): (u8, Option<u8>),
    tuplet: (bool, bool),
    duration: u64,
) -> io::Result<()> {
    let voice_s = xml_voice.to_string();
    let units_s = duration.to_string();
    w.create_element("note").write_inner_content(|w| {
        // MusicXML's full-note group: the chord marker comes first, before the pitch/rest.
        if chord {
            w.create_element("chord").write_empty()?;
        }
        if ev.rest {
            if ev.measure_rest {
                w.create_element("rest").with_attribute(("measure", "yes")).write_empty()?;
            } else {
                w.create_element("rest").write_empty()?;
            }
        } else {
            let (step, alter, octave) = (ev.step.unwrap_or(0), ev.alter.unwrap_or(0), ev.octave.unwrap_or(4));
            let alter_s = alter.to_string();
            let octave_s = octave.to_string();
            w.create_element("pitch").write_inner_content(|w| {
                w.create_element("step").write_text_content(BytesText::new(LETTER_NAMES[step as usize % 7]))?;
                if alter != 0 {
                    w.create_element("alter").write_text_content(BytesText::new(alter_s.as_str()))?;
                }
                w.create_element("octave").write_text_content(BytesText::new(octave_s.as_str()))?;
                Ok(())
            })?;
        }
        w.create_element("duration").write_text_content(BytesText::new(units_s.as_str()))?;
        if ev.tie_stop {
            w.create_element("tie").with_attribute(("type", "stop")).write_empty()?;
        }
        if ev.tie_start {
            w.create_element("tie").with_attribute(("type", "start")).write_empty()?;
        }
        w.create_element("voice").write_text_content(BytesText::new(voice_s.as_str()))?;
        w.create_element("type").write_text_content(BytesText::new(&ev.note_type))?;
        for _ in 0..ev.dots {
            w.create_element("dot").write_empty()?;
        }
        if let Some(acc) = ev.accidental {
            let name = ACC_NAMES[acc as usize];
            w.create_element("accidental").write_text_content(BytesText::new(name))?;
        }
        if let Some((actual, normal)) = ev.tuplet {
            w.create_element("time-modification").write_inner_content(|w| {
                w.create_element("actual-notes").write_text_content(BytesText::new(&actual.to_string()))?;
                w.create_element("normal-notes").write_text_content(BytesText::new(&normal.to_string()))?;
                Ok(())
            })?;
        }
        if let Some(staff) = staff {
            w.create_element("staff").write_text_content(BytesText::new(&staff.to_string()))?;
        }
        if ev.tie_stop || ev.tie_start || tuplet.0 || tuplet.1 {
            w.create_element("notations").write_inner_content(|w| {
                if ev.tie_stop {
                    w.create_element("tied").with_attribute(("type", "stop")).write_empty()?;
                }
                if ev.tie_start {
                    w.create_element("tied").with_attribute(("type", "start")).write_empty()?;
                }
                if tuplet.0 {
                    w.create_element("tuplet").with_attributes([("type", "start"), ("bracket", "yes")]).write_empty()?;
                }
                if tuplet.1 {
                    w.create_element("tuplet").with_attribute(("type", "stop")).write_empty()?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(())
}

// -------------------------------------------------------------- reading

/// Parse a `.musicxml` document. Unknown elements are skipped; the errors name what the
/// importer cannot use.
pub fn parse(bytes: &[u8]) -> Result<MusicXmlFile, String> {
    if bytes.starts_with(ZIP_MAGIC) {
        return Err("compressed .mxl is not supported yet: save the score as plain .musicxml".into());
    }
    let mut r = Reader::from_reader(bytes);
    r.config_mut().trim_text(true);
    r.config_mut().expand_empty_elements = true;

    let mut out = MusicXmlFile { title: None, parts: Vec::new(), tempo: Vec::new() };
    let mut part_names: HashMap<String, String> = HashMap::new();
    let mut stack: Vec<String> = Vec::new();
    // Set when the part's Start element is read, before anything reads it.
    let mut cur_part_id;
    let mut score_part_id = String::new();

    // Current part state.
    let mut divisions = 1.0f64;
    let mut measure_units: u64 = 0;
    let mut measure_start_beat: f64 = 0.0;
    let mut measure: Option<XmlMeasure> = None;
    // Where the next note starts, in the FILE's divisions and kept exact. A position is
    // rounded to internal units (48 per quarter) only when a note is placed: tuplet notes
    // that fall between units then share their beat exactly, instead of each rounding long
    // and the surplus piling up behind them.
    let mut cursor = 0f64;
    let mut last_start = 0u64;
    // The last root note's (file duration, rounded length): a chord member as long as its
    // root takes that length instead of rounding its own endpoints, which could end it a
    // unit past the root and past the next onset.
    // The last root note's (file duration, rounded length, file cursor, grace shift): a
    // chord member takes the root's rounded length when it lasts as long as the root, and
    // otherwise rounds its own end from the root's unrounded file position.
    let mut root: Option<(f64, u64, f64, u64)> = None;
    let mut parsed_notes = 0usize;
    // A pickup measure (`implicit="yes"`, or an unmarked short first measure) shifts its
    // notes to end at the barline; the grid itself always advances a full signature.
    let mut implicit_measure = false;
    let mut measure_max = 0u64;
    // The measure's index within the part: only the first can be an unmarked pickup.
    let mut measure_ix = 0u64;
    struct Builder {
        chord: bool,
        rest: bool,
        /// A `<grace/>` note: no duration of its own.
        grace: bool,
        /// A slashed grace (`<grace slash="yes"/>`, an acciaccatura): crushed in quickly.
        slash: bool,
        letter: u8,
        alter: i8,
        octave: i8,
        duration: f64,
        voice: i32,
        staff: u32,
        tie_start: bool,
        tie_stop: bool,
    }
    let mut note: Option<Builder> = None;
    let mut transpose = Transpose::default();
    // The key signature as the part writes it, once it states one.
    let mut written_key: Option<i8> = None;
    // Grace notes carry no duration: they wait here for the note they decorate and take
    // their time from it.
    let mut graces: Vec<Builder> = Vec::new();

    let name_of = |e: &quick_xml::events::BytesStart| -> String {
        let qname = e.name();
        let raw: &str = qname.as_ref();
        raw.to_string()
    };

    loop {
        let ev = match r.read_event() {
            Ok(ev) => ev,
            Err(e) => return Err(format!("broken MusicXML: {e}")),
        };
        match ev {
            Event::Start(ref e) => {
                let name = name_of(e);
                match (stack.last().map(String::as_str), name.as_str()) {
                    (_, "score-timewise") => return Err("timewise MusicXML is not supported: save as partwise".into()),
                    (Some("work"), "work-title") => {}
                    (Some("score-part"), _) => {}
                    (Some("part-list"), "score-part") => {
                        score_part_id = attr(e, "id").unwrap_or_default();
                    }
                    (Some("part"), _) if name == "measure" => {}
                    (Some("score-partwise"), "part") => {
                        cur_part_id = attr(e, "id").unwrap_or_default();
                        divisions = 1.0;
                        measure_units = 0;
                        measure_start_beat = 0.0;
                        measure_ix = 0;
                        transpose = Transpose::default();
                        written_key = None;
                        out.parts.push(XmlPart { name: part_names.get(&cur_part_id).cloned().unwrap_or_default(), measures: Vec::new() });
                        cursor = 0.0;
                        last_start = 0;
                    }
                    (Some("measure"), "attributes") => {}
                    (Some("attributes"), "key") => {}
                    (Some("attributes"), "time") => {}
                    (Some("measure"), "note") => {
                        note = Some(Builder {
                            chord: false,
                            rest: false,
                            grace: false,
                            slash: false,
                            letter: 0,
                            alter: 0,
                            octave: 4,
                            duration: 0.0,
                            voice: 1,
                            staff: 1,
                            tie_start: false,
                            tie_stop: false,
                        });
                    }
                    (Some("note"), "pitch") => {}
                    (Some("measure"), "direction") => {}
                    _ => {}
                }
                if name == "transpose" {
                    transpose.begin(attr(e, "number").and_then(|n| n.parse().ok()));
                }
                if name == "tie" {
                    match attr(e, "type").as_deref() {
                        Some("start") => {
                            if let Some(b) = note.as_mut() {
                                b.tie_start = true;
                            }
                        }
                        Some("stop") => {
                            if let Some(b) = note.as_mut() {
                                b.tie_stop = true;
                            }
                        }
                        _ => {}
                    }
                }
                if name == "grace" {
                    if let Some(b) = note.as_mut() {
                        b.grace = true;
                        b.slash = attr(e, "slash").as_deref() == Some("yes");
                    }
                }
                if matches!(name.as_str(), "backup" | "forward") {
                    // the cursor jumps: graces waiting for their note have lost it
                    graces.clear();
                }
                if name == "sound" {
                    if let Some(t) = attr(e, "tempo").and_then(|t| t.parse::<f64>().ok()).filter(|t| t.is_finite() && *t > 0.0) {
                        let beat = measure_start_beat + units(cursor, divisions)? as f64 / 48.0;
                        if !out.tempo.iter().any(|&(b, _)| b == beat) {
                            out.tempo.push((beat, t));
                        }
                    }
                }
                if name == "measure" && stack.last().map(String::as_str) == Some("part") {
                    // The previous measure's key/time carry until new attributes say otherwise.
                    let carried = out.parts.last().and_then(|p| p.measures.last()).cloned();
                    measure = Some(XmlMeasure {
                        notes: Vec::new(),
                        num: carried.as_ref().map(|m| m.num).unwrap_or(4),
                        den: carried.as_ref().map(|m| m.den).unwrap_or(4),
                        time_explicit: false,
                        fifths: carried.as_ref().map(|m| m.fifths).unwrap_or(0),
                        mode: carried.and_then(|m| m.mode),
                    });
                    implicit_measure = attr(e, "implicit").as_deref() == Some("yes");
                    cursor = 0.0;
                    last_start = 0;
                    root = None;
                    measure_max = 0;
                    graces.clear();
                }
                stack.push(name);
            }
            Event::Text(t) => {
                let raw: &str = t.as_ref();
                let text = unescape(raw).map(|s| s.trim().to_string()).unwrap_or_default();
                if text.is_empty() {
                    continue;
                }
                let parent = stack.last().map(String::as_str).unwrap_or("");
                let grand = stack.get(stack.len().wrapping_sub(2)).map(String::as_str).unwrap_or("");
                match (grand, parent) {
                    ("work", "work-title") => out.title = Some(text),
                    ("score-part", "part-name") => {
                        part_names.insert(score_part_id.clone(), text);
                    }
                    ("attributes", "divisions") => {
                        if let Ok(d) = text.parse::<f64>() {
                            if d > 0.0 && d.is_finite() {
                                // the cursor counts the file's time: it changes unit with the divisions
                                cursor = cursor / divisions * d;
                                divisions = d;
                            }
                        }
                    }
                    ("key", "fifths") => {
                        if let Ok(f) = text.parse::<i8>() {
                            written_key = Some(f);
                        }
                    }
                    ("transpose", "chromatic") => transpose.add(&text, 1.0),
                    ("transpose", "octave-change") => transpose.add(&text, 12.0),
                    ("key", "mode") => {
                        if let Some(m) = measure.as_mut() {
                            m.mode = Some(text);
                        }
                    }
                    ("time", "beats") => {
                        if let Some(m) = measure.as_mut() {
                            if let Ok(n) = text.parse::<u8>() {
                                m.num = n;
                                m.time_explicit = true;
                            }
                        }
                    }
                    ("time", "beat-type") => {
                        if let Some(m) = measure.as_mut() {
                            if let Ok(d) = text.parse::<u8>() {
                                m.den = d;
                                m.time_explicit = true;
                            }
                        }
                    }
                    ("note", "duration") => {
                        if let Some(b) = note.as_mut() {
                            if let Ok(d) = text.parse::<f64>() {
                                // a negative or infinite duration would round to spans that
                                // reverse or overflow; the file is broken, say so
                                if !d.is_finite() || d < 0.0 {
                                    return Err("a duration must be finite and not negative".into());
                                }
                                b.duration = d;
                            }
                        }
                    }
                    ("note", "voice") => {
                        if let Some(b) = note.as_mut() {
                            if let Ok(v) = text.parse::<i32>() {
                                b.voice = v;
                            }
                        }
                    }
                    ("note", "staff") => {
                        if let Some(b) = note.as_mut() {
                            if let Ok(s) = text.parse::<u32>() {
                                b.staff = s;
                            }
                        }
                    }
                    ("pitch", "step") => {
                        if let Some(b) = note.as_mut() {
                            if let Some(ix) = LETTER_NAMES.iter().position(|&l| l == text.to_uppercase()) {
                                b.letter = ix as u8;
                            }
                        }
                    }
                    ("pitch", "alter") => {
                        if let Some(b) = note.as_mut() {
                            if let Ok(a) = text.parse::<i8>() {
                                b.alter = a;
                            }
                        }
                    }
                    ("backup", "duration") => {
                        if let Ok(d) = text.parse::<f64>() {
                            if !d.is_finite() || d < 0.0 {
                                return Err("a duration must be finite and not negative".into());
                            }
                            units(d, divisions)?;
                            cursor = (cursor - d).max(0.0);
                        }
                    }
                    ("forward", "duration") => {
                        if let Ok(d) = text.parse::<f64>() {
                            if !d.is_finite() || d < 0.0 {
                                return Err("a duration must be finite and not negative".into());
                            }
                            units(d, divisions)?;
                            cursor += d;
                            let at = units(cursor, divisions)?;
                            measure_max = measure_max.max(at);
                            in_bounds(measure_units + at)?;
                        }
                    }
                    ("pitch", "octave") => {
                        if let Some(b) = note.as_mut() {
                            if let Ok(o) = text.parse::<i8>() {
                                b.octave = o;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::End(ref e) => {
                let name = stack.pop().unwrap_or_default();
                let parent = stack.last().map(String::as_str).unwrap_or("");
                match (parent, name.as_str()) {
                    ("note", "chord") => {
                        if let Some(b) = note.as_mut() {
                            b.chord = true;
                        }
                    }
                    ("note", "rest") => {
                        if let Some(b) = note.as_mut() {
                            b.rest = true;
                        }
                    }
                    ("note", "note") => {}
                    ("measure", "note") => {
                        // a grace note has no duration yet: it waits for the note it decorates
                        if note.as_ref().is_some_and(|b| b.grace) {
                            graces.extend(note.take());
                        } else if let (Some(b), Some(m), Some(_part)) = (note.take(), measure.as_mut(), out.parts.last_mut()) {
                            // The note takes the internal units (48 per quarter) its exact
                            // start and end each round to; a chord member keeps its root's
                            // start and brings its own length.
                            let own = units(b.duration, divisions)?;
                            let (start, end) = if b.chord {
                                match root {
                                    // as long as its root: the root's rounded length, so the
                                    // member ends with it whatever the divisions round to
                                    Some((d, len, _, _)) if d == b.duration => (last_start, last_start + len),
                                    // of another length: its end from the root's own unrounded
                                    // file position, the grace shift included, not from a start
                                    // that had already been rounded for the root's length
                                    Some((_, _, file, taken)) => {
                                        let taken_file = taken as f64 * divisions / 48.0;
                                        (last_start, units(file + taken_file + b.duration, divisions)?)
                                    }
                                    _ => (last_start, last_start + own),
                                }
                            } else {
                                (units(cursor, divisions)?, units(cursor + b.duration, divisions)?)
                            };
                            let midi = if b.rest {
                                None
                            } else {
                                Some(
                                    transpose
                                        .sounding(b.letter, b.alter, b.octave, b.staff)
                                        .ok_or("a note is outside the MIDI range (C-1 to G9)")?,
                                )
                            };
                            in_bounds(measure_units + end)?;
                            // Grace notes take their time from the note they decorate, on the
                            // beat: half of it for an appoggiatura, a quarter for a slashed
                            // acciaccatura, split evenly between them. The note keeps its end,
                            // so the voice's timeline holds and the bar still sums.
                            let mut taken = 0u64;
                            if !b.rest && !b.chord {
                                let roots = graces.iter().filter(|g| !g.rest && !g.chord).count() as u64;
                                let slashed = graces.iter().any(|g| g.slash);
                                if let Some(each) = grace_len(end - start, roots, slashed) {
                                    for g in graces.iter().filter(|g| !g.rest) {
                                        let grace_midi = transpose
                                            .sounding(g.letter, g.alter, g.octave, g.staff)
                                            .ok_or("a grace note is outside the MIDI range (C-1 to G9)")?;
                                        let gstart = if g.chord { last_start } else { start + taken };
                                        parsed_notes += 1;
                                        if parsed_notes > crate::midi_file::MAX_NOTES {
                                            return Err(format!("too many notes to import (more than {})", crate::midi_file::MAX_NOTES));
                                        }
                                        m.notes.push(XmlNote {
                                            midi: Some(grace_midi),
                                            start: (measure_units + gstart) as u32,
                                            len: each as u32,
                                            voice: g.voice,
                                            staff: g.staff,
                                            chord: g.chord,
                                            tie_start: g.tie_start,
                                            tie_stop: g.tie_stop,
                                            rest: false,
                                        });
                                        if !g.chord {
                                            last_start = gstart;
                                            taken += each;
                                        }
                                    }
                                }
                            }
                            graces.clear();
                            // the note itself starts behind its graces; one whose duration reaches
                            // a unit never rounds shorter than it, wherever it starts
                            let start = start + taken;
                            let len = ((end - start).max(if b.rest { 0 } else { own.min(1) })) as u32;
                            if !b.rest && b.duration > 0.0 && len == 0 {
                                return Err("a note shorter than one division cannot be imported".into());
                            }
                            if !b.rest && b.duration > 0.0 {
                                // Bound the allocation while parsing, not after the whole
                                // document is in memory.
                                parsed_notes += 1;
                                if parsed_notes > crate::midi_file::MAX_NOTES {
                                    return Err(format!("too many notes to import (more than {})", crate::midi_file::MAX_NOTES));
                                }
                                m.notes.push(XmlNote {
                                    midi,
                                    start: (measure_units + start) as u32,
                                    len,
                                    voice: b.voice,
                                    staff: b.staff,
                                    chord: b.chord,
                                    tie_start: b.tie_start,
                                    tie_stop: b.tie_stop,
                                    rest: b.rest,
                                });
                            }
                            if !b.chord {
                                // the file cursor as the root sits, before it advances
                                root = Some((b.duration, len as u64, cursor, taken));
                                cursor += b.duration;
                                last_start = start;
                                measure_max = measure_max.max(end);
                            }
                        }
                    }
                    ("part", "measure") => {
                        if let (Some(m), Some(part)) = (measure.take(), out.parts.last_mut()) {
                            // A zero or off-grid unit would divide the measure length by zero.
                            if m.num == 0 || m.den == 0 || !matches!(m.den, 1 | 2 | 4 | 8 | 16) {
                                return Err(format!(
                                    "the time signature {}/{} cannot be imported (the unit must be 1, 2, 4, 8 or 16)",
                                    m.num, m.den
                                ));
                            }
                            // A regular measure lasts its signature's length. A pickup
                            // (anacrusis) — an explicit `implicit="yes"`, or, because many
                            // engravers omit the mark, an unmarked FIRST measure filling at
                            // most half its signature — keeps the grid too: its notes shift
                            // to END at the barline, which is what an upbeat is. Bar numbers
                            // then agree with the pattern's bar ruler and the pickup keeps
                            // its sheet rhythm (it leads into bar 1 by exactly its own
                            // length, instead of sitting a padded bar away from it). A
                            // measure fuller than its signature advances by its content so
                            // the next measure's positions stay clear of it.
                            let signature = m.num as u64 * 192 / m.den as u64;
                            let pickup = implicit_measure || (measure_ix == 0 && measure_max > 0 && measure_max * 2 < signature);
                            let mut m = m;
                            if let Some(written) = written_key {
                                // a part marked as having no key has none at any pitch
                                m.fifths = if m.mode.as_deref() == Some("none") { written } else { transpose.sounding_key(written) };
                            }
                            let advance = if implicit_measure && measure_max > signature {
                                measure_max
                            } else {
                                if pickup && measure_max < signature {
                                    let shift = signature - measure_max;
                                    for nx in &mut m.notes {
                                        nx.start += shift as u32;
                                    }
                                    // a tempo change inside this upbeat moves with its notes —
                                    // only inside it: earlier measures' marks keep their beats,
                                    // and the opening tempo at beat zero stays where it is
                                    let within = measure_start_beat + measure_max as f64 / 48.0;
                                    let first = measure_ix == 0;
                                    for (beat, _) in out.tempo.iter_mut() {
                                        if *beat >= measure_start_beat && *beat < within && !(first && *beat == 0.0) {
                                            *beat += shift as f64 / 48.0;
                                        }
                                    }
                                }
                                signature
                            };
                            measure_units += advance;
                            in_bounds(measure_units)?;
                            measure_start_beat += advance as f64 / 48.0;
                            part.measures.push(m);
                            measure_ix += 1;
                        }
                    }
                    ("score-partwise", "part") => {}
                    _ => {}
                }
                let _ = e;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    for p in &out.parts {
        if p.measures.is_empty() {
            return Err("the file has no measures to import".into());
        }
        let notes = p.measures.iter().map(|m| m.notes.len()).sum::<usize>();
        if notes > crate::midi_file::MAX_NOTES {
            return Err(format!("too many notes to import ({} > {})", notes, crate::midi_file::MAX_NOTES));
        }
    }
    Ok(out)
}

/// How far a transposing part (a clarinet in B flat, a horn in F) sounds from what it writes:
/// `<transpose>` holds until the next one, for one staff when it is numbered, else for all.
#[derive(Default)]
struct Transpose {
    /// Semitones for the staves without their own.
    all: i32,
    staves: HashMap<u32, i32>,
    /// The staff the element being read is for.
    reading: Option<u32>,
}

impl Transpose {
    fn begin(&mut self, staff: Option<u32>) {
        self.reading = staff;
        match staff {
            Some(n) => {
                self.staves.insert(n, 0);
            }
            None => {
                self.staves.clear();
                self.all = 0;
            }
        }
    }

    /// `text` steps of `unit` semitones. Quarter tones round, and an absurd value stays large
    /// enough to put every note out of range.
    fn add(&mut self, text: &str, unit: f64) {
        let Some(v) = text.parse::<f64>().ok().filter(|v| !v.is_nan()) else { return };
        let to = match self.reading {
            Some(n) => self.staves.entry(n).or_default(),
            None => &mut self.all,
        };
        *to += (v * unit).round().clamp(-1000.0, 1000.0) as i32;
    }

    fn of(&self, staff: u32) -> i32 {
        self.staves.get(&staff).copied().unwrap_or(self.all)
    }

    fn sounding(&self, letter: u8, alter: i8, octave: i8, staff: u32) -> Option<u8> {
        u8::try_from(written_midi(letter, alter, octave) + self.of(staff)).ok().filter(|&k| k <= 127)
    }

    /// A written key signature (the first staff's) at sounding pitch: a semitone is seven
    /// fifths, and of two spellings the one with fewer accidentals is taken.
    fn sounding_key(&self, fifths: i8) -> i8 {
        let semis = self.of(1).rem_euclid(12);
        if semis == 0 {
            return fifths;
        }
        let f = (fifths as i32 + 7 * semis).rem_euclid(12);
        (if f > 6 { f - 12 } else { f }) as i8
    }
}

fn attr(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| {
            let k: &str = a.key.as_ref();
            k == key
        })
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Explicit1_0).ok().map(|v| v.to_string()))
}

/// Re-join what notation chopped: tied noteheads of one voice become the original held
/// note again. The open tie is found by voice, staff and pitch at the expected next onset,
/// so an unrelated note in between does not break the chain, and a chord member's
/// continuation re-enters its own note.
pub fn join_ties(notes: &[XmlNote]) -> Vec<XmlNote> {
    let mut sorted: Vec<XmlNote> = notes.to_vec();
    sorted.sort_by_key(|n| (n.start, n.voice, n.staff, n.midi));
    let mut out: Vec<XmlNote> = Vec::with_capacity(sorted.len());
    // (voice, staff, pitch) → index into `out` of the notehead an open tie hangs from.
    let mut open: HashMap<(i32, u32, u8), usize> = HashMap::new();
    for n in sorted {
        if n.rest {
            out.push(n);
            continue;
        }
        let key = (n.voice, n.staff, n.midi.unwrap_or(0));
        let joined = if n.tie_stop {
            match open.get(&key).copied() {
                Some(ix) => {
                    let prev = &out[ix];
                    if prev.tie_start && prev.start + prev.len == n.start {
                        let carried = n.tie_start;
                        out[ix].len += n.len;
                        if carried {
                            open.insert(key, ix);
                        } else {
                            open.remove(&key);
                        }
                        true
                    } else {
                        false
                    }
                }
                None => false,
            }
        } else {
            false
        };
        if !joined {
            out.push(n);
            if n.tie_start {
                open.insert(key, out.len() - 1);
            }
        }
    }
    out
}

/// The import-dialog summary of a document.
pub fn inspect(bytes: &[u8]) -> Result<XmlInfo, String> {
    let f = parse(bytes)?;
    let first = f.parts.first();
    let (num, den, fifths, mode) =
        first.and_then(|p| p.measures.first()).map(|m| (m.num, m.den, m.fifths, m.mode.clone())).unwrap_or((4, 4, 0, None));
    Ok(XmlInfo {
        title: f.title,
        parts: f
            .parts
            .iter()
            .map(|p| XmlPartInfo {
                name: p.name.clone(),
                measures: p.measures.len(),
                notes: p.measures.iter().map(|m| m.notes.iter().filter(|n| !n.rest).count()).sum(),
                staves: p.measures.iter().flat_map(|m| m.notes.iter().map(|n| n.staff)).max().unwrap_or(1),
            })
            .collect(),
        tempo: f.tempo,
        num,
        den,
        fifths,
        mode,
    })
}

// -------------------------------------------------------------- tests

/// The longest score an import takes, in internal units (48 per quarter): 10,000 bars of 4/4.
/// It keeps every position and length well inside `u32`.
const MAX_UNITS: u64 = 48 * 4 * 10_000;

/// A `<duration>` — or a position in the file's divisions — in internal units (48 per
/// quarter), halves rounding up; a negative, non-finite or absurd one is refused.
fn units(d: f64, divisions: f64) -> Result<u64, String> {
    let u = (d * 48.0 / divisions).round();
    if !u.is_finite() || u < 0.0 || u > MAX_UNITS as f64 {
        return Err(format!("a duration of {d} cannot be imported"));
    }
    Ok(u as u64)
}

fn in_bounds(pos: u64) -> Result<(), String> {
    if pos > MAX_UNITS {
        return Err("the score is too long to import (more than 10,000 bars)".into());
    }
    Ok(())
}

/// The units each of `count` grace notes decorating a note of `dur` units takes: they share
/// half the note (an appoggiatura) or a quarter of it (a slashed acciaccatura), and the note
/// keeps its end. `None` when the note is too short to give any time away.
fn grace_len(dur: u64, count: u64, slashed: bool) -> Option<u64> {
    let share = dur / if slashed { 4 } else { 2 };
    (count > 0 && share >= count).then(|| share / count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::{notate, InNote};

    fn n(midi: u8, step: f32, len: f32) -> InNote {
        InNote { midi, step, len, spell: None }
    }

    /// The round trip the importer relies on: notate → write → parse → join → the notes
    /// we started with (quantized to the grid).
    fn round_trip(notes: &[InNote], bar: f64, key: Option<u8>, scale: u32) -> Vec<XmlNote> {
        let total = notes.iter().map(|n| f64::from(n.step) + f64::from(n.len.max(0.25))).fold(0.0, f64::max);
        let score = notate(notes, bar, total, key, scale);
        let bytes = write(&score, Some("Test"), "Piano", Some(120.0));
        let parsed = parse(&bytes).expect("parse");
        let part = parsed.parts.first().expect("part");
        let raw: Vec<XmlNote> = part.measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
        join_ties(&raw)
    }

    fn strip_rests(notes: Vec<XmlNote>) -> Vec<(u8, u32, u32)> {
        let mut v: Vec<(u8, u32, u32)> = notes.iter().filter(|n| !n.rest).map(|n| (n.midi.unwrap(), n.start, n.len)).collect();
        v.sort_by_key(|&(m, s, _)| (s, m));
        v
    }

    fn expected(notes: &[InNote]) -> Vec<(u8, u32, u32)> {
        let mut v: Vec<(u8, u32, u32)> = notes
            .iter()
            .map(|n| {
                (
                    n.midi,
                    ((n.step as f64 * UNITS_PER_STEP) / 2.0).round() as u32 * 2,
                    ((n.len as f64 * UNITS_PER_STEP) / 2.0).round() as u32 * 2,
                )
            })
            .collect();
        v.sort_by_key(|&(m, s, _)| (s, m));
        v
    }

    #[test]
    fn quarters_round_trip() {
        let notes = [n(60, 0.0, 4.0), n(64, 4.0, 4.0), n(67, 8.0, 4.0), n(72, 12.0, 4.0)];
        assert_eq!(strip_rests(round_trip(&notes, 4.0, Some(0), 1)), expected(&notes));
    }

    #[test]
    fn ties_and_syncopation_round_trip_as_one_note() {
        // The syncopated note and the barline-crossing note come back whole.
        let notes = [n(67, 6.0, 4.0), n(60, 12.0, 8.0)];
        assert_eq!(strip_rests(round_trip(&notes, 4.0, Some(0), 1)), expected(&notes));
    }

    #[test]
    fn triplets_round_trip() {
        let notes = [n(60, 0.0, 4.0 / 3.0), n(62, 4.0 / 3.0, 4.0 / 3.0), n(64, 8.0 / 3.0, 4.0 / 3.0)];
        assert_eq!(strip_rests(round_trip(&notes, 4.0, Some(0), 1)), expected(&notes));
    }

    #[test]
    fn a_quintuplet_round_trips_exactly() {
        // Five 16ths in a beat are 9.6 units each, not whole ones: the file states 240
        // divisions a quarter and writes each as the 48 that is exactly, its time
        // modification saying 5:4. Read back they land on the nearest units — where the
        // same run in an imported file lands — and the notes around them keep their places.
        let steps = |units: u32| (units as f64 / 12.0) as f32;
        let mut notes = vec![n(48, 0.0, 4.0)];
        for (midi, at, len) in [(76u8, 48u32, 10u32), (80, 58, 9), (83, 67, 10), (88, 77, 9), (92, 86, 10)] {
            notes.push(InNote { midi, step: steps(at), len: steps(len), spell: None });
        }
        notes.push(n(72, 8.0, 4.0));
        let score = notate(&notes, 3.0, 12.0, Some(0), 1);
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        assert!(xml.contains("<divisions>240</divisions>"));
        assert_eq!(xml.matches("<actual-notes>5</actual-notes>").count(), 5);
        assert_eq!(xml.matches("<normal-notes>4</normal-notes>").count(), 5);
        assert_eq!(xml.matches("<tuplet type=\"start\"").count(), 1, "one bracket for the run");
        let parsed = parse(xml.as_bytes()).expect("parse");
        let raw: Vec<XmlNote> = parsed.parts[0].measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
        assert_eq!(
            strip_rests(join_ties(&raw)),
            vec![(48, 0, 48), (76, 48, 10), (80, 58, 9), (83, 67, 10), (88, 77, 9), (92, 86, 10), (72, 96, 48)]
        );
    }

    #[test]
    fn grand_staff_and_chords_round_trip() {
        let notes = [n(48, 0.0, 16.0), n(55, 0.0, 16.0), n(60, 0.0, 16.0), n(64, 0.0, 8.0), n(67, 0.0, 8.0)];
        assert_eq!(strip_rests(round_trip(&notes, 4.0, Some(0), 1)), expected(&notes));
    }

    #[test]
    fn key_time_and_mode_survive_the_round_trip() {
        let score = notate(&[n(63, 0.0, 4.0)], 3.5, 4.0, Some(3), 1);
        let bytes = write(&score, None, "Piano", None);
        let parsed = parse(&bytes).expect("parse");
        let m = &parsed.parts[0].measures[0];
        assert_eq!((m.num, m.den, m.fifths, m.mode.as_deref()), (7, 8, -3, Some("major")));
    }

    #[test]
    fn tempo_is_written_and_read() {
        let score = notate(&[n(60, 0.0, 4.0)], 4.0, 16.0, Some(0), 1);
        let parsed = parse(&write(&score, None, "Piano", Some(97.5))).expect("parse");
        assert_eq!(parsed.tempo, vec![(0.0, 97.5)]);
    }

    #[test]
    fn a_chord_of_three_lengths_round_trips_every_note() {
        // C4 whole plus two unequal members (E4 five steps, G4 nine): two voices hold two
        // lengths, so one of them is written at another length, and none is lost.
        let notes = [n(60, 0.0, 16.0), n(64, 0.0, 5.0), n(67, 0.0, 9.0)];
        let score = notate(&notes, 4.0, 16.0, Some(0), 1);
        let bytes = write(&score, None, "Piano", None);
        let f = parse(&bytes).expect("parse");
        let raw: Vec<XmlNote> = f.parts[0].measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
        let mut got: Vec<(u8, u32)> = strip_rests(join_ties(&raw)).iter().map(|x| (x.0, x.1)).collect();
        got.sort();
        assert_eq!(got, vec![(60, 0), (64, 0), (67, 0)]);
    }

    #[test]
    fn accidental_spelling_is_in_the_document() {
        // Eb major: the Db gets a flat glyph; the Eb needs none.
        let score = notate(&[n(63, 0.0, 1.0), n(61, 1.0, 1.0)], 4.0, 17.0, Some(3), 1);
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        assert!(xml.contains("<accidental>flat</accidental>"));
        assert!(xml.contains("<alter>-1</alter>"));
        assert_eq!(xml.matches("<accidental>").count(), 1);
    }

    #[test]
    fn a_musically_valid_document_structure() {
        // The shape MuseScore expects: partwise, one part, two staves, divisions, key, time.
        let score = notate(&[n(60, 0.0, 16.0)], 4.0, 16.0, Some(0), 1);
        let xml = String::from_utf8(write(&score, Some("Sketch"), "Grand piano", None)).expect("utf8");
        assert!(xml.contains("<score-partwise version=\"4.0\">"));
        assert!(xml.contains("<work-title>Sketch</work-title>"));
        assert!(xml.contains("<part-name>Grand piano</part-name>"));
        assert!(xml.contains("<divisions>48</divisions>"));
        assert!(xml.contains("<staves>2</staves>"));
        assert!(xml.contains(r#"<clef number="2">"#));
        assert!(xml.contains("<rest measure=\"yes\"/>"));
    }

    #[test]
    fn compressed_mxl_is_refused_clearly() {
        let err = parse(b"PK\x03\x04 not really a zip").unwrap_err();
        assert!(err.contains(".mxl"), "{err}");
    }

    #[test]
    fn a_broken_time_signature_is_refused_not_divided_by_zero() {
        // `<beat-type>0</beat-type>` would divide the measure length by zero.
        let doc = br#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>4</divisions><time><beats>4</beats><beat-type>0</beat-type></time></attributes>
    <note><rest/><duration>4</duration><voice>1</voice></note>
  </measure></part>
</score-partwise>"#;
        let err = parse(doc).unwrap_err();
        assert!(err.contains("time signature 4/0"), "{err}");
    }

    fn one_measure(body: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
    {body}
  </measure></part>
</score-partwise>"#
        )
        .into_bytes()
    }

    /// `parts` of (attributes after the divisions, music) as one-measure parts.
    fn transposing(parts: &[(&str, &str)]) -> Vec<u8> {
        let list: String = (0..parts.len()).map(|i| format!(r#"<score-part id="P{i}"><part-name>P{i}</part-name></score-part>"#)).collect();
        let body: String = parts
            .iter()
            .enumerate()
            .map(|(i, (attrs, music))| {
                format!(
                    r#"<part id="P{i}"><measure number="1"><attributes><divisions>1</divisions>{attrs}</attributes>{music}</measure></part>"#
                )
            })
            .collect();
        format!(r#"<score-partwise version="4.0"><part-list>{list}</part-list>{body}</score-partwise>"#).into_bytes()
    }

    fn written_note(step: &str, octave: i8, more: &str) -> String {
        format!("<note><pitch><step>{step}</step><octave>{octave}</octave></pitch><duration>1</duration><voice>1</voice>{more}</note>")
    }

    fn pitches(p: &XmlPart) -> Vec<u8> {
        p.measures.iter().flat_map(|m| m.notes.iter().filter_map(|n| n.midi)).collect()
    }

    #[test]
    fn transposing_instruments_are_read_at_the_pitch_they_sound() {
        // everyone sounds the same concert key (B flat major), and the last part is not transposed
        let c5 = written_note("C", 5, "");
        let f = parse(&transposing(&[
            // clarinet, alto sax, tenor sax, horn, double bass
            ("<key><fifths>0</fifths></key><transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose>", &c5),
            ("<key><fifths>1</fifths></key><transpose><diatonic>-5</diatonic><chromatic>-9</chromatic></transpose>", &c5),
            (
                "<key><fifths>0</fifths></key><transpose><diatonic>-1</diatonic><chromatic>-2</chromatic><octave-change>-1</octave-change></transpose>",
                &c5,
            ),
            ("<key><fifths>-1</fifths></key><transpose><diatonic>-4</diatonic><chromatic>-7</chromatic></transpose>", &c5),
            ("<key><fifths>-2</fifths></key><transpose><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>", &c5),
            ("<key><fifths>-2</fifths></key>", &c5),
        ]))
        .unwrap();
        assert_eq!(f.parts.iter().map(|p| pitches(p)[0]).collect::<Vec<_>>(), [70, 63, 58, 65, 60, 72]);
        assert_eq!(f.parts.iter().map(|p| p.measures[0].fifths).collect::<Vec<_>>(), [-2; 6]);
    }

    #[test]
    fn a_transposition_lasts_until_the_next_one_and_the_key_follows() {
        let c5 = written_note("C", 5, "");
        // measure 2 says nothing; measure 3 changes to an instrument in A, written in three flats for concert C
        let music = format!(
            r#"{c5}</measure><measure number="2">{c5}</measure><measure number="3">
            <attributes><key><fifths>-3</fifths></key><transpose><chromatic>-3</chromatic></transpose></attributes>{c5}"#
        );
        let f = parse(&transposing(&[("<key><fifths>2</fifths></key><transpose><chromatic>-2</chromatic></transpose>", &music)])).unwrap();
        assert_eq!(pitches(&f.parts[0]), [70, 70, 69]);
        assert_eq!(f.parts[0].measures.iter().map(|m| m.fifths).collect::<Vec<_>>(), [0, 0, 0]);
    }

    #[test]
    fn a_numbered_transposition_is_for_its_staff_only() {
        let music = written_note("C", 5, "<staff>1</staff>") + &written_note("C", 5, "<staff>2</staff>");
        let f =
            parse(&transposing(&[(r#"<staves>2</staves><transpose number="2"><chromatic>-12</chromatic></transpose>"#, &music)])).unwrap();
        assert_eq!(pitches(&f.parts[0]), [72, 60]);
    }

    #[test]
    fn grace_notes_transpose_and_a_concert_score_does_not() {
        let grace = "<note><grace/><pitch><step>D</step><octave>5</octave></pitch><voice>1</voice></note>";
        let music = grace.to_string() + &written_note("C", 5, "");
        let f = parse(&transposing(&[
            ("<transpose><chromatic>-2</chromatic></transpose>", &music),
            // a score saved at concert pitch names the player's transposition in <for-part>
            ("<concert-score/><for-part><part-transpose><chromatic>-2</chromatic></part-transpose></for-part>", &music),
        ]))
        .unwrap();
        assert_eq!(pitches(&f.parts[0]), [72, 70]);
        assert_eq!(pitches(&f.parts[1]), [74, 72]);
    }

    #[test]
    fn a_part_without_a_key_signature_does_not_gain_one() {
        // horns are often written without a signature, whatever the key
        for key in ["", "<key><fifths>0</fifths><mode>none</mode></key>"] {
            let f = parse(&transposing(&[(&format!("{key}<transpose><chromatic>-7</chromatic></transpose>"), &written_note("C", 5, ""))]))
                .unwrap();
            assert_eq!((f.parts[0].measures[0].fifths, pitches(&f.parts[0])[0]), (0, 65), "{key}");
        }
    }

    #[test]
    fn an_absurd_transposition_is_refused_and_a_broken_one_ignored() {
        let c5 = written_note("C", 5, "");
        for (v, ok) in [("1e300", false), ("-200", false), ("NaN", true), ("x", true)] {
            let got = parse(&transposing(&[(&format!("<transpose><chromatic>{v}</chromatic></transpose>"), &c5)]));
            assert_eq!(got.is_ok(), ok, "{v}");
        }
    }

    #[test]
    fn a_pitch_outside_midi_is_refused_not_wrapped() {
        for octave in ["10", "12", "-3"] {
            let doc = one_measure(&format!(
                "<note><pitch><step>B</step><octave>{octave}</octave></pitch><duration>4</duration><voice>1</voice></note>"
            ));
            let err = parse(&doc).unwrap_err();
            assert!(err.contains("MIDI range"), "{octave}: {err}");
        }
        assert_eq!(Transpose::default().sounding(4, 0, 9, 1), Some(127)); // G9
        assert_eq!(Transpose::default().sounding(5, 0, 9, 1), None); // A9
    }

    #[test]
    fn absurd_durations_are_refused_not_overflowed() {
        for body in [
            "<forward><duration>1e300</duration></forward>",
            "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1e300</duration><voice>1</voice></note>",
            "<note><pitch><step>C</step><octave>4</octave></pitch><duration>NaN</duration><voice>1</voice></note>",
            "<note><pitch><step>C</step><octave>4</octave></pitch><duration>-4</duration><voice>1</voice></note>",
        ] {
            assert!(parse(&one_measure(body)).is_err(), "{body}");
        }
    }

    #[test]
    fn a_non_numeric_tempo_mark_is_ignored() {
        let doc = one_measure(
            r#"<direction><sound tempo="NaN"/></direction><note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice></note>"#,
        );
        assert!(parse(&doc).expect("parse").tempo.is_empty());
    }

    #[test]
    fn timewise_documents_are_refused() {
        let doc = br#"<?xml version="1.0"?><score-timewise version="4.0"><measure number="1"><part id="P1"/></measure></score-timewise>"#;
        let err = parse(doc).unwrap_err();
        assert!(err.contains("timewise"), "{err}");
    }

    #[test]
    fn unknown_elements_are_skipped() {
        // A MuseScore-style document with layout, print and misc elements around the notes.
        let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <identification><encoding><software>MuseScore</software></encoding></identification>
  <defaults><scaling><millimeters>7</millimeters><tenths>40</tenths></scaling></defaults>
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1" width="391">
      <print new-system="yes"/>
      <attributes><divisions>480</divisions><key><fifths>0</fifths></key><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>
      <direction placement="up"><direction-type><words>Andante</words></direction-type></direction>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>1920</duration><voice>1</voice><type>whole</type></note>
      <barline location="right"><bar-style>light-heavy</bar-style></barline>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        let notes = join_ties(&f.parts[0].measures[0].notes);
        assert_eq!(strip_rests(notes), vec![(60, 0, 192)]);
        // divisions = 480: 1920 units of 480 = one whole note = 192 units of 48.
    }

    #[test]
    fn onsets_normalize_with_the_file_divisions() {
        // Two quarters at divisions 480: the second starts at 48 internal units, not 480.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>480</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>480</duration><voice>1</voice><type>quarter</type></note>
    <note><pitch><step>D</step><octave>4</octave></pitch><duration>480</duration><voice>1</voice><type>quarter</type></note>
  </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(strip_rests(join_ties(&f.parts[0].measures[0].notes)), vec![(60, 0, 48), (62, 48, 48)]);
    }

    #[test]
    fn a_pickup_measure_becomes_an_upbeat_at_the_barline() {
        // One quarter marked implicit in 4/4: it shifts to end at the barline (the upbeat
        // it is), bar 1 starts on the grid, and a tempo mark in the pickup's measure still
        // reads at beat 0.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="0" implicit="yes">
      <attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <direction placement="up"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>90</per-minute></metronome></direction-type><sound tempo="90"/></direction>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice><type>quarter</type></note>
    </measure>
    <measure number="1">
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>16</duration><voice>1</voice><type>whole</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(f.tempo, vec![(0.0, 90.0)], "the pickup's tempo mark is its real beat");
        assert_eq!(strip_rests(f.parts[0].measures[0].notes.clone()), vec![(60, 144, 48)], "the upbeat ends at the barline");
        let m2 = &f.parts[0].measures[1];
        assert_eq!(strip_rests(m2.notes.clone()), vec![(62, 192, 192)], "bar 1 starts on the grid");
    }

    #[test]
    fn tempo_positions_use_the_internal_scale() {
        // divisions = 4: a quarter's cursor is 48 internal units, so a tempo mark after it
        // reads at beat 1, not 48/4 = 12.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice><type>quarter</type></note>
    <direction placement="up"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>105</per-minute></metronome></direction-type><sound tempo="105"/></direction>
  </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(f.tempo, vec![(1.0, 105.0)], "the mark sits one quarter in: {:?}", f.tempo);
    }

    #[test]
    fn a_one_unit_pickup_sits_one_unit_before_the_barline() {
        // divisions = 48: a 1-unit (1/48) pickup shifts to unit 191 — right against the
        // barline — and bar 1 starts on the grid at 192.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="0" implicit="yes">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>64th</type></note>
    </measure>
    <measure number="1">
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>192</duration><voice>1</voice><type>whole</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(strip_rests(f.parts[0].measures[0].notes.clone()), vec![(60, 191, 1)], "against the barline");
        let m2 = &f.parts[0].measures[1];
        assert_eq!(strip_rests(m2.notes.clone()), vec![(62, 192, 192)], "bar 1 starts on the grid");
    }

    #[test]
    fn join_ties_survive_an_intervening_note() {
        // G4 tied over the second beat with a bass note starting between its halves: the
        // chain is found by voice, staff and pitch, not by neighborhood.
        let g1 =
            XmlNote { midi: Some(67), start: 0, len: 48, voice: 1, staff: 1, chord: false, tie_start: true, tie_stop: false, rest: false };
        let bass = XmlNote {
            midi: Some(48),
            start: 36,
            len: 48,
            voice: 1,
            staff: 2,
            chord: false,
            tie_start: false,
            tie_stop: false,
            rest: false,
        };
        let g2 =
            XmlNote { midi: Some(67), start: 48, len: 48, voice: 1, staff: 1, chord: false, tie_start: false, tie_stop: true, rest: false };
        let joined = join_ties(&[g1, bass, g2]);
        let g: Vec<&XmlNote> = joined.iter().filter(|n| n.midi == Some(67)).collect();
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].start, g[0].len), (0, 96));
    }

    #[test]
    fn chord_heads_come_before_their_pitch() {
        // MusicXML's full-note group: <chord/> precedes <pitch>, or the schema rejects the
        // file (our own reader is order-tolerant, so check the document).
        let score = notate(&[n(60, 0.0, 16.0), n(64, 0.0, 16.0)], 4.0, 16.0, Some(0), 1);
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        let chord_note = xml.split("<note>").find(|s| s.contains("<chord/>")).expect("a chord note");
        let pitch_at = chord_note.find("<pitch>").expect("pitch inside the same note");
        let chord_at = chord_note.find("<chord/>").expect("chord inside the same note");
        assert!(chord_at < pitch_at, "chord marker first: {chord_note}");
    }

    #[test]
    fn backups_stay_inside_their_measure() {
        // Two measures, both staves busy in both: every <backup> rewinds one measure, not
        // an absolute position that crosses the barline.
        let notes = [
            n(72, 0.0, 16.0),
            n(67, 16.0, 8.0),
            n(72, 24.0, 8.0), // treble
            n(48, 0.0, 16.0),
            n(43, 16.0, 16.0), // bass
        ];
        let score = notate(&notes, 4.0, 32.0, Some(0), 1);
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        for d in xml.match_indices("<backup>").filter_map(|(i, _)| {
            xml[i..].lines().nth(2).and_then(|l| l.trim().strip_prefix("<duration>").and_then(|s| s.strip_suffix("</duration>")))
        }) {
            let d: u64 = d.parse().expect("duration number");
            assert!(d <= 192, "backup {d} crosses the measure");
        }
    }

    #[test]
    fn an_unmarked_pickup_measure_becomes_an_upbeat() {
        // The Chopin-style file: no `implicit` attribute, but the first measure holds one
        // quarter in a 3/4 signature. It shifts to end at the barline (the upbeat it is)
        // and bar 1 follows on the grid, not behind a padded, misplaced full bar.
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>48</divisions><key><fifths>0</fifths></key><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>E</step><octave>4</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
    </measure>
    <measure number="2">
      <note><pitch><step>A</step><octave>2</octave></pitch><duration>48</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>96</duration><voice>1</voice><type>half</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(xml.as_bytes()).expect("parse");
        let mut got: Vec<(u32, u32, bool)> =
            f.parts[0].measures.iter().flat_map(|m| m.notes.iter().copied()).map(|nx| (nx.start, nx.len, nx.rest)).collect();
        got.sort_by_key(|x| (x.0, x.1));
        assert_eq!(got, vec![(96, 48, false), (144, 48, false), (192, 96, false)], "upbeat at the barline, then on-grid bars: {got:?}");
    }

    #[test]
    fn the_upbeat_pattern_notates_and_round_trips() {
        // The imported upbeat (a quarter ending at bar 1) notates on the uniform grid —
        // rests fill bar 0 ahead of it, the chords after it read whole — and exporting and
        // re-parsing lands every note back on its pattern step.
        let notes =
            [n(64, 8.0, 4.0), n(45, 12.0, 4.0), n(57, 12.0, 4.0), n(60, 12.0, 4.0), n(72, 16.0, 4.0), n(45, 24.0, 4.0), n(72, 28.0, 4.0)];
        let score = notate(&notes, 3.0, 36.0, Some(0), 1);
        assert!(score.measures.iter().all(|m| m.units == 144), "the grid stays uniform");
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        let f = parse(xml.as_bytes()).expect("parse");
        let mut got: Vec<(u32, u32, u8)> = f.parts[0]
            .measures
            .iter()
            .flat_map(|m| m.notes.iter().copied())
            .filter(|nx| !nx.rest)
            .map(|nx| (nx.start, nx.len, nx.midi.unwrap()))
            .collect();
        got.sort_by_key(|x| (x.0, x.2));
        let mut want: Vec<(u32, u32, u8)> = notes.iter().map(|x| ((x.step * 12.0) as u32, (x.len * 12.0) as u32, x.midi)).collect();
        want.sort_by_key(|x| (x.0, x.2));
        assert_eq!(got, want, "every note back as it went in: {got:?} vs {want:?}");
    }

    #[test]
    fn grace_notes_take_their_time_from_the_note_they_decorate() {
        // The Chopin waltz's bar: two 16th graces before an eighth (divisions 60, as the file
        // has them). They used to vanish — a `<grace/>` note carries no duration. Now they
        // read as real notes on the beat, splitting half the eighth between them, and the
        // note they decorate keeps its END, so nothing after it moves.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>60</divisions><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>E</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><grace/><pitch><step>F</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>30</duration><voice>1</voice><type>eighth</type></note>
      <note><pitch><step>D</step><alter>1</alter><octave>5</octave></pitch><duration>30</duration><voice>1</voice><type>eighth</type></note>
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>120</duration><voice>1</voice><type>half</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        // E5 and F5 as 32nds, the decorated E5 a 16th, then the bar exactly where it was
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(76, 0, 6), (77, 6, 6), (76, 12, 12), (75, 24, 24), (76, 48, 96)]
        );
    }

    #[test]
    fn a_slashed_grace_is_crushed_shorter() {
        // An acciaccatura (`slash="yes"`) takes a quarter of its note, an appoggiatura half:
        // a 16th out of the quarter, leaving a dotted eighth.
        let note = |grace: &str| {
            format!(
                r#"<note>{grace}<pitch><step>D</step><alter>1</alter><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>"#
            )
        };
        let doc = |body: &str| {
            format!(
                r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>1</beats><beat-type>4</beat-type></time></attributes>
      {body}
    </measure></part>
</score-partwise>"#
            )
        };
        let slashed = parse(doc(&note(r#"<grace slash="yes"/>"#)).as_bytes()).expect("parse");
        assert_eq!(strip_rests(slashed.parts[0].measures[0].notes.clone()), vec![(75, 0, 12), (76, 12, 36)]);
        let plain = parse(doc(&note("<grace/>")).as_bytes()).expect("parse");
        assert_eq!(strip_rests(plain.parts[0].measures[0].notes.clone()), vec![(75, 0, 24), (76, 24, 24)]);
    }

    #[test]
    fn a_grace_chord_shares_one_slice() {
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>2</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>C</step><octave>5</octave></pitch><voice>1</voice><type>eighth</type></note>
      <note><grace/><chord/><pitch><step>E</step><octave>5</octave></pitch><voice>1</voice><type>eighth</type></note>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>48</duration><voice>1</voice><type>quarter</type></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        let m = &f.parts[0].measures[0];
        assert_eq!(strip_rests(m.notes.clone()), vec![(72, 0, 24), (76, 0, 24), (72, 24, 24)], "the chord sounds together for one slice");
        assert!(m.notes.iter().filter(|n| !n.rest && n.start == 0).all(|n| n.len == 24));
    }

    #[test]
    fn a_grace_before_a_chord_keeps_the_members_with_their_root() {
        // The review's Major: the grace shortens the chord's root, and a member rounding
        // its own length then ran the root's FULL value into the next beat. A member as
        // long as its root takes the root's rounded length, so the whole chord ends at
        // the next onset.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>D</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
      <note><pitch><step>A</step><octave>2</octave></pitch><duration>48</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(74, 0, 24), (60, 24, 24), (64, 24, 24), (45, 48, 48)],
            "grace, the whole chord for the shortened quarter, then the next beat on time"
        );
    }

    #[test]
    fn chord_members_round_from_their_roots_end() {
        // At divisions 60 the units land unevenly (a 12-division quarter is 9.6 units). At
        // cursor 6 the root rounds to [5, 14) — but a member rounding its own duration ran
        // to 5 + 10 = 15, a unit past its root. A member as long as its root takes the
        // root's rounded length.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>60</divisions><time><beats>1</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>6</duration><voice>1</voice><type>16th</type></note>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice><type>quarter</type></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>30</duration><voice>2</voice><type>quarter</type></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(62, 0, 5), (60, 5, 9), (64, 5, 9)],
            "the member ends with its root at 14, not at its own rounded 15"
        );
    }

    #[test]
    fn a_chord_member_of_another_length_rounds_from_the_roots_file_onset() {
        // Divisions 60: the root (18 divisions at cursor 6) rounds to [5, 19). A member of
        // 12 divisions ends at the root's file position + its own length — unit 14 — not at
        // the root's rounded start + its own rounded length (5 + 10 = 15).
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>60</divisions><time><beats>1</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>6</duration><voice>1</voice><type>16th</type></note>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>18</duration><voice>1</voice><type>quarter</type></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>12</duration><voice>2</voice><type>quarter</type></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(62, 0, 5), (60, 5, 14), (64, 5, 9)],
            "the member ends at 14 (6 + 12 as the file counts it), not at 15"
        );
    }

    #[test]
    fn a_later_upbeat_shifts_only_its_own_tempo_marks() {
        // A tempo mark in measure 1 keeps its beat when measure 2's implicit upbeat shifts
        // its own mark three beats right with its notes.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>96</duration><voice>1</voice><type>half</type></note>
      <direction placement="above"><direction-type><words>Poco più</words></direction-type><sound tempo="90"/></direction>
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>96</duration><voice>1</voice><type>half</type></note>
    </measure>
    <measure number="2" implicit="yes">
      <direction placement="above"><direction-type><words>Menu presto</words></direction-type><sound tempo="80"/></direction>
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        // the upbeat's quarter ends at beat 5; its mark at beat 4 rides three beats right
        assert_eq!(f.tempo, vec![(2.0, 90.0), (7.0, 80.0)], "measure 1's mark stays, the upbeat's moves");
    }

    #[test]
    fn the_gapped_run_round_trips_as_written() {
        // The gapped chain's review ask: what the exporter writes must keep the middle note
        // where and how long the notation laid it — an accepted (and re-timed) run would
        // write it at 32 for 32 instead of the file's 34 for 30.
        let at = |units: u32| (units as f64 / 12.0) as f32;
        let notes = [n(60, at(0), at(32)), n(62, at(34), at(30)), n(64, at(64), at(32))];
        let score = crate::notation::notate(&notes, 4.0, 9.0, Some(0), 1);
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        let f = parse(xml.as_bytes()).expect("parse");
        let got: Vec<(u8, u32, u32)> = strip_rests(join_ties(&f.parts[0].measures[0].notes));
        assert_eq!(got, vec![(60, 0, 32), (62, 34, 30), (64, 64, 32)], "each note back at its own place and length: {got:?}");
    }

    #[test]
    fn an_off_grid_length_goes_into_the_file_as_it_is_written() {
        // A note dragged to 2.83 steps is written as a dotted eighth, and the file says so too.
        let notes = [n(60, 0.0, 34.0 / 12.0)];
        let score = crate::notation::notate(&notes, 4.0, 3.0, Some(0), 1);
        assert_eq!(score.quantized, 1, "and the export says it was changed");
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        let f = parse(xml.as_bytes()).expect("parse");
        assert_eq!(strip_rests(join_ties(&f.parts[0].measures[0].notes)), vec![(60, 0, 36)]);
    }

    #[test]
    fn a_scale_at_the_bound_keeps_every_duration_exact() {
        // The bound question from the review: a scale that still fits `divisions * scale`
        // could overflow a big span's duration. The limit now divides by the score's own
        // largest span, so a chain of tuplet ratios that grows the scale to the cap keeps
        // even a whole-measure rest's duration exact.
        let tuplet = |actual: u8| crate::notation::NotEvent {
            measure: 0,
            staff: 1,
            voice: 1,
            rest: false,
            measure_rest: false,
            step: Some(0),
            alter: Some(0),
            octave: Some(4),
            accidental: None,
            units: 4,
            note_type: "16th".into(),
            dots: 0,
            tuplet: Some((actual, 1)),
            tie_start: false,
            tie_stop: false,
            onset: 0.0,
            len_steps: 1.0,
            midi: Some(60),
            note_ix: Some(0),
            absorbed: false,
        };
        let rest = crate::notation::NotEvent {
            measure: 0,
            staff: 1,
            voice: 1,
            rest: true,
            measure_rest: true,
            step: None,
            alter: None,
            octave: None,
            accidental: None,
            units: 192,
            note_type: "whole".into(),
            dots: 0,
            tuplet: None,
            tie_start: false,
            tie_stop: false,
            onset: 0.0,
            len_steps: 16.0,
            midi: None,
            note_ix: None,
            absorbed: false,
        };
        let score = crate::notation::Score {
            divisions: 48,
            time_num: 4,
            time_den: 4,
            fifths: 0,
            mode: None,
            measures: vec![crate::notation::NotMeasure { index: 0, units: 192, clefs: [Clef::Treble, Clef::Bass], time: None }],
            events: vec![
                rest,
                tuplet(47),
                tuplet(43),
                tuplet(41),
                tuplet(37),
                tuplet(31),
                tuplet(29),
                tuplet(23),
                tuplet(19),
                tuplet(17),
                tuplet(13),
                tuplet(11),
                tuplet(7),
                tuplet(5),
                tuplet(3),
            ],
            shortened: 0,
            quantized: 0,
        };
        // ratios whose coprime product grows the scale PAST the cap, so the growth guard
        // itself fires mid-chain (the first five fit; the sixth would overflow a measure
        // span): everything after writes at the bounded scale, exact, never wrapped (the
        // written file is beyond what an import accepts — XmlNote's u32 fields — which is
        // the importer's own bound doing its job)
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        // mirror the growth: each prime ratio multiplies in while the measure's whole
        // content at the scale — the rest's 192 plus the members' rounded-up shares (21)
        // = 213 units — still fits a u64, and the guard breaks the chain at the first
        // ratio that would not
        let mut scale = 1u64;
        for r in [47u64, 43, 41, 37, 31, 29, 23, 19, 17, 13, 11, 7, 5, 3] {
            let Some(next) = scale.checked_mul(r) else { break };
            if next > u64::MAX / 213 {
                break;
            }
            scale = next;
        }
        assert!(scale > 1_000_000_000_000_000, "the chain grows the scale into the quadrillions: {scale}");
        assert!(
            xml.contains(&format!("<duration>{}</duration>", 192 * scale)),
            "the measure rest's duration stays exact at the bounded scale"
        );
        assert!(!xml.contains(&format!("<duration>{}</duration>", u64::MAX)), "nothing writes a wrapped duration");
        assert!(xml.contains(&format!("<duration>{}</duration>", 12 * scale / 47)), "a first-run member's exact share too");
    }

    #[test]
    fn sequential_notes_and_a_backup_hold_at_the_guard_scale() {
        // The overflow shape the per-event bound missed: one duration fits a u64 at the
        // bounded scale, but a voice's cursor adds sixteen of them in a row — and the
        // backup that rewinds the measure for the second voice writes that whole reach.
        // The limit now divides by the fullest measure's content (32 sixteenths = 384
        // units), so the scale stops where the cursor, the backup and every duration
        // still fit, and the backup comes out exact. The tuplets live in their own
        // measure: they only drive the scale up.
        let sixteenth = |measure: u32, staff: u8, onset: f32| crate::notation::NotEvent {
            measure,
            staff,
            voice: 1,
            rest: false,
            measure_rest: false,
            step: Some(0),
            alter: Some(0),
            octave: Some(4),
            accidental: None,
            units: 12,
            note_type: "16th".into(),
            dots: 0,
            tuplet: None,
            tie_start: false,
            tie_stop: false,
            onset,
            len_steps: 1.0,
            midi: Some(60),
            note_ix: Some(0),
            absorbed: false,
        };
        let member = |actual: u8| crate::notation::NotEvent {
            measure: 1,
            staff: 1,
            voice: 1,
            rest: false,
            measure_rest: false,
            step: Some(0),
            alter: Some(0),
            octave: Some(4),
            accidental: None,
            units: 12,
            note_type: "16th".into(),
            dots: 0,
            tuplet: Some((actual, 1)),
            tie_start: false,
            tie_stop: false,
            onset: 16.0,
            len_steps: 1.0,
            midi: Some(60),
            note_ix: Some(0),
            absorbed: false,
        };
        let mut events = Vec::new();
        for i in 0..16 {
            events.push(sixteenth(0, 1, i as f32));
            events.push(sixteenth(0, 2, i as f32));
        }
        for r in [47u8, 43, 41, 37, 31, 29, 23, 19, 17, 13, 11, 7, 5, 3] {
            events.push(member(r));
        }
        let score = crate::notation::Score {
            divisions: 48,
            time_num: 4,
            time_den: 4,
            fifths: 0,
            mode: None,
            measures: vec![
                crate::notation::NotMeasure { index: 0, units: 192, clefs: [Clef::Treble, Clef::Bass], time: None },
                crate::notation::NotMeasure { index: 1, units: 192, clefs: [Clef::Treble, Clef::Bass], time: None },
            ],
            events,
            shortened: 0,
            quantized: 0,
        };
        let xml = String::from_utf8(write(&score, None, "Piano", None)).expect("utf8");
        // mirror the growth: the cap divides by measure 0's content (384 units), so the
        // chain stops at the first prime that would push a measure past a u64
        let mut scale = 1u64;
        for r in [47u64, 43, 41, 37, 31, 29, 23, 19, 17, 13, 11, 7, 5, 3] {
            let Some(next) = scale.checked_mul(r) else { break };
            if next > u64::MAX / 384 {
                break;
            }
            scale = next;
        }
        assert!(scale > 1_000_000_000_000_000, "the chain grows the scale into the quadrillions: {scale}");
        assert!(192u128 * scale as u128 <= u64::MAX as u128, "the whole measure — cursor and backup — fits by construction");
        assert!(xml.contains(&format!("<duration>{}</duration>", 12 * scale)), "each sixteenth's duration is exact at the bounded scale");
        assert!(
            xml.contains(&format!("<duration>{}</duration>", 192 * scale)),
            "the backup (the voice's full cursor reach) is exact, not wrapped"
        );
        assert!(!xml.contains(&format!("<duration>{}</duration>", u64::MAX)), "nothing writes a wrapped duration");
        // and the test discriminates: under the old per-event bound (limit over the largest
        // single span, 12 units) the chain would have grown further — far enough that the
        // backup wraps a u64
        let mut old = 1u64;
        for r in [47u64, 43, 41, 37, 31, 29, 23, 19, 17, 13, 11, 7, 5, 3] {
            let Some(next) = old.checked_mul(r) else { break };
            if next > u64::MAX / 12 {
                break;
            }
            old = next;
        }
        assert!(192u128 * old as u128 > u64::MAX as u128, "the old per-event bound would have wrapped this backup: {old}");
    }

    #[test]
    fn a_grace_shifts_every_member_of_an_uneven_chord() {
        // A grace before an uneven chord: the root (a whole) loses half its time to the
        // grace, so the whole chord starts at 24 — and the half-note member lasts its own
        // 24 units from there, ending at 48. Its end is its start plus its length, not the
        // root's ungraced file position.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>D</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>48</duration><voice>1</voice><type>whole</type></note>
      <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>24</duration><voice>1</voice><type>half</type></note>
      <note><pitch><step>A</step><octave>2</octave></pitch><duration>48</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(74, 0, 24), (60, 24, 24), (67, 24, 24), (45, 48, 48)],
            "grace, then the whole for its remaining half, the half-note member beside it, the next beat on time"
        );
    }

    #[test]
    fn a_grace_keeps_an_uneven_members_written_length() {
        // CodeRabbit's scenario: a grace before a chord whose member is longer than the
        // decorated remainder. The grace shifts the whole chord a quarter later, and every
        // note keeps its written length from there: the root ends at 48 as the file had it,
        // the 36-unit member runs 24 to 60 and overlaps the next beat — the pattern's own
        // overlapping-notes semantics, which the notation voices. Clipping it to the root's
        // end (or to its unshifted end, 36) would change the musician's written duration.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>D</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>48</duration><voice>1</voice><type>whole</type></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>36</duration><voice>1</voice><type>half</type></note>
      <note><pitch><step>A</step><octave>2</octave></pitch><duration>48</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>
    </measure></part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(74, 0, 24), (60, 24, 24), (64, 24, 36), (45, 48, 48)],
            "grace, root, the member at its written 36, the next note on time"
        );
    }

    #[test]
    fn a_negative_duration_is_refused() {
        // A broken file could round a fractional forward against a negative note duration
        // into a reversed span and underflow the subtraction. The sign is refused before
        // any rounding, for notes as for backup and forward.
        let doc = |dur: &str| {
            format!(
                r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <forward><duration>0.5</duration></forward>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>{dur}</duration><voice>1</voice><type>quarter</type></note>
    </measure></part>
</score-partwise>"#
            )
        };
        assert!(parse(doc("-0.1").as_bytes()).is_err(), "negative note duration");
        assert!(parse(doc("NaN").as_bytes()).is_err(), "not a number");
        assert!(parse(doc("1").as_bytes()).is_ok(), "a fractional cursor with a whole note is fine");
        let backup = doc("1").replace("<forward>", "<backup>").replace("</forward>", "</backup>");
        assert!(parse(backup.as_bytes()).is_ok());
    }

    #[test]
    fn a_tempo_change_inside_the_pickup_moves_with_it() {
        // 4/4 with a marked upbeat: quarter, tempo 90, eighth. The notes shift to end at
        // the barline and the tempo change shifts with them; the opening tempo at beat
        // zero stays where it is.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1" implicit="yes">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <direction placement="above"><direction-type><words>Andante</words></direction-type><sound tempo="120"/></direction>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
      <direction placement="above"><direction-type><words>Poco più</words></direction-type><sound tempo="90"/></direction>
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>24</duration><voice>1</voice><type>eighth</type></note>
    </measure>
    <measure number="2">
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>48</duration><voice>1</voice><type>quarter</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        // the upbeat's content is a quarter and an eighth (72 units): it shifts 120 units
        // = 2.5 beats right, the tempo mark at its first beat 1.0 lands at 3.5
        assert_eq!(f.tempo, vec![(0.0, 120.0), (3.5, 90.0)], "the upbeat's tempo moves, the opening stays");
    }

    #[test]
    fn graces_with_nothing_to_decorate_are_dropped() {
        // A note too short to give time away keeps its whole length, and graces that lose
        // their note — a rest or a cursor jump follows — never steal from a later one.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>48</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
      <note><grace/><pitch><step>B</step><octave>4</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><grace/><pitch><step>C</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><grace/><pitch><step>D</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><grace/><pitch><step>E</step><octave>5</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><pitch><step>G</step><octave>4</octave></pitch><duration>3</duration><voice>1</voice><type>64th</type></note>
      <note><grace/><pitch><step>B</step><octave>4</octave></pitch><voice>1</voice><type>16th</type></note>
      <note><rest/><duration>45</duration><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>96</duration><voice>1</voice><type>half</type></note>
      <note><rest/><duration>48</duration><voice>1</voice><type>quarter</type></note>
      <backup><duration>192</duration></backup>
      <note><grace/><pitch><step>B</step><octave>4</octave></pitch><voice>5</voice><type>16th</type></note>
      <backup><duration>0</duration></backup>
      <note><pitch><step>C</step><octave>3</octave></pitch><duration>48</duration><voice>5</voice><staff>2</staff><type>quarter</type></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![(48, 0, 48), (67, 0, 3)],
            "the 64th keeps its 3 units; no grace survives its lost note"
        );
    }

    #[test]
    fn a_dotted_note_in_a_triplet_fills_its_bar() {
        let third = 1.0 / 3.0;
        let notes = [n(72, 0.0, third), n(74, third, third), n(76, 2.0 * third, third), n(77, 1.0, 1.0), n(79, 2.0, 2.0)];
        let mut score = notate(&notes, 4.0, 16.0, Some(0), 1);
        // the same length either way: a dotted triplet eighth is an eighth's time
        let e = score.events.iter_mut().find(|e| e.midi == Some(79)).unwrap();
        (e.note_type, e.dots, e.units, e.tuplet) = ("eighth".into(), 1, 24, Some((3, 2)));
        let scale = divisions_of(&score) / score.divisions as u64;
        for (staff, voice, events) in voice_events_of(&score, 0) {
            let mut at = std::collections::BTreeMap::new();
            for e in events {
                at.insert((e.onset * 1000.0) as u32, duration_of(e, scale));
            }
            assert_eq!(at.values().sum::<u64>(), 192 * scale, "staff {staff} voice {voice} fills the bar");
        }
    }

    #[test]
    fn tuplets_keep_the_bar_from_running_long() {
        // The waltz's bar 22: an eighth triplet and a quintuplet of 16ths (divisions 60, as
        // the file has them: 12 divisions is 9.6 internal units, which cannot be written on
        // the engine's grid). Rounding each duration on its own made every quintuplet 16th 10
        // units, so the quintuplet overran its beat by a 64th; the backup behind it landed a
        // 64th into the bar (the bass late), and the last note's tie tail crossed the
        // barline, where it pushed the next bar's first notes into voice 2. Positions come
        // from the exact time now, so only each note's own length rounds and the bar sums.
        let doc = r#"<?xml version="1.0"?><score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>60</divisions><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><pitch><step>E</step><octave>4</octave></pitch><duration>20</duration><voice>1</voice><type>eighth</type>
        <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>G</step><alter>1</alter><octave>4</octave></pitch><duration>20</duration><voice>1</voice><type>eighth</type>
        <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>B</step><octave>4</octave></pitch><duration>20</duration><voice>1</voice><type>eighth</type>
        <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>E</step><octave>5</octave></pitch><duration>12</duration><voice>1</voice><type>16th</type>
        <time-modification><actual-notes>5</actual-notes><normal-notes>4</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>G</step><alter>1</alter><octave>5</octave></pitch><duration>12</duration><voice>1</voice><type>16th</type>
        <time-modification><actual-notes>5</actual-notes><normal-notes>4</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>B</step><octave>5</octave></pitch><duration>12</duration><voice>1</voice><type>16th</type>
        <time-modification><actual-notes>5</actual-notes><normal-notes>4</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>E</step><octave>6</octave></pitch><duration>12</duration><voice>1</voice><type>16th</type>
        <time-modification><actual-notes>5</actual-notes><normal-notes>4</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>G</step><alter>1</alter><octave>6</octave></pitch><duration>12</duration><voice>1</voice><type>16th</type>
        <time-modification><actual-notes>5</actual-notes><normal-notes>4</normal-notes></time-modification><staff>1</staff></note>
      <note><pitch><step>B</step><octave>6</octave></pitch><duration>45</duration><voice>1</voice><type>eighth</type><dot/><staff>1</staff></note>
      <note><pitch><step>C</step><octave>7</octave></pitch><duration>15</duration><voice>1</voice><type>16th</type><tie type="start"/><staff>1</staff></note>
      <backup><duration>180</duration></backup>
      <note><pitch><step>E</step><octave>2</octave></pitch><duration>60</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>
    </measure>
  </part>
</score-partwise>"#;
        let f = parse(doc.as_bytes()).expect("parse");
        assert_eq!(
            strip_rests(f.parts[0].measures[0].notes.clone()),
            vec![
                (40, 0, 48),
                (64, 0, 16),
                (68, 16, 16),
                (71, 32, 16),
                (76, 48, 10),
                (80, 58, 9),
                (83, 67, 10),
                (88, 77, 9),
                (92, 86, 10),
                (95, 96, 36),
                (96, 132, 12)
            ],
            "the quintuplet fills exactly one beat, the bass starts on the downbeat, the last note ends at the barline"
        );
    }
}
