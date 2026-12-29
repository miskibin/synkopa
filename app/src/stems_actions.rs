//! "Extract stems" (FL Studio's *Extract stems from sample*): an audio clip split into drums,
//! bass, other and vocals by HTDemucs or Stem Fission, each stem a new track right below the
//! clip, the clip muted, one undo step. The same function answers the app's dialog (with
//! progress and cancel), the session socket and `synkopa --project FILE stems`.
//!
//! The separation runs off the engine lock: the region is copied out first
//! ([`wave_engine::Engine::stem_region`]), the stems stream to WAV files in the project's media
//! folder as the separator finishes them, and only then are they placed
//! ([`wave_engine::Engine::place_stems`]), which checks that the clip is still there.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::{json, Value};
use wave_engine::errors::ERR_NO_STEM_MODEL;
use wave_engine::sources::Audio;
use wave_engine::{Engine, PlacedStems, StemFile};

use crate::actions::{arg, need_u64, Host, R};
use crate::{fission, models};

/// Seconds of the source either side of the clip's region the separator also hears, so the
/// first and last notes are separated with what leads into them (not cut from silence).
pub const CONTEXT_S: f64 = 3.0;

/// The stems, in the model's order: id, the name new tracks get, their colour.
pub const STEMS: [(&str, &str, &str); 4] =
    [("drums", "Drums", "#e8a33d"), ("bass", "Bass", "#8f6ee8"), ("other", "Other", "#47b8a8"), ("vocals", "Vocals", "#e05a8a")];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemModelStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub installed: bool,
    pub license_note: &'static str,
    pub license_url: &'static str,
    pub path: String,
    pub runtime_needed: bool,
    pub stems: Vec<&'static str>,
}

fn status_of(m: &'static wave_stems::ModelInfo) -> StemModelStatus {
    let path = wave_stems::model_path_for(m.id);
    StemModelStatus {
        id: m.id,
        name: m.name,
        bytes: m.bytes,
        installed: path.is_file(),
        license_note: wave_stems::LICENSE_NOTE,
        license_url: wave_stems::LICENSE_URL,
        path: path.display().to_string(),
        runtime_needed: false,
        stems: m.stems.to_vec(),
    }
}

pub fn status() -> StemModelStatus {
    status_of(&wave_stems::STANDARD)
}

pub fn statuses() -> Vec<StemModelStatus> {
    wave_stems::MODELS.iter().map(status_of).chain(fission::models().iter().map(fission::Spec::status)).collect()
}

pub fn selected(id: Option<&str>) -> R<StemModelStatus> {
    let Some(id) = id else { return Ok(status()) };
    let all = statuses();
    all.iter()
        .find(|m| m.id == id)
        .cloned()
        .ok_or_else(|| format!("no stem model `{id}` (has: {})", all.iter().map(|m| m.id).collect::<Vec<_>>().join(", ")))
}

fn model_of(a: &Value) -> R<StemModelStatus> {
    selected(arg(a, "model").map(|v| v.as_str().ok_or("`model`: a model id (see `stems_models`)")).transpose()?)
}

pub fn install(m: &StemModelStatus, cancel: &AtomicBool, progress: impl Fn(u64, u64)) -> R<StemModelStatus> {
    if let Some(spec) = fission::models().iter().find(|x| x.id == m.id) {
        spec.install(cancel, progress)?;
    } else {
        let info = wave_stems::model_info(m.id).ok_or("unknown stem model")?;
        models::fetch(&download_for(info), Some(cancel), progress)?;
    }
    selected(Some(m.id))
}

pub fn download_for(m: &wave_stems::ModelInfo) -> models::Download {
    models::Download { url: m.url, sha256: m.sha256, bytes: m.bytes, dst: wave_stems::model_path_for(m.id) }
}

#[cfg(test)]
pub fn download() -> models::Download {
    download_for(&wave_stems::STANDARD)
}

