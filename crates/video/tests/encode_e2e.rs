//! An end-to-end encode when an ffmpeg binary exists (skipped honestly where it does not —
//! the pure parts above run everywhere, this one needs the real encoder).

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use wave_video::analysis::analyze;
use wave_video::encode::Quality;
use wave_video::encode::{encode, write_wav, Container, Tags};
use wave_video::render::{Accent, FrameRenderer, VideoOptions};

const RATE: u32 = 48_000;

fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wave-video-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn webm_and_mp4_come_out_valid() {
    let Some(ffmpeg) = wave_video::ffmpeg::find_system() else {
        eprintln!("SKIPPED: no ffmpeg on the PATH; the encode step is only tested where ffmpeg exists");
        return;
    };
    let dir = scratch_dir();
    let opts = VideoOptions { width: 320, height: 180, fps: 30, accent: Accent::Mono };
    // half a second, fading in, so the visuals and the soundtrack both have content
    let mix: Vec<f32> = (0..RATE as usize / 2)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            let s = (0.5 * (std::f64::consts::TAU * 440.0 * t).sin() * t.min(1.0)) as f32;
            [s, s]
        })
        .collect();
    let renderer = FrameRenderer::new(&opts, analyze(&mix, RATE, opts.fps), None);
    for container in [Container::Webm, Container::Mp4] {
        let audio = dir.join("a.wav");
        let out = dir.join(format!("v.{}", container.ext()));
        write_wav(&mix, RATE, &audio).unwrap();
        let tags = Tags { title: Some("Nightdrive".into()), artist: Some("A. Musician".into()), license: Some("CC BY 4.0".into()) };
        encode(
            &ffmpeg,
            container,
            Quality::Balanced,
            &opts,
            &tags,
            &renderer,
            &audio,
            &out,
            &AtomicBool::new(false),
            &mut |done, total| {
                assert!(done <= total);
            },
        )
        .unwrap();
        let size = std::fs::metadata(&out).unwrap().len();
        assert!(size > 2_000, "{} came out at {size} bytes", container.ext());
        // ffprobe sits beside ffmpeg in a standard install; where it does, pin the streams
        let probe = ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
        if probe.is_file() {
            let probe = std::process::Command::new(&probe)
                .args(["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams"])
                .arg(&out)
                .output()
                .unwrap();
            let v: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
            let fmt_tags = &v["format"]["tags"];
            // the Matroska muxer stores tag names uppercase, the MP4 demuxer lowercase
            let pick = |a: &str, b: &str| fmt_tags[a].as_str().or_else(|| fmt_tags[b].as_str());
            assert_eq!(pick("title", "TITLE"), Some("Nightdrive"), "title tag in {}: {}", container.ext(), fmt_tags);
            assert_eq!(pick("artist", "ARTIST"), Some("A. Musician"), "artist tag in {}: {}", container.ext(), fmt_tags);
            let license = match container {
                Container::Webm => pick("license", "LICENSE"),
                Container::Mp4 => pick("comment", "COMMENT"),
            };
            assert_eq!(license, Some("CC BY 4.0"), "license tag in {}: {}", container.ext(), fmt_tags);
            let streams = v["streams"].as_array().unwrap();
            let codec = |kind: &str| {
                streams.iter().find(|s| s["codec_type"] == kind).unwrap_or_else(|| panic!("no {kind} stream")).as_object().unwrap()
                    ["codec_name"]
                    .as_str()
                    .unwrap()
                    .to_string()
            };
            let dur = v["format"]["duration"].as_str().unwrap().parse::<f64>().unwrap();
            assert!((dur - 0.5).abs() < 0.25, "{} duration {dur}", container.ext());
            match container {
                Container::Webm => {
                    assert_eq!(codec("video"), "vp9");
                    assert_eq!(codec("audio"), "opus");
                }
                Container::Mp4 => {
                    assert_eq!(codec("video"), "h264");
                    assert_eq!(codec("audio"), "aac");
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancel_during_the_final_mux_removes_the_file() {
    let Some(ffmpeg) = wave_video::ffmpeg::find_system() else {
        eprintln!("SKIPPED: no ffmpeg on the PATH");
        return;
    };
    let dir = scratch_dir();
    let opts = VideoOptions { width: 320, height: 180, fps: 30, accent: wave_video::render::Accent::Blue };
    let mix = vec![0.4f32; RATE as usize];
    let renderer = FrameRenderer::new(&opts, analyze(&mix, RATE, opts.fps), None);
    let audio = dir.join("c.wav");
    let out = dir.join("c.webm");
    write_wav(&mix, RATE, &audio).unwrap();
    // the cancel lands after the last frame was submitted: ffmpeg is still muxing, and the
    // export must kill it and remove the file instead of reporting success
    let cancel = AtomicBool::new(false);
    let r = encode(
        &ffmpeg,
        Container::Webm,
        wave_video::encode::Quality::Balanced,
        &opts,
        &Tags::default(),
        &renderer,
        &audio,
        &out,
        &cancel,
        &mut |done, total| {
            if done == total {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        },
    );
    assert_eq!(r.unwrap_err(), "cancelled");
    assert!(!out.exists(), "a cancelled export must not leave a file");
    let _ = std::fs::remove_file(&audio);
}

#[test]
fn playlist_short_encodes_portrait_h264_with_aac() {
    use wave_video::shorts::{Lane, ProjectCard, Region};
    let Some(ffmpeg) = wave_video::ffmpeg::find_system() else {
        eprintln!("SKIPPED: no ffmpeg on the PATH");
        return;
    };
    let dir = scratch_dir().with_extension("playlist");
    std::fs::create_dir_all(&dir).unwrap();
    let opts = VideoOptions { width: 720, height: 1280, fps: 30, accent: Accent::Amber };
    let audio = dir.join("mix.wav");
    let out = dir.join("playlist.mp4");
    let mix: Vec<f32> = (0..RATE as usize / 2)
        .flat_map(|i| {
            let x = 0.3 * (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin();
            [x, x]
        })
        .collect();
    let renderer = FrameRenderer::new(&opts, analyze(&mix, RATE, opts.fps), None).with_project_card(ProjectCard {
        title: "Night Drive".into(),
        creator: "Test artist".into(),
        duration: 0.5,
        lanes: vec![Lane { name: "Drums".into(), regions: vec![Region { start: 0.125, end: 0.5, color: [238, 159, 65] }] }],
    });
    write_wav(&mix, RATE, &audio).unwrap();
    encode(
        &ffmpeg,
        Container::Mp4,
        Quality::Balanced,
        &opts,
        &Tags::default(),
        &renderer,
        &audio,
        &out,
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    let probe = ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    if probe.is_file() {
        let raw = std::process::Command::new(probe).args(["-v", "error", "-show_streams", "-of", "json"]).arg(&out).output().unwrap();
        assert!(raw.status.success());
        let meta: serde_json::Value = serde_json::from_slice(&raw.stdout).unwrap();
        let streams = meta["streams"].as_array().unwrap();
        assert!(streams.iter().any(|s| s["codec_name"] == "h264" && s["width"] == 720 && s["height"] == 1280));
        assert!(streams.iter().any(|s| s["codec_name"] == "aac" && s["channels"] == 2));
    }
    assert!(std::fs::metadata(&out).unwrap().len() > 2_000);
    let _ = std::fs::remove_dir_all(&dir);
}
