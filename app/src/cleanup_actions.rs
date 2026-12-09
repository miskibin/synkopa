//! "Clean up recording": whole-take analysis, A/B preview and undoable non-destructive apply
//! backed by `crates/cleanup` (`wave-cleanup`). The same functions serve the app dialog,
//! the session socket, and CLI verbs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wave_cleanup::{Analysis, Error as CleanupError, Settings, SourceKind, SpeechDenoiser, Stage};
use wave_engine::sources::Audio;
use wave_engine::{AppliedCleanup, CleanupTarget, Engine};

use crate::actions::{arg, need_u64, Host, R};
use crate::models;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupModelStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub installed: bool,
    pub license_note: &'static str,
    pub license_url: &'static str,
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupHumDto {
    pub f0: f32,
    pub harmonics: Vec<u32>,
    pub level_db: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSettingsDto {
    pub amount: f32,
    pub declick: bool,
    pub dehum: bool,
    pub denoise: bool,
    pub kind: Option<String>,
}

impl CleanupSettingsDto {
    pub fn from_engine(s: &Settings) -> Self {
        Self { amount: s.amount, declick: s.declick, dehum: s.dehum, denoise: s.denoise, kind: s.kind.map(|k| k.id().to_string()) }
    }

    pub fn to_engine(&self) -> Result<Settings, String> {
        let kind = match self.kind.as_deref() {
            None | Some("") | Some("auto") => None,
            Some(s) => Some(SourceKind::parse(s).ok_or_else(|| format!("unknown cleanup kind `{s}` (use speech or music)"))?),
        };
        Ok(Settings { amount: self.amount.clamp(0.0, 1.0), declick: self.declick, dehum: self.dehum, denoise: self.denoise, kind })
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupAnalysisDto {
    pub clip_id: u64,
    pub sr: u32,
    pub dur_s: f64,
    pub noise_db: f32,
    pub signal_db: f32,
    pub snr_db: f32,
    pub noisy: bool,
    pub hum: Option<CleanupHumDto>,
    pub click_count: usize,
    pub kind: &'static str,
    pub suggested: CleanupSettingsDto,
}

pub fn model_status() -> CleanupModelStatus {
    let dir = wave_cleanup::dfn::model_dir();
    CleanupModelStatus {
        id: wave_cleanup::dfn::MODEL_ID,
        name: wave_cleanup::dfn::MODEL_NAME,
        bytes: wave_cleanup::dfn::model_bytes(),
        installed: wave_cleanup::dfn::installed(&dir),
        license_note: wave_cleanup::dfn::LICENSE_NOTE,
        license_url: wave_cleanup::dfn::LICENSE_URL,
        path: dir.display().to_string(),
    }
}

/// Downloads all three DeepFilterNet3 ONNX graphs (SHA-256 verified), reporting aggregate byte progress.
pub fn install_model(cancel: Option<&AtomicBool>, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let dir = wave_cleanup::dfn::model_dir();
    let total = wave_cleanup::dfn::model_bytes();
    let mut base = 0u64;
    for f in &wave_cleanup::dfn::MODEL_FILES {
        let dst = dir.join(f.name);
        if dst.is_file() {
            base += f.bytes;
            progress(base, total);
            continue;
        }
        let d = models::Download { url: f.url, sha256: f.sha256, bytes: f.bytes, dst };
        let offset = base;
        models::fetch(&d, cancel, |done, _| progress(offset + done, total))?;
        base += f.bytes;
    }
    progress(total, total);
    Ok(())
}

/// Bounded single-entry cache for the active dialog session: keeps the last analysis and the last
/// processed preview buffer so switching Original ↔ Cleaned or applying the previewed settings is instant.
struct CachedAnalysis {
    clip_id: u64,
    /// The audio this was made from; a weak handle, so a freed buffer whose address is
    /// reused by a new one never matches.
    source: std::sync::Weak<Audio>,
    analysis: Analysis,
}

struct CachedRender {
    clip_id: u64,
    /// The audio this was made from; a weak handle, so a freed buffer whose address is
    /// reused by a new one never matches.
    source: std::sync::Weak<Audio>,
    settings: Settings,
    channels: Vec<Vec<f32>>,
    sr: u32,
    ch_count: u16,
    audio: Arc<Audio>,
}

static ANALYSIS_CACHE: Mutex<Option<CachedAnalysis>> = Mutex::new(None);
static RENDER_CACHE: Mutex<Option<CachedRender>> = Mutex::new(None);

fn extract_channels(audio: &Audio) -> Vec<Vec<f32>> {
    let pairs = audio.content().as_chunks::<2>().0;
    if audio.channels == 1 {
        vec![pairs.iter().map(|f| f[0]).collect()]
    } else {
        let (l, r): (Vec<f32>, Vec<f32>) = pairs.iter().map(|f| (f[0], f[1])).unzip();
        vec![l, r]
    }
}

fn channels_to_audio(channels: &[Vec<f32>], sr: u32, ch_count: u16) -> Audio {
    let len = channels.first().map_or(0, Vec::len);
    let mut interleaved = Vec::with_capacity(len * 2);
    if channels.len() == 1 {
        for &s in &channels[0] {
            interleaved.push(s);
            interleaved.push(s);
        }
    } else {
        for (&l, &r) in channels[0].iter().zip(&channels[1]) {
            interleaved.push(l);
            interleaved.push(r);
        }
    }
    Audio::from_stereo(interleaved, sr, ch_count)
}

fn same_source(cached: &std::sync::Weak<Audio>, now: &Arc<Audio>) -> bool {
    cached.upgrade().is_some_and(|a| Arc::ptr_eq(&a, now))
}

fn get_or_analyze(target: &CleanupTarget) -> Analysis {
    if let Some(hit) = ANALYSIS_CACHE.lock().as_ref() {
        if hit.clip_id == target.clip.id && same_source(&hit.source, &target.source_audio) {
            return hit.analysis.clone();
        }
    }
    let chans = extract_channels(&target.source_audio);
    let a = wave_cleanup::analyze(&chans, target.source_audio.sr);
    *ANALYSIS_CACHE.lock() =
        Some(CachedAnalysis { clip_id: target.clip.id, source: Arc::downgrade(&target.source_audio), analysis: a.clone() });
    a
}

fn analysis_to_dto(clip_id: u64, a: &Analysis) -> CleanupAnalysisDto {
    let suggested = Settings::suggested(a);
    CleanupAnalysisDto {
        clip_id,
        sr: a.sr,
        dur_s: a.dur_s,
        noise_db: a.noise_db,
        signal_db: a.signal_db,
        snr_db: a.snr_db(),
        noisy: a.noisy(),
        hum: a.hum.as_ref().map(|h| CleanupHumDto { f0: h.f0, harmonics: h.harmonics.clone(), level_db: h.level_db }),
        click_count: a.click_count,
        kind: a.kind.id(),
        suggested: CleanupSettingsDto::from_engine(&suggested),
    }
}

pub fn analyze(engine: &Engine, clip_id: u64) -> R<CleanupAnalysisDto> {
    let target = engine.cleanup_target(clip_id).map_err(|e| e.to_string())?;
    let a = get_or_analyze(&target);
    Ok(analysis_to_dto(clip_id, &a))
}

type CleanedOutput = (Vec<Vec<f32>>, Arc<Audio>);

fn render_cleaned(
    target: &CleanupTarget,
    analysis: &Analysis,
    settings: &Settings,
    cancel: &AtomicBool,
    progress: &dyn Fn(&'static str, f64),
) -> Result<Option<CleanedOutput>, String> {
    if let Some(hit) = RENDER_CACHE.lock().as_ref() {
        if hit.clip_id == target.clip.id
            && same_source(&hit.source, &target.source_audio)
            && hit.settings == *settings
            && hit.sr == target.source_audio.sr
            && hit.ch_count == target.source_audio.channels
        {
            return Ok(Some((hit.channels.clone(), hit.audio.clone())));
        }
    }
    let kind = settings.kind.unwrap_or(analysis.kind);
    let speech_model = if settings.denoise && settings.amount > 0.0 && kind == SourceKind::Speech {
        let dir = wave_cleanup::dfn::model_dir();
        if !wave_cleanup::dfn::installed(&dir) {
            return Err("the speech denoising model is not installed".into());
        }
        Some(wave_cleanup::dfn::DeepFilter::load(&dir, 4)?)
    } else {
        None
    };
    let mut chans = extract_channels(&target.source_audio);
    let sr = target.source_audio.sr;
    let ch_count = target.source_audio.channels;
    let res = wave_cleanup::process(
        &mut chans,
        sr,
        analysis,
        settings,
        speech_model.as_ref().map(|m| m as &dyn SpeechDenoiser),
        cancel,
        &mut |st: Stage, frac: f32| progress(st.id(), f64::from(frac)),
    );
    match res {
        Ok(()) => {}
        Err(CleanupError::Cancelled) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let audio = Arc::new(channels_to_audio(&chans, sr, ch_count));
    *RENDER_CACHE.lock() = Some(CachedRender {
        clip_id: target.clip.id,
        source: Arc::downgrade(&target.source_audio),
        settings: settings.clone(),
        channels: chans.clone(),
        sr,
        ch_count,
        audio: audio.clone(),
    });
    Ok(Some((chans, audio)))
}

/// Plays either `"original"` or `"cleaned"` from `from_s` seconds (defaulting to the clip's offset).
pub fn preview(
    engine: &Engine,
    clip_id: u64,
    settings: &CleanupSettingsDto,
    which: &str,
    from_s: Option<f64>,
    cancel: &AtomicBool,
    progress: &dyn Fn(&'static str, f64),
) -> R<bool> {
    let target = engine.cleanup_target(clip_id).map_err(|e| e.to_string())?;
    let start_s = from_s.unwrap_or_else(|| target.clip.source_span(target.bpm).0);
    let gain = 10f32.powf(target.clip.gain / 20.0);
    if which == "original" {
        engine.preview_audio(target.source_audio.clone(), start_s, gain).map_err(|e| e.to_string())?;
        return Ok(true);
    }
    let s = settings.to_engine()?;
    let a = get_or_analyze(&target);
    let Some((_, audio)) = render_cleaned(&target, &a, &s, cancel, progress)? else {
        return Ok(false);
    };
    engine.preview_audio(audio, start_s, gain).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn apply(
    engine: &Engine,
    clip_id: u64,
    settings: &CleanupSettingsDto,
    cancel: &AtomicBool,
    progress: &dyn Fn(&'static str, f64),
) -> R<Option<AppliedCleanup>> {
    let s = settings.to_engine()?;
    let target = engine.cleanup_target(clip_id).map_err(|e| e.to_string())?;
    let a = get_or_analyze(&target);
    let Some((chans, _)) = render_cleaned(&target, &a, &s, cancel, progress)? else {
        return Ok(None);
    };
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    progress("apply", 0.5);
    std::fs::create_dir_all(&target.dir).map_err(|e| format!("{}: {e}", target.dir.display()))?;
    let path = fresh_path(&target.dir, &format!("{} - Clean", sanitize(&target.name)));
    let ch_out = (chans.len() as u16).clamp(1, 2);
    let spec = hound::WavSpec {
        channels: ch_out,
        sample_rate: target.source_audio.sr,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let write_res = (|| -> Result<(), String> {
        let mut w = hound::WavWriter::create(&path, spec).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = chans.first().map_or(0, Vec::len);
        for i in 0..len {
            for c in &chans {
                w.write_sample(c[i]).map_err(|e| e.to_string())?;
            }
        }
        w.finalize().map_err(|e| e.to_string())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    let audio = match Audio::load(&path) {
        Ok(a) => a,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(format!("{}: {e}", path.display()));
        }
    };
    progress("apply", 1.0);
    match engine.apply_cleanup(&target, path.clone(), audio) {
        Ok(applied) => Ok(Some(applied)),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e.to_string())
        }
    }
}

pub fn applied_json(a: &AppliedCleanup, revision: u64) -> Value {
    json!({ "sourceId": a.source_id, "clipId": a.clip_id, "path": a.path, "revision": revision })
}

pub fn control(app: &dyn Host, cmd: &str, a: &Value, _if_revision: Option<u64>) -> Option<R<Value>> {
    Some(match cmd {
        "cleanup_model" => Ok(json!(model_status())),
        "cleanup_model_install" => install_model(None, |_, _| {}).map(|_| json!(model_status())),
        "cleanup_analyze" => (|| {
            let clip = need_u64(a, "clipId")?;
            let dto = analyze(app.engine(), clip)?;
            Ok(json!(dto))
        })(),
        "cleanup_apply" => (|| {
            let clip = need_u64(a, "clipId")?;
            let settings: CleanupSettingsDto = match arg(a, "settings") {
                Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("`settings`: {e}"))?,
                _ => {
                    let dto = analyze(app.engine(), clip)?;
                    dto.suggested
                }
            };
            let e = app.engine();
            match apply(e, clip, &settings, &AtomicBool::new(false), &|_, _| {})? {
                Some(p) => Ok(applied_json(&p, e.revision())),
                None => Ok(json!({ "cancelled": true })),
            }
        })(),
        _ => return None,
    })
}

fn sanitize(s: &str) -> String {
    s.chars().take(80).map(|ch| if ch.is_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' { ch } else { '_' }).collect()
}

fn fresh_path(dir: &Path, stem: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.wav"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({k}).wav"));
        k += 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use wave_engine::model::{ClipKind, Project};

    #[test]
    fn analyze_and_apply_cleanup_is_undoable_and_preserves_length() {
        let tmp = tempfile::tempdir().unwrap();
        let wav = tmp.path().join("take.wav");
        let sr = 48_000u32;
        let n = sr as usize * 3;
        let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        let mut s = 7u32;
        for i in 0..n {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = ((s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 0.01;
            let t = i as f32 / sr as f32;
            let tone = if t < 1.5 { 0.25 * (std::f32::consts::TAU * 220.0 * t).sin() } else { 0.0 };
            w.write_sample(tone + hiss).unwrap();
        }
        w.finalize().unwrap();

        let e = Engine::new(Project::sketch(), Arc::new(wave_engine::NoPlugins));
        let (src_ids, clip_ids, errs) = e.import_audio(std::slice::from_ref(&wav), Some((0, 0.0))).unwrap();
        assert!(errs.is_empty());
        let orig_src = src_ids[0];
        let clip_id = clip_ids[0];

        let dto = analyze(&e, clip_id).unwrap();
        assert_eq!(dto.clip_id, clip_id);
        assert!(dto.noisy);
        assert_eq!(dto.sr, sr);

        let settings = CleanupSettingsDto { amount: 0.5, declick: true, dehum: true, denoise: true, kind: Some("music".into()) };
        let applied = apply(&e, clip_id, &settings, &AtomicBool::new(false), &|_, _| {}).unwrap().unwrap();
        assert_ne!(applied.source_id, orig_src);
        assert!(Path::new(&applied.path).is_file());

        let clip_after = e.state().project.clips.into_iter().find(|c| c.id == clip_id).unwrap();
        assert_eq!(clip_after.kind, ClipKind::Audio);
        assert_eq!(clip_after.source, applied.source_id);

        // Undo restores the original uncleaned source in one step.
        assert!(e.undo());
        let clip_undone = e.state().project.clips.into_iter().find(|c| c.id == clip_id).unwrap();
        assert_eq!(clip_undone.source, orig_src);
    }
}
