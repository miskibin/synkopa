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
        if !(30.0..=300.0).contains(&self.bpm) || !(1..=8).contains(&self.bars) {
            return Err("Choose 1–8 whole bars at 30–300 BPM.".into());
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

/// Settings persisted by the UI. An omitted device lets ggml choose its best backend.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct RepaintOptions {
    pub model: String,
    pub device: String,
}

impl Runtime {
    /// The pinned CLI enumerates registered ggml devices on an unknown --device,
    /// before opening its request or any weights.
    pub fn devices(&self) -> Vec<String> {
        let mut cmd = Command::new(&self.exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let Ok(mut log) = tempfile::tempfile() else { return vec![] };
        let Ok(stderr) = log.try_clone() else { return vec![] };
        let Ok(mut child) = cmd
            .args(["--device", "__synkopa_probe__", "--request", "probe", "--models"])
            .arg(&self.models)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
        else {
            return vec![];
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return vec![];
                }
            }
        }
        let mut bytes = Vec::new();
        if log.rewind().is_err() || log.take(128 * 1024).read_to_end(&mut bytes).is_err() {
            return vec![];
        }
        String::from_utf8_lossy(&bytes)
            .lines()
            .find_map(|s| s.strip_prefix("--device __synkopa_probe__ not found. Available:"))
            .map(|s| s.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// The accelerated binary is optional. A missing driver or an unloadable
    /// binary must not prevent a machine from using its bundled CPU renderer.
    pub fn variation_runtime(root: &Path, packaged_gpu: Option<&Path>) -> (Self, Vec<String>) {
        let rt = Self::from_dir(root);
        let gpu = root.join(format!("ace-synth-gpu{}", std::env::consts::EXE_SUFFIX));
        for path in std::iter::once(gpu.as_path()).chain(packaged_gpu) {
            if path.is_file() {
                let accelerated = Self { exe: path.to_owned(), models: rt.models.clone() };
                let devices = accelerated.devices();
                if devices.iter().any(|d| d != "CPU") {
                    return (accelerated, devices);
                }
            }
        }
        let devices = rt.devices();
        (rt, devices)
    }
}

#[derive(Serialize)]
pub struct Rendered {
    pub peaks: Vec<f32>,
    pub frames: usize,
    pub start: usize,
    pub max_start: usize,
    pub seed: u32,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug)]
enum RenderFailure {
    UnusableAudio,
    TextEncoderMemory,
    AudioCodes,
    Other(String),
}

impl From<String> for RenderFailure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<&str> for RenderFailure {
    fn from(message: &str) -> Self {
        Self::Other(message.into())
    }
}

impl RenderFailure {
    fn message(self) -> String {
        match self {
            Self::UnusableAudio => "The model produced two unusable takes. Try another description or seed.".into(),
            Self::TextEncoderMemory => {
                "ACE-Step could not allocate memory to encode the prompt. Try a shorter description or free up memory and try again.".into()
            }
            Self::AudioCodes => "ACE-Step could not decode the audio codes. Try another description or seed.".into(),
            Self::Other(message) => message,
        }
    }
}

fn retry_take<T>(seed: u32, cancelled: &impl Fn() -> bool, mut attempt: impl FnMut(u32) -> Result<T, RenderFailure>) -> Result<T, String> {
    if cancelled() {
        return Err("Render cancelled.".into());
    }
    match attempt(seed) {
        Err(RenderFailure::UnusableAudio | RenderFailure::TextEncoderMemory | RenderFailure::AudioCodes) => {
            if cancelled() {
                return Err("Render cancelled.".into());
            }
            // A deterministic second seed keeps a reported take reproducible.
            attempt(seed.wrapping_add(0x9e3779b9)).map_err(RenderFailure::message)
        }
        result => result.map_err(RenderFailure::message),
    }
}

/// Write a single take to a caller-owned fresh directory. On error the caller drops the directory.
pub fn render(runtime: &Runtime, req: &Request, dir: &Path, cancelled: impl Fn() -> bool) -> Result<Rendered, String> {
    render_with_reference(runtime, req, dir, cancelled, None)
}

