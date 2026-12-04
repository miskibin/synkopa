//! Optional, out-of-process ACE-Step renderer. All I/O and DSP run on a worker.
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const MODELS: [&str; 3] = ["acestep-v15-turbo-Q4_K_M.gguf", "Qwen3-Embedding-0.6B-Q8_0.gguf", "vae-BF16.gguf"];
const SR: usize = 48_000;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub prompt: String,
    pub bpm: f64,
    pub key: Option<String>,
    pub bars: u8,
    pub seed: u32,
}

impl Request {
    fn frames(&self) -> Result<usize, String> {
        if self.prompt.trim().is_empty() || self.prompt.len() > 2000 {
            return Err("Describe the instrument or texture in 1–2000 bytes.".into());
        }
        if !(30.0..=300.0).contains(&self.bpm) || !matches!(self.bars, 1 | 2 | 4 | 8) {
            return Err("Choose 1, 2, 4 or 8 bars at 30–300 BPM.".into());
        }
        if self.key.as_ref().is_some_and(|s| s.len() > 40) {
            return Err("Invalid project key.".into());
        }
        Ok((SR as f64 * 240.0 * f64::from(self.bars) / self.bpm).round() as usize)
    }
}

pub struct Runtime {
    pub exe: PathBuf,
    pub models: PathBuf,
}
impl Runtime {
    pub fn from_dir(root: &Path) -> Self {
        Self { exe: root.join(format!("ace-synth{}", std::env::consts::EXE_SUFFIX)), models: root.join("models") }
    }
    pub fn ready(&self) -> bool {
        self.exe.is_file() && MODELS.iter().all(|f| self.models.join(f).is_file())
    }
}

#[derive(Serialize)]
pub struct Rendered {
    pub peaks: Vec<f32>,
    pub frames: usize,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Write a single take to a caller-owned fresh directory. On error the caller drops the directory.
pub fn render(runtime: &Runtime, req: &Request, dir: &Path, cancelled: impl Fn() -> bool) -> Result<Rendered, String> {
    let frames = req.frames()?;
    if !runtime.ready() {
        return Err("Install the Loop Sketchpad runtime and three GGUF models first.".into());
    }
    let scratch = tempfile::tempdir_in(dir).map_err(err)?;
    let input = scratch.path().join("take.json");
    let payload = serde_json::json!({
        "caption": format!("Isolated instrumental sample loop, no vocals. {}", req.prompt.trim()),
        "lyrics": "[Instrumental]", "bpm": req.bpm.round(), "keyscale": req.key.as_deref().unwrap_or(""),
        "timesignature": "4", "duration": (frames as f64 / SR as f64 + 240.0 / req.bpm).max(10.0).ceil(),
        "seed": req.seed, "inference_steps": 8, "guidance_scale": 1.0, "shift": 3.0,
        "synth_model": MODELS[0], "output_format": "wav16"
    });
    fs::write(&input, payload.to_string()).map_err(err)?;
    let log_path = scratch.path().join("render.log");
    let mut command = Command::new(&runtime.exe);
    command
        .arg("--models")
        .arg(&runtime.models)
        .arg("--request")
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log_path).map_err(err)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| format!("Failed to start ace-synth: {e}"))?;
    let started = Instant::now();
    loop {
        if cancelled() || started.elapsed() > Duration::from_secs(1800) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Render cancelled or timed out.".into());
        }
        if let Some(status) = child.try_wait().map_err(err)? {
            if status.success() {
                break;
            }
            let mut log = File::open(log_path).map_err(err)?;
            let n = log.metadata().map_err(err)?.len();
            log.seek(SeekFrom::Start(n.saturating_sub(2048))).map_err(err)?;
            let mut bytes = vec![];
            log.take(2048).read_to_end(&mut bytes).map_err(err)?;
            return Err(format!("ace-synth exited ({status}): {}", String::from_utf8_lossy(&bytes).trim()));
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let mut wav = hound::WavReader::open(scratch.path().join("take0.wav")).map_err(err)?;
    let spec = wav.spec();
    if spec.channels != 2 || spec.sample_rate != SR as u32 || spec.bits_per_sample != 16 || wav.duration() as usize > frames + SR * 16 {
        return Err("Unexpected ACE-Step output format or duration.".into());
    }
    let samples = wav.samples::<i16>().collect::<Result<Vec<_>, _>>().map_err(err)?;
    let (audio, peaks) = cut(&samples, frames, req.bpm)?;
    let mut out = hound::WavWriter::create(dir.join("loop.wav"), spec).map_err(err)?;
    for s in audio {
        out.write_sample(s).map_err(err)?;
    }
    out.finalize().map_err(err)?;
    Ok(Rendered { peaks, frames })
}

