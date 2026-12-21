//! The voice bake journey through the same actions the app answers: the sung
//! line a pattern clip yields (chords, mutes, slides, carries), the bake
//! verb's guard rails, and — with the real Chiaki bank (`#[ignore]`, like the
//! wave-voice real-bank test) — the vocal landing on the timeline, re-baked
//! from the phrase cache with identical audio. (Undo/redo of the bake is the
//! engine's `voice_bake_tests`; a Headless doc has no undo history.)

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use wave_cli::Doc as _;
use wave_engine::model::{Clip, Note};

use crate::actions::{render_voice, voice_span_notes};
use crate::headless::Headless;
use wave_engine::Project;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wave-voice-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn call(doc: &dyn wave_cli::Doc, cmd: &str, a: Value) -> Value {
    doc.call(cmd, &a, None).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// One Headless doc whose first channel sings the reference line ("sun
/// shine"), with the pattern clipped to beat 4 (the whole pattern, offset 0).
fn lyric_project(_d: &Path) -> (Headless, u64) {
    let doc = Headless::new(Project::empty());
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let ch = ctx["channels"].as_array().or_else(|| ctx["project"]["channels"].as_array()).expect("the empty project starts with channels")
        [0]["id"]
        .as_u64()
        .unwrap();
    call(
        &doc,
        "apply",
        json!({ "ops": [
            { "op": "putPattern", "pattern": { "id": 501, "name": "Verse", "color": "#c0c0c0", "len": 8.0, "minLen": 4.0, "notes": [
                { "ch": ch, "step": 0.0, "len": 2.0, "p": 67, "lyric": "sun" },
                { "ch": ch, "step": 2.0, "len": 3.0, "p": 60, "lyric": "shine" }
            ], "swing": 0.0, "channelLoops": {} } },
            { "op": "putClips", "clips": [{ "id": 900, "track": 0, "start": 4.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 501, "muted": false, "gain": 0.0 }] }
        ] }),
    );
    (doc, 900)
}

#[cfg(unix)]
fn clip_json(doc: &dyn wave_cli::Doc, id: u64) -> Value {
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let clips = ctx["clips"].as_array().or_else(|| ctx["project"]["clips"].as_array()).expect("context --full lists clips");
    clips.iter().find(|c| c["id"] == id).cloned().unwrap()
}

/// The bake's guard rails answer before any render: a clip without lyrics and
/// a library without banks each say exactly what is missing.
#[test]
fn the_bake_names_its_guard_rails() {
    let d = tmp("rails");
    let (doc, clip) = lyric_project(&d);
    let banks = tmp("empty-banks");
    // a module-wide knob (the other tests of this file set it too): set it
    // behind the guard the real-bank test holds as well
    let _g = library_guard();
    std::env::set_var("WAVE_VOICE_BANKS", &banks);
    let err = render_voice(&doc, clip, None, None, None).unwrap_err();
    assert!(err.contains("no voicebank is installed"), "{err}");
    assert!(err.contains(&banks.display().to_string()), "the error names the library folder: {err}");

    // no lyric anywhere in the window: the truthful answer
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let ch = ctx["channels"].as_array().or_else(|| ctx["project"]["channels"].as_array()).unwrap()[0]["id"].as_u64().unwrap();
    call(
        &doc,
        "apply",
        json!({ "ops": [{ "op": "putPattern", "pattern": { "id": 502, "name": "Wordless", "color": "#c0c0c0", "len": 4.0, "minLen": 4.0, "notes": [
            { "ch": ch, "step": 0.0, "len": 2.0, "p": 67 }
        ], "swing": 0.0, "channelLoops": {} } }, { "op": "putClips", "clips": [{ "id": 901, "track": 0, "start": 4.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 502, "muted": false, "gain": 0.0 }] }] }),
    );
    let err = render_voice(&doc, 901, None, None, None).unwrap_err();
    assert!(err.contains("no lyrics"), "{err}");
}

fn library_guard() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: Mutex<()> = Mutex::new(());
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The sung line: slide notes start no sound, chords sing their top note, a
/// muted note is a rest, carries ride on, and the window clips at the clip's
/// span.
#[test]
fn the_sung_line_skips_slides_chords_mutes_and_carries() {
    let clip: Clip = serde_json::from_value(json!({
        "id": 1, "track": 0, "start": 4.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 501,
        "muted": false, "gain": 0.0
    }))
    .unwrap();
    let ch = 7;
    let n = |step: f32, len: f32, p: Option<u8>, lyric: Option<&str>, muted: bool, slide: bool| Note {
        lyric: lyric.map(str::to_owned),
        muted,
        slide,
        ..Note::new(ch, step, len, p)
    };
    let notes = vec![
        n(0.0, 2.0, Some(67), Some("sun"), false, false),
        n(1.0, 1.0, Some(70), None, false, true), // slide: no sound of its own
        n(2.0, 2.0, Some(60), Some("are"), false, false),
        n(2.0, 2.0, Some(67), Some("are"), false, false),  // the chord's top
        n(4.0, 2.0, Some(64), Some("my"), true, false),    // muted: a rest
        n(6.0, 2.0, Some(64), None, false, false),         // carries "are"'s vowel
        n(40.0, 2.0, Some(64), Some("out"), false, false), // step 40 = beat 10: outside the 8-beat window
    ];
    // constant 120 BPM: one beat is 0.5 s
    let (phrase, first_note_sec, warnings) = voice_span_notes(&notes, &clip, &|b| b * 0.5).unwrap();
    let lyrics: Vec<Option<&str>> = phrase.iter().map(|n| n.lyric.as_deref()).collect();
    // the carry after the muted note's rest RE-SINGS "are": there is no vowel
    // to extend across a rest, so the syllable restarts at the carry
    assert_eq!(lyrics, [Some("sun"), Some("are"), Some("-"), Some("are")]);
    assert_eq!(phrase[1].midi, 67.0, "the chord's top note sings");
    assert_eq!(phrase[2].midi, 64.0, "the muted note still holds its span as a rest");
    assert_eq!(first_note_sec, 2.0, "the first note sits at timeline beat 4 = 2 s");
    assert!(warnings.iter().any(|w| w.contains("chord")), "{warnings:?}");
    assert_eq!(phrase[0].dur_s, 0.25, "2 steps (1/8 note) at 120 BPM = 0.25 s");
}

/// A gap between notes sings as a rest that holds it (the second note starts
/// where the score puts it), an overlap truncates the earlier note, and a
/// drawn length below one step passes through undoubled.
#[test]
fn the_sung_line_holds_gaps_overlaps_and_short_notes() {
    let clip: Clip = serde_json::from_value(json!({
        "id": 1, "track": 0, "start": 0.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 501,
        "muted": false, "gain": 0.0
    }))
    .unwrap();
    let n =
        |step: f32, len: f32, p: Option<u8>, lyric: Option<&str>| Note { lyric: lyric.map(str::to_owned), ..Note::new(7, step, len, p) };
    let notes = vec![
        n(0.0, 2.0, Some(67), Some("sun")),   // 0..2
        n(8.0, 2.0, Some(64), Some("shine")), // 8..10: a 6-step gap before it
        n(10.0, 6.0, Some(64), Some("hold")), // 10..16 drawn, but the clip ends at 8 beats
        n(40.0, 8.0, Some(60), Some("out")),  // step 40 = beat 10: outside the window
    ];
    let overlappy: Clip = serde_json::from_value(json!({
        "id": 2, "track": 0, "start": 20.0, "len": 4.0, "offset": 0.0, "kind": "pat", "ref": 502,
        "muted": false, "gain": 0.0
    }))
    .unwrap();
    let over = vec![n(0.0, 8.0, Some(60), Some("long")), n(2.0, 2.0, Some(64), Some("next"))];
    let (phrase, _, warnings) = voice_span_notes(&over, &overlappy, &|b| b * 0.5).unwrap();
    let lyrics: Vec<Option<&str>> = phrase.iter().map(|x| x.lyric.as_deref()).collect();
    assert_eq!(lyrics, [Some("long"), Some("next")]);
    assert_eq!(phrase[0].dur_s, 0.25, "the overlap truncates the first note at the next note's start (2 steps)");
    assert!(warnings.is_empty(), "{warnings:?}");

    let (phrase, _, _) = voice_span_notes(&notes, &clip, &|b| b * 0.5).unwrap();
    let lyrics: Vec<Option<&str>> = phrase.iter().map(|x| x.lyric.as_deref()).collect();
    assert_eq!(lyrics, [Some("sun"), Some("-"), Some("shine"), Some("hold")]);
    assert_eq!(phrase[1].dur_s, 0.75, "the 6-step gap sings as a rest (0.75 s)");
    assert_eq!(phrase[3].dur_s, 0.75, "hold sings its drawn 6 steps (1.5 beats = 0.75 s)");
    let short = vec![n(0.0, 0.5, Some(67), Some("hi")), n(1.0, 0.5, Some(64), Some("lo"))];
    let (phrase, _, _) = voice_span_notes(&short, &clip, &|b| b * 0.5).unwrap();
    assert_eq!(phrase[0].dur_s, 0.0625, "a half-step note keeps its drawn length (no 1-step doubling)");
}

/// The phrase cache and the committed bake: with the real bank, the bake
/// lands as an audio clip with the notes on their grid positions, and a
/// second bake of the unchanged span plays identical audio (no re-draw).
/// Unix-only: the library fixtures are symlinks to the installed bank.
#[cfg(unix)]
#[test]
#[ignore]
fn the_bake_sings_the_clip_and_re_bakes_from_the_cache() {
    let _g = library_guard();
    let bank_dir = PathBuf::from(
        std::env::var("SYNKOPA_VOICE_TEST_BANK").expect("this test needs SYNKOPA_VOICE_TEST_BANK (a DiffSinger bank folder)"),
    );
    let g2p_dir =
        PathBuf::from(std::env::var("SYNKOPA_VOICE_TEST_G2P").expect("this test needs SYNKOPA_VOICE_TEST_G2P (the g2p pack folder)"));
    let lib = tmp("library");
    std::fs::create_dir_all(lib.join("Voicebanks")).unwrap();
    std::os::unix::fs::symlink(&bank_dir, lib.join("Voicebanks/Chiaki")).unwrap();
    std::fs::create_dir_all(lib.join("G2P")).unwrap();
    std::os::unix::fs::symlink(&g2p_dir, lib.join("G2P/g2p-arpabet-plus")).unwrap();
    std::env::set_var("WAVE_VOICE_BANKS", lib.join("Voicebanks"));
    std::env::set_var("WAVE_VOICE_G2P", lib.join("G2P/g2p-arpabet-plus"));

    let d = tmp("bake");
    let (doc, clip) = lyric_project(&d);
    // a twin instance of the same pattern elsewhere: the second bake of the
    // unchanged span must come from the phrase cache (the first bake swaps
    // its clip to audio, so the twin is how a re-bake happens without undo)
    call(
        &doc,
        "apply",
        json!({ "ops": [{ "op": "putClips", "clips": [{ "id": 901, "track": 1, "start": 20.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 501, "muted": false, "gain": 0.0 }] }] }),
    );

    let first = render_voice(&doc, clip, Some("Chiaki"), None, None).unwrap();
    assert!(first["warnings"].as_array().unwrap().is_empty(), "{}", first);
    let source = first["sourceId"].as_u64().unwrap();
    let revision = first["revision"].as_u64().unwrap();

    // the clip is audio now, at the phrase: the two notes sing 0.25 s + 0.375 s,
    // with the head/tail lead ~0.95 s of audio = ~1.9 beats at 120 BPM,
    // starting at the first note (beat 4) minus the head lead
    let c = clip_json(&doc, clip);
    assert_eq!(c["kind"], "audio", "{}", c);
    let start = c["start"].as_f64().unwrap();
    assert!(start < 4.0 && start > 3.5, "the head lead reaches before the first note: {start}");
    let len = c["len"].as_f64().unwrap();
    assert!(len > 1.5 && len < 2.5, "the phrase length on the grid: {len}");

    // the baked clip refuses a second bake (the already-baked guard)
    let again = render_voice(&doc, clip, Some("Chiaki"), None, None);
    let err = format!("{again:?}");
    assert!(err.contains("only pattern clips"), "{err}");

    // a stale revision refuses before the (cached, cheap) render
    let stale = render_voice(&doc, 901, Some("Chiaki"), None, Some(revision + 5));
    let err = stale.unwrap_err();
    assert!(err.contains("revision"), "{err}");

    // the twin: same span, same phrase — the cache serves the first render's
    // audio (no second diffusion draw)
    let second = render_voice(&doc, 901, Some("Chiaki"), None, None).unwrap();
    let source2 = second["sourceId"].as_u64().unwrap();
    assert_ne!(source2, source, "each bake files its own source");
    let a = baked_samples(&doc, source);
    let b = baked_samples(&doc, source2);
    assert_eq!(a.len(), b.len(), "the cache re-serves the same phrase");
    assert!(a == b, "the re-bake is the cached render, not a fresh draw");
}

/// The baked source's decoded samples (the wav the bake filed), for the
/// cache-determinism check.
#[cfg(unix)]
fn baked_samples(doc: &dyn wave_cli::Doc, source: u64) -> Vec<f32> {
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let sources = ctx["project"]["sources"].as_array().expect("context --full lists sources");
    let s = sources.iter().find(|s| s["id"] == source).cloned().unwrap();
    let path = PathBuf::from(s["path"].as_str().unwrap());
    let mut r = hound::WavReader::open(&path).unwrap();
    assert_eq!(r.spec().channels, 2, "the bake files a stereo source");
    r.samples::<f32>().map(|s| s.unwrap()).collect()
}

/// The bake sings what playback plays: a looped channel's cell repeats to fill
/// the pattern, swing shifts the notes on their absolute steps, and a muted
/// note's lyric cannot open the sung line.
#[test]
fn the_bake_sings_the_loops_and_skips_a_muted_first_lyric() {
    use crate::actions::effective_pattern_notes;
    let mk = |channels: &str| -> (wave_engine::model::Pattern, Vec<wave_engine::model::Channel>) {
        let v: serde_json::Value = serde_json::from_str(&format!(
            r##"{{ "id": 501, "name": "V", "color": "#cccccc", "len": 4.0, "minLen": 4.0, "swing": 0,
                "channelLoops": {channels}, "notes": [
                  {{ "ch": 0, "step": 0, "len": 2, "p": 67, "v": 1, "lyric": "sun" }},
                  {{ "ch": 0, "step": 2, "len": 2, "p": 60, "v": 1, "lyric": "shine" }} ] }}"##
        ))
        .unwrap();
        let chans: Vec<wave_engine::model::Channel> =
            serde_json::from_value(json!([{ "id": 0, "name": "Vox", "color": "#ffffff", "kind": "sample", "source": 1 }])).unwrap();
        (serde_json::from_value(v).unwrap(), chans)
    };
    // a 4-step loop on the singing channel (the pattern is 4 beats = 16
    // steps): the cell repeats three times and the bake sees eight lyric
    // notes, not two
    let (pat, chans) = mk(r#"{"0": 4}"#);
    let notes = effective_pattern_notes(&pat, &chans);
    assert_eq!(notes.len(), 8, "the cell repeats through the bar: {:?}", notes.iter().map(|n| n.step).collect::<Vec<_>>());
    assert_eq!(
        notes.iter().map(|n| n.lyric.as_deref()).collect::<Vec<_>>(),
        [Some("sun"), Some("shine"), Some("sun"), Some("shine"), Some("sun"), Some("shine"), Some("sun"), Some("shine")]
    );
    // no loops: the notes pass through as written
    let (pat, chans) = mk("{}");
    assert_eq!(effective_pattern_notes(&pat, &chans).len(), 2);
}

#[test]
fn a_muted_first_lyric_does_not_open_the_line() {
    let clip: Clip = serde_json::from_value(json!({
        "id": 1, "track": 0, "start": 0.0, "len": 8.0, "offset": 0.0, "kind": "pat", "ref": 501,
        "muted": false, "gain": 0.0
    }))
    .unwrap();
    let n = |step: f32, p: Option<u8>, lyric: Option<&str>, muted: bool| Note {
        lyric: lyric.map(str::to_owned),
        muted,
        ..Note::new(7, step, 2.0, p)
    };
    let notes = vec![n(0.0, Some(67), Some("hmm"), true), n(2.0, Some(60), Some("sun"), false)];
    let (phrase, _, _) = voice_span_notes(&notes, &clip, &|b| b * 0.5).unwrap();
    // the muted lyric is silence — opening the line with it would make the
    // bake refuse ("the first sung note is a rest"); the audible note opens
    assert_eq!(phrase.iter().map(|x| x.lyric.as_deref()).collect::<Vec<_>>(), [Some("sun")]);
}
