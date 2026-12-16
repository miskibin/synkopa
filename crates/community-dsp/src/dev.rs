//! Phase 3 author tooling core: deterministic package check, immutable hot-reload generations,
//! and isolated developer digest installation.
//!
//! Used by `synkopa community check`, `synkopa community dev`, `synkopa community dev stop`,
//! and `synkopa community install-local`.

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use crate::direct::ProcessOutcome;
use crate::package::{verify_package_zip, VerifiedPackage};
use crate::runtime::{CommunityDspInstance, ENGINE_METERS};

/// Exact filenames recognized inside a community effect source directory.
pub const RECOGNIZED_FILES: [&str; 4] = ["manifest.json", "dsp.wasm", "viz.js", "texture.png"];

/// Pack a source directory deterministically into a `.zip` buffer and verify it with the
/// production package/manifest/theme/Wasm verifier.
///
/// Security invariants:
/// - Reads ONLY the four recognized filenames directly inside `dir`.
/// - Rejects symlinks and path escapes for every recognized file.
/// - Uses deterministic ZIP entry ordering and fixed timestamps so identical inputs always
///   produce the exact same SHA-256 digest.
pub fn pack_and_verify_dir(dir: &Path) -> Result<(Vec<u8>, VerifiedPackage), String> {
    let canon_dir = std::fs::canonicalize(dir).map_err(|e| format!("invalid directory {}: {e}", dir.display()))?;
    if !canon_dir.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }

    let mut entries: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for &name in &RECOGNIZED_FILES {
        let candidate = dir.join(name);
        let meta = match std::fs::symlink_metadata(&candidate) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("stat {name}: {e}")),
        };
        if meta.file_type().is_symlink() {
            return Err(format!("symlink not allowed for package member '{name}'"));
        }
        if !meta.is_file() {
            return Err(format!("package member '{name}' must be a regular file"));
        }
        let canon_file = std::fs::canonicalize(&candidate).map_err(|e| format!("canonicalize {name}: {e}"))?;
        if !canon_file.starts_with(&canon_dir) {
            return Err(format!("package member '{name}' escapes source directory"));
        }
        let bytes = std::fs::read(&canon_file).map_err(|e| format!("read {name}: {e}"))?;
        entries.push((name, bytes));
    }

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for (name, bytes) in &entries {
            zip.start_file(*name, opts).map_err(|e| format!("zip start {name}: {e}"))?;
            zip.write_all(bytes).map_err(|e| format!("zip write {name}: {e}"))?;
        }
        zip.finish().map_err(|e| format!("zip finish: {e}"))?;
    }
    let zip_bytes = buf.into_inner();
    let pkg = verify_package_zip(&zip_bytes).map_err(|e| e.to_string())?;
    Ok((zip_bytes, pkg))
}

/// Load and verify either a `.zip` package file or a source directory.
pub fn load_and_verify_target(path: &Path) -> Result<(Vec<u8>, VerifiedPackage), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("cannot access {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("symlinks are not allowed as package targets: {}", path.display()));
    }
    if meta.is_dir() {
        pack_and_verify_dir(path)
    } else if meta.is_file() {
        let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let pkg = verify_package_zip(&bytes).map_err(|e| e.to_string())?;
        Ok((bytes, pkg))
    } else {
        Err(format!("unsupported target type: {}", path.display()))
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    pub ok: bool,
    pub target: String,
    pub sha256: Option<String>,
    pub id: Option<String>,
    pub version: Option<String>,
    pub dsp_block_us: Option<f64>,
    pub has_viz: bool,
    pub viz_checked: bool,
    pub errors: Vec<String>,
}

