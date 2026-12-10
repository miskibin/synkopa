//! MusicXML (`.musicxml`): writing a [`Score`](crate::notation::Score) as a score-partwise
//! document (one part, grand staff) and reading one back into notes, so sketches move
//! cleanly into MuseScore, Dorico and Sibelius and written parts come home.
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

use crate::notation::{letter_midi, Score, UNITS_PER_STEP};

/// The compressed-archive magic (`PK\x03\x04`): `.mxl` files start with it.
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

// -------------------------------------------------------------- the file model

/// One raw notated notehead the reader produced (rests included; the importer skips them).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlNote {
    /// MIDI key, `None` for rests.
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
    /// The key signature in effect.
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
const ACC_NAMES: [&str; 3] = ["sharp", "flat", "natural"];

/// Serialize a score as plain `.musicxml`: one part, two staves, voices 1/2 on the treble
/// staff and 5/6 on the bass staff (the convention MuseScore reads as a piano part).
/// `tempo` becomes the quarter-note metronome mark of the first measure.
pub fn write(score: &Score, title: Option<&str>, part_name: &str, tempo: Option<f64>) -> Vec<u8> {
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
            w.create_element("score-part").with_attribute(("id", "P1")).write_inner_content(|w| {
                w.create_element("part-name").write_text_content(BytesText::new(part_name))?;
                Ok(())
            })?;
            Ok(())
        })?;
        w.create_element("part").with_attribute(("id", "P1")).write_inner_content(|w| {
            write_part(w, score, tempo)?;
            Ok(())
        })?;
        Ok(())
    });
    w.into_inner()
}

