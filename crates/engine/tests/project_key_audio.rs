//! The song key heard in the audio clips follows a clip's transposition.

use std::path::PathBuf;
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 44_100;

/// Eight seconds of A minor: i–iv–v–i chords, two seconds each.
fn a_minor(path: &PathBuf) {
    let chords: [&[f32]; 4] =
        [&[220.0, 261.63, 329.63], &[146.83, 220.0, 293.66, 349.23], &[164.81, 246.94, 329.63, 415.30], &[220.0, 261.63, 329.63, 440.0]];
    let spec = hound::WavSpec { channels: 1, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for (c, ch) in chords.iter().enumerate() {
        for i in 0..SR as usize * 2 {
            let t = (c * SR as usize * 2 + i) as f32 / SR as f32;
            let env = (1.0 - (i as f32 / (SR as f32 * 2.0))).max(0.2);
            w.write_sample(ch.iter().map(|f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * 0.15 * env).unwrap();
        }
    }
    w.finalize().unwrap();
}

#[test]
fn a_transposed_clip_is_heard_in_its_new_key() {
    let dir = std::env::temp_dir().join(format!("wave-projkey-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("chords.wav");
    a_minor(&wav);
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (_, clips, _) = e.import_audio(&[wav], Some((0, 0.0))).unwrap();
    let k = e.project_key();
    assert_eq!(k.suggestion.map(|s| (s.root, s.minor)), Some((9, true)), "{k:?}");
    assert_eq!(k.audio_clips, 1);
    // up two semitones: the clip plays B minor now
    let mut p = e.project();
    p.clips.iter_mut().find(|c| c.id == clips[0]).unwrap().pitch = 2.0;
    e.set_project(p, None, None).unwrap();
    let k = e.project_key();
    assert_eq!(k.suggestion.map(|s| (s.root, s.minor)), Some((11, true)), "{k:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two seconds of A minor, then six of a loud F♯ major chord.
fn a_minor_then_f_sharp(path: &PathBuf) {
    let spec = hound::WavSpec { channels: 1, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..SR as usize * 8 {
        let t = i as f32 / SR as f32;
        let (ch, amp): (&[f32], f32) =
            if t < 2.0 { (&[220.0, 261.63, 329.63, 110.0], 0.15) } else { (&[185.0, 233.08, 277.18, 369.99], 0.25) };
        w.write_sample(ch.iter().map(|f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * amp).unwrap();
    }
    w.finalize().unwrap();
}

#[test]
fn a_warped_clip_is_heard_where_its_markers_put_it() {
    let dir = std::env::temp_dir().join(format!("wave-projkey-warp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("two-keys.wav");
    a_minor_then_f_sharp(&wav);
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (_, clips, _) = e.import_audio(&[wav], Some((0, 0.0))).unwrap();
    // the clip shows its first 4 s (8 beats at 120); a marker stretches the source's first 2 s
    // (the A minor) over all of them, so the F♯ after it is never heard
    let mut p = e.project();
    p.bpm = 120.0;
    let c = p.clips.iter_mut().find(|c| c.id == clips[0]).unwrap();
    c.len = 8.0;
    c.offset = 0.0;
    c.stretch = 1.0;
    c.warp = vec![WarpPoint { at: 2.0, to: 4.0 }];
    e.set_project(p, None, None).unwrap();
    assert_eq!(e.project().clips[0].warp.len(), 1, "the marker is kept");
    let k = e.project_key();
    assert_eq!(k.key.as_ref().map(|s| (s.root, s.minor)), Some((9, true)), "{k:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A library loop written to `dir` under `name`, imported at `at` beats; returns its clip id.
fn import_lib(e: &Engine, dir: &std::path::Path, file: &str, name: &str, at: f64) -> Id {
    let f = factory::file(file).unwrap_or_else(|| panic!("{file} is in the library"));
    let path = dir.join(name);
    std::fs::write(&path, f.bytes).unwrap();
    let (_, clips, _) = e.import_audio(&[path], Some((0, at))).unwrap();
    clips[0]
}

/// The Pluck Eerie loop (A minor) with 808s and claps on other tracks, as a beat is built:
/// it used to read as F major, its relative's neighbour, from the audio alone.
#[test]
fn a_minor_pluck_loop_under_a_beat_is_heard_in_a_minor() {
    let dir = std::env::temp_dir().join(format!("wave-projkey-pluck-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    // a name that states no key: the audio alone must tell
    import_lib(&e, &dir, "loop-pluck-eerie-140-amin.ogg", "pluck.ogg", 0.0);
    for (i, f) in ["kick-808.flac", "bass-808.flac", "clap-808.flac"].iter().enumerate() {
        for b in 0..4 {
            import_lib(&e, &dir, f, &format!("hit{i}{b}.flac"), b as f64 * 2.0 + i as f64 * 0.5);
        }
    }
    let k = e.project_key();
    assert_eq!(k.key.as_ref().map(|s| (s.root, s.minor)), Some((9, true)), "{k:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A loop whose file name states its key is taken at its word, even when its notes alone
/// would fit the relative major as well (here C major chords, named A minor).
#[test]
fn the_key_a_file_name_states_wins_over_an_ambiguous_ear() {
    let dir = std::env::temp_dir().join(format!("wave-projkey-named-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("Keys Loop 120 Am.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    // C – F – G – C, two seconds each
    let chords: [&[f32]; 4] = [
        &[130.81, 261.63, 329.63, 392.0],
        &[174.61, 261.63, 349.23, 440.0],
        &[196.0, 246.94, 293.66, 392.0],
        &[130.81, 261.63, 329.63, 392.0],
    ];
    for (c, ch) in chords.iter().enumerate() {
        for i in 0..SR as usize * 2 {
            let t = (c * SR as usize * 2 + i) as f32 / SR as f32;
            w.write_sample(ch.iter().map(|f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * 0.12).unwrap();
        }
    }
    w.finalize().unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (_, clips, _) = e.import_audio(std::slice::from_ref(&wav), Some((0, 0.0))).unwrap();
    let k = e.project_key();
    assert_eq!(k.key.as_ref().map(|s| (s.root, s.minor)), Some((9, true)), "{k:?}");
    let clip = e.music_analysis(Some(clips[0]), None).unwrap().key.unwrap();
    assert_eq!((clip.root, clip.minor), (9, true));
    // the pitch classes shown are still the ones heard (C major's, no G♯)
    assert!(clip.chroma[0] > 0.5 && clip.chroma[8] < 0.2, "{:?}", clip.chroma);
    // transposed up two semitones, it plays B minor
    let mut p = e.project();
    p.clips.iter_mut().find(|c| c.id == clips[0]).unwrap().pitch = 2.0;
    e.set_project(p, None, None).unwrap();
    assert_eq!(e.project_key().key.map(|s| (s.root, s.minor)), Some((11, true)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_name_the_audio_contradicts_is_not_trusted() {
    // a render of "Keys Loop 120 Am" two semitones up keeps the name but plays D – G – A – D
    let dir = std::env::temp_dir().join(format!("wave-projkey-stale-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("Keys Loop 120 Am (in place).wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    let up = 2f32.powf(2.0 / 12.0);
    let chords: [&[f32]; 4] = [
        &[130.81, 261.63, 329.63, 392.0],
        &[174.61, 261.63, 349.23, 440.0],
        &[196.0, 246.94, 293.66, 392.0],
        &[130.81, 261.63, 329.63, 392.0],
    ];
    for (c, ch) in chords.iter().enumerate() {
        for i in 0..SR as usize * 2 {
            let t = (c * SR as usize * 2 + i) as f32 / SR as f32;
            w.write_sample(ch.iter().map(|f| (std::f32::consts::TAU * f * up * t).sin()).sum::<f32>() * 0.12).unwrap();
        }
    }
    w.finalize().unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (_, clips, _) = e.import_audio(std::slice::from_ref(&wav), Some((0, 0.0))).unwrap();
    let heard = |k: Option<(u8, bool)>| matches!(k, Some((2, false)) | Some((11, true)));
    let k = e.project_key().key.map(|s| (s.root, s.minor));
    assert!(heard(k), "{k:?}");
    let clip = e.music_analysis(Some(clips[0]), None).unwrap().key.map(|k| (k.root, k.minor));
    assert!(heard(clip), "{clip:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
