//! The video export's input boundaries: cover art is measured before its pixels are allocated,
//! and a real image decodes.

use std::path::{Path, PathBuf};

use super::read_cover;

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A real tiny PNG whose IHDR is rewritten to claim `width`×`height` — the file is structurally
/// valid (so the header read succeeds), but its pixels were never allocated, so a refusal must
/// happen on the header alone.
fn png_claiming(width: u32, height: u32) -> Vec<u8> {
    let mut png = {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(4, 2, image::Rgb([90, 140, 240])))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode");
        bytes
    };
    // the IHDR's data starts after the signature, the length and the type: 8 + 4 + 4 = 16
    png[16..20].copy_from_slice(&width.to_be_bytes());
    png[20..24].copy_from_slice(&height.to_be_bytes());
    let ihdr_crc_at = 16 + 13;
    let crc = crc32(&png[12..ihdr_crc_at]);
    png[ihdr_crc_at..ihdr_crc_at + 4].copy_from_slice(&crc.to_be_bytes());
    png
}

fn temp(name: &str, bytes: &[u8]) -> PathBuf {
    let p = std::env::temp_dir().join(format!("wave-video-cover-{}-{name}", std::process::id()));
    std::fs::write(&p, bytes).expect("write fixture");
    p
}

#[test]
fn an_oversized_cover_is_refused_on_its_header() {
    let p = temp("huge.png", &png_claiming(20_000, 10_000));
    let err = read_cover(&p).unwrap_err();
    assert!(err.contains("too large"), "{err}");
    assert!(err.contains("20000×10000"), "{err}");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn a_cover_within_the_limit_decodes() {
    let small = temp("small.png", &png_claiming(64, 64));
    // a header-only PNG is not decodable, but 64×64 passes the size gate: the error is a decode
    // error, not the size refusal
    let err = read_cover(&small).unwrap_err();
    assert!(!err.contains("too large"), "{err}");
    let _ = std::fs::remove_file(&small);

    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(4, 2, image::Rgb([90, 140, 240])))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode");
    let real = temp("real.png", &bytes);
    let art = read_cover(&real).expect("a real small cover decodes");
    assert_eq!((art.width, art.height), (4, 2));
    assert_eq!(art.rgba.len(), 4 * 2 * 4);
    let _ = std::fs::remove_file(&real);
}

#[test]
fn the_video_look_parses_with_defaults_and_truthful_errors() {
    use crate::actions::VideoLook;
    use serde_json::json;
    let look = VideoLook::parse(&json!({}), Path::new("Song.webm")).expect("all defaults");
    assert_eq!(look.container, wave_video::encode::Container::Webm);
    assert!(!look.portrait && !look.small);
    assert_eq!(look.fps, 30);
    assert_eq!(look.size(), (1920, 1080));
    // the output extension decides the container when the argument is absent
    let look = VideoLook::parse(&json!({ "portrait": true }), Path::new("Song.mp4")).expect("mp4 by extension");
    assert_eq!(look.container, wave_video::encode::Container::Mp4);
    assert_eq!(look.size(), (1080, 1920));
    let look = VideoLook::parse(
        &json!({ "resolution": 720, "portrait": true, "fps": 60, "accent": "emerald", "quality": "high" }),
        Path::new("v.webm"),
    )
    .expect("all set");
    assert!(look.small && look.fps == 60 && look.quality == wave_video::encode::Quality::High);
    assert_eq!(look.size(), (720, 1280));
    assert_eq!(look.accent, wave_video::render::Accent::Emerald);
    // the look: Horizon in project colours unless asked; the retired spectrum reads as Horizon
    let look = VideoLook::parse(&json!({}), Path::new("v.webm")).unwrap();
    assert_eq!(look.style, wave_video::scenes::Style::Horizon);
    assert!(look.project_colors);
    let look = VideoLook::parse(&json!({ "style": "stage", "colors": "accent" }), Path::new("v.webm")).unwrap();
    assert_eq!(look.style, wave_video::scenes::Style::Stage);
    assert!(!look.project_colors);
    assert_eq!(VideoLook::parse(&json!({ "style": "spectrum" }), Path::new("v.webm")).unwrap().style, wave_video::scenes::Style::Horizon);
    for (field, value) in [
        ("resolution", json!(1440)),
        ("fps", json!(24)),
        ("accent", json!("crimson")),
        ("quality", json!("tiny")),
        ("style", json!("lava")),
        ("colors", json!("rainbow")),
    ] {
        let err = VideoLook::parse(&json!({ field: value }), Path::new("v.webm")).unwrap_err();
        assert!(err.contains(&format!("`{field}`")), "{field}: {err}");
    }
}

