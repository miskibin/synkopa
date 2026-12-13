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
    for (field, value) in [("resolution", json!(1440)), ("fps", json!(24)), ("accent", json!("crimson")), ("quality", json!("tiny"))] {
        let err = VideoLook::parse(&json!({ field: value }), Path::new("v.webm")).unwrap_err();
        assert!(err.contains(&format!("`{field}`")), "{field}: {err}");
    }
}

#[test]
fn playlist_is_portrait_only_and_preserves_old_defaults() {
    use crate::actions::VideoLook;
    use serde_json::json;
    let out = Path::new("out.mp4");
    assert!(!VideoLook::parse(&json!({"portrait": true}), out).unwrap().playlist);
    assert!(VideoLook::parse(&json!({"portrait": true, "template": "playlist"}), out).unwrap().playlist);
    assert!(VideoLook::parse(&json!({"template": "playlist"}), out).unwrap_err().contains("9:16"));
    assert!(VideoLook::parse(&json!({"portrait": true, "template": "bogus"}), out).unwrap_err().contains("spectrum"));
}

#[test]
fn playlist_card_maps_clip_timing_to_the_selected_range() {
    use super::{video_project_card, Bounce};
    use wave_engine::model::TempoPoint;
    let mut p = wave_engine::Project::sketch();
    let clip = p.clips.iter_mut().find(|c| c.kind == wave_engine::model::ClipKind::Pat).expect("demo pattern");
    clip.start = 2.0;
    clip.len = 5.0;
    let keep = clip.id;
    p.clips.retain(|c| c.id == keep);
    p.bpm = 120.0;
    p.tempo_points = vec![TempoPoint { beat: 4.0, bpm: 60.0, ramp: false }];
    let bounce = Bounce { from: 3.0, to: 8.0, tail: 0.0, rate: 48000, wrap: false, auto_tail: false, pattern: None };
    let card = video_project_card(&p, Some("Night Drive.synkopa"), bounce);
    assert_eq!(card.title, "Night Drive");
    assert_eq!(card.duration, 4.5);
    assert_eq!(card.lanes[0].regions[0].start, 0.0);
    assert_eq!(card.lanes[0].regions[0].end, 3.5);
}
