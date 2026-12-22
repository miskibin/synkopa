//! The scenes: every style draws something of the song on top of its background, moves with
//! the music, stays still in silence and is a pure function of the frame (deterministic, and a
//! frame drawn on its own equals the same frame drawn in sequence).
//! `WAVE_SCENE_PNG=<dir> cargo test -p wave-video --test scenes` writes a frame per style to look at.

use wave_video::analysis::analyze;
use wave_video::render::{Accent, FrameRenderer, VideoOptions};
use wave_video::scenes::Style;
use wave_video::song::{Levels, Song, SongChannel, SongClip, SongInsert, SongNote, SongPattern};

const RATE: u32 = 48_000;
const FPS: u32 = 30;
const BPM: f64 = 120.0;
const SECONDS: f64 = 4.0;

/// Kick on every beat and a held chord: loud on beats, near-silent between them.
fn mix() -> Vec<f32> {
    let n = (SECONDS * f64::from(RATE)) as usize;
    (0..n)
        .flat_map(|i| {
            let t = i as f64 / f64::from(RATE);
            let beat = (t * BPM / 60.0).fract();
            let kick = (std::f64::consts::TAU * 55.0 * t).sin() * (1.0 - beat * 6.0).max(0.0);
            let pad = 0.12 * ((std::f64::consts::TAU * 220.0 * t).sin() + (std::f64::consts::TAU * 330.0 * t).sin());
            let s = (0.6 * kick + pad) as f32;
            [s, s]
        })
        .collect()
}

fn note(ch: usize, step: f32, len: f32, key: u8) -> SongNote {
    SongNote { ch, step, len, key, vel: 0.8 }
}

/// Eight bars (insert 0 is the master, as in a project): drums all through, a chord pattern from bar 1, a lead from bar 3, two markers.
fn song(frames: usize) -> Song {
    let inserts = [
        ("Master", [0x8a, 0x90, 0x9a], 0.0),
        ("Drums", [0xe0, 0x6c, 0x4a], 0.0),
        ("Keys", [0x4a, 0x9e, 0xe0], -0.4),
        ("Lead", [0x9a, 0x6c, 0xe0], 0.35),
        ("Bass", [0x4a, 0xc0, 0x8a], 0.0),
    ];
    let drums = SongPattern { len: 4.0, notes: (0..4).map(|b| note(0, b as f32 * 4.0, 1.0, 60)).collect() };
    let chords = SongPattern {
        len: 8.0,
        notes: [57u8, 60, 64, 53, 57, 60].iter().enumerate().map(|(i, &k)| note(1, if i < 3 { 0.0 } else { 16.0 }, 16.0, k)).collect(),
    };
    let lead =
        SongPattern { len: 4.0, notes: [69u8, 72, 76, 74].iter().enumerate().map(|(i, &k)| note(2, i as f32 * 4.0, 3.0, k)).collect() };
    let clip = |row: u32, start: f64, end: f64, insert: usize, pattern: usize| SongClip {
        row,
        start,
        end,
        offset: 0.0,
        color: inserts[insert].1,
        insert: Some(insert),
        pattern: Some(pattern),
    };
    let n = inserts.len();
    let (mut peak, mut rms, mut beats) = (vec![0f32; frames * n], vec![0f32; frames * n], vec![]);
    for f in 0..frames {
        let beat = (f + 1) as f64 / f64::from(FPS) * BPM / 60.0;
        beats.push(beat);
        let hit = (1.0 - beat.fract() * 4.0).max(0.0) as f32;
        let row = [0.7, 0.9 * hit, 0.35, if beat >= 8.0 { 0.5 } else { 0.0 }, 0.4 * hit];
        for (i, v) in row.into_iter().enumerate() {
            peak[f * n + i] = v;
            rms[f * n + i] = v * 0.5;
        }
    }
    Song {
        title: "Night Drive".into(),
        bpm: BPM,
        key_name: "A minor".into(),
        key: Some((9, 0b1011_0101_1010_1101)),
        from: 0.0,
        len: 32.0,
        tracks: 4,
        clips: vec![clip(0, 0.0, 32.0, 1, 0), clip(1, 0.0, 32.0, 2, 1), clip(2, 8.0, 24.0, 3, 2), clip(3, 16.0, 32.0, 4, 0)],
        patterns: vec![drums, chords, lead],
        channels: vec![
            SongChannel { name: "Kick".into(), color: inserts[1].1, pitched: false },
            SongChannel { name: "Bass".into(), color: inserts[2].1, pitched: true },
            SongChannel { name: "Keys".into(), color: inserts[3].1, pitched: true },
        ],
        markers: vec![(0.0, "Intro".into()), (16.0, "Drop".into())],
        bar_starts: (0..=8).map(|b| f64::from(b) * 4.0).collect(),
        inserts: inserts.iter().map(|&(name, color, pan)| SongInsert { name: name.into(), color, pan, width: 1.0, muted: false }).collect(),
        levels: Levels { inserts: n, beats, peak, rms },
    }
}

