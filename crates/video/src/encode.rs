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

/// The file's metadata tags, from the project's song info ("Project info"). WebM carries
/// them as Matroska tags (TITLE, ARTIST, LICENSE); MP4 as the iTunes atoms `©nam`, `©ART`
/// and `©cmt` — ffmpeg's fixed MP4 tag list has no license slot (and `copyright` maps to
/// nothing on current ffmpeg), so the license rides as the comment there, like the MP3's
/// ID3 does. Players and YouTube read title and artist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub license: Option<String>,
}

impl Tags {
    /// The `-metadata` pairs for `container`, unset fields skipped: ffmpeg would happily
    /// write an empty tag, which shows up in players as a blank row.
    pub fn args(&self, container: Container) -> Vec<(&'static str, &str)> {
        let license = match container {
            Container::Webm => self.license.as_deref().map(|v| ("license", v)),
            Container::Mp4 => self.license.as_deref().map(|v| ("comment", v)),
        };
        [self.title.as_deref().map(|v| ("title", v)), self.artist.as_deref().map(|v| ("artist", v)), license]
            .into_iter()
            .flatten()
            .collect()
    }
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
pub fn ffmpeg_args(container: Container, quality: Quality, opts: &VideoOptions, tags: &Tags, audio: &Path, out: &Path) -> Vec<String> {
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
        // `-crf` with `-b:v 0` is VP9's constant-quality mode; `cpu-used 4` trades some
        // compression for speed (a song-length 1080p60 encode at 2 took tens of minutes),
        // which is fine for flat-color visuals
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
            "4".into(),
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
    for (k, v) in tags.args(container) {
        a.extend(["-metadata".into(), format!("{k}={v}")]);
    }
    // the muxer is named, not guessed from the extension: the encode writes `<out>.part`
    let muxer = match container {
        Container::Webm => "webm",
        Container::Mp4 => "mp4",
    };
    a.extend(["-shortest".into(), "-f".into(), muxer.into(), out.display().to_string()]);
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

/// The file ffmpeg writes while encoding, beside `out`: renamed onto `out` only on success,
/// so a cancel or a failure never leaves a broken video or destroys the file being replaced.
pub fn part_path(out: &Path) -> std::path::PathBuf {
    let mut name = out.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    out.with_file_name(name)
}

/// Render every frame through `renderer` and pipe it to `ffmpeg`'s stdin. `on_frame` reports
/// `(done, total)` for progress; `cancel` stops the render and kills ffmpeg. ffmpeg writes
/// [`part_path`], which replaces `out` only once the encode succeeded.
#[allow(clippy::too_many_arguments)] // the pipeline's stages, one each — like the Tauri export commands
pub fn encode(
    ffmpeg: &Path,
    container: Container,
    quality: Quality,
    opts: &VideoOptions,
    tags: &Tags,
    renderer: &FrameRenderer,
    audio: &Path,
    out: &Path,
    cancel: &AtomicBool,
    on_frame: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let part = part_path(out);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(ffmpeg_args(container, quality, opts, tags, audio, &part)).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    // ffmpeg is a console program: without this the windowed app flashes a console for the
    // whole encode, and closing it kills the export
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start {}: {e}", ffmpeg.display()))?;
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
    let result = match frames {
        Err(e) if e == "cancelled" => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = err_log.join();
            Err(e)
        }
        // ffmpeg stopped reading: it exited (an encoder missing from this build, an unwritable
        // folder), and its own message says why — far more use than "broken pipe"
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            let log = err_log.join().unwrap_or_default();
            Err(if log.trim().is_empty() { e } else { format!("ffmpeg failed: {}", log.trim()) })
        }
        Ok(()) => loop {
            // the final frames are still inside ffmpeg after our last write: a cancel that
            // lands during the mux must kill it, not report success
            match child.try_wait() {
                Err(e) => break Err(format!("cannot wait for ffmpeg: {e}")),
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(_)) => break Err(format!("ffmpeg failed: {}", err_log.join().unwrap_or_default().trim())),
                Ok(None) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = err_log.join();
                        break Err("cancelled".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        },
    };
    match result {
        Ok(()) => std::fs::rename(&part, out).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("{}: {e}", out.display())
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Accent;

    #[test]
    fn the_command_matches_the_container_and_quality() {
        let opts = VideoOptions {
            width: 640,
            height: 360,
            fps: 30,
            accent: Accent::Blue,
            style: crate::scenes::Style::Spectrum,
            project_colors: false,
        };
        let audio = Path::new("/tmp/a.wav");
        let out = Path::new("/tmp/v.webm");
        let a = ffmpeg_args(Container::Webm, Quality::Balanced, &opts, &Tags::default(), audio, out);
        let s = a.join(" ");
        assert!(s.contains("-f rawvideo -pix_fmt rgba -s 640x360 -r 30 -i pipe:0"));
        assert!(s.contains("libvpx-vp9") && s.contains("libopus"));
        assert!(s.contains("-crf 32"), "balanced VP9: {s}");
        assert!(s.ends_with("-shortest -f webm /tmp/v.webm"));
        assert!(!s.contains("-metadata"), "no tags, no metadata args: {s}");
        let s = ffmpeg_args(Container::Mp4, Quality::High, &opts, &Tags::default(), audio, Path::new("/tmp/v.mp4")).join(" ");
        assert!(s.contains("libx264") && s.contains("aac") && s.contains("+faststart"));
        assert!(s.contains("-crf 16"), "best-quality MP4: {s}");
        let s = ffmpeg_args(Container::Webm, Quality::Small, &opts, &Tags::default(), audio, out).join(" ");
        assert!(s.contains("-crf 36"), "small VP9: {s}");
        // the song info rides as -metadata pairs, unset fields skipped; the license lands as
        // the comment on MP4 (the iTunes atom list has no license slot) and as license on WebM
        let tags = Tags { title: Some("Nightdrive".into()), artist: Some("A. Musician".into()), license: None };
        let s = ffmpeg_args(Container::Mp4, Quality::Balanced, &opts, &tags, audio, Path::new("/tmp/v.mp4")).join(" ");
        assert!(s.contains("-metadata title=Nightdrive"), "song info tags: {s}");
        assert!(s.contains("-metadata artist=A. Musician"), "creator as the artist tag: {s}");
        assert!(!s.contains("license"), "unset fields are skipped: {s}");
        let s = ffmpeg_args(
            Container::Mp4,
            Quality::Balanced,
            &opts,
            &Tags { license: Some("CC BY 4.0".into()), ..Tags::default() },
            audio,
            Path::new("/tmp/v.mp4"),
        )
        .join(" ");
        assert!(s.contains("-metadata comment=CC BY 4.0"), "license as the MP4 comment: {s}");
        let s = ffmpeg_args(
            Container::Webm,
            Quality::Balanced,
            &opts,
            &Tags { license: Some("CC BY 4.0".into()), ..Tags::default() },
            audio,
            out,
        )
        .join(" ");
        assert!(s.contains("-metadata license=CC BY 4.0"), "license tag: {s}");
        assert!(s.ends_with("-metadata license=CC BY 4.0 -shortest -f webm /tmp/v.webm"), "tags go before the output name: {s}");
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