/// Pick a beat-aligned window using positive energy flux. Wrap a few milliseconds of tail across the seam.
fn cut(pcm: &[i16], frames: usize, bpm: f64) -> Result<(Vec<i16>, Vec<f32>), String> {
    const HOP: usize = 240;
    let available = pcm.len() / 2;
    if frames < HOP || available < frames {
        return Err("Render was shorter than the requested loop.".into());
    }
    let envelope: Vec<f64> =
        pcm.chunks(HOP * 2).map(|w| (w.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / w.len() as f64).sqrt()).collect();
    if envelope.iter().copied().fold(0.0, f64::max) < 10.0 {
        return Err("The model returned silence.".into());
    }
    let flux = |i: usize| (envelope[i] - if i == 0 { 0.0 } else { envelope[i - 1] }).max(0.0);
    let beat = 60.0 * SR as f64 / (bpm * HOP as f64);
    let end = ((available - frames) / HOP).min((beat * 4.0) as usize);
    let score = |i: usize| {
        let mut s = 1.8 * flux(i);
        for b in 1..8 {
            let next = i + (b as f64 * beat).round() as usize;
            if next + 1 >= envelope.len() {
                break;
            }
            s += [next - 1, next, next + 1].into_iter().map(flux).fold(0.0, f64::max) / (b as f64).sqrt();
        }
        s
    };
    let start = (0..=end).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0) * HOP;
    let mut out = pcm[start * 2..(start + frames) * 2].to_vec();
    let fade = (SR / 125).min(frames / 4);
    // Keep the first transient intact. If the source has pre-roll, blend into its lead-in.
    for i in 0..fade {
        let w = (i + 1) as f32 / fade as f32;
        for ch in 0..2 {
            let k = (frames - fade + i) * 2 + ch;
            let pre = (start + i).checked_sub(fade).map_or(f32::from(out[ch]), |j| f32::from(pcm[2 * j + ch]));
            out[k] = (f32::from(out[k]) * (1.0 - w) + pre * w).round() as i16;
        }
    }
    let peaks = out
        .chunks(frames.div_ceil(256) * 2)
        .map(|chunk| chunk.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0)
        .collect();
    Ok((out, peaks))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_or_short_or_silent_audio() {
        let r = Request { prompt: "keys".into(), bpm: f64::NAN, key: None, bars: 4, seed: 1 };
        assert!(r.frames().is_err());
        assert!(cut(&[0; 20], 500, 90.0).is_err());
        assert!(cut(&[0; 2000], 500, 90.0).is_err());
    }
    #[test]
    fn fractional_tempo_exact_length_and_bounded_peaks() {
        let r = Request { prompt: "keys".into(), bpm: 93.5, key: None, bars: 1, seed: 1 };
        let n = r.frames().unwrap();
        let data: Vec<_> = (0..(n + 1000) * 2).map(|i| ((i / 2) % 5000) as i16).collect();
        let (x, p) = cut(&data, n, r.bpm).unwrap();
        assert_eq!(x.len(), n * 2);
        assert!(p.len() <= 256);
        assert!(x[x.len() - 2].abs_diff(x[0]) <= 1);
    }
}
