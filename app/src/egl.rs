//! Linux GUI startup, before GTK, WebKit or any worker threads.
//!
//! libglvnd stops looking for vendors as soon as it sees an explicit list,
//! even if every path in it has disappeared. WebKitGTK 2.50 then aborts its
//! web process with EGL_BAD_PARAMETER, even with CPU painting enabled.
use std::ffi::OsStr;

const FILES: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
const DIRS: &str = "__EGL_VENDOR_LIBRARY_DIRS";

/// Only discard a list when every entry is demonstrably missing. Preserve
/// mixed lists, their order, and anything we cannot inspect (e.g. permissions).
fn stale(list: &OsStr) -> bool {
    std::env::split_paths(list).all(|path| matches!(path.try_exists(), Ok(false)))
}

pub fn restore_vendor_discovery() {
    // Match libglvnd precedence. A file list shadows even valid directory overrides.
    for key in [FILES, DIRS] {
        let Some(paths) = std::env::var_os(key) else { continue };
        if !stale(&paths) {
            break;
        }
        eprintln!("Synkopa: ignoring {key} for this launch because none of its paths exist");
        std::env::remove_var(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::join_paths;

    #[test]
    fn falls_back_only_when_all_the_configured_paths_are_missing() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let old = dir.join("old.json");
        let current = dir.join("driver.json");
        let both = join_paths([&old, &current]).unwrap();
        assert!(stale(old.as_os_str()));
        assert!(stale(&both));
        assert!(stale(dir.join("removed").as_os_str()));

        std::fs::write(&current, "{}").unwrap();
        assert!(!stale(&both));
        assert!(!stale(current.as_os_str()));
        assert!(!stale(dir.as_os_str()));
    }

    #[test]
    fn keeps_an_override_when_a_path_cannot_be_checked() {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("loop");
        std::os::unix::fs::symlink(&link, &link).unwrap();
        assert!(link.try_exists().is_err());
        assert!(!stale(link.as_os_str()));
    }
}
