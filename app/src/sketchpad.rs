//! One optional session. Its discarded candidates live only for the lifetime of the window.
use crate::{actions, App};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use wave_engine::sources::Audio;
use wave_loop_sketchpad::{Request, Runtime};

struct Take {
    dir: tempfile::TempDir,
    audio: Arc<Audio>,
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
fn runtime_dir() -> PathBuf {
    std::env::var_os("SYNKOPA_SKETCHPAD_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::library::library_dir().with_file_name("Loop Sketchpad"))
}
fn current<'a>(s: &'a mut Option<Session>, id: &str) -> Result<&'a mut Session, String> {
    s.as_mut().filter(|s| s.id == id).ok_or_else(|| "Sketchpad session closed.".into())
}
pub fn open(app: &App, id: String) -> Result<Value, String> {
    if id.is_empty() || id.len() > 80 {
        return Err("Invalid Sketchpad session.".into());
    }
    let root = runtime_dir();
    let mut slot = SESSION.lock();
    if let Some(old) = slot.take() {
        if let Some(c) = old.busy {
            c.store(true, Ordering::Release);
        }
        app.engine.preview_stop();
    }
    *slot = Some(Session { id, takes: vec![], busy: None });
    Ok(json!({"ready":Runtime::from_dir(&root).ready(),"root": root}))
}
pub fn close(app: &App, id: &str) {
    let mut slot = SESSION.lock();
    if current(&mut slot, id).is_ok() {
        if let Some(c) = slot.take().and_then(|s| s.busy) {
            c.store(true, Ordering::Release);
        }
        app.engine.preview_stop();
    }
}
/// A normal desktop exit must reap the optional child before the process disappears.
pub fn shutdown() {
    let old = SESSION.lock().take();
    if let Some(flag) = old.and_then(|s| s.busy) {
        flag.store(true, Ordering::Release);
    }
    drop(RENDER.lock());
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
        if s.busy.is_some() || s.takes.len() >= 3 {
            return Err("Start a new set of takes.".into());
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
        let audio = Audio::load(&dir.path().join("loop.wav")).map_err(|e| e.to_string())?;
        Ok((Arc::new(Take { dir, audio: Arc::new(audio), beats: f64::from(req.bars) * 4.0, bpm: req.bpm, seed: req.seed }), rendered))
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
    Ok(json!({"index":index, "peaks":rendered.peaks}))
}
pub fn audition(app: &App, id: &str, index: Option<usize>, anchor: Option<f64>) -> Result<(), String> {
    let mut slot = SESSION.lock();
    let s = current(&mut slot, id)?;
    if let Some(index) = index {
        let take = s.takes.get(index).ok_or("Unknown take")?;
        app.engine.preview_loop(take.audio.clone(), take.beats, anchor).map_err(|e| e.to_string())
    } else {
        app.engine.preview_stop();
        Ok(())
    }
}
pub fn place(app: &App, id: &str, index: usize, track: u32, beat: f64) -> Result<Value, String> {
    let take = current(&mut SESSION.lock(), id)?.takes.get(index).cloned().ok_or("Unknown take")?;
    let root = wave_engine::engine::scratch_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    // The chosen file survives closing and undo/redo; Save copies it into the project audio folder.
    let prefix = format!("Loop {} BPM {:08x} ", take.bpm, take.seed);
    let mut dest = tempfile::Builder::new().prefix(&prefix).suffix(".wav").tempfile_in(root).map_err(|e| e.to_string())?;
    let mut src = std::fs::File::open(take.dir.path().join("loop.wav")).map_err(|e| e.to_string())?;
    std::io::copy(&mut src, &mut dest).map_err(|e| e.to_string())?;
    let (_, path) = dest.keep().map_err(|e| e.to_string())?;
    let placed = actions::import(app, &json!({"paths":[path],"track":track,"beat":beat}));
    if placed.is_err() {
        let _ = std::fs::remove_file(path);
    }
    placed
}
