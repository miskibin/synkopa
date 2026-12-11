//! Crash-proof CLAP discovery built on `wave-plugin-scan`.
//!
//! Unknown `.clap` modules are probed in isolated child processes with a
//! timeout; results are cached in `clap-scan-cache.json` keyed by binary size +
//! mtime, and crashing/hanging modules go to `clap-blocklist.txt`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use wave_plugin_scan::{ModuleScan, ScanLists, ScanTarget, WorkerHandler, WorkerSpawn};

use crate::module::{has_clap_extension, resolve_binary, Module};

const MAX_SCAN_DEPTH: usize = 8;

/// One CLAP plugin, as the plugin browser lists it and a project stores it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    /// The `.clap` file (Linux/Windows) or `.clap` bundle directory (macOS).
    pub path: String,
    /// The CLAP plugin ID string (e.g. `"com.u-he.diva"`).
    pub cid: String,
    pub name: String,
    pub vendor: String,
    /// Features joined by `" | "` (e.g. `"Instrument | Synthesizer"`).
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScannedPlugin {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) vendor: String,
    pub(crate) version: String,
    pub(crate) features: Vec<String>,
    #[serde(skip)]
    pub(crate) path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Instrument,
    Effect,
}

impl Kind {
    pub(crate) fn from_features(features: &[String]) -> Self {
        let has = |needle: &str| features.iter().any(|f| f.eq_ignore_ascii_case(needle));
        if has("instrument") {
            return Self::Instrument;
        }
        if !has("audio-effect") && (has("synthesizer") || has("sampler") || has("drum-machine") || has("drum")) {
            return Self::Instrument;
        }
        Self::Effect
    }
}

impl ScannedPlugin {
    pub(crate) fn kind(&self) -> Kind {
        Kind::from_features(&self.features)
    }

    pub(crate) fn to_plugin_info(&self) -> PluginInfo {
        let category = self.features.join(" | ");
        PluginInfo {
            path: self.path.to_string_lossy().into_owned(),
            cid: self.id.clone(),
            name: self.name.clone(),
            vendor: self.vendor.clone(),
            category,
        }
    }
}

/// The file whose size + mtime fingerprint detects updates to a `.clap` module.
pub fn fingerprint_path(module: &Path) -> PathBuf {
    resolve_binary(module).unwrap_or_else(|_| module.to_path_buf())
}

impl ScanTarget for ScannedPlugin {
    const FORMAT: &'static str = "clap";

    fn read_module(module: &Path) -> Result<Vec<Self>, String> {
        let loaded = Module::load(module).map_err(|e| e.to_string())?;
        let descs = loaded.descriptors().map_err(|e| e.to_string())?;
        Ok(descs
            .into_iter()
            .map(|d| ScannedPlugin {
                id: d.id,
                name: d.name,
                vendor: d.vendor,
                version: d.version,
                features: d.features,
                path: PathBuf::new(),
            })
            .collect())
    }

    fn fingerprint_path(module: &Path) -> PathBuf {
        fingerprint_path(module)
    }

    fn with_module_path(mut self, module: &Path) -> Self {
        self.path = module.to_path_buf();
        self
    }
}

/// The worker handler to pass to `wave_plugin_scan::run_worker_if_requested`.
pub fn worker_handler() -> WorkerHandler {
    ScannedPlugin::worker_handler()
}

/// Run as a CLAP scan worker if `WAVE_SCAN_WORKER=clap` is set (exits the process).
pub fn run_scan_worker_if_requested() -> bool {
    wave_plugin_scan::run_worker_if_requested(&[worker_handler()]);
    false
}

