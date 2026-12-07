//! One optional session. Its discarded candidates live only for the lifetime of the window.
use crate::{actions, models, App};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::Manager;
use wave_engine::sources::Audio;
use wave_loop_sketchpad::{RepaintOptions, Request, Runtime};

#[derive(Clone)]
struct Take {
    dir: Arc<tempfile::TempDir>,
    file: Arc<tempfile::TempPath>,
    frames: usize,
    gain: f32,
    beats: f64,
    bpm: f64,
    seed: u32,
}
struct Session {
    id: String,
    takes: Vec<Arc<Take>>,
    busy: Option<Arc<AtomicBool>>,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
// Superseded jobs must exit before another model is loaded.
static RENDER: Mutex<()> = Mutex::new(());
static EXITING: AtomicBool = AtomicBool::new(false);
fn runtime_dir() -> PathBuf {
    std::env::var_os("SYNKOPA_SKETCHPAD_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::library::library_dir().with_file_name("Loop Sketchpad"))
}
struct VariationModel {
    label: &'static str,
    file: &'static str,
    url: &'static str,
    sha: &'static str,
    bytes: u64,
}
macro_rules! dit {
    ($label:literal,$file:literal,$sha:literal,$bytes:literal) => {
        VariationModel {
            label: $label,
            file: $file,
            url: concat!("https://huggingface.co/Serveurperso/ACE-Step-1.5-GGUF/resolve/666ac70204440867d8c01ba4b119cc79c95b370a/", $file),
            sha: $sha,
            bytes: $bytes,
        }
    };
}
const VARIATION_MODELS: &[VariationModel] = &[
    dit!("Turbo", "acestep-v15-turbo-Q4_K_M.gguf", "55b4d8514850f3d0f82536f37e99673aaf48df802b5ae5b153eea32a2e2daa5e", 1445710272),
    dit!("Base", "acestep-v15-base-Q4_K_M.gguf", "942ec6a7bc11a40809af5f337063f2af2acc63e4fcd4a92b0cb42dc2bc7c41e8", 1445710208),
    dit!("XL Turbo", "acestep-v15-xl-turbo-Q4_K_M.gguf", "475e60e8644b1f91eebc0cd25f24c060bed06e64a862b4e60ffafe634c740478", 2989922688),
    dit!("XL Base", "acestep-v15-xl-base-Q4_K_M.gguf", "13b08ac84e0cdca8ac770d6bc12842046113c9479ddcedd2672ac87ac458ff78", 2989922656),
];
pub fn variation_choices(gpu: Option<&std::path::Path>) -> Value {
    let (rt, devices) = Runtime::variation_runtime(&runtime_dir(), gpu);
    let models: Vec<_> = VARIATION_MODELS
        .iter()
        .map(|m| json!({"id":m.file,"name":m.label,"bytes":m.bytes,"installed":rt.models.join(m.file).is_file()}))
        .collect();
    json!({"models":models,"ready":!devices.is_empty() && wave_loop_sketchpad::MODELS[1..].iter().all(|f| rt.models.join(f).is_file()),"devices":devices})
}
// The one model download in flight; Cancel and app exit stop it between chunks.
static DOWNLOAD: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
pub fn download_variation_model(id: &str, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let m = VARIATION_MODELS.iter().find(|m| m.file == id).ok_or("Unknown variation model.")?;
    let stop = Arc::new(AtomicBool::new(EXITING.load(Ordering::Acquire)));
    {
        let mut slot = DOWNLOAD.lock();
        if slot.is_some() {
            return Err("A model download is already running.".into());
        }
        *slot = Some(stop.clone());
    }
    let result = models::fetch(
        &models::Download { dst: runtime_dir().join("models").join(m.file), url: m.url, sha256: m.sha, bytes: m.bytes },
        Some(&stop),
        progress,
    );
    *DOWNLOAD.lock() = None;
    result
}
pub fn cancel_variation_download() {
    if let Some(stop) = &*DOWNLOAD.lock() {
        stop.store(true, Ordering::Release);
    }
}
pub fn packaged_gpu(app: &App) -> Option<PathBuf> {
    Some(app.handle.get()?.path().resource_dir().ok()?.join("sketchpad").join(format!("ace-synth-gpu{}", std::env::consts::EXE_SUFFIX)))
}
pub fn generate_variation(
    engine: &wave_engine::Engine,
    input: wave_engine::engine::VariationInput,
    direction: &str,
    options: &RepaintOptions,
    gpu: Option<&std::path::Path>,
) -> Result<u64, String> {
    let _worker = RENDER.try_lock().ok_or("Another ACE-Step render is running.")?;
    let (runtime, devices) = Runtime::variation_runtime(&runtime_dir(), gpu);
    if !options.device.is_empty() && !devices.contains(&options.device) {
        return Err(format!("Device {} is unavailable. Select Auto or another device.", options.device));
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    input.write_context(&dir.path().join("context.wav")).map_err(|e| e.to_string())?;
    let caption = if direction.trim().is_empty() {
        "A variation of this instrumental phrase, retaining its instrument, tone and groove."
    } else {
        direction.trim()
    };
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
    let path = wave_loop_sketchpad::repaint(&runtime, dir.path(), caption, input.duration, input.mask, seed, options, || {
        EXITING.load(Ordering::Acquire)
    })?;
    engine.place_variation(input, &path).map_err(|e| e.to_string())
}
pub fn bundled(app: &App) -> Option<PathBuf> {
    let dir = app.handle.get()?.path().resource_dir().ok()?;
    Some(dir.join("sketchpad").join(format!("ace-synth{}", std::env::consts::EXE_SUFFIX))).filter(|p| p.is_file())
}

pub fn install(packaged: Option<PathBuf>, id: &str, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let root = runtime_dir();
    let runtime = Runtime::from_dir(&root);

    if !runtime.exe.is_file() && packaged.is_none() {
        return Err("The CPU renderer is missing from this build.".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut slot = SESSION.lock();
        let s = current(&mut slot, id)?;
        if s.busy.is_some() {
            return Err("Sketchpad is busy.".into());
        }
        s.busy = Some(stop.clone());
    }
    let result = (|| {
        let _worker = RENDER.lock();
        macro_rules! model {
            ($name:literal,$sha:literal,$bytes:literal) => {
                models::Download {
                    url: concat!(
                        "https://huggingface.co/Serveurperso/ACE-Step-1.5-GGUF/resolve/666ac70204440867d8c01ba4b119cc79c95b370a/",
                        $name
                    ),
                    dst: runtime.models.join($name),
                    sha256: $sha,
                    bytes: $bytes,
                }
            };
        }
        let files = [
            model!("acestep-v15-turbo-Q4_K_M.gguf", "55b4d8514850f3d0f82536f37e99673aaf48df802b5ae5b153eea32a2e2daa5e", 1445710272),
            model!("Qwen3-Embedding-0.6B-Q8_0.gguf", "972f23255e46adfe744a0eb9a0039f3c63988f65753b0968d776e8b27168c321", 784144960),
            model!("vae-BF16.gguf", "0599862ac5d15cd308e1d2e368373aea6c02e25ebd1737ad4a4562a0901b0ef8", 337420928),
        ];
        let total = files.iter().map(|d| d.bytes).sum();
        let mut done = 0;
        for d in files {
            if stop.load(Ordering::Acquire) {
                return Err(models::DOWNLOAD_CANCELLED.into());
            }
            models::fetch(&d, Some(&stop), |n, _| progress(done + n, total))?;
            done += d.bytes;
            progress(done, total);
        }
        if !runtime.exe.is_file() {
            let src = packaged.ok_or("CPU renderer unavailable")?;
            let tmp = tempfile::NamedTempFile::new_in(&root).map_err(|e| e.to_string())?;
            std::fs::copy(src, tmp.path()).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            tmp.persist(&runtime.exe).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    current(&mut SESSION.lock(), id)?.busy = None;
    result
}
fn current<'a>(s: &'a mut Option<Session>, id: &str) -> Result<&'a mut Session, String> {
    s.as_mut().filter(|s| s.id == id).ok_or_else(|| "Sketchpad session closed.".into())
}
pub fn open(app: &dyn actions::Host, id: String, packaged: Option<PathBuf>) -> Result<Value, String> {
    if id.is_empty() || id.len() > 80 {
        return Err("Invalid Sketchpad session.".into());
    }
    let root = runtime_dir();
    let mut slot = SESSION.lock();
    if let Some(old) = slot.take() {
        if let Some(c) = old.busy {
            c.store(true, Ordering::Release);
        }
        app.engine().preview_stop();
    }
    *slot = Some(Session { id, takes: vec![], busy: None });
    Ok(
        json!({"ready":Runtime::from_dir(&root).ready(),"root": root,"installable":Runtime::from_dir(&root).exe.is_file() || packaged.is_some()}),
    )
}
pub fn close(app: &dyn actions::Host, id: &str) {
    let mut slot = SESSION.lock();
    if current(&mut slot, id).is_ok() {
        if let Some(c) = slot.take().and_then(|s| s.busy) {
            c.store(true, Ordering::Release);
        }
        app.engine().preview_stop();
    }
}
/// A normal desktop exit must reap the optional child before the process disappears.
pub fn shutdown() {
    EXITING.store(true, Ordering::Release);
    cancel_variation_download();
    let old = SESSION.lock().take();
    if let Some(flag) = old.and_then(|s| s.busy) {
        flag.store(true, Ordering::Release);
    }
    drop(RENDER.lock());
}

pub fn resume_after_failed_update() {
    EXITING.store(false, Ordering::Release);
}

pub fn cancel(id: &str) {
    if let Ok(s) = current(&mut SESSION.lock(), id) {
        if let Some(c) = &s.busy {
            c.store(true, Ordering::Release);
        }
    }
}
pub fn generate(id: &str, req: Request) -> Result<Value, String> {
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut slot = SESSION.lock();
        let s = current(&mut slot, id)?;
        if s.busy.is_some() || s.takes.len() >= 16 {
            return Err("A render is already running or all 16 take slots are used.".into());
        }
        s.busy = Some(stop.clone());
    }
    let result: Result<_, String> = (|| {
        let _worker = RENDER.lock();
        if stop.load(Ordering::Acquire) {
            return Err("Cancelled.".into());
        }
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let rendered = wave_loop_sketchpad::render(&Runtime::from_dir(&runtime_dir()), &req, dir.path(), || stop.load(Ordering::Acquire))?;
        let file = dir.path().join("loop.wav");
        let file = Arc::new(tempfile::TempPath::try_from_path(file).map_err(|e| e.to_string())?);
        let audio = Audio::load(&file).map_err(|e| e.to_string())?;
        Ok((
            Arc::new(Take {
                dir: Arc::new(dir),
                file,
                frames: rendered.frames,
                gain: preview_gain(&audio),
                beats: f64::from(req.bars) * 4.0,
                bpm: req.bpm,
                seed: rendered.seed,
            }),
            rendered,
        ))
    })();
    let mut slot = SESSION.lock();
    let s = current(&mut slot, id)?;
    s.busy = None;
    let (take, rendered) = result?;
    if stop.load(Ordering::Acquire) {
        return Err("Cancelled.".into());
    }
    let index = s.takes.len();
    s.takes.push(take);
    Ok(json!({"index":index, "peaks":rendered.peaks, "start":rendered.start, "maxStart":rendered.max_start}))
}
pub fn audition(app: &dyn actions::Host, id: &str, index: Option<usize>, anchor: Option<f64>) -> Result<(), String> {
    if let Some(index) = index {
        let take = current(&mut SESSION.lock(), id)?.takes.get(index).cloned().ok_or("Unknown take")?;
        let audio = Audio::load(&take.file).map_err(|e| e.to_string())?;
        let mut slot = SESSION.lock();
        current(&mut slot, id)?;
        app.engine().preview_loop_at_gain(Arc::new(audio), take.beats, anchor, take.gain).map_err(|e| e.to_string())
    } else {
        let mut slot = SESSION.lock();
        current(&mut slot, id)?;
        app.engine().preview_stop();
        Ok(())
    }
}

fn preview_gain(audio: &Audio) -> f32 {
    let loudness = wave_engine::autovocal::stereo_lufs(audio.content(), audio.sr);
    let peak = audio.peak().max(0.0001);
    (10_f32.powf((-18.0 - loudness as f32) / 20.0)).min(4.0).min(0.89 / peak)
}

pub fn slip(id: &str, index: usize, start: usize) -> Result<Value, String> {
    let take = current(&mut SESSION.lock(), id)?.takes.get(index).cloned().ok_or("Unknown take")?;
    let (pcm, peaks) = wave_loop_sketchpad::slip(take.dir.path(), take.frames, start)?;
    let temp = tempfile::Builder::new().suffix(".wav").tempfile_in(take.dir.path()).map_err(|e| e.to_string())?;
    let spec = hound::WavSpec { channels: 2, sample_rate: 48000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::new(std::io::BufWriter::new(temp.as_file()), spec).map_err(|e| e.to_string())?;
    for s in pcm {
        writer.write_sample(s).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())?;
    let audio = Audio::load(temp.path()).map_err(|e| e.to_string())?;
    let gain = preview_gain(&audio);
    let mut slot = SESSION.lock();
    let dest = current(&mut slot, id)?.takes.get_mut(index).ok_or("Unknown take")?;
    if !Arc::ptr_eq(dest, &take) {
        return Err("Take changed during edit.".into());
    }
    let file = Arc::new(temp.into_temp_path());
    *dest = Arc::new(Take { file, gain, ..(*take).clone() });
    Ok(json!({"peaks":peaks,"start":start}))
}

pub fn place(app: &dyn actions::Host, id: &str, index: usize, track: u32, beat: f64) -> Result<Value, String> {
    let take = current(&mut SESSION.lock(), id)?.takes.get(index).cloned().ok_or("Unknown take")?;
    let root = wave_engine::engine::scratch_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    // The chosen file survives closing and undo/redo; Save copies it into the project audio folder.
    let prefix = format!("Loop {} BPM {:08x} ", take.bpm, take.seed);
    let mut dest = tempfile::Builder::new().prefix(&prefix).suffix(".wav").tempfile_in(root).map_err(|e| e.to_string())?;
    let mut src = std::fs::File::open(&**take.file).map_err(|e| e.to_string())?;
    std::io::copy(&mut src, &mut dest).map_err(|e| e.to_string())?;
    let (_, path) = dest.keep().map_err(|e| e.to_string())?;
    let placed = actions::import(app, &json!({"paths":[path],"track":track,"beat":beat}));
    if placed.is_err() {
        let _ = std::fs::remove_file(path);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{actions::Host, headless::Headless};
    use wave_engine::Project;

    /// Run with the installed renderer and an isolated source WAV (at least four seconds).
    #[test]
    #[ignore = "requires SYNKOPA_SKETCHPAD_HOME and SYNKOPA_TEST_VARIATION_INPUT"]
    fn native_variation_returns_an_unused_take() {
        let wav = PathBuf::from(std::env::var_os("SYNKOPA_TEST_VARIATION_INPUT").unwrap());
        let host = Headless::new(Project::empty());
        let e = host.engine();
        let dir = tempfile::tempdir().unwrap();
        e.save(&dir.path().join("Variation.synkopa")).unwrap();
        let (_, clips, errors) = e.import_audio(&[wav], Some((0, 0.0))).unwrap();
        assert!(errors.is_empty());
        let id = clips[0];
        let before = e.render(0.0, 8.0, 0.0, 48000).unwrap();
        let result = crate::actions::control(&host, "generate_variation", &json!({
            "clip":id,"from":4.0,"to":8.0,"direction":"Electric bass, syncopated phrase, same tone.",
            "options":{"model":std::env::var("SYNKOPA_TEST_MODEL").unwrap_or_default(),"device":std::env::var("SYNKOPA_TEST_DEVICE").unwrap_or_default()}
        }), None, None).unwrap();
        let take = result["take"].as_u64().unwrap();
        let p = e.project();
        let comp = &p.comps[0];
        assert!(!comp.regions.iter().any(|r| r.take == take));
        let t = comp.take(take).unwrap();
        assert_eq!((t.start, t.len), (4.0, 4.0));
        assert_eq!(before.len(), e.render(0.0, 8.0, 0.0, 48000).unwrap().len());
        assert!(e.undo());
        assert!(e.project().comps.is_empty());
        assert!(e.redo());
        let project_path = dir.path().join("Variation.synkopa");
        e.save(&project_path).unwrap();
        assert!(e.open(&project_path).unwrap().is_empty());
        assert!(e.project().comps[0].take(take).is_some());
    }

    // Opt-in: runs the actual packaged renderer and downloads any missing weights to the specified test cache.
    #[test]
    #[ignore = "requires SYNKOPA_SKETCHPAD_HOME and SYNKOPA_TEST_RENDERER, downloads up to 2.57 GB"]
    fn packaged_install_render_slip_and_place() {
        let home = std::env::var_os("SYNKOPA_SKETCHPAD_HOME").expect("dedicated test cache");
        let binary = PathBuf::from(std::env::var_os("SYNKOPA_TEST_RENDERER").expect("path to the packaged renderer"));
        assert!(binary.is_file() && PathBuf::from(home).is_absolute());
        let host = Headless::new(Project::sketch());
        let id = "test-real-renderer";
        open(&host, id.into(), Some(binary.clone())).unwrap();
        let pct = std::cell::Cell::new(0);
        install(Some(binary), id, |done, total| pct.set(100 * done / total)).unwrap();
        assert_eq!(pct.get(), 100);
        let req = Request {
            prompt: "Solo dry electric piano, D minor. No drums.".into(),
            bpm: 124.0,
            bars: 2,
            key: Some("D minor".into()),
            seed: 2019,
        };
        let r = generate(id, req).unwrap();
        assert_eq!(r["index"], 0);
        let mut rt = host.engine().create_rt(48000., 256);
        let mut l = [0.; 256];
        let mut rbuf = [0.; 256];
        let anchor = 12.;
        let rev = host.engine().revision();
        host.engine().play(anchor);
        audition(&host, id, Some(0), Some(anchor)).unwrap();
        for _ in 0..50 {
            rt.process(&mut l, &mut rbuf, None);
        }
        let new_start = if r["start"] == 0 { 480 } else { 0 };
        let adjusted = slip(id, 0, new_start).unwrap();
        assert_eq!(adjusted["start"], new_start);
        assert!(slip(id, 0, usize::MAX).is_err());
        audition(&host, id, Some(0), Some(anchor)).unwrap();
        for _ in 0..100 {
            rt.process(&mut l, &mut rbuf, None);
        }
        assert!(l.iter().any(|v| v.abs() > 1e-4));
        let take = current(&mut SESSION.lock(), id).unwrap().takes[0].clone();
        let expected = std::fs::read(&**take.file).unwrap();
        drop(take);
        audition(&host, id, None, None).unwrap();
        assert_eq!(rev, host.engine().revision());
        let inserted = place(&host, id, 0, 0, anchor).unwrap();
        assert_eq!(inserted["clipIds"].as_array().unwrap().len(), 1);
        close(&host, id);
        assert!(host.engine().undo() && host.engine().redo());
        let dir = tempfile::tempdir().unwrap();
        let project_path = dir.path().join("Groove.synkopa");
        host.engine().save(&project_path).unwrap();
        assert!(host.engine().open(&project_path).unwrap().is_empty());
        let project = host.engine().project();
        let clip = project.clips.iter().find(|c| c.id == inserted["clipIds"][0].as_u64().unwrap()).unwrap();
        assert_eq!(clip.start, anchor);
        assert_eq!(std::fs::read(&project.sources.last().unwrap().path).unwrap(), expected);
    }
}