fn opts(style: Style, w: u32, h: u32) -> VideoOptions {
    VideoOptions { width: w, height: h, fps: FPS, accent: Accent::Blue, style, project_colors: true }
}

fn renderer(o: &VideoOptions) -> FrameRenderer {
    let analysis = analyze(&mix(), RATE, FPS);
    let frames = analysis.frames;
    FrameRenderer::new(o, analysis, None, Some(song(frames)))
}

fn frame(r: &FrameRenderer, o: &VideoOptions, f: usize) -> tiny_skia::Pixmap {
    let mut pix = tiny_skia::Pixmap::new(o.width, o.height).unwrap();
    r.draw(f, &mut pix);
    pix
}

const SCENES: [Style; 8] = Style::ALL;

#[test]
fn every_scene_draws_the_song_and_moves_with_it() {
    let mut seen: Vec<Vec<u8>> = vec![];
    for style in SCENES {
        let o = opts(style, 320, 180);
        let r = renderer(&o);
        // on a kick (frame 60 = beat 4) and between kicks
        let (on, off) = (frame(&r, &o, 60), frame(&r, &o, 67));
        assert_ne!(on.data(), off.data(), "{style:?} does not move with the music");
        assert!(!seen.iter().any(|s| s == on.data()), "{style:?} draws the same as another style");
        seen.push(on.data().to_vec());
        // deterministic: a fresh renderer draws the frame byte-for-byte the same
        assert_eq!(frame(&renderer(&o), &o, 60).data(), on.data(), "{style:?} is not deterministic");
    }
}

#[test]
fn scenes_fit_portrait_and_tiny_canvases() {
    for style in SCENES {
        for (w, h) in [(180, 320), (64, 36), (1080, 1920)] {
            let o = opts(style, w, h);
            let r = renderer(&o);
            for f in [0, 45, 119, 10_000] {
                frame(&r, &o, f);
            }
        }
    }
}

#[test]
fn a_song_scene_without_a_song_draws_horizon() {
    let spectrum = opts(Style::Horizon, 320, 180);
    let keys = opts(Style::Keys, 320, 180);
    let analysis = || analyze(&mix(), RATE, FPS);
    let a = frame(&FrameRenderer::new(&spectrum, analysis(), None, None), &spectrum, 30);
    let b = frame(&FrameRenderer::new(&keys, analysis(), None, None), &keys, 30);
    assert_eq!(a.data(), b.data());
}

#[test]
fn accent_colours_replace_the_project_colours() {
    let o = opts(Style::Stage, 320, 180);
    let mono = VideoOptions { project_colors: false, ..opts(Style::Stage, 320, 180) };
    assert_ne!(frame(&renderer(&o), &o, 60).data(), frame(&renderer(&mono), &mono, 60).data());
}

