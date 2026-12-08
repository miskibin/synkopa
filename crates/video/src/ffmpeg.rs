//! Locating the ffmpeg binary the encoder pipes into: the `SYNKOPA_FFMPEG` override, then the
//! system's copy on PATH, then the app's own download under the tools directory (like the models
//! directory) — downloading only when neither exists, so an installed ffmpeg is never re-downloaded.

use std::path::{Path, PathBuf};

fn exe() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Where a download unpacks to: `<tools>/ffmpeg[.exe]`.
pub fn downloaded_path(tools: &Path) -> PathBuf {
    tools.join(exe())
}

/// `SYNKOPA_FFMPEG` names an ffmpeg binary explicitly (odd installs, tests).
fn override_path() -> Option<PathBuf> {
    std::env::var_os("SYNKOPA_FFMPEG").map(PathBuf::from)
}

/// An ffmpeg on the PATH, if any.
pub fn find_system() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(exe())).find(|p| p.is_file())
}

/// The binary to use, if one can be found without downloading. A set-but-missing
/// `SYNKOPA_FFMPEG` is reported, not silently ignored.
pub fn resolve(tools: &Path) -> Result<Option<PathBuf>, String> {
    if let Some(p) = override_path() {
        if p.is_file() {
            return Ok(Some(p));
        }
        return Err(format!("SYNKOPA_FFMPEG points at {}, which does not exist", p.display()));
    }
    if let Some(p) = find_system() {
        return Ok(Some(p));
    }
    let p = downloaded_path(tools);
    Ok(p.is_file().then_some(p))
}

/// The binary to use, downloading into `tools` if that is the only option left. `progress`
/// hears downloaded/total bytes while a download runs. `cancel` is checked before and after
/// each step: the fetch itself cannot be interrupted (the sidecar streams it in one call),
/// but a cancel is honored at every boundary around it, so the wait is bounded by one
/// download, not by unpacking after it.
pub fn ensure(tools: &Path, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<PathBuf, String> {
    if let Some(p) = resolve(tools)? {
        return Ok(p);
    }
    download(tools, cancel, progress)?;
    let p = downloaded_path(tools);
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("ffmpeg download finished but {} is missing", p.display()))
    }
}

/// Download and unpack ffmpeg into `tools` (once; every later export finds the binary).
pub fn download(tools: &Path, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
    std::fs::create_dir_all(tools).map_err(|e| format!("cannot create {}: {e}", tools.display()))?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let url = ffmpeg_sidecar::download::ffmpeg_download_url().map_err(|e| e.to_string())?;
    // the sidecar's callback is `Fn`, so the `FnMut` reporter goes through a cell
    let progress = std::cell::RefCell::new(progress);
    let archive = ffmpeg_sidecar::download::download_ffmpeg_package_with_progress(url, tools, |ev| {
        if let ffmpeg_sidecar::download::FfmpegDownloadProgressEvent::Downloading { total_bytes, downloaded_bytes } = ev {
            (progress.borrow_mut())(downloaded_bytes, Some(total_bytes));
        }
    })
    .map_err(|e| format!("ffmpeg download failed: {e}; install ffmpeg yourself (e.g. via the system package manager) and put it on the PATH to skip the download"))?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    ffmpeg_sidecar::download::unpack_ffmpeg(&archive, tools)
        .map_err(|e| format!("ffmpeg unpack failed: {e}; install ffmpeg yourself and put it on the PATH to skip the download"))?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_prefers_the_override_then_the_system_then_the_download() {
        let tools = std::env::temp_dir().join("wave-video-resolve-test");
        // no override: falls through to the system, which every CI runner and this rig has
        std::env::remove_var("SYNKOPA_FFMPEG");
        let system = find_system();
        assert_eq!(resolve(&tools).unwrap(), system);
        // a set-but-missing override is a truthful error, not a silent fallback
        std::env::set_var("SYNKOPA_FFMPEG", "/nowhere/ffmpeg");
        assert!(resolve(&tools).unwrap_err().contains("SYNKOPA_FFMPEG"));
        // an existing override wins over the system copy
        let fake = std::env::temp_dir().join("wave-video-fake-ffmpeg");
        std::fs::write(&fake, b"").unwrap();
        std::env::set_var("SYNKOPA_FFMPEG", &fake);
        assert_eq!(resolve(&tools).unwrap(), Some(fake.clone()));
        std::env::remove_var("SYNKOPA_FFMPEG");
        let _ = std::fs::remove_file(&fake);
    }
}