/// Offline comparison harness: ACE uses the reference as timbre conditioning.
pub fn render_with_reference(
    runtime: &Runtime,
    req: &Request,
    dir: &Path,
    cancelled: impl Fn() -> bool,
    reference: Option<&Path>,
) -> Result<Rendered, String> {
    retry_take(req.seed, &cancelled, |seed| render_once(runtime, &Request { seed, ..req.clone() }, dir, &cancelled, reference))
}

fn render_once(
    runtime: &Runtime,
    req: &Request,
    dir: &Path,
    cancelled: &impl Fn() -> bool,
    reference: Option<&Path>,
) -> Result<Rendered, RenderFailure> {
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
    run_synth(runtime, &input, scratch.path(), reference.map(|p| ("--ref-audio", p)), None, cancelled)?;
    let mut wav = hound::WavReader::open(scratch.path().join("take0.wav")).map_err(err)?;
    let spec = wav.spec();
    if spec.channels != 2 || spec.sample_rate != SR as u32 || spec.bits_per_sample != 16 || wav.duration() as usize > frames + SR * 16 {
        return Err("Unexpected ACE-Step output format or duration.".into());
    }
    let samples = wav.samples::<i16>().collect::<Result<Vec<_>, _>>().map_err(err)?;
    let start = best_start(&samples, frames, req.bpm)?;
    let max_start = samples.len() / 2 - frames;
    let (audio, peaks) = crop(&samples, frames, start)?;
    if dominated_by_dc(&audio) {
        return Err(RenderFailure::UnusableAudio);
    }
    let mut out = hound::WavWriter::create(dir.join("loop.wav"), spec).map_err(err)?;
    for s in audio {
        out.write_sample(s).map_err(err)?;
    }
    out.finalize().map_err(err)?;
    drop(wav);
    fs::rename(scratch.path().join("take0.wav"), dir.join("source.wav")).map_err(err)?;
    Ok(Rendered { peaks, frames, start, max_start, seed: req.seed })
}

fn renderer_failure(status: impl std::fmt::Display, log: &str) -> RenderFailure {
    // Both text-encoder allocation failures report how many tokens the graph needs.
    // The tokenizer's non-fatal "unknown token" warnings do not identify a failed render.
    if log.lines().any(|line| line.starts_with("[TextEncoder] FATAL: failed to allocate graph (")) {
        RenderFailure::TextEncoderMemory
    } else if log.lines().any(|line| line.starts_with("[Build-Context Batch") && line.ends_with("FATAL: detokenizer decode failed")) {
        RenderFailure::AudioCodes
    } else {
        RenderFailure::Other(format!("ace-synth exited ({status}): {}", log.trim()))
    }
}

fn run_synth(
    runtime: &Runtime,
    input: &Path,
    dir: &Path,
    audio: Option<(&str, &Path)>,
    device: Option<&str>,
    cancelled: &impl Fn() -> bool,
) -> Result<(), RenderFailure> {
    let log_path = dir.join("render.log");
    let mut command = Command::new(&runtime.exe);
    command
        .arg("--models")
        .arg(&runtime.models)
        .arg("--request")
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log_path).map_err(err)?);
    if let Some(device) = device {
        command.arg("--device").arg(device);
    }
    if let Some((flag, path)) = audio {
        command.arg(flag).arg(path);
    }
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
            return Err(renderer_failure(status, &String::from_utf8_lossy(&bytes)));
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(())
}

