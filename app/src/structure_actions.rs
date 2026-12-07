use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use wave_engine::errors::ERR_NO_STRUCTURE_MODEL;
use wave_engine::Engine;

use crate::{actions::R, models};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureModelStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub installed: bool,
    pub license_note: &'static str,
    pub license_url: &'static str,
    pub path: String,
}

pub fn status() -> StructureModelStatus {
    let path = wave_structure::model_path();
    StructureModelStatus {
        id: wave_structure::MODEL_ID,
        name: wave_structure::MODEL_NAME,
        bytes: wave_structure::MODEL_BYTES,
        installed: path.is_file(),
        license_note: wave_structure::LICENSE_NOTE,
        license_url: wave_structure::LICENSE_URL,
        path: path.display().to_string(),
    }
}

pub fn download() -> models::Download {
    models::Download {
        url: wave_structure::MODEL_URL,
        sha256: wave_structure::MODEL_SHA256,
        bytes: wave_structure::MODEL_BYTES,
        dst: wave_structure::model_path(),
    }
}

// One install and one analysis can run independently. Keep the token tied to the
// job so a delayed cancel for a different clip cannot interrupt the current one.
static INSTALL: Mutex<Option<Job>> = Mutex::new(None);
static ANALYSIS: Mutex<Option<Job>> = Mutex::new(None);

struct Job {
    clip: Option<u64>,
    cancelled: Arc<AtomicBool>,
}

pub struct ActiveJob {
    slot: &'static Mutex<Option<Job>>,
    pub cancelled: Arc<AtomicBool>,
}

impl Drop for ActiveJob {
    fn drop(&mut self) {
        *self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

pub fn begin(clip: Option<u64>) -> R<ActiveJob> {
    let slot = if clip.is_some() { &ANALYSIS } else { &INSTALL };
    // a cancelled job (the dialog was closed) holds the slot until its next progress check:
    // reopening the dialog waits for it instead of failing
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut active = loop {
        let active = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match active.as_ref() {
            Some(job) if job.cancelled.load(Ordering::Relaxed) && std::time::Instant::now() < deadline => {
                drop(active);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            _ => break active,
        }
    };
    if active.is_some() {
        return Err("a song structure operation is already in progress".into());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    *active = Some(Job { clip, cancelled: cancelled.clone() });
    Ok(ActiveJob { slot, cancelled })
}

pub fn cancel(clip: Option<u64>) {
    let slot = if clip.is_some() { &ANALYSIS } else { &INSTALL };
    if let Some(job) = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().filter(|job| job.clip == clip) {
        job.cancelled.store(true, Ordering::Relaxed);
    }
}

pub fn install(progress: impl Fn(u64, u64)) -> R<StructureModelStatus> {
    let job = begin(None)?;
    models::fetch(&download(), Some(&job.cancelled), progress).map_err(|error| {
        if error == models::DOWNLOAD_CANCELLED {
            wave_engine::errors::ERR_CANCELLED.into()
        } else {
            error
        }
    })?;
    Ok(status())
}

pub fn ensure_model(engine: &Engine) -> R<()> {
    if engine.has_structure_model() {
        return Ok(());
    }
    let path = wave_structure::model_path();
    if !path.is_file() {
        return Err(format!("{ERR_NO_STRUCTURE_MODEL} song section detection needs the all-in-one model"));
    }
    engine.set_structure_model(Arc::new(wave_structure::AllInOne::load(&path)?));
    Ok(())
}