pub fn control(app: &dyn Host, cmd: &str, a: &Value, _if_revision: Option<u64>) -> Option<R<Value>> {
    Some(match cmd {
        "stems_model" => model_of(a).map(|m| json!(m)),
        "stems_models" => Ok(json!(statuses())),
        // the install answers with the installed model's own status, as it always has —
        // the whole table is the `stems_models` listing, not an install response
        "stems_model_install" => {
            let m = match model_of(a) {
                Ok(m) => m,
                Err(e) => return Some(Err(e)),
            };
            install(&m, &AtomicBool::new(false), |_, _| {}).map(|s| json!(s))
        }
        "extract_stems" => (|| {
            let clip = need_u64(a, "clipId")?;
            let m = model_of(a)?;
            let which = if m.id == "dereverb" && arg(a, "stems").is_none() { vec!["vocals".into()] } else { stems_arg(a)? };
            let e = app.engine();
            match extract_for(e, clip, &which, &m, &AtomicBool::new(false), &|_, _| {})? {
                Some(p) => Ok(placed_json(&p, e.revision())),
                None => Ok(json!({ "cancelled": true })),
            }
        })(),
        _ => return None,
    })
}

/// `stems`: the ids to extract (default: all four), in any order.
pub fn stems_arg(a: &Value) -> R<Vec<String>> {
    match arg(a, "stems") {
        None | Some(Value::Null) => Ok(STEMS.iter().map(|s| s.0.to_string()).collect()),
        Some(Value::Array(v)) => {
            v.iter().map(|x| x.as_str().map(str::to_owned).ok_or("`stems`: a list of stem names".to_string())).collect()
        }
        Some(Value::String(s)) => Ok(s.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect()),
        Some(_) => Err("`stems`: a list of stem names for this model".into()),
    }
}

pub fn placed_json(p: &PlacedStems, revision: u64) -> Value {
    json!({ "sourceIds": p.source_ids, "clipIds": p.clip_ids, "track": p.track, "mutedClip": p.muted_clip, "revision": revision })
}