/// Repaint accepts clip-local seconds and returns the masked region at its original sample alignment.
#[allow(clippy::too_many_arguments)]
pub fn repaint(
    runtime: &Runtime,
    dir: &Path,
    caption: &str,
    duration: f64,
    mask: [f64; 2],
    seed: u32,
    options: &RepaintOptions,
    cancelled: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let model = if options.model.is_empty() { MODELS[0] } else { &options.model };
    if !model.starts_with("acestep-v15-")
        || !model.ends_with(".gguf")
        || !model.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err("Invalid ACE-Step model filename.".into());
    }
    if !runtime.models.join(model).is_file() {
        return Err(format!("Model {model} is not installed."));
    }
    if !runtime.exe.is_file() || !MODELS[1..].iter().all(|f| runtime.models.join(f).is_file()) {
        return Err("Install the Loop Sketchpad renderer and models from Loop Sketchpad first.".into());
    }
    let [a, b] = mask;
    if !(0.1..=72.01).contains(&duration)
        || !a.is_finite()
        || !b.is_finite()
        || a < 0.0
        || b <= a
        || b > duration + 1e-8
        || caption.len() > 2000
    {
        return Err("Invalid variation range or direction.".into());
    }
    let scratch = retry_take(seed, &cancelled, |seed| {
        let scratch = tempfile::tempdir_in(dir).map_err(err)?;
        let input = scratch.path().join("take.json");
        let payload = serde_json::json!({"task_type":"repaint","caption":caption,"lyrics":"[Instrumental]","duration":duration,
            "repainting_start":a,"repainting_end":b,"seed":seed,
            "synth_model":model,"output_format":"wav16"});
        fs::write(&input, payload.to_string()).map_err(err)?;
        run_synth(
            runtime,
            &input,
            scratch.path(),
            Some(("--src-audio", &dir.join("context.wav"))),
            (!options.device.is_empty()).then_some(options.device.as_str()),
            &cancelled,
        )?;
        Ok(scratch)
    })?;
    let mut wav = hound::WavReader::open(scratch.path().join("take0.wav")).map_err(err)?;
    let spec = wav.spec();
    let first = (a * SR as f64).round() as u32;
    let frames = ((b - a) * SR as f64).round() as u32;
    if spec.channels != 2 || spec.sample_rate != SR as u32 || spec.bits_per_sample != 16 || wav.duration() < first + frames {
        return Err("ACE-Step returned an incomplete variation.".into());
    }
    wav.seek(first).map_err(err)?;
    let samples = wav.samples::<i16>().take(frames as usize * 2).collect::<Result<Vec<_>, _>>().map_err(err)?;
    if samples.iter().all(|v| v.unsigned_abs() < 4) || dominated_by_dc(&samples) {
        return Err("ACE-Step returned an unusable take. Try again.".into());
    }
    let path = dir.join("variation.wav");
    let mut out = hound::WavWriter::create(&path, spec).map_err(err)?;
    for v in samples {
        out.write_sample(v).map_err(err)?;
    }
    out.finalize().map_err(err)?;
    Ok(path)
}

/// A failed decoder can emit a nearly constant high DC voltage on either
/// channel. A full-scale waveform then hides an almost inaudible take.
fn dominated_by_dc(pcm: &[i16]) -> bool {
    let n = (pcm.len() / 2) as f64;
    let mut sum = [0.0; 2];
    let mut squares = [0.0; 2];
    for frame in pcm.as_chunks::<2>().0 {
        for (c, &sample) in frame.iter().enumerate() {
            let x = f64::from(sample) / 32768.0;
            sum[c] += x;
            squares[c] += x * x;
        }
    }
    (0..2).any(|c| {
        let mean = sum[c] / n;
        let ac = (squares[c] / n - mean * mean).max(0.0);
        mean.abs() > 0.20 && ac < (mean * 0.15).powi(2)
    })
}

pub fn slip(dir: &Path, frames: usize, start: usize) -> Result<(Vec<i16>, Vec<f32>), String> {
    let mut wav = hound::WavReader::open(dir.join("source.wav")).map_err(err)?;
    let pcm = wav.samples().collect::<Result<Vec<i16>, _>>().map_err(err)?;
    crop(&pcm, frames, start)
}

fn best_start(pcm: &[i16], frames: usize, bpm: f64) -> Result<usize, String> {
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
        // A downbeat can recur in the same position in later bars. Also compare
        // the envelope across the proposed seam, so one loud stray hit doesn't decide it.
        for bar in 1..=3 {
            let at = i + (4.0 * beat * bar as f64).round() as usize;
            if at + 1 < envelope.len() {
                s += flux(at).max(flux(at + 1)) / bar as f64;
            }
        }
        let tail = i + frames / HOP;
        let mismatch: f64 = (1..=4)
            .filter(|&j| tail >= j && tail - j < envelope.len())
            .map(|j| (envelope[i.saturating_sub(j)] - envelope[tail - j]).abs())
            .sum();
        s - 0.18 * mismatch
    };
    Ok((0..=end).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0) * HOP)
}