/// Run production package, manifest, theme contrast, Wasm ABI v1, and deterministic DSP smoke
/// checks on a `.zip` or source directory.
///
/// If `viz.js` is present, validates basic registration invariants (`registerViz`) and checks
/// whether `require_viz_harness` was requested without an available WebView harness (returning
/// `ok: false` when Viz is present and cannot be checked under strict mode).
pub fn check_target(path: &Path, require_viz_harness: bool) -> CheckReport {
    let target = path.display().to_string();
    let (_zip, pkg) = match load_and_verify_target(path) {
        Ok(v) => v,
        Err(e) => {
            return CheckReport {
                ok: false,
                target,
                sha256: None,
                id: None,
                version: None,
                dsp_block_us: None,
                has_viz: false,
                viz_checked: false,
                errors: vec![e],
            };
        }
    };

    let mut errors = Vec::new();
    let mut dsp_block_us = None;

    // Deterministic 48 kHz / 128-frame DSP smoke test (impulse + sine).
    match CommunityDspInstance::from_package(&pkg, 48_000.0, 128) {
        Ok(mut inst) => {
            let mut l = [0.0f32; 128];
            let mut r = [0.0f32; 128];
            l[0] = 1.0;
            r[0] = -1.0;
            for i in 1..128 {
                l[i] = (i as f32 * 0.1).sin() * 0.5;
                r[i] = (i as f32 * 0.13).cos() * 0.5;
            }
            let t0 = Instant::now();
            match inst.process_block(&mut l, &mut r) {
                ProcessOutcome::Ok => {
                    dsp_block_us = Some(t0.elapsed().as_secs_f64() * 1e6);
                    if l.iter().chain(&r).any(|s| !s.is_finite()) {
                        errors.push("DSP produced non-finite output during smoke check".into());
                    }
                    let mut wire = [0.0f32; ENGINE_METERS];
                    inst.meters(&mut wire);
                    if wire.iter().any(|m| !m.is_finite()) {
                        errors.push("DSP produced non-finite meter reading".into());
                    }
                }
                ProcessOutcome::Fault(code) => {
                    errors.push(format!("DSP faulted during smoke check: {code:?}"));
                }
            }
        }
        Err(e) => errors.push(format!("DSP instantiation failed: {e}")),
    }

    let has_viz = pkg.viz_js.is_some();
    let mut viz_checked = !has_viz;
    if let Some(ref js) = pkg.viz_js {
        if !js.contains("registerViz") {
            errors.push("viz.js does not call registerViz(...)".into());
        } else if require_viz_harness {
            errors.push("viz.js is present but desktop WebView qualification harness was not invoked".into());
        } else {
            viz_checked = true;
        }
    }

    CheckReport {
        ok: errors.is_empty(),
        target,
        sha256: Some(pkg.sha256),
        id: Some(pkg.manifest.id),
        version: Some(pkg.manifest.version),
        dsp_block_us,
        has_viz,
        viz_checked,
        errors,
    }
}

/// Result of attempting to reload a new immutable generation in a disposable dev audition session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ReloadOutcome {
    Swapped { generation: u64, sha256: String, preserved_params: usize },
    Unchanged { generation: u64, sha256: String },
    KeptLastGood { generation: u64, error: String },
}

/// Disposable, unsavable hot-reload audition session (`synkopa community dev <dir>`).
///
/// - Never alters project identity or undo history.
/// - Swaps ONLY completely validated immutable generations.
/// - Preserves compatible parameter values by parameter ID across reloads.
/// - Retains the last good generation when an edit fails validation.
pub struct DevAuditionSession {
    generation: u64,
    current: Option<VerifiedPackage>,
    params: BTreeMap<String, f64>,
    last_error: Option<String>,
}

impl Default for DevAuditionSession {
    fn default() -> Self {
        Self::new()
    }
}

