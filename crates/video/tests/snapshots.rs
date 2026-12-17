//! Frame snapshots: the renderer's output is a pure function of the mixdown, so a committed PNG
//! per interesting frame pins the visuals byte-exactly. `WAVE_UPDATE_SNAPSHOTS=1 cargo test`
//! re-records them after an intentional look change.

use wave_video::analysis::analyze;
use wave_video::render::{Accent, CoverArt, FrameRenderer, VideoOptions};

const RATE: u32 = 48_000;

/// A two-second mix: a swelling bass with harmonics, a bright ping every second and a noise
/// floor, so quiet, loud and mid frames differ and most spectrum bands carry some energy.
fn mix() -> Vec<f32> {
    let mut state = 0x12345678u32;
    let mut noise = move || {
        // xorshift: a deterministic stand-in for room tone
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32 - 0.5) * 0.04
    };
    (0..2 * RATE as usize)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            // one beat a second: near-silent between hits, so dynamics reach the visuals
            let swell = (t * std::f64::consts::PI).sin().powi(3);
            let tone = |f: f64, a: f64| a * swell * (std::f64::consts::TAU * f * t).sin();
            let bass = tone(110.0, 0.4) + tone(220.0, 0.15) + tone(330.0, 0.07);
            let ping = if t.fract() < 0.08 {
                (0.5 * (std::f64::consts::TAU * 2_000.0 * t).sin() * (1.0 - t.fract() / 0.08).powi(2)) as f32
            } else {
                0.0
            };
            let air = noise();
            let s = bass as f32 + ping + air;
            [s, s]
        })
        .collect()
}

/// A 96×96 gradient with a bright corner, standing in for decoded cover art.
fn cover() -> CoverArt {
    let (w, h) = (96u32, 96u32);
    let rgba = (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                let (r, g, b) = ((x * 255 / w) as u8, (y * 255 / h) as u8, 180u8);
                let hot = x < 12 && y < 12;
                [if hot { 255 } else { r }, g, b, 255u8]
            })
        })
        .collect();
    CoverArt { rgba, width: w, height: h }
}

fn snap(name: &str, pix: &tiny_skia::Pixmap) {
    let dir = format!("{}/snapshots", env!("CARGO_MANIFEST_DIR"));
    let path = format!("{dir}/{name}.png");
    let bytes = pix.encode_png().expect("png encode");
    if std::env::var("WAVE_UPDATE_SNAPSHOTS").as_deref() == Ok("1") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, bytes).unwrap();
        return;
    }
    match std::fs::read(&path) {
        Ok(saved) => assert_eq!(
            saved, bytes,
            "frame {name} drifted from its snapshot; re-record with WAVE_UPDATE_SNAPSHOTS=1 if the change is intended"
        ),
        Err(_) => panic!("missing snapshot {path}; record it with WAVE_UPDATE_SNAPSHOTS=1"),
    }
}

fn draw(opts: &VideoOptions, frame: usize, cover: Option<&CoverArt>) -> tiny_skia::Pixmap {
    let renderer = FrameRenderer::new(opts, analyze(&mix(), RATE, opts.fps), cover, None);
    let mut pix = tiny_skia::Pixmap::new(opts.width, opts.height).unwrap();
    renderer.draw(frame, &mut pix);
    pix
}

#[test]
fn frames_match_their_snapshots() {
    let land = VideoOptions {
        width: 320,
        height: 180,
        fps: 30,
        accent: Accent::Blue,
        style: wave_video::scenes::Style::Spectrum,
        project_colors: false,
    };
    let port = VideoOptions {
        width: 180,
        height: 320,
        fps: 30,
        accent: Accent::Blue,
        style: wave_video::scenes::Style::Spectrum,
        project_colors: false,
    };
    snap("land-quiet", &draw(&land, 3, None));
    snap("land-loud", &draw(&land, 45, None));
    snap("port-mid", &draw(&port, 15, None));
    snap("land-cover", &draw(&land, 45, Some(&cover())));
    snap("port-cover", &draw(&port, 15, Some(&cover())));
    let mut emerald_land = land;
    emerald_land.accent = Accent::Emerald;
    snap("land-emerald", &draw(&emerald_land, 45, None));
}

#[test]
fn the_swell_reaches_the_visuals() {
    let opts = VideoOptions {
        width: 320,
        height: 180,
        fps: 30,
        accent: Accent::Blue,
        style: wave_video::scenes::Style::Spectrum,
        project_colors: false,
    };
    let a = analyze(&mix(), RATE, opts.fps);
    let sum = |f: usize| a.spectrum[f * a.bands..][..a.bands].iter().sum::<f32>();
    assert!(sum(45) > sum(3) * 2.0, "loud {} vs quiet {}", sum(45), sum(3));
    assert!(a.wave[45] > a.wave[3], "the ribbon must breathe with the swell");
}

#[test]
fn every_pixel_is_opaque_for_the_encoder() {
    // the encoder pipes the pixmap buffer as straight RGBA; opacity makes premultiplied == straight
    for opts in [
        VideoOptions {
            width: 320,
            height: 180,
            fps: 30,
            accent: Accent::Blue,
            style: wave_video::scenes::Style::Spectrum,
            project_colors: false,
        },
        VideoOptions {
            width: 180,
            height: 320,
            fps: 30,
            accent: Accent::Blue,
            style: wave_video::scenes::Style::Spectrum,
            project_colors: false,
        },
    ] {
        let pix = draw(&opts, 12, Some(&cover()));
        assert!(pix.data().iter().skip(3).step_by(4).all(|&a| a == 255), "transparent pixels would be misread by ffmpeg");
    }
}