#[test]
fn the_video_song_is_what_playback_hears() {
    use crate::actions::{video_song, Bounce};
    let mut p = wave_engine::demo::demo_project();
    let bounce = Bounce { from: 0.0, to: 32.0, tail: 0.0, rate: 48_000, wrap: false, auto_tail: false, pattern: None };
    let tap = || wave_engine::LevelTap::new(1600);
    let song = video_song(&p, &bounce, tap());
    let audible = p.clips.iter().filter(|c| !c.muted && c.len > 0.0 && c.kind != wave_engine::ClipKind::Auto).count();
    assert_eq!(song.clips.len(), audible);
    assert!(song.clips.windows(2).all(|w| w[0].start <= w[1].start), "sorted by start");
    assert_eq!(song.inserts.len(), p.inserts.len());
    assert_eq!(song.channels.len(), p.channels.len());
    assert!(song.bars() >= 1 && song.bar_starts.len() as i64 > song.bars());
    // a muted track leaves the map; a muted channel's notes leave every pattern
    let row = song.clips.iter().find(|c| c.pattern.is_some()).expect("a pattern clip").row;
    p.tracks[row as usize].muted = true;
    let ch = p.patterns.iter().flat_map(|x| &x.notes).next().expect("a note").ch;
    p.channels.iter_mut().find(|c| c.id == ch).unwrap().mute = true;
    let quiet = video_song(&p, &bounce, tap());
    assert!(quiet.clips.iter().all(|c| c.row != row));
    let ci = p.channels.iter().position(|c| c.id == ch).unwrap();
    assert!(quiet.patterns.iter().all(|x| x.notes.iter().all(|n| n.ch != ci)));
    // a pattern export is that one pattern on one row
    let pat = p.patterns[0].id;
    let one = video_song(&p, &Bounce { pattern: Some(pat), to: p.patterns[0].len, ..bounce }, tap());
    assert_eq!(one.clips.len(), 1);
    assert_eq!(one.clips[0].pattern, Some(0));
    assert!(one.markers.is_empty());
}

#[test]
fn a_solo_linked_to_a_lane_filters_only_the_pattern_video() {
    use crate::actions::{video_song, Bounce};
    let mut p = wave_engine::demo::demo_project();
    let song = Bounce { from: 0.0, to: 32.0, tail: 0.0, rate: 48_000, wrap: false, auto_tail: false, pattern: None };
    let tap = || wave_engine::LevelTap::new(1600);
    let pat = p.patterns.iter().position(|x| !x.notes.is_empty()).unwrap();
    let played = p.patterns[pat].notes[0].ch;
    let other = p.channels.iter().position(|c| c.id != played).unwrap();
    let before = video_song(&p, &song, tap()).patterns[pat].notes.len();
    p.channels[other].solo = true;
    p.tracks[0].solo = true;
    p.tracks[0].instrument_channel = Some(p.channels[other].id);
    assert_eq!(video_song(&p, &song, tap()).patterns[pat].notes.len(), before, "the lane already enforces the solo");
    let alone = video_song(&p, &Bounce { pattern: Some(p.patterns[pat].id), to: p.patterns[pat].len, ..song }, tap());
    assert!(alone.patterns[pat].notes.iter().all(|n| n.ch == other), "a pattern by itself has no lane to do it");
}

#[test]
fn the_video_follows_each_clip_and_channel_to_the_insert_it_plays_on() {
    use crate::actions::{video_song, Bounce};
    let mut p = wave_engine::demo::demo_project();
    let bounce = Bounce { from: 0.0, to: 64.0, tail: 0.0, rate: 48_000, wrap: false, auto_tail: false, pattern: None };
    let tap = || wave_engine::LevelTap::new(1600);
    // a pattern clip whose pattern plays two channels
    let (ci, pi, a, b) = p
        .clips
        .iter()
        .enumerate()
        .filter(|(_, c)| c.kind == wave_engine::ClipKind::Pat && !c.muted && c.len > 0.0)
        .find_map(|(ci, c)| {
            let pi = p.patterns.iter().position(|x| x.id == c.source)?;
            let mut chs: Vec<u64> = p.patterns[pi].notes.iter().map(|n| n.ch).collect();
            chs.dedup();
            chs.sort_unstable();
            chs.dedup();
            (chs.len() >= 2).then(|| (ci, pi, chs[0], chs[1]))
        })
        .expect("a pattern clip playing two channels");
    // its track plays into an insert that is muted; channel `a` is routed past it, `b` follows the track
    let row = p.clips[ci].track as usize;
    let (muted, own) = (p.inserts[1].id, p.inserts[2].id);
    p.tracks[row].insert = muted;
    p.inserts[1].muted = true;
    p.channels.iter_mut().find(|c| c.id == a).unwrap().insert = Some(own);
    p.channels.iter_mut().find(|c| c.id == b).unwrap().insert = None;
    let (ia, ib) = (p.channels.iter().position(|c| c.id == a).unwrap(), p.channels.iter().position(|c| c.id == b).unwrap());
    let song = video_song(&p, &bounce, tap());
    let clip = song
        .clips
        .iter()
        .find(|c| c.row == row as u32 && (c.start - p.clips[ci].start).abs() < 1e-9)
        .expect("the clip stays: a channel in it is still heard");
    let notes = &song.patterns[clip.pattern.unwrap()].notes;
    assert!(notes.iter().any(|n| n.ch == ia), "the channel routed past the muted track plays");
    assert!(notes.iter().all(|n| n.ch != ib), "the channel following the muted track is silent");
    // the pattern itself is untouched for clips on heard tracks
    assert!(song.patterns[pi].notes.iter().any(|n| n.ch == ib));
    // with the channel's own insert muted too, nothing of the clip is heard
    p.inserts[2].muted = true;
    let quiet = video_song(&p, &bounce, tap());
    assert!(!quiet.clips.iter().any(|c| c.row == row as u32 && (c.start - p.clips[ci].start).abs() < 1e-9));
    assert!(quiet.patterns.iter().all(|x| x.notes.iter().all(|n| n.ch != ia)));
}
