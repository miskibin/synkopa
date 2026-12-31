//! MusicXML through the shared actions, as the app and `synkopa --project FILE musicxml …`
//! use them: inspect, import (a new pattern with a Keys channel per part, key/meter/tempo
//! adoption, one part into a channel), export of one pattern, and an import → export round
//! trip that keeps every note.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wave_cli::Files as _;
use wave_engine::model::SigPoint;
use wave_engine::musicxml;
use wave_engine::notation::{self, InNote};
use wave_engine::Project;

use super::song_sections;
use crate::headless::Files;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wave-musicxml-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn n(midi: u8, step: f32, len: f32) -> InNote {
    InNote { midi, step, len, spell: None }
}

/// A 4/4 sketch written with our own writer: a melody over a held chord, two staves, 97 BPM.
fn score_file(d: &Path) -> (PathBuf, Vec<InNote>) {
    let melody = [n(72, 0.0, 4.0), n(71, 4.0, 2.0), n(67, 6.0, 2.0), n(69, 8.0, 4.0), n(72, 12.0, 4.0)];
    let chords = [n(48, 0.0, 16.0), n(55, 0.0, 16.0), n(60, 8.0, 8.0), n(64, 8.0, 8.0)];
    let notes: Vec<InNote> = melody.iter().chain(chords.iter()).copied().collect();
    let score = notation::notate(&notes, 4.0, 16.0, Some(0), 1);
    let path = d.join("sketch.musicxml");
    std::fs::write(&path, musicxml::write(&score, Some("Sketch"), "Piano", Some(97.0))).unwrap();
    (path, notes)
}

fn call(doc: &dyn wave_cli::Doc, cmd: &str, a: Value) -> Value {
    doc.call(cmd, &a, None).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// The pattern's notes as the export writes them: `(midi, start_units, len_units)`.
fn exported_notes(d: &Path, doc: &dyn wave_cli::Doc, pid: u64) -> Vec<(u8, u32, u32)> {
    let out = d.join("back.musicxml");
    call(doc, "musicxml_export", json!({ "out": out, "pattern": pid }));
    let f = musicxml::parse(&std::fs::read(&out).unwrap()).unwrap();
    let raw: Vec<musicxml::XmlNote> = f.parts[0].measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
    let mut got: Vec<(u8, u32, u32)> =
        musicxml::join_ties(&raw).iter().filter(|n| !n.rest).map(|n| (n.midi.unwrap(), n.start, n.len)).collect();
    got.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.0.cmp(&b.0)));
    got
}