/// Standard CLAP search directories per the CLAP specification, plus `CLAP_PATH`.
pub fn default_search_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };

    if let Some(env_path) = std::env::var_os("CLAP_PATH") {
        for p in std::env::split_paths(&env_path) {
            if !p.as_os_str().is_empty() {
                push(p);
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            push(PathBuf::from(home).join(".clap"));
        }
        push(PathBuf::from("/usr/lib/clap"));
        push(PathBuf::from("/usr/local/lib/clap"));
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            push(PathBuf::from(home).join("Library/Audio/Plug-Ins/CLAP"));
        }
        push(PathBuf::from("/Library/Audio/Plug-Ins/CLAP"));
    }

    #[cfg(windows)]
    {
        if let Some(common) = std::env::var_os("COMMONPROGRAMFILES") {
            push(PathBuf::from(common).join("CLAP"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            push(PathBuf::from(local).join("Programs").join("Common").join("CLAP"));
        }
    }

    dirs
}

/// Walk `roots` and collect every `.clap` module (files on Linux/Windows, bundles
/// or files on macOS).
pub(crate) fn find_modules(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        collect_modules(root, 0, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn collect_modules(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if has_clap_extension(&path) {
            // On macOS a `.clap` is a bundle directory; on Linux/Windows it is a file.
            #[cfg(target_os = "macos")]
            let usable = path.is_dir() || path.is_file();
            #[cfg(not(target_os = "macos"))]
            let usable = path.is_file();
            if usable {
                out.push(path);
                continue;
            }
        }
        if path.is_dir() {
            collect_modules(&path, depth + 1, out);
        }
    }
}

fn persistent_scanner() -> &'static ModuleScan<ScannedPlugin> {
    static SCANNER: OnceLock<ModuleScan<ScannedPlugin>> = OnceLock::new();
    SCANNER.get_or_init(|| ModuleScan::<ScannedPlugin>::persistent().with_spawn(WorkerSpawn::Auto))
}

/// Scan the standard CLAP directories (plus any extra folders) for effects and instruments.
pub fn scan_both(rescan: bool, extra_roots: &[PathBuf]) -> (Vec<PluginInfo>, Vec<PluginInfo>) {
    let (effects, instruments, _) = scan_inventory(rescan, extra_roots, None).expect("a scan without a retry cannot fail");
    (effects, instruments)
}

static DISCOVER: Mutex<()> = Mutex::new(());

/// Apply a user-requested block to the same scanner that owns the inventory.
pub fn block_module(module: &Path) {
    let _discover = DISCOVER.lock().unwrap_or_else(|e| e.into_inner());
    persistent_scanner().blocklist().block(module);
}

/// A scan or a targeted retry, with the module-level problems shown in Settings.
pub fn scan_inventory(rescan: bool, extra_roots: &[PathBuf], retry: Option<&Path>) -> Result<ScanLists<PluginInfo>, String> {
    let _discover = DISCOVER.lock().unwrap_or_else(|e| e.into_inner());
    let mut roots = default_search_paths();
    for r in extra_roots {
        if !roots.contains(r) {
            roots.push(r.clone());
        }
    }
    let modules = find_modules(&roots);
    let scanner = persistent_scanner();
    let pass = if let Some(module) = retry {
        scanner.retry(&modules, module)?;
        scanner.list_cached(&modules)
    } else if rescan {
        scanner.scan_all(&modules)
    } else {
        scanner.list_cached(&modules)
    };
    let mut effects = Vec::new();
    let mut instruments = Vec::new();
    for p in pass.found {
        match p.kind() {
            Kind::Instrument => instruments.push(p.to_plugin_info()),
            Kind::Effect => effects.push(p.to_plugin_info()),
        }
    }
    Ok((effects, instruments, scanner.problems(&modules)))
}

/// Scan for CLAP effects.
pub fn scan(rescan: bool) -> Vec<PluginInfo> {
    scan_both(rescan, &[]).0
}

/// Scan for CLAP instruments.
pub fn scan_instruments(rescan: bool) -> Vec<PluginInfo> {
    scan_both(rescan, &[]).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_instruments_and_effects_from_features() {
        assert_eq!(Kind::from_features(&["instrument".into(), "synthesizer".into()]), Kind::Instrument);
        assert_eq!(Kind::from_features(&["synthesizer".into()]), Kind::Instrument);
        assert_eq!(Kind::from_features(&["audio-effect".into(), "reverb".into()]), Kind::Effect);
        assert_eq!(Kind::from_features(&[]), Kind::Effect);
    }

    #[test]
    fn finds_clap_modules_recursively() {
        let dir = std::env::temp_dir().join(format!("wave-clap-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("Vendor");
        std::fs::create_dir_all(&nested).unwrap();
        let a = dir.join("a.clap");
        let b = nested.join("b.CLAP");
        let ignored = dir.join("readme.txt");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();
        std::fs::write(&ignored, b"z").unwrap();

        let found = find_modules(std::slice::from_ref(&dir));
        assert_eq!(found, vec![b, a]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