fn crop(pcm: &[i16], frames: usize, start: usize) -> Result<(Vec<i16>, Vec<f32>), String> {
    if frames == 0 || frames > pcm.len() / 2 || start > pcm.len() / 2 - frames {
        return Err("Loop start outside source.".into());
    }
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
    fn token_related_renderer_failures_retry_with_one_fresh_seed() {
        let fatal = "[TextEncoder] FATAL: failed to allocate graph (148 tokens)";
        let mut seeds = vec![];
        let rendered = retry_take(u32::MAX, &|| false, |seed| {
            seeds.push(seed);
            if seeds.len() == 1 {
                Err(renderer_failure(1, fatal))
            } else {
                Ok(seed)
            }
        });
        assert_eq!(seeds, [u32::MAX, 0x9e3779b8]);
        assert_eq!(rendered.unwrap(), seeds[1]);

        let mut attempts = 0;
        let failed = retry_take(0, &|| false, |_| {
            attempts += 1;
            Err::<(), _>(renderer_failure(1, "[TextEncoder] FATAL: failed to allocate graph (embed lookup, 8 tokens)"))
        });
        assert_eq!(attempts, 2);
        assert!(failed.unwrap_err().contains("could not allocate memory to encode the prompt"));
        assert!(matches!(renderer_failure(1, "[Build-Context Batch0] FATAL: detokenizer decode failed"), RenderFailure::AudioCodes));
    }

    #[test]
    fn retry_skips_cancellation_and_unrelated_renderer_errors() {
        let unrelated = "[BPE] WARNING: unknown token 'x'\n[Load] Missing model";
        let mut attempts = 0;
        let failed = retry_take(0, &|| false, |_| {
            attempts += 1;
            Err::<(), _>(renderer_failure(1, unrelated))
        });
        assert_eq!(attempts, 1);
        assert!(failed.unwrap_err().contains("[Load] Missing model"));

        let cancelled = std::cell::Cell::new(false);
        let stopped = retry_take(0, &|| cancelled.get(), |_| {
            assert!(!cancelled.replace(true));
            Err::<(), _>(RenderFailure::UnusableAudio)
        });
        assert_eq!(stopped.unwrap_err(), "Render cancelled.");
    }
    #[test]
    fn rejects_invalid_or_short_or_silent_audio() {
        let r = Request { prompt: "keys".into(), bpm: f64::NAN, key: None, bars: 4, seed: 1 };
        assert!(r.frames().is_err());
        assert!(best_start(&[0; 20], 500, 90.0).is_err());
        assert!(best_start(&[0; 2000], 500, 90.0).is_err());
    }
    #[test]
    fn rejects_a_stuck_channel_but_keeps_quiet_and_bass_heavy_takes() {
        let stuck: Vec<_> = (0..96000).flat_map(|i| [31000 + (i % 64) as i16, 14000]).collect();
        assert!(dominated_by_dc(&stuck));
        for amplitude in [50.0, 26000.0] {
            let bass: Vec<_> = (0..96000)
                .flat_map(|i| {
                    let x = (amplitude * (2.0 * std::f64::consts::PI * 35.0 * i as f64 / 48000.0).sin()) as i16;
                    [x, -x]
                })
                .collect();
            assert!(!dominated_by_dc(&bass));
        }
    }
    #[test]
    fn fractional_tempo_exact_length_and_bounded_peaks() {
        let r = Request { prompt: "keys".into(), bpm: 93.5, key: None, bars: 1, seed: 1 };
        let n = r.frames().unwrap();
        let data: Vec<_> = (0..(n + 1000) * 2).map(|i| ((i / 2) % 5000) as i16).collect();
        let start = best_start(&data, n, r.bpm).unwrap();
        let (x, p) = crop(&data, n, start).unwrap();
        assert!(crop(&data, n, 1001).is_err());
        assert_eq!(x.len(), n * 2);
        assert!(p.len() <= 256);
        assert!(x[x.len() - 2].abs_diff(x[0]) <= 1);
    }
}