#[test]
fn inspect_reports_parts_signature_and_tempo() {
    let d = tmp("inspect");
    let (path, notes) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    let r = call(&*doc, "musicxml_inspect", json!({ "path": path }));
    assert_eq!(r["num"], 4);
    assert_eq!(r["den"], 4);
    assert_eq!(r["fifths"], 0);
    assert_eq!(r["tempoPoints"][0]["bpm"], 97.0);
    let parts = r["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1, "the grand staff is one part");
    assert_eq!(parts[0]["staves"], 2);
    assert_eq!(parts[0]["notes"], notes.len());
    assert!(!doc.dirty(), "inspecting is not an edit");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn import_makes_a_pattern_and_the_export_round_trips_it() {
    let d = tmp("roundtrip");
    let (path, notes) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    let r = call(&*doc, "musicxml_import", json!({ "path": path, "setTempo": true }));
    assert_eq!(r["tempoSet"], true);
    assert_eq!(r["bar"], 4.0);
    assert_eq!(r["beat"], 0.0);
    // the clip and the pattern agree in beats: the sketch is one bar, not sixteen beats
    assert_eq!(r["len"], 4.0, "the clip is sized in beats");
    assert_eq!(r["channelIds"].as_array().unwrap().len(), 1, "one Keys channel for the one part");
    // the project took the score's tempo (the score opens at beat 0, placed at beat 0)
    let ctx = call(&*doc, "context", json!({ "full": true }));
    let bpm = ctx["bpm"].as_f64().or(ctx["project"]["bpm"].as_f64()).unwrap_or(0.0);
    assert!((bpm - 97.0).abs() < 0.01, "{bpm}");

    // the pattern exported back gives the same notes: keys, positions, lengths
    let pid = r["patternId"].as_u64().unwrap();
    let got = exported_notes(&d, &*doc, pid);
    let mut want: Vec<(u8, u32, u32)> =
        notes.iter().map(|n| (n.midi, (n.step as f64 * 12.0) as u32, (n.len as f64 * 12.0) as u32)).collect();
    want.sort_by_key(|x| (x.1, x.0));
    assert_eq!(got, want, "every note back as it went in");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn the_pattern_takes_the_scores_meter_without_the_tempo_opt_in() {
    // A user's 3/4 MuseScore export: the pitches and lengths land, and the pattern's own
    // meter must follow the score even with the tempo opt-in left off — the default —
    // or every barline draws a beat short.
    let d = tmp("meter");
    let notes: Vec<InNote> = [n(72, 0.0, 4.0), n(71, 4.0, 4.0), n(69, 8.0, 4.0)].to_vec();
    let score = notation::notate(&notes, 3.0, 12.0, Some(0), 1);
    let path = d.join("waltz.musicxml");
    std::fs::write(&path, musicxml::write(&score, Some("Waltz"), "Piano", None)).unwrap();
    let doc = Files.create("empty").unwrap();
    // no setTempo: the import dialog's default
    let r = call(&*doc, "musicxml_import", json!({ "path": path }));
    assert_eq!(r["bar"], 3.0, "the pattern keeps the score's 3/4 without the tempo opt-in");
    assert_eq!(r["tempoSet"], false, "the project timeline is untouched");
    // the round trip: the pattern exported back is a 3/4 score
    let pid = r["patternId"].as_u64().unwrap();
    let out = d.join("back.musicxml");
    call(&*doc, "musicxml_export", json!({ "out": out, "pattern": pid }));
    let f = musicxml::parse(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!((f.parts[0].measures[0].num, f.parts[0].measures[0].den), (3, 4), "the meter round trips");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_score_placed_later_keeps_the_project_tempo_until_it_starts() {
    let d = tmp("placement");
    let (path, _) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    let r = call(&*doc, "musicxml_import", json!({ "path": path, "setTempo": true, "beat": 16 }));
    assert_eq!(r["tempoSet"], true);
    // the score opens at 97 but starts at beat 16: beats 0–16 keep the project's tempo
    let ctx = call(&*doc, "context", json!({ "full": true }));
    let bpm = ctx["bpm"].as_f64().or(ctx["project"]["bpm"].as_f64()).unwrap_or(0.0);
    assert!((bpm - 128.0).abs() < 0.01, "base tempo untouched, got {bpm}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn key_and_meter_travel_with_the_notes_when_adopted() {
    let d = tmp("adopt");
    // an Eb-major 7/8 score: three held notes, one measure
    let notes = [n(63, 0.0, 4.0), n(65, 4.0, 3.0), n(67, 7.0, 7.0)];
    let score = notation::notate(&notes, 3.5, 14.0, Some(3), 1);
    let path = d.join("adopt.musicxml");
    std::fs::write(&path, musicxml::write(&score, None, "Piano", None)).unwrap();
    let doc = Files.create("empty").unwrap();
    let r = call(&*doc, "musicxml_import", json!({ "path": path, "setTempo": true }));
    assert_eq!(r["bar"], 3.5, "the pattern inherits the score's meter");
    // the export reads the key back: the project key Eb major writes fifths -3
    let pid = r["patternId"].as_u64().unwrap();
    let out = d.join("back.musicxml");
    call(&*doc, "musicxml_export", json!({ "out": out, "pattern": pid }));
    let f = musicxml::parse(&std::fs::read(&out).unwrap()).unwrap();
    let m = &f.parts[0].measures[0];
    assert_eq!((m.num, m.den, m.fifths, m.mode.as_deref()), (7, 8, -3, Some("major")));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_transposing_part_arrives_at_concert_pitch_with_the_songs_key() {
    let d = tmp("transposing");
    // a clarinet in B flat reads C major and sounds B flat major
    let xml = r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Clarinet in Bb</part-name></score-part></part-list>
        <part id="P1"><measure number="1"><attributes><divisions>1</divisions><key><fifths>0</fifths><mode>major</mode></key>
        <time><beats>4</beats><beat-type>4</beat-type></time><transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose></attributes>
        <note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><voice>1</voice></note></measure></part></score-partwise>"#;
    let path = d.join("clarinet.musicxml");
    std::fs::write(&path, xml).unwrap();
    let doc = Files.create("empty").unwrap();
    assert_eq!(call(&*doc, "musicxml_inspect", json!({ "path": path }))["fifths"], -2);
    let r = call(&*doc, "musicxml_import", json!({ "path": path, "setTempo": true }));
    let pid = r["patternId"].as_u64().unwrap();
    // the export writes concert pitch, in the key the song took from the score
    assert_eq!(exported_notes(&d, &*doc, pid)[0].0, 70);
    assert_eq!(musicxml::parse(&std::fs::read(d.join("back.musicxml")).unwrap()).unwrap().parts[0].measures[0].fifths, -2);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_part_goes_into_a_channel_adding_or_replacing() {
    let d = tmp("into");
    let (path, notes) = score_file(&d);
    let doc = Files.create("sketch").unwrap();
    let chans = call(&*doc, "channels", json!({}));
    let ch = chans.as_array().unwrap()[0]["id"].as_u64().unwrap();
    let into = |replace: bool| {
        call(&*doc, "musicxml_import", json!({ "path": path, "parts": [0], "into": { "pattern": 1, "ch": ch, "replace": replace } }))
    };
    assert_eq!(into(true)["notes"], notes.len());
    assert_eq!(into(false)["notes"], notes.len(), "without replace it adds");
    assert_eq!(into(true)["notes"], notes.len(), "replace takes the channel back to the part alone");
    assert!(doc.dirty());
    std::fs::remove_dir_all(&d).ok();
}

/// The notated events (notes only) of a `staff_view` reply.
fn sounding(v: &Value) -> Vec<&Value> {
    v["score"]["events"].as_array().unwrap().iter().filter(|e| e["rest"].as_bool() == Some(false)).collect()
}

#[test]
fn staff_view_lays_out_one_channel_and_is_a_read() {
    let d = tmp("staffview");
    let (path, notes) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    let r = call(&*doc, "musicxml_import", json!({ "path": path }));
    let pid = r["patternId"].as_u64().unwrap();
    let ch = r["channelIds"][0].as_u64().unwrap();
    let view = |layout: &str| call(&*doc, "staff_view", json!({ "pattern": pid, "ch": ch, "layout": layout }));
    // grand staff: the melody and the C4+ chord halves read on staff 1, the low chord on 2
    // (events are ordered by measure, staff, voice, onset — the two staves come out grouped)
    let grand = view("grand");
    assert_eq!(grand["pattern"], pid);
    assert_eq!(grand["ch"], ch);
    assert_eq!(sounding(&grand).len(), notes.len(), "every played note notated once");
    let mut staves: Vec<u8> = sounding(&grand).iter().map(|e| e["staff"].as_u64().unwrap() as u8).collect();
    staves.sort();
    assert_eq!(staves, [1, 1, 1, 1, 1, 1, 1, 2, 2]);
    // the single-staff layouts move every notated event onto the one staff, all of them
    let treble = view("treble");
    assert!(treble["score"]["events"].as_array().unwrap().iter().all(|e| e["staff"] == 1), "no bass staff exists");
    let written: std::collections::BTreeSet<u64> = sounding(&treble).iter().map(|e| e["noteIx"].as_u64().unwrap()).collect();
    assert_eq!(written.len(), notes.len(), "no note is lost");
    assert_eq!(treble["notes"].as_array().unwrap().len(), notes.len(), "each traces back to a stored note");
    let bass = view("bass");
    assert!(bass["score"]["events"].as_array().unwrap().iter().all(|e| e["staff"] == 2), "no treble staff exists");
    let rev_before = doc.revision();
    view("grand");
    assert_eq!(doc.revision(), rev_before, "the staff view is a read: no undo step");
    assert!(doc.call("staff_view", &json!({ "pattern": pid, "ch": ch, "layout": "alto" }), None).is_err());
    assert!(doc.call("staff_view", &json!({ "pattern": pid, "ch": 999_999 }), None).is_err());
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn errors_name_what_is_missing() {
    let d = tmp("errs");
    let (path, _) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    assert!(doc.call("musicxml_export", &json!({ "out": d.join("x.musicxml") }), None).is_err(), "a pattern is required");
    assert!(doc.call("musicxml_export", &json!({ "out": d.join("x.musicxml"), "pattern": 999_999 }), None).is_err());
    assert!(doc.call("musicxml_import", &json!({ "path": path, "into": { "pattern": 1 } }), None).is_err(), "into needs a channel");
    // a compressed archive refuses with the message that says what to do
    let bad = d.join("pack.musicxml");
    std::fs::write(&bad, b"PK\x03\x04 not really a zip").unwrap();
    let e = doc.call("musicxml_inspect", &json!({ "path": bad }), None).unwrap_err();
    assert!(e.contains(".mxl"), "{e}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn replacing_a_channel_clears_its_loop_and_its_loop_mode() {
    let d = tmp("loopclear");
    let (path, notes) = score_file(&d);
    let doc = Files.create("sketch").unwrap();
    let chans = call(&*doc, "channels", json!({}));
    let ch = chans.as_array().unwrap()[0]["id"].as_u64().unwrap();
    let project = |doc: &dyn wave_cli::Doc| {
        let c = call(doc, "context", json!({ "full": true }));
        if c["project"].is_object() {
            c["project"].clone()
        } else {
            c
        }
    };
    // give the destination channel an automatic beat loop on pattern 1
    let mut pat = project(&*doc)["patterns"][0].clone();
    pat["channelLoopModes"][ch.to_string()] = json!("beat");
    call(&*doc, "apply", json!({ "ops": [{ "op": "putPattern", "pattern": pat }] }));
    let seeded = project(&*doc)["patterns"][0]["channelLoopModes"].clone();
    assert!(seeded.as_object().map(|m| !m.is_empty()).unwrap_or(false), "the loop mode seeds: {seeded}");

    let r = call(&*doc, "musicxml_import", json!({ "path": path, "parts": [0], "into": { "pattern": 1, "ch": ch, "replace": true } }));
    assert_eq!(r["notes"], notes.len());
    // replace clears the loop AND its automatic mode: putPattern's fit would otherwise
    // re-derive the loop from the mode and the imported notes would sit unplayed
    let pat2 = project(&*doc)["patterns"][0].clone();
    assert!(
        pat2["channelLoopModes"].as_object().map(|m| m.is_empty()).unwrap_or(true),
        "the automatic mode goes: {}",
        pat2["channelLoopModes"]
    );
    assert!(
        pat2["channelLoops"].as_object().map(|m| !m.contains_key(ch.to_string().as_str())).unwrap_or(true),
        "the loop goes: {}",
        pat2["channelLoops"]
    );
    std::fs::remove_dir_all(&d).ok();
}

/// The pattern's notes as one `putPattern` write — the op the Score view's editor emits
/// (`putNotes`), used here to drive each editing gesture against the real engine.
fn put_notes(doc: &dyn wave_cli::Doc, pid: u64, notes: &[(u8, f32, f32)]) {
    let project = call(doc, "context", json!({ "full": true }));
    let project = if project["project"].is_object() { project["project"].clone() } else { project };
    let mut pat = project["patterns"].as_array().unwrap().iter().find(|p| p["id"].as_u64() == Some(pid)).unwrap().clone();
    pat["notes"] = json!(notes
        .iter()
        .map(|(p, step, len)| json!({ "ch": 8800u64, "step": step, "len": len, "p": p, "v": 0.9, "trig": false }))
        .collect::<Vec<_>>());
    call(doc, "apply", json!({ "ops": [{ "op": "putPattern", "pattern": pat }] }));
}

/// The notated pitches with their onsets, sorted — the shape the assertions read.
fn notated(v: &Value) -> Vec<(u8, f32)> {
    let mut got: Vec<(u8, f32)> =
        sounding(v).iter().map(|e| (e["midi"].as_u64().unwrap() as u8, e["onset"].as_f64().unwrap() as f32)).collect();
    got.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.0.cmp(&b.0)));
    got
}

#[test]
fn a_chosen_name_is_on_the_page_in_the_song_and_in_the_export() {
    let d = tmp("spelled");
    let doc = Files.create("empty").unwrap();
    let note = |step: f32, spell: i8| json!({ "ch": 8800, "step": step, "len": 4.0, "p": 61, "trig": false, "spell": spell });
    call(
        &*doc,
        "apply",
        json!({ "ops": [
        { "op": "putChannel", "channel": { "id": 8800, "name": "Keys", "kind": "keys", "color": "#e0a44a", "vol": 0.8, "pan": 0, "mute": false, "solo": false, "insert": null, "keys": { "instrument": "grand-piano", "dynamics": 100 }, "root": 60 } },
        { "op": "putPattern", "pattern": { "id": 8801, "name": "Names", "color": "#7c8cf8", "bar": 4.0, "len": 4.0, "minLen": 4.0, "notes": [note(0.0, -5), note(4.0, 7)] } },
        { "op": "putClips", "clips": [{ "id": 8802, "kind": "pat", "ref": 8801, "track": 0, "start": 0.0, "len": 4.0, "offset": 0.0, "muted": false, "gain": 0.0 }] }
    ] }),
    );
    let names = |v: &Value| -> Vec<(i64, i64)> {
        sounding(v).iter().map(|e| (e["step"].as_i64().unwrap(), e["alter"].as_i64().unwrap())).collect()
    };
    let chosen = vec![(1, -1), (0, 1)]; // D flat, then C sharp: the same key
    assert_eq!(names(&call(&*doc, "staff_view", json!({ "pattern": 8801, "ch": 8800, "layout": "treble" }))), chosen);
    assert_eq!(names(&call(&*doc, "song_score", json!({}))["parts"][0]), chosen);
    let out = d.join("names.musicxml");
    call(&*doc, "musicxml_export", json!({ "out": out, "pattern": 8801 }));
    let xml = std::fs::read_to_string(&out).unwrap();
    let steps: Vec<&str> = xml.split("<step>").skip(1).map(|x| &x[..1]).collect();
    assert_eq!(steps, ["D", "C"]);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn score_edits_re_notate_the_right_bars_notes_and_rests() {
    // The Score view's editing contract, end to end: every gesture is a putPattern of the
    // mutated notes, and the engine's re-notate must read them back in the right bars, with
    // the right values, rests filling the gaps and ties carrying a note across the barline.
    let doc = Files.create("empty").unwrap();
    call(
        &*doc,
        "apply",
        json!({ "ops": [
        { "op": "putChannel", "channel": { "id": 8800, "name": "Keys", "kind": "keys", "color": "#e0a44a", "vol": 0.8, "pan": 0, "mute": false, "solo": false, "insert": null, "keys": { "instrument": "grand-piano", "dynamics": 100 }, "root": 60 } },
        { "op": "putPattern", "pattern": { "id": 8801, "name": "Edits", "color": "#7c8cf8", "bar": 4.0, "len": 8.0, "minLen": 4.0, "notes": [] } }
    ] }),
    );
    let view = || call(&*doc, "staff_view", json!({ "pattern": 8801, "ch": 8800, "layout": "grand" }));
    let seed = [(60u8, 0.0f32, 4.0f32), (64, 4.0, 4.0), (67, 8.0, 4.0)];
    put_notes(&*doc, 8801, &seed);
    let v = view();
    assert_eq!(notated(&v), vec![(60, 0.0), (64, 4.0), (67, 8.0)], "the seed reads as written");
    assert_eq!(v["score"]["measures"].as_array().unwrap().len(), 1, "the fit holds the pattern at its content");

    // drag a notehead a degree up: same bar, new pitch, nothing else moves
    put_notes(&*doc, 8801, &[(60, 0.0, 4.0), (65, 4.0, 4.0), (67, 8.0, 4.0)]);
    assert_eq!(notated(&view()), vec![(60, 0.0), (65, 4.0), (67, 8.0)], "the diatonic move re-notates");

    // drag a notehead across the barline: it lands in bar 2 and a rest fills the gap
    put_notes(&*doc, 8801, &[(60, 0.0, 4.0), (65, 4.0, 4.0), (67, 16.0, 4.0)]);
    let v = view();
    assert_eq!(notated(&v), vec![(60, 0.0), (65, 4.0), (67, 16.0)], "the moved note keeps its pitch at the new onset");
    assert_eq!(v["score"]["measures"].as_array().unwrap().len(), 2, "the edit grows the score to two bars");
    for m in v["score"]["measures"].as_array().unwrap() {
        assert_eq!(m["units"], 192, "a bar keeps its time after edits");
    }
    // the move vacated beats 3-4 of bar 1: a half rest fills them on the treble staff, and
    // the silent bass staff takes its centered whole-bar rest
    let bar0_rests: Vec<(u8, u32)> = v["score"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["measure"].as_u64() == Some(0) && e["rest"].as_bool() == Some(true))
        .map(|e| (e["staff"].as_u64().unwrap() as u8, e["units"].as_u64().unwrap() as u32))
        .collect();
    assert_eq!(
        bar0_rests,
        vec![(1, 96), (2, 192)],
        "the vacated beats fill with a half rest; the empty bass takes the bar rest: {bar0_rests:?}"
    );

    // write a note on empty staff (a press on the staff) and delete it again
    put_notes(&*doc, 8801, &[(60, 0.0, 4.0), (65, 4.0, 4.0), (69, 20.0, 4.0), (67, 16.0, 4.0)]);
    assert_eq!(notated(&view()), vec![(60, 0.0), (65, 4.0), (67, 16.0), (69, 20.0)], "the created note reads");
    put_notes(&*doc, 8801, &[(60, 0.0, 4.0), (65, 4.0, 4.0), (67, 16.0, 4.0)]);

    // resize a note across the barline: the length survives as tied pieces
    put_notes(&*doc, 8801, &[(60, 0.0, 20.0), (65, 4.0, 4.0), (67, 16.0, 4.0)]);
    let v = view();
    let c4: Vec<(f32, u32, bool, bool)> = v["score"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["midi"].as_u64() == Some(60))
        .map(|e| {
            (
                e["onset"].as_f64().unwrap() as f32,
                e["units"].as_u64().unwrap() as u32,
                e["tieStart"].as_bool().unwrap(),
                e["tieStop"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(c4, vec![(0.0, 192, true, false), (16.0, 48, false, true)], "the dragged length ties across the barline: {c4:?}");
    assert_eq!(notated(&v).len(), 4, "the tie is one note read twice, the others untouched");

    std::fs::remove_dir_all(tmp("scoreedits")).ok();
}

#[test]
fn a_written_note_traces_back_past_muted_notes_and_loops() {
    let doc = Files.create("empty").unwrap();
    let note =
        |step: u32, p: u8, muted: bool| json!({ "ch": 8800, "step": step, "len": 4, "p": p, "v": 0.9, "trig": false, "muted": muted });
    call(
        &*doc,
        "apply",
        json!({ "ops": [
        { "op": "putChannel", "channel": { "id": 8800, "name": "Keys", "kind": "keys", "color": "#e0a44a", "vol": 0.8, "pan": 0, "mute": false, "solo": false, "insert": null, "keys": { "instrument": "grand-piano", "dynamics": 100 }, "root": 60 } },
        { "op": "putPattern", "pattern": { "id": 8801, "name": "Loop", "color": "#7c8cf8", "bar": 4.0, "len": 4.0, "minLen": 4.0,
          "channelLoops": { "8800": 8 }, "notes": [note(0, 72, true), note(4, 64, false), note(0, 60, false)] } }
    ] }),
    );
    let v = call(&*doc, "staff_view", json!({ "pattern": 8801, "ch": 8800 }));
    let stored: Vec<(u64, u64)> = sounding(&v)
        .iter()
        .map(|e| (e["midi"].as_u64().unwrap(), v["notes"][e["noteIx"].as_u64().unwrap() as usize].as_u64().unwrap()))
        .collect();
    assert_eq!(stored, [(60, 2), (64, 1), (60, 2), (64, 1)], "each repeat leads back to its cell's note");
}

#[test]
fn parts_without_a_name_are_called_part() {
    let part = |id: &str| {
        format!(
            r#"<part id="{id}"><measure number="1"><attributes><divisions>1</divisions></attributes><note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note></measure></part>"#
        )
    };
    let doc = format!(
        r#"<?xml version="1.0"?><score-partwise version="4.0"><part-list><score-part id="P1"><part-name></part-name></score-part><score-part id="P2"><part-name/></score-part></part-list>{}{}</score-partwise>"#,
        part("P1"),
        part("P2")
    );
    let d = std::env::temp_dir().join(format!("wave-xml-unnamed-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let path = d.join("unnamed.musicxml");
    std::fs::write(&path, doc).unwrap();
    let files = crate::headless::Files;
    let doc = wave_cli::Files::create(&files, "empty").unwrap();
    let info = doc.call("musicxml_inspect", &json!({ "path": path }), None).unwrap();
    assert_eq!(info["parts"][0]["name"], "Part");
    assert!(info["parts"][0].get("preview").is_none(), "only the import window asks for it");
    let drawn = doc.call("musicxml_inspect", &json!({ "path": path, "preview": true }), None).unwrap();
    assert_eq!(drawn["parts"][0]["preview"], json!([[0, 199, 60]]));
    doc.call("musicxml_import", &json!({ "path": path, "routeFree": true }), None).unwrap();
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let names: Vec<&str> = ctx["project"]["channels"].as_array().unwrap().iter().skip(4).map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Part", "Part 2"]);
    std::fs::remove_dir_all(&d).ok();
}

/// A trio in 3/4 for two staves' worth of piano, a treble and a bass instrument.
fn trio(d: &Path) -> (PathBuf, Vec<(&'static str, Vec<InNote>)>) {
    let parts = vec![
        ("Violin", vec![n(76, 0.0, 4.0), n(79, 4.0, 8.0), n(74, 12.0, 6.0), n(72, 18.0, 6.0)]),
        ("Piano", vec![n(72, 0.0, 12.0), n(41, 0.0, 12.0), n(74, 12.0, 12.0), n(43, 12.0, 12.0)]),
        // rests in the first bar: the parts still share their barlines
        ("Cello", vec![n(48, 12.0, 4.0), n(43, 16.0, 8.0)]),
    ];
    let scores: Vec<_> = parts.iter().map(|(_, notes)| notation::notate(notes, 3.0, 24.0, Some(0), 1)).collect();
    let out: Vec<_> =
        parts.iter().zip(&scores).map(|((name, _), score)| musicxml::OutPart { name, score, staff: None, program: None }).collect();
    let path = d.join("trio.musicxml");
    std::fs::write(&path, musicxml::write_parts(&out, Some("Trio"), Some(90.0))).unwrap();
    (path, parts)
}

/// A file's part: name, staves, measures and notes `(midi, start, len)`.
type PartRead = (String, u32, usize, Vec<(u8, u32, u32)>);

fn parts_of(path: &Path) -> Vec<PartRead> {
    let f = musicxml::parse(&std::fs::read(path).unwrap()).unwrap();
    f.parts
        .iter()
        .map(|p| {
            let raw: Vec<musicxml::XmlNote> = p.measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
            let staves = raw.iter().map(|n| n.staff).max().unwrap_or(1);
            let mut notes: Vec<_> =
                musicxml::join_ties(&raw).iter().filter(|n| !n.rest).map(|n| (n.midi.unwrap(), n.start, n.len)).collect();
            notes.sort_by_key(|x| (x.1, x.0));
            (p.name.clone(), staves, p.measures.len(), notes)
        })
        .collect()
}

#[test]
fn every_instrument_is_a_part_of_its_own_and_comes_back_as_it_went_out() {
    let d = tmp("parts");
    let (path, parts) = trio(&d);
    let doc = Files.create("empty").unwrap();
    let mut from = path;
    // import, export, and the same again with the exported file
    for round in ["once.musicxml", "twice.musicxml"] {
        let made = call(&*doc, "musicxml_import", json!({ "path": from }));
        let out = d.join(round);
        let r = call(&*doc, "musicxml_export", json!({ "out": out, "pattern": made["patternId"] }));
        assert_eq!((&r["parts"], &r["drums"], &r["measures"]), (&json!(3), &json!([]), &json!(2)), "{round}");
        let got = parts_of(&out);
        for ((name, notes), (got_name, staves, measures, got_notes)) in parts.iter().zip(&got) {
            // the second import finds the first one's channels: its names are numbered
            assert!(got_name.starts_with(name), "{round}: {got_name}");
            assert_eq!((*staves, *measures), (if *name == "Piano" { 2 } else { 1 }, 2), "{round}: {name}");
            let mut want: Vec<_> = notes.iter().map(|n| (n.midi, (n.step * 12.0) as u32, (n.len * 12.0) as u32)).collect();
            want.sort_by_key(|x| (x.1, x.0));
            assert_eq!(got_notes, &want, "{round}: {name}");
        }
        let f = musicxml::parse(&std::fs::read(&out).unwrap()).unwrap();
        assert!(f.parts.iter().flat_map(|p| &p.measures).all(|m| (m.num, m.den) == (3, 4)), "one meter for every part");
        from = out;
    }
    let xml = std::fs::read_to_string(&from).unwrap();
    assert_eq!(xml.matches("<per-minute>").count(), 1, "one tempo mark");
    assert_eq!(xml.matches("<staves>").count(), 1, "only the piano has two staves");
    assert_eq!(xml.matches("<sign>F</sign>").count(), 2, "the piano's left hand and the cello");
    assert!(xml.contains("<midi-program>1</midi-program>"), "a piano sounds as one");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn drums_are_left_out_and_named() {
    let d = tmp("drums");
    let (path, _) = score_file(&d);
    let doc = Files.create("empty").unwrap();
    let made = call(&*doc, "musicxml_import", json!({ "path": path }));
    let ctx = call(&*doc, "context", json!({ "full": true }));
    let kick = ctx["project"]["channels"].as_array().unwrap().iter().find(|c| c["name"] == "Kick").unwrap()["id"].clone();
    let with_kick = |doc: &dyn wave_cli::Doc, pid: &Value, keep: bool| {
        let ctx = call(doc, "context", json!({ "full": true }));
        let mut pat = ctx["project"]["patterns"].as_array().unwrap().iter().find(|p| &p["id"] == pid).unwrap().clone();
        let mut notes = if keep { pat["notes"].as_array().unwrap().clone() } else { vec![] };
        notes.push(json!({ "ch": kick, "step": 0, "len": 1 }));
        pat["notes"] = json!(notes);
        call(doc, "apply", json!({ "ops": [{ "op": "putPattern", "pattern": pat }] }));
    };
    let out = d.join("out.musicxml");
    with_kick(&*doc, &made["patternId"], true);
    let r = call(&*doc, "musicxml_export", json!({ "out": out, "pattern": made["patternId"] }));
    assert_eq!((&r["parts"], &r["drums"]), (&json!(1), &json!(["Kick"])));
    assert_eq!(parts_of(&out).iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["Piano"]);
    // nothing but drums: said, and no file written over
    std::fs::remove_file(&out).unwrap();
    with_kick(&*doc, &made["patternId"], false);
    let e = doc.call("musicxml_export", &json!({ "out": out, "pattern": made["patternId"] }), None).unwrap_err();
    assert!(e.contains("only drums (Kick)"), "{e}");
    assert!(!out.exists());
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn the_full_score_reads_every_instrument_on_the_same_measures() {
    let d = tmp("full");
    let (path, parts) = trio(&d);
    let doc = Files.create("empty").unwrap();
    let made = call(&*doc, "musicxml_import", json!({ "path": path }));
    let pid = &made["patternId"];
    let chans: Vec<Value> = call(&*doc, "context", json!({ "full": true }))["project"]["channels"].as_array().unwrap().clone();
    let kick = chans.iter().find(|c| c["name"] == "Kick").unwrap()["id"].clone();
    let v = call(&*doc, "full_score", json!({ "pattern": pid }));
    let got = v["parts"].as_array().unwrap();
    assert_eq!(got.iter().map(|p| &p["ch"]).collect::<Vec<_>>(), made["channelIds"].as_array().unwrap().iter().collect::<Vec<_>>());
    for (p, (name, notes)) in got.iter().zip(&parts) {
        assert_eq!(p["notes"].as_array().unwrap().len(), notes.len(), "{name}");
        let s = &p["score"];
        assert_eq!((&s["timeNum"], &s["timeDen"], &s["fifths"]), (&json!(3), &json!(4), &got[0]["score"]["fifths"]), "{name}");
        assert_eq!(s["measures"].as_array().unwrap().len(), 2, "{name}");
    }
    // an empty channel gets a staff when it is the one to write on; a drum never does
    let ops = json!({ "ops": [{ "op": "putChannel", "channel": { "id": 9901, "name": "Flute", "kind": "keys", "color": "#fff", "vol": 0.8, "pan": 0.0, "mute": false, "solo": false, "insert": null, "keys": { "instrument": "grand-piano", "dynamics": 100 }, "root": 60 } }] });
    call(&*doc, "apply", ops);
    let count = |ch: &Value| call(&*doc, "full_score", json!({ "pattern": pid, "ch": ch }))["parts"].as_array().unwrap().len();
    assert_eq!((count(&json!(9901)), count(&got[0]["ch"]), count(&kick)), (4, 3, 3));
    assert_eq!(v["drums"], json!([]));
    // a note that rings past the last bar line: every part gets the measure it ends in
    let mut pat = call(&*doc, "context", json!({ "full": true }))["project"]["patterns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| &p["id"] == pid)
        .unwrap()
        .clone();
    let last = got[2]["ch"].clone();
    pat["notes"].as_array_mut().unwrap().push(json!({ "ch": last, "step": 20, "len": 16, "p": 50, "trig": false }));
    call(&*doc, "apply", json!({ "ops": [{ "op": "putPattern", "pattern": pat }] }));
    let long = call(&*doc, "full_score", json!({ "pattern": pid }));
    let counts: Vec<usize> = long["parts"].as_array().unwrap().iter().map(|p| p["score"]["measures"].as_array().unwrap().len()).collect();
    assert!(counts.iter().all(|&c| c == counts[0] && c > 2), "{counts:?}");
    assert!(doc.call("full_score", &json!({ "pattern": 999_999 }), None).is_err());
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn the_song_score_writes_what_the_playlist_plays() {
    let doc = Files.create("empty").unwrap();
    let ctx = call(&*doc, "context", json!({ "full": true }));
    let tracks = ctx["project"]["tracks"].as_array().unwrap().clone();
    let kick = ctx["project"]["channels"].as_array().unwrap().iter().find(|c| c["name"] == "Kick").unwrap()["id"].clone();
    let keys = |id: u64, name: &str| json!({ "op": "putChannel", "channel": { "id": id, "name": name, "kind": "keys", "color": "#fff", "vol": 0.8, "pan": 0.0, "mute": false, "solo": false, "insert": null, "keys": { "instrument": "grand-piano", "dynamics": 100 }, "root": 60 } });
    let pat = |id: u64, notes: Value| json!({ "op": "putPattern", "pattern": { "id": id, "name": "P", "color": "#fff", "len": 4.0, "minLen": 4.0, "bar": 4.0, "notes": notes } });
    let clip = |id: u64, track: u32, start: f64, len: f64, offset: f64, pattern: u64, muted: bool| json!({ "id": id, "track": track, "start": start, "len": len, "offset": offset, "kind": "pat", "ref": pattern, "muted": muted, "gain": 0.0 });
    let mut silent = tracks[3].clone();
    silent["muted"] = json!(true);
    let ops = json!({ "ops": [
        keys(9901, "Flute"), keys(9902, "Cello"), keys(9903, "Unheard"),
        pat(9911, json!([{ "ch": 9901, "step": 0, "len": 4, "p": 72 }, { "ch": 9901, "step": 8, "len": 8, "p": 76 }])),
        pat(9912, json!([{ "ch": 9902, "step": 0, "len": 16, "p": 45 }, { "ch": kick, "step": 0, "len": 1 }])),
        pat(9913, json!([{ "ch": 9903, "step": 0, "len": 4, "p": 60 }])),
        { "op": "putTrack", "track": silent, "index": 3 },
        { "op": "putClips", "clips": [
            // twice over the flute's bar, the second time cut in its half note
            clip(9921, 0, 0.0, 7.0, 0.0, 9911, false),
            // from its third beat on
            clip(9922, 0, 8.0, 2.0, 2.0, 9911, false),
            clip(9923, 1, 4.0, 4.0, 0.0, 9912, false),
            clip(9924, 2, 0.0, 4.0, 0.0, 9913, true),
            clip(9925, 3, 0.0, 40.0, 0.0, 9913, false),
            // the same bar once more on another track: still one note each
            clip(9926, 2, 4.0, 4.0, 0.0, 9912, false),
        ] },
        // 4/4 said twice, then 3/4 from bar 3
        { "op": "setSigPoints", "points": [{ "beat": 0.0, "num": 4, "den": 4 }, { "beat": 4.0, "num": 4, "den": 4 }, { "beat": 8.0, "num": 3, "den": 4 }] },
    ] });
    call(&*doc, "apply", ops);
    let v = call(&*doc, "song_score", json!({}));
    let parts = v["parts"].as_array().unwrap();
    assert_eq!(parts.iter().map(|p| p["ch"].as_u64().unwrap()).collect::<Vec<_>>(), [9901, 9902]);
    assert_eq!(v["drums"], json!(["Kick"]));
    let struck = |p: &Value| -> Vec<(u64, f64)> {
        let events = p["score"]["events"].as_array().unwrap();
        events
            .iter()
            .filter(|e| e["rest"] == false && e["tieStop"] == false)
            .map(|e| (e["midi"].as_u64().unwrap(), e["onset"].as_f64().unwrap()))
            .collect()
    };
    assert_eq!(struck(&parts[0]), [(72, 0.0), (76, 8.0), (72, 16.0), (76, 24.0), (76, 32.0)]);
    assert_eq!(parts[0]["clips"], json!([9921, 9921, 9921, 9921, 9922]));
    assert_eq!(parts[0]["notes"], json!([0, 1, 0, 1, 1]));
    assert_eq!(struck(&parts[1]), [(45, 16.0)]);
    // the half note the clip cuts is a quarter
    let cut = parts[0]["score"]["events"].as_array().unwrap().iter().find(|e| e["onset"] == 24.0).unwrap();
    assert_eq!(cut["lenSteps"], 4.0);
    // the song ends with its last heard pattern, and only a real change of meter is written
    for p in parts {
        let times: Vec<Value> = p["score"]["measures"].as_array().unwrap().iter().map(|m| m["time"].clone()).collect();
        assert_eq!(times, [Value::Null, Value::Null, json!([3, 4])]);
    }
}

#[test]
fn an_empty_playlist_has_an_empty_song_score() {
    let doc = Files.create("empty").unwrap();
    assert_eq!(call(&*doc, "song_score", json!({})), json!({ "parts": [], "drums": [] }));
}

#[test]
fn a_meter_change_inside_a_bar_cuts_it_short() {
    let mut p = Project::empty();
    p.sig_points = vec![SigPoint { beat: 6.0, num: 6, den: 8 }];
    let got: Vec<_> = song_sections(&p, 11.0).iter().map(|s| (s.meter, s.bars, s.units)).collect();
    assert_eq!(got, [((4, 4), 1, 192), ((2, 4), 1, 96), ((6, 8), 2, 144)]);
}