fn write_part(w: &mut Writer<Vec<u8>>, score: &Score, tempo: Option<f64>) -> io::Result<()> {
    for (mi, measure) in score.measures.iter().enumerate() {
        let m = mi as u32;
        let voice_events = voice_events_of(score, m);
        let number = (mi + 1).to_string();
        w.create_element("measure").with_attribute(("number", number.as_str())).write_inner_content(|w| {
            if mi == 0 {
                write_attributes(w, score)?;
                if let Some(bpm) = tempo {
                    write_tempo(w, bpm)?;
                }
            }
            let mut first_voice = true;
            let mut prev_cursor = "0".to_string();
            for (staff, voice, events) in &voice_events {
                if !first_voice {
                    // Rewind the previous voice's timeline to the measure start.
                    let dur = prev_cursor.clone();
                    w.create_element("backup").write_inner_content(|w| {
                        w.create_element("duration").write_text_content(BytesText::new(dur.as_str()))?;
                        Ok(())
                    })?;
                }
                first_voice = false;
                let xml_voice = if *staff == 1 { *voice } else { *voice + 4 };
                let mut last_start: Option<u64> = None;
                for (ei, ev) in events.iter().enumerate() {
                    let start = (ev.onset as f64 * UNITS_PER_STEP).round() as u64 - m as u64 * measure.units as u64;
                    // Chord members sit at the cursor or behind it (the cursor note
                    // that carries the voice's timeline went out first).
                    let chord = matches!(last_start, Some(s) if s >= start);
                    write_note(w, ev, chord, xml_voice, tuplet_role(events, ei))?;
                    last_start = Some(start);
                }
                prev_cursor = measure_cursor(&voice_events, *staff, *voice, m as u64 * measure.units as u64);
            }
            Ok(())
        })?;
    }
    Ok(())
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

/// Units the voice timeline of (staff, voice) spans: what a `<backup>` before it rewinds.
fn measure_cursor(voice_events: &[(u8, u8, Vec<&crate::notation::NotEvent>)], staff: u8, voice: u8, mu_start: u64) -> String {
    let Some((_, _, events)) = voice_events.iter().find(|(s, v, _)| *s == staff && *v == voice) else {
        return "0".into();
    };
    let mut cursor = 0i64;
    for ev in events {
        let start = (ev.onset as f64 * UNITS_PER_STEP).round() as i64 - mu_start as i64;
        // Chord members share an onset and do not advance the cursor.
        if start >= cursor {
            cursor = start + ev.units as i64;
        }
    }
    cursor.to_string()
}

/// Tuplet bracket role of the event within its voice timeline: first/last of a run of
/// triplet events.
fn tuplet_role(events: &[&crate::notation::NotEvent], ix: usize) -> (bool, bool) {
    if !events[ix].tuplet {
        return (false, false);
    }
    let start = ix - events[..ix].iter().rev().take_while(|e| e.tuplet).count();
    let end = ix + events[ix + 1..].iter().take_while(|e| e.tuplet).count();
    (ix == start, ix == end)
}

fn write_attributes(w: &mut Writer<Vec<u8>>, score: &Score) -> io::Result<()> {
    let divisions = score.divisions.to_string();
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
        w.create_element("staves").write_text_content(BytesText::new("2"))?;
        w.create_element("clef").with_attribute(("number", "1")).write_inner_content(|w| {
            w.create_element("sign").write_text_content(BytesText::new("G"))?;
            w.create_element("line").write_text_content(BytesText::new("2"))?;
            Ok(())
        })?;
        w.create_element("clef").with_attribute(("number", "2")).write_inner_content(|w| {
            w.create_element("sign").write_text_content(BytesText::new("F"))?;
            w.create_element("line").write_text_content(BytesText::new("4"))?;
            Ok(())
        })?;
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

fn write_note(w: &mut Writer<Vec<u8>>, ev: &crate::notation::NotEvent, chord: bool, xml_voice: u8, tuplet: (bool, bool)) -> io::Result<()> {
    let voice_s = xml_voice.to_string();
    let units_s = ev.units.to_string();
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
        if ev.tuplet {
            w.create_element("time-modification").write_inner_content(|w| {
                w.create_element("actual-notes").write_text_content(BytesText::new("3"))?;
                w.create_element("normal-notes").write_text_content(BytesText::new("2"))?;
                Ok(())
            })?;
        }
        w.create_element("staff").write_text_content(BytesText::new(&ev.staff.to_string()))?;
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
    let mut cursor = 0u64;
    let mut last_start = 0u64;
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
                        out.parts.push(XmlPart { name: part_names.get(&cur_part_id).cloned().unwrap_or_default(), measures: Vec::new() });
                        cursor = 0;
                        last_start = 0;
                    }
                    (Some("measure"), "attributes") => {}
                    (Some("attributes"), "key") => {}
                    (Some("attributes"), "time") => {}
                    (Some("measure"), "note") => {
                        note = Some(Builder {
                            chord: false,
                            rest: false,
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
                if name == "sound" {
                    if let Some(t) = attr(e, "tempo").and_then(|t| t.parse::<f64>().ok()).filter(|t| t.is_finite() && *t > 0.0) {
                        let beat = measure_start_beat + cursor as f64 / 48.0;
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
                    cursor = 0;
                    last_start = 0;
                    measure_max = 0;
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
                                divisions = d;
                            }
                        }
                    }
                    ("key", "fifths") => {
                        if let Some(m) = measure.as_mut() {
                            if let Ok(f) = text.parse::<i8>() {
                                m.fifths = f;
                            }
                        }
                    }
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
                            cursor = cursor.saturating_sub(units(d, divisions)?);
                        }
                    }
                    ("forward", "duration") => {
                        if let Ok(d) = text.parse::<f64>() {
                            cursor += units(d, divisions)?;
                            measure_max = measure_max.max(cursor);
                            in_bounds(measure_units + cursor)?;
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
                        if let (Some(b), Some(m), Some(_part)) = (note.take(), measure.as_mut(), out.parts.last_mut()) {
                            // the cursor runs in internal units (48 per quarter), whatever
                            // the file's divisions are
                            let start = if b.chord { last_start } else { cursor };
                            let midi = if b.rest {
                                None
                            } else {
                                Some(letter_midi(b.letter, b.alter, b.octave).ok_or("a note is outside the MIDI range (C-1 to G9)")?)
                            };
                            let dur = units(b.duration, divisions)?;
                            in_bounds(measure_units + start + dur)?;
                            let len = dur as u32;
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
                                cursor += dur;
                                last_start = start;
                                measure_max = measure_max.max(cursor);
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
                            let advance = if implicit_measure && measure_max > signature {
                                measure_max
                            } else {
                                if pickup && measure_max < signature {
                                    let shift = signature - measure_max;
                                    for nx in &mut m.notes {
                                        nx.start += shift as u32;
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

/// A `<duration>` in internal units; a negative, non-finite or absurd one is refused.
fn units(d: f64, divisions: f64) -> Result<u64, String> {
    let u = (d / divisions * 48.0).round();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::{notate, InNote};

    fn n(midi: u8, step: f32, len: f32) -> InNote {
        InNote { midi, step, len }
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
    fn a_two_re_entering_chord_round_trips_what_survives() {
        // C4 whole plus two unequal members (E4 five steps, G4 nine): a sequential voice
        // holds one re-entering line, so G4 (reaching furthest) keeps voice 2 and round-trips
        // whole while the E4 merges away, disclosed in the result.
        let notes = [n(60, 0.0, 16.0), n(64, 0.0, 5.0), n(67, 0.0, 9.0)];
        let score = notate(&notes, 4.0, 16.0, Some(0), 1);
        assert_eq!(score.dropped, 1);
        let bytes = write(&score, None, "Piano", None);
        let f = parse(&bytes).expect("parse");
        let raw: Vec<XmlNote> = f.parts[0].measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
        let mut got = strip_rests(join_ties(&raw));
        got.sort_by_key(|x| (x.1, x.0));
        assert_eq!(got, vec![(60, 0, 192), (67, 0, 108)]);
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

    #[test]
    fn a_pitch_outside_midi_is_refused_not_wrapped() {
        for octave in ["10", "12", "-3"] {
            let doc = one_measure(&format!(
                "<note><pitch><step>B</step><octave>{octave}</octave></pitch><duration>4</duration><voice>1</voice></note>"
            ));
            let err = parse(&doc).unwrap_err();
            assert!(err.contains("MIDI range"), "{octave}: {err}");
        }
        assert_eq!(letter_midi(4, 0, 9), Some(127)); // G9
        assert_eq!(letter_midi(5, 0, 9), None); // A9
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
}