#[test]
fn a_song_with_nothing_in_it_still_renders() {
    let analysis = analyze(&mix(), RATE, FPS);
    for style in SCENES {
        let o = opts(style, 320, 180);
        let r = FrameRenderer::new(&o, analysis.clone(), None, Some(Song { bpm: BPM, ..Song::default() }));
        frame(&r, &o, 30);
    }
}

#[test]
fn notes_at_the_top_and_bottom_of_midi_draw_on_the_keyboard() {
    let analysis = analyze(&mix(), RATE, FPS);
    let frames = analysis.frames;
    for keys in [[120u8, 127], [0, 7], [0, 127]] {
        let mut s = song(frames);
        s.patterns[2].notes = keys.iter().enumerate().map(|(i, &k)| note(2, i as f32 * 4.0, 3.0, k)).collect();
        s.patterns[1].notes.clear();
        for (w, h) in [(320, 180), (180, 320), (1920, 1080)] {
            let o = opts(Style::Keys, w, h);
            let r = FrameRenderer::new(&o, analysis.clone(), None, Some(s.clone()));
            frame(&r, &o, 140);
        }
    }
}

#[test]
fn write_frames_for_review() {
    let Ok(dir) = std::env::var("WAVE_SCENE_PNG") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    for style in SCENES {
        for (tag, w, h) in [("land", 1280, 720), ("port", 720, 1280)] {
            let o = opts(style, w, h);
            let r = renderer(&o);
            let t = std::time::Instant::now();
            let pix = frame(&r, &o, 100);
            eprintln!("{} {tag}: {:?}/frame", style.name(), t.elapsed());
            std::fs::write(format!("{dir}/{}-{tag}.png", style.name()), pix.encode_png().unwrap()).unwrap();
        }
    }
}

#[test]
fn the_retired_spectrum_name_reads_as_horizon() {
    assert_eq!(Style::from_name("spectrum"), Some(Style::Horizon));
    assert_eq!(Style::from_name("horizon"), Some(Style::Horizon));
    for s in Style::ALL {
        assert_eq!(Style::from_name(s.name()), Some(s));
    }
}

#[test]
fn horizon_is_still_in_silence_and_breathes_with_the_mix() {
    let o = opts(Style::Horizon, 320, 180);
    let silent = vec![0f32; 2 * RATE as usize * 2];
    let r = FrameRenderer::new(&o, analyze(&silent, RATE, FPS), None, None);
    // without a song, no readout; in silence frames differ only by the progress line
    let (a, b) = (frame(&r, &o, 10), frame(&r, &o, 40));
    let rows = |p: &tiny_skia::Pixmap| p.data()[..(p.width() * (p.height() - 4) * 4) as usize].to_vec();
    assert_eq!(rows(&a), rows(&b));
    let loud = renderer(&o);
    assert_ne!(rows(&frame(&loud, &o, 60)), rows(&a));
}

#[test]
fn train_works_without_song_metadata_and_reacts_to_audio() {
    let o = opts(Style::Train, 320, 180);
    let mix = mix();
    let loud = FrameRenderer::new(&o, analyze(&mix, RATE, FPS), None, None);
    let quiet = FrameRenderer::new(&o, analyze(&vec![0.; mix.len()], RATE, FPS), None, None);
    assert_ne!(frame(&loud, &o, 0).data(), frame(&quiet, &o, 0).data());
}

#[test]
fn lighthouse_flashes_on_the_downbeat() {
    let o = opts(Style::Lighthouse, 320, 180);
    let r = renderer(&o);
    // the sky above the lamp: 120 BPM at 30 fps is 60 frames a bar
    let sky = |f: usize| {
        let pix = frame(&r, &o, f);
        (0..30).flat_map(|y| (210..276).map(move |x| (x, y))).map(|(x, y)| u32::from(pix.pixel(x, y).unwrap().red())).sum::<u32>()
    };
    for down in [60, 120] {
        assert!(sky(down) > sky(down - 30) * 5 / 4, "no flash at frame {down}: {} vs {}", sky(down), sky(down - 30));
    }
}
