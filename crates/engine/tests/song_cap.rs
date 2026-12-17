//! The song cap (`TOTAL_BEATS` = 16384 beats): content near the bound imports, plays and ends
//! the song — the song ends where its content ends, never at the constant, so a whole-song
//! export (whose range is the caller's `0..song_end()`) trims to the content — and points an
//! older build clamped to the former 2048 stay exactly where they are when the file reloads.

use std::path::PathBuf;
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wave-songcap-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 1 s stereo 220 Hz tone wav.
fn tone(name: &str) -> PathBuf {
    let wav = tmp(name).join("tone.wav");
    let x: Vec<f32> = (0..SR as usize)
        .flat_map(|i| {
            let s = 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin();
            [s, s]
        })
        .collect();
    sources::write_wav(&wav, &x, SR).unwrap();
    wav
}

/// A routed project with no effects (nothing adds sound of its own), an empty arrangement and
/// a plain 120 BPM (the routed default's 128 would fog every length math below).
fn clean() -> Project {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    p.bpm = 120.0;
    p.clips.clear();
    p
}

fn chan(p: &Project, name: &str) -> Id {
    p.channels.iter().find(|c| c.name == name).unwrap().id
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn left(x: &[f32]) -> Vec<f32> {
    x.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

fn pattern(id: Id, notes: Vec<Note>, len: f64) -> Pattern {
    Pattern {
        id,
        name: "Far".into(),
        color: "#4f8ef7".into(),
        len,
        min_len: len,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: std::collections::BTreeMap::new(),
        channel_rates: std::collections::BTreeMap::new(),
        channel_loop_modes: std::collections::BTreeMap::new(),
    }
}

fn clip(id: Id, track: u32, start: f64, len: f64, pat: Id) -> Clip {
    Clip {
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        id,
        track,
        start,
        len,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: pat,
        muted: false,
        gain: 0.0,
        fade_in: 0.0,
        fade_out: 0.0,
        pan: 0.0,
        norm: false,
        rev: false,
        tune: None,
        stretch: 1.0,
        resample: false,
        follow_tempo: false,
        pitch: 0.0,
        insert: None,
        root: 60,
        group: None,
    }
}

#[test]
fn an_import_near_the_cap_lands_and_the_song_ends_on_its_bar() {
    let e = Engine::new(clean(), Arc::new(NoPlugins));
    let wav = tone("import");
    let at = TOTAL_BEATS - 8.0;
    let (_, clips, errs) = e.import_audio(std::slice::from_ref(&wav), Some((2, at))).unwrap();
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(clips.len(), 1, "one clip placed");
    let p = e.project();
    assert_eq!(p.clips.len(), 1);
    let c = &p.clips[0];
    assert!((c.start - at).abs() < 1e-9, "the clip lands where it was dropped: {} vs {at}", c.start);
    assert!((c.len - 2.0).abs() < 1e-9, "a 1 s file is 2 beats at 120 BPM: {}", c.len);
    // the song ends on the bar the clip ends in (16378 - slack ends bar 4094, so 16380) —
    // content-driven, well short of the cap: this is the bound every export range rides on
    let end = p.song_end();
    assert!((end - 16380.0).abs() < 1e-9, "song_end {end}");
}

#[test]
fn a_far_audio_clip_sounds_when_its_window_is_rendered() {
    let e = Engine::new(clean(), Arc::new(NoPlugins));
    let wav = tone("far");
    let at = TOTAL_BEATS - 8.0;
    e.import_audio(std::slice::from_ref(&wav), Some((2, at))).unwrap();
    let end = e.project().song_end();
    // render just the content's window: a whole-song bounce is the caller's 0..song_end
    let out = e.render(at, end, 0.0, SR).unwrap();
    assert_eq!(out.len() % 2, 0);
    let secs = out.len() as f64 / 2.0 / f64::from(SR);
    assert!((secs - 2.0).abs() < 0.02, "the window is the content's length: {secs}s");
    assert!(left(&out).iter().any(|v| v.abs() > 0.05), "the far clip sounds");
}

#[test]
fn a_pattern_clip_at_the_far_end_plays_its_notes() {
    let mut p = clean();
    let k = chan(&p, "Kick");
    // a kick on every beat of the pattern's one bar, played at the cap's last bar
    let notes: Vec<Note> = (0..4).map(|i| Note::new(k, i as f32 * 4.0, 1.0, None)).collect();
    p.patterns = vec![pattern(1, notes, 4.0)];
    p.clips = vec![clip(1, 0, TOTAL_BEATS - 4.0, 4.0, 1)];
    let e = Engine::new(p, Arc::new(NoPlugins));
    assert_eq!(e.project().song_end(), TOTAL_BEATS, "the clip ends exactly on the cap's bar line");
    let out = e.render(TOTAL_BEATS - 4.0, TOTAL_BEATS, 0.0, SR).unwrap();
    assert!(rms(&out) > 0.01, "the far pattern clip plays: rms {}", rms(&out));
}

#[test]
fn tempo_points_past_the_former_cap_are_honored() {
    let mut p = clean();
    p.tempo_points.push(TempoPoint { beat: 10000.0, bpm: 240.0, ramp: false });
    let e = Engine::new(p, Arc::new(NoPlugins));
    // four beats before the point (120 BPM) take 2 s, four beats after it (240 BPM) take 1 s:
    // a point well past the former 2048 cap is in force
    let out = e.render(9996.0, 10000.0, 0.0, SR).unwrap();
    assert!((out.len() as f64 / 2.0 / f64::from(SR) - 2.0).abs() < 0.02, "{} frames", out.len());
    let out = e.render(10000.0, 10004.0, 0.0, SR).unwrap();
    assert!((out.len() as f64 / 2.0 / f64::from(SR) - 1.0).abs() < 0.02, "{} frames", out.len());
}

#[test]
fn points_at_the_former_cap_stay_put_when_a_project_reloads() {
    // a file saved by an older build (cap 2048) carries points clamped to that cap; raising
    // the cap must not relocate them
    let mut p = clean();
    p.tempo_points.push(TempoPoint { beat: 2048.0, bpm: 150.0, ramp: false });
    p.sig_points.push(SigPoint { beat: 2048.0, num: 7, den: 8 });
    let back = Project::from_json(serde_json::to_value(&p).unwrap()).unwrap();
    assert_eq!(back.tempo_points, p.tempo_points, "tempo point stays at 2048");
    assert_eq!(back.sig_points, p.sig_points, "signature point stays at 2048");
}
