//! Encoding: pipe RGBA frames into an ffmpeg binary on stdin and mux the mixdown as the
//! soundtrack. The pixmap pixels are premultiplied, but the renderer composites everything onto
//! an opaque background, so every pixel's alpha is 255 and the raw buffer is plain RGBA for ffmpeg.

use crate::render::{FrameRenderer, VideoOptions};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Output container. WebM (VP9 + Opus) is the default — the open format browsers and YouTube
/// take natively; MP4 (H.264 + AAC) rides on the same ffmpeg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Webm,
    Mp4,
}

impl Container {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Webm => "webm",
            Self::Mp4 => "mp4",
        }
    }
}

/// How hard the encoder works for size against fidelity: three stops the dialog names
/// "Smaller file", "Balanced" and "Best quality".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Small,
    Balanced,
    High,
}

impl Quality {
    /// `name` is one of `"small" | "balanced" | "high"`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "small" => Some(Self::Small),
            "balanced" => Some(Self::Balanced),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    /// The constant-quality value per container: VP9's `-crf` scale runs coarser than x264's,
    /// so the same stop gets a different number there.
    pub fn crf(self, container: Container) -> &'static str {
        match (container, self) {
            (Container::Webm, Self::Small) => "36",
            (Container::Webm, Self::Balanced) => "32",
            (Container::Webm, Self::High) => "28",
            (Container::Mp4, Self::Small) => "24",
            (Container::Mp4, Self::Balanced) => "20",
            (Container::Mp4, Self::High) => "16",
        }
    }
}

/// The ffmpeg arguments for `container`: frames arrive on stdin as raw RGBA at the video's
/// frame rate, the soundtrack is a WAV file. Pure, so tests pin it.
pub fn ffmpeg_args(container: Container, quality: Quality, opts: &VideoOptions, audio: &Path, out: &Path) -> Vec<String> {
    let mut a = vec![
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{}x{}", opts.width, opts.height),
        "-r".into(),
        opts.fps.to_string(),
        "-i".into(),
        "pipe:0".into(),
        "-i".into(),
        audio.display().to_string(),
        "-map".into(),
        "0:v".into(),
        "-map".into(),
        "1:a".into(),
    ];
    match container {
        // `-crf` with `-b:v 0` is VP9's constant-quality mode; `cpu-used 2` trades some
        // compression for speed, which is fine for flat-color visuals
        Container::Webm => a.extend([
            "-c:v".into(),
            "libvpx-vp9".into(),
            "-crf".into(),
            quality.crf(container).into(),
            "-b:v".into(),
            "0".into(),
            "-deadline".into(),
            "good".into(),
            "-cpu-used".into(),
            "2".into(),
            "-row-mt".into(),
            "1".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            "192k".into(),
        ]),
        Container::Mp4 => a.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "medium".into(),
            "-crf".into(),
            quality.crf(container).into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
            "-movflags".into(),
            "+faststart".into(),
        ]),
    }
    a.extend(["-shortest".into(), out.display().to_string()]);
    a
}

/// The soundtrack as a 16-bit PCM stereo WAV: a video codec is far lossier than the
/// quantization, so no dither decisions here.
pub fn write_wav(interleaved: &[f32], rate: u32, path: &Path) -> Result<(), String> {
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| format!("{}: {e}", path.display()))?;
    for s in interleaved {
        w.write_sample((s.clamp(-1.0, 1.0) * 32_767.0) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// Render every frame through `renderer` and pipe it to `ffmpeg`'s stdin. `on_frame` reports
/// `(done, total)` for progress; `cancel` stops the render, kills ffmpeg and removes the
/// partial file.
#[allow(clippy::too_many_arguments)] // the pipeline's stages, one each — like the Tauri export commands
pub fn encode(
    ffmpeg: &Path,
    container: Container,
    quality: Quality,
    opts: &VideoOptions,
    renderer: &FrameRenderer,
    audio: &Path,
    out: &Path,
    cancel: &AtomicBool,
    on_frame: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let mut child = Command::new(ffmpeg)
        .args(ffmpeg_args(container, quality, opts, audio, out))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", ffmpeg.display()))?;
    let mut stdin = child.stdin.take().expect("just piped");
    let stderr = child.stderr.take().expect("just piped");
    // `-loglevel error` keeps this tiny, but a pipe must still be drained or ffmpeg blocks
    let err_log = std::thread::spawn(move || {
        let mut buf = String::new();
        for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            if buf.len() < 8_000 {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    });
    let mut pix = tiny_skia::Pixmap::new(opts.width, opts.height).ok_or("canvas size")?;
    let total = renderer.frames();
    let frames = (0..total).try_for_each(|frame| {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }
        renderer.draw(frame, &mut pix);
        stdin.write_all(pix.data()).map_err(|e| format!("ffmpeg stopped reading frames: {e}"))?;
        on_frame(frame + 1, total);
        Ok(())
    });
    drop(stdin); // EOF so ffmpeg can flush the file
    match frames {
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = err_log.join();
            let _ = std::fs::remove_file(out);
            Err(e)
        }
        Ok(()) => loop {
            // the final frames are still inside ffmpeg after our last write: a cancel that
            // lands during the mux must kill it and remove the partial file, not report success
            match child.try_wait() {
                Err(e) => return Err(format!("cannot wait for ffmpeg: {e}")),
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => return Err(format!("ffmpeg failed: {}", err_log.join().unwrap_or_default())),
                Ok(None) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = err_log.join();
                        let _ = std::fs::remove_file(out);
                        return Err("cancelled".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Accent;

    #[test]
    fn the_command_matches_the_container_and_quality() {
        let opts = VideoOptions { width: 640, height: 360, fps: 30, accent: Accent::Blue };
        let audio = Path::new("/tmp/a.wav");
        let out = Path::new("/tmp/v.webm");
        let a = ffmpeg_args(Container::Webm, Quality::Balanced, &opts, audio, out);
        let s = a.join(" ");
        assert!(s.contains("-f rawvideo -pix_fmt rgba -s 640x360 -r 30 -i pipe:0"));
        assert!(s.contains("libvpx-vp9") && s.contains("libopus"));
        assert!(s.contains("-crf 32"), "balanced VP9: {s}");
        assert!(s.ends_with("-shortest /tmp/v.webm"));
        let s = ffmpeg_args(Container::Mp4, Quality::High, &opts, audio, Path::new("/tmp/v.mp4")).join(" ");
        assert!(s.contains("libx264") && s.contains("aac") && s.contains("+faststart"));
        assert!(s.contains("-crf 16"), "best-quality MP4: {s}");
        let s = ffmpeg_args(Container::Webm, Quality::Small, &opts, audio, out).join(" ");
        assert!(s.contains("-crf 36"), "small VP9: {s}");
    }

    #[test]
    fn the_wav_holds_the_samples() {
        let mix = (0..4_800).map(|i| if i % 2 == 0 { ((i as f32) / 4_800.0) * 0.5 } else { -0.25 }).collect::<Vec<_>>();
        let dir = std::env::temp_dir().join("wave-video-wav-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.wav");
        write_wav(&mix, 48_000, &path).unwrap();
        let r = hound::WavReader::open(&path).unwrap();
        assert_eq!(r.spec().channels, 2);
        assert_eq!(r.spec().sample_rate, 48_000);
        let samples = r.into_samples::<i16>().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(samples.len(), mix.len());
        assert_eq!(samples[0], (0.0 * 32_767.0) as i16);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