pub fn extract_for(
    engine: &Engine,
    clip_id: u64,
    which: &[String],
    info: &StemModelStatus,
    cancel: &AtomicBool,
    progress: &dyn Fn(&'static str, f64),
) -> R<Option<PlacedStems>> {
    let labels: &[(&str, &str, &str)] =
        if info.id == "dereverb" { &[("vocals", "Dry vocal", "#e05a8a"), ("reverb", "Reverb", "#8f6ee8")] } else { &STEMS };
    let picked: Vec<usize> = (0..labels.len())
        .filter(|&i| info.stems.contains(&labels[i].0) && which.iter().any(|w| w.eq_ignore_ascii_case(labels[i].0)))
        .collect();
    if let Some(bad) = which.iter().find(|w| !info.stems.iter().any(|s| s.eq_ignore_ascii_case(w))) {
        return Err(format!("no stem called `{bad}` ({})", info.stems.join(", ")));
    }
    if picked.is_empty() {
        return Err("pick at least one stem".into());
    }
    if !info.installed {
        return Err(format!(
            "{ERR_NO_STEM_MODEL} the stem separation model is not installed ({} MB download; `synkopa stems --install --model {}` or the Extract stems dialog)",
            (info.bytes as f64 / 1e6).round(),info.id
        ));
    }
    let _one = wave_stems::separation_slot()?;
    progress("prepare", 0.0);
    let region = engine.stem_region(clip_id, CONTEXT_S).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&region.dir).map_err(|e| format!("{}: {e}", region.dir.display()))?;
    let paths: Vec<PathBuf> =
        picked.iter().map(|&i| fresh_path(&region.dir, &format!("{} - {}", sanitize(&region.name), labels[i].1))).collect();
    let cleanup = |paths: &[PathBuf]| {
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    };
    if let Some(spec) = fission::models().iter().find(|x| x.id == info.id) {
        progress("load", 0.0);
        let outputs = picked.iter().zip(&paths).map(|(&i, p)| (labels[i].0, p.clone())).collect::<Vec<_>>();
        let result = spec.separate(&region.data, region.sr, &outputs, cancel, progress);
        if result.is_err() || cancel.load(Ordering::Relaxed) {
            cleanup(&paths);
            return match result {
                Err(e) if e != models::DOWNLOAD_CANCELLED => Err(e),
                _ => Ok(None),
            };
        }
    } else {
        let model = wave_stems::model_path_for(info.id);
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = region.data.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip();
        if region.sr != wave_stems::SR {
            // HTDemucs runs at 44.1 kHz; the stems stay there (any rate plays, and resampling them
            // back would only cost time and a second filter)
            let (from, to) = (f64::from(region.sr), f64::from(wave_stems::SR));
            (l, r) = std::thread::scope(|s| {
                let a = s.spawn(|| wave_stems::resample(&l, from, to));
                let b = wave_stems::resample(&r, from, to);
                (a.join().unwrap_or_default(), b)
            });
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        progress("load", 0.0);
        let sep = wave_stems::Separator::load(&model, wave_stems::default_threads())?;
        let idx: Vec<usize> = picked
            .iter()
            .map(|&i| {
                sep.sources().iter().position(|s| s == labels[i].0).ok_or(format!("the installed model has no `{}` stem", labels[i].0))
            })
            .collect::<R<_>>()?;
        let spec =
            hound::WavSpec { channels: 2, sample_rate: wave_stems::SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writers = Vec::with_capacity(paths.len());
        for p in &paths {
            match hound::WavWriter::create(p, spec) {
                Ok(w) => writers.push(w),
                Err(e) => {
                    drop(writers);
                    cleanup(&paths);
                    return Err(format!("{}: {e}", p.display()));
                }
            }
        }
        let full_source = region.from_s == 0.0 && region.data.len() == region.source_audio.frames * 2;
        let cache_bytes = l.len().saturating_mul(4 * size_of::<f32>());
        let cache_order = wave_structure::INPUT_STEMS.map(|name| sep.sources().iter().position(|s| s == name));
        let mut structure_stems = match cache_order {
            [Some(bass), Some(drums), Some(other), Some(vocals)] if full_source && cache_bytes <= 256 * 1024 * 1024 => {
                let stems = std::array::from_fn(|_| Vec::with_capacity(l.len()));
                Some(([bass, drums, other, vocals], stems))
            }
            _ => None,
        };
        let res = sep.separate(
            &l,
            &r,
            |f| {
                progress("separate", f64::from(f));
                !cancel.load(Ordering::Relaxed)
            },
            |stems| {
                if let Some((order, mono)) = &mut structure_stems {
                    for (dest, &index) in mono.iter_mut().zip(order.iter()) {
                        wave_structure::append_mono(dest, &stems[index]);
                    }
                }
                for (w, &i) in writers.iter_mut().zip(&idx) {
                    for v in &stems[i] {
                        w.write_sample(*v).map_err(|e| e.to_string())?;
                    }
                }
                Ok(())
            },
        );
        // the model's memory goes before the stems are decoded
        drop(sep);
        drop((l, r));
        let finished: Result<(), String> = writers.into_iter().try_for_each(|w| w.finalize().map_err(|e| e.to_string()));
        match res {
            Err(wave_stems::Error::Cancelled) => {
                cleanup(&paths);
                return Ok(None);
            }
            Err(e) => {
                cleanup(&paths);
                return Err(e.to_string());
            }
            Ok(()) => {}
        }
        if let Err(e) = finished {
            cleanup(&paths);
            return Err(format!("writing the stems: {e}"));
        }
        if cancel.load(Ordering::Relaxed) {
            cleanup(&paths);
            return Ok(None);
        }
        if let Some((_, stems)) = structure_stems {
            engine.cache_structure_stems(&region.clip, &region.source_audio, std::sync::Arc::new(stems));
        }
    }
    progress("place", 1.0);
    let mut files = Vec::with_capacity(paths.len());
    for (p, &i) in paths.iter().zip(&picked) {
        match Audio::load(p) {
            Ok(audio) => files.push(StemFile { label: labels[i].1.into(), color: labels[i].2.into(), path: p.clone(), audio }),
            Err(e) => {
                cleanup(&paths);
                return Err(format!("{}: {e}", p.display()));
            }
        }
    }
    match engine.place_stems(&region, files) {
        Ok(p) => Ok(Some(p)),
        Err(e) => {
            cleanup(&paths);
            Err(e.to_string())
        }
    }
}

/// Like the engine's media names: letters, digits, spaces, `-` and `_`.
fn sanitize(s: &str) -> String {
    // short enough that the folder, the stem name and a counter stay far below Windows' MAX_PATH
    s.chars().take(80).map(|ch| if ch.is_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' { ch } else { '_' }).collect()
}

/// `dir/stem.wav`, or `dir/stem (2).wav` … when taken (never overwrite media another project uses).
fn fresh_path(dir: &Path, stem: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.wav"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({k}).wav"));
        k += 1;
    }
    p
}
