//! Last UI checkpoint. Independent of the engine, plugin locks and fatal signal handlers.
//! Only the desktop main window sends these. A missing checkpoint is always OK.
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

// Wire format v1, see ui/src/lib/activity.ts. No arguments, device names or free text.
#[derive(Serialize, Deserialize, Clone)]
pub struct Activity {
    events: Vec<(u8, u32, i32)>,
    audio: Option<[u32; 6]>,
    state: [u32; 5],
}

#[derive(Serialize, Deserialize, Clone)]
struct Checkpoint {
    pid: u32,
    saved: u64,
    runtime: String,
    activity: Activity,
}

#[derive(Serialize)]
pub struct Context {
    runtime: String,
    previous: Option<Checkpoint>,
}

struct Session {
    path: PathBuf,
    _lock: File,
    previous: Option<Checkpoint>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Session {
    fn open(path: PathBuf, pid: Option<u32>) -> Option<Self> {
        let lock = File::options().create(true).truncate(false).write(true).open(path.with_extension("lock")).ok()?;
        lock.try_lock().ok()?;
        let previous = (|| {
            let f = File::open(&path).ok()?;
            if f.metadata().ok()?.len() > 4096 {
                return None;
            }
            let p: Checkpoint = serde_json::from_reader(f.take(4096)).ok()?;
            // A stale file, an interrupted write or a second app instance must not mix sessions.
            (Some(p.pid) == pid
                && now().checked_sub(p.saved)? < 86400
                && p.activity.events.len() <= 24
                && p.runtime.len() <= 384
                && p.runtime.chars().all(|c| c.is_ascii_alphanumeric() || " ._-=,()".contains(c)))
            .then_some(p)
        })();
        Some(Self { path, _lock: lock, previous })
    }

    fn save(&self, activity: Activity, runtime: String) -> std::io::Result<()> {
        if activity.events.len() > 24 {
            return Ok(());
        }
        let p = Checkpoint { pid: std::process::id(), saved: now(), runtime, activity };
        let mut f = tempfile::NamedTempFile::new_in(self.path.parent().unwrap_or_else(|| std::path::Path::new(".")))?;
        f.write_all(&serde_json::to_vec(&p)?)?;
        f.persist(&self.path)?;
        Ok(())
    }
}

fn runtime() -> String {
    static INFO: OnceLock<String> = OnceLock::new();
    INFO.get_or_init(|| {
        let webview = tauri::webview_version().unwrap_or_default();
        let mut parts = vec![format!("Synkopa {} ({} {})", crate::version(), std::env::consts::OS, std::env::consts::ARCH)];
        if !webview.is_empty() && webview.chars().all(|c| c.is_ascii_digit() || c == '.') {
            parts.push(format!("WebView {webview}"));
        }
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("APPIMAGE").is_some() {
                parts.push("AppImage".into());
            }
            for key in [
                "XDG_SESSION_TYPE",
                "GDK_BACKEND",
                "SYNKOPA_AUTO_WEBKIT_SHM",
                "WEBKIT_DMABUF_RENDERER_FORCE_SHM",
                "WEBKIT_FORCE_DMABUF_RENDERER",
                "WEBKIT_DISABLE_DMABUF_RENDERER",
                "WEBKIT_DISABLE_COMPOSITING_MODE",
            ] {
                if let Ok(value) = std::env::var(key) {
                    if matches!(value.as_str(), "x11" | "wayland" | "0" | "1") {
                        parts.push(format!("{key}={value}"));
                    }
                }
            }
        }
        parts.join(", ")
    })
    .clone()
}

fn session() -> &'static Mutex<Option<Session>> {
    static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();
    SESSION.get_or_init(|| {
        let path = wave_plugin_scan::data_file("report-session-v1.json");
        Mutex::new(path.and_then(|p| Session::open(p, crate::plugins::last_crash().map(|r| r.pid))))
    })
}

pub fn context() -> Context {
    let previous = session().lock().ok().and_then(|s| s.as_ref()?.previous.clone());
    Context { runtime: runtime(), previous }
}

pub fn save(activity: Activity) {
    if let Ok(s) = session().lock() {
        if let Some(s) = s.as_ref() {
            let _ = s.save(activity, runtime());
        }
    }
}

pub fn close() {
    // Drop ownership even if a final write was queued but hasn't started yet.
    if let Ok(mut s) = session().lock() {
        if let Some(s) = s.take() {
            let _ = std::fs::remove_file(&s.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_recent_checkpoint_from_the_right_process_survives() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        let pid = Some(std::process::id());
        let s = Session::open(path.clone(), None).unwrap();
        assert!(Session::open(path.clone(), pid).is_none());
        s.save(Activity { events: vec![(3, 10, -1)], audio: None, state: [0; 5] }, "Synkopa 1.2".into()).unwrap();
        drop(s);
        let read = |pid| Session::open(path.clone(), pid).unwrap().previous;
        assert!(read(None).is_none());
        assert!(read(Some(0)).is_none());
        let mut p = read(pid).unwrap();
        assert_eq!(p.activity.events, [(3, 10, -1)]);
        let mut malformed = p.clone();
        malformed.runtime = "/home/ann/private".into();
        std::fs::write(&path, serde_json::to_vec(&malformed).unwrap()).unwrap();
        assert!(read(pid).is_none());
        std::fs::write(&path, [0; 4097]).unwrap();
        assert!(read(pid).is_none());
        p.saved -= 86401;
        std::fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(read(pid).is_none());
        std::fs::write(&path, "{").unwrap();
        assert!(read(pid).is_none());
    }
}