impl DevAuditionSession {
    pub fn new() -> Self {
        Self { generation: 0, current: None, params: BTreeMap::new(), last_error: None }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn current(&self) -> Option<&VerifiedPackage> {
        self.current.as_ref()
    }

    pub fn params(&self) -> &BTreeMap<String, f64> {
        &self.params
    }

    pub fn set_param(&mut self, id: &str, value: f64) {
        if value.is_finite() {
            self.params.insert(id.to_string(), value.clamp(0.0, 1.0));
        }
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Validate `dir` as a complete immutable generation and swap only if valid.
    pub fn reload_dir(&mut self, dir: &Path) -> ReloadOutcome {
        let (_zip, pkg) = match pack_and_verify_dir(dir) {
            Ok(v) => v,
            Err(error) => {
                self.last_error = Some(error.clone());
                return ReloadOutcome::KeptLastGood { generation: self.generation, error };
            }
        };

        if let Some(prev) = &self.current {
            if prev.sha256 == pkg.sha256 {
                self.last_error = None;
                return ReloadOutcome::Unchanged { generation: self.generation, sha256: pkg.sha256 };
            }
        }

        // Preserve compatible parameter values by string ID; initialize new parameters to defaults.
        let mut next_params = BTreeMap::new();
        let mut preserved = 0usize;
        for p in &pkg.manifest.params {
            if let Some(&old_val) = self.params.get(&p.id) {
                next_params.insert(p.id.clone(), old_val.clamp(0.0, 1.0));
                preserved += 1;
            } else {
                next_params.insert(p.id.clone(), p.default.clamp(0.0, 1.0));
            }
        }

        self.generation += 1;
        let sha = pkg.sha256.clone();
        self.current = Some(pkg);
        self.params = next_params;
        self.last_error = None;
        ReloadOutcome::Swapped { generation: self.generation, sha256: sha, preserved_params: preserved }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevInstallReport {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub path: String,
}

/// Install a verified local package (`.zip` or directory) into the separate developer digest
/// registry (`dev_dir/<sha256>.zip`). Refuses revoked digests (developer install cannot override
/// a revocation).
pub fn install_local_to_dev_registry(target: &Path, dev_dir: &Path, revoked: &HashSet<String>) -> Result<DevInstallReport, String> {
    let (zip_bytes, pkg) = load_and_verify_target(target)?;
    if revoked.contains(&pkg.sha256) {
        return Err(format!("package {} ({}) is revoked and cannot be installed locally", pkg.manifest.id, pkg.sha256));
    }
    std::fs::create_dir_all(dev_dir).map_err(|e| format!("create dev registry dir: {e}"))?;
    let final_path: PathBuf = dev_dir.join(format!("{}.zip", pkg.sha256));
    let tmp_path = dev_dir.join(format!(".{}.tmp", pkg.sha256));
    std::fs::write(&tmp_path, &zip_bytes).map_err(|e| format!("write staging package: {e}"))?;
    std::fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("commit dev package: {e}")
    })?;
    Ok(DevInstallReport { id: pkg.manifest.id, version: pkg.manifest.version, sha256: pkg.sha256, path: final_path.display().to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::reference_gain_sat;

    fn write_valid_dir(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        let fx = reference_gain_sat();
        std::fs::write(dir.join("dsp.wasm"), &fx.bytes).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "schemaVersion": 1,
                "abiVersion": 1,
                "id": "dev.test.drive",
                "version": "1.0.0",
                "name": "Dev Drive",
                "author": "Tester",
                "params": [
                    { "id": "drive", "label": "Drive", "default": 0.3 },
                    { "id": "mix", "label": "Mix", "default": 0.8 }
                ],
                "theme": { "preset": "blackface" }
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("viz.js"), "registerViz({ update() { return true; }, draw() {} });").unwrap();
    }

    #[test]
    fn check_and_hot_reload_preserve_params_and_recover_after_invalid_edit() {
        let root = std::env::temp_dir().join(format!("synkopa-dev-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src");
        write_valid_dir(&src);

        // 1. Check passes cleanly & produces deterministic digest.
        let r1 = check_target(&src, false);
        assert!(r1.ok, "expected check ok: {:?}", r1.errors);
        let r2 = check_target(&src, false);
        assert_eq!(r1.sha256, r2.sha256, "directory packing must be deterministic");

        // 2. Strict viz harness flag fails when viz.js is present without harness.
        let strict = check_target(&src, true);
        assert!(!strict.ok);

        // 3. Hot-reload session: initial load, user tweaks param, invalid edit keeps last good,
        //    valid edit swaps generation and preserves tweaked param by ID.
        let mut sess = DevAuditionSession::new();
        let first = sess.reload_dir(&src);
        assert!(matches!(first, ReloadOutcome::Swapped { generation: 1, .. }));
        sess.set_param("drive", 0.91);

        // Corrupt manifest.json -> keeps generation 1 & last good package.
        std::fs::write(src.join("manifest.json"), "{ invalid json").unwrap();
        let bad = sess.reload_dir(&src);
        assert!(matches!(bad, ReloadOutcome::KeptLastGood { generation: 1, .. }));
        assert_eq!(sess.current().unwrap().manifest.version, "1.0.0");

        // Valid v1.0.1 edit adding a new param "tone" -> swaps to generation 2, preserves "drive" = 0.91!
        std::fs::write(
            src.join("manifest.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "schemaVersion": 1,
                "abiVersion": 1,
                "id": "dev.test.drive",
                "version": "1.0.1",
                "name": "Dev Drive",
                "author": "Tester",
                "params": [
                    { "id": "drive", "label": "Drive", "default": 0.3 },
                    { "id": "tone", "label": "Tone", "default": 0.6 }
                ],
                "theme": { "preset": "vocoder" }
            }))
            .unwrap(),
        )
        .unwrap();
        let ok2 = sess.reload_dir(&src);
        assert!(matches!(ok2, ReloadOutcome::Swapped { generation: 2, preserved_params: 1, .. }));
        assert_eq!(sess.params().get("drive"), Some(&0.91));
        assert_eq!(sess.params().get("tone"), Some(&0.6));
        assert!(!sess.params().contains_key("mix"));

        // 4. Local install into separate dev registry succeeds, but revoked digest is rejected.
        let dev_reg = root.join("dev-reg");
        let installed = install_local_to_dev_registry(&src, &dev_reg, &HashSet::new()).unwrap();
        assert!(Path::new(&installed.path).exists());

        let mut revoked = HashSet::new();
        revoked.insert(installed.sha256.clone());
        assert!(install_local_to_dev_registry(&src, &dev_reg, &revoked).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn pack_rejects_symlinks() {
        let root = std::env::temp_dir().join(format!("synkopa-dev-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src");
        write_valid_dir(&src);
        let outside = root.join("outside.js");
        std::fs::write(&outside, "registerViz({ update() { return true; }, draw() {} });").unwrap();
        std::fs::remove_file(src.join("viz.js")).unwrap();
        std::os::unix::fs::symlink(&outside, src.join("viz.js")).unwrap();

        let err = pack_and_verify_dir(&src).unwrap_err();
        assert!(err.contains("symlink"), "expected symlink rejection, got: {err}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
