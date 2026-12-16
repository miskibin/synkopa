//! Content-addressed Community Effect package registry (by exact ZIP SHA-256).
//!
//! Shared between desktop (`App`) and headless/CLI (`Headless`) so desktop and CLI use the
//! exact same verifier, digest resolution, revocation checks, and ABI v1 Wasmi DSP instance.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use base64::Engine as _;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use wave_community_dsp::{
    verify_package_zip, CommunityDspInstance, FaultCode, ManifestV1, ProcessOutcome, ResolvedTheme, VerifiedPackage, ENGINE_METERS,
};
use wave_engine::model::{CommunityRef, Id};
use wave_engine::processor::{watch_offline_failure, ParamBlock, ProcessCtx, Processor, METERS};

/// Serializable UI/IPC descriptor for an installed Community effect release (keyed by `sha256`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDescriptor {
    pub sha256: String,
    pub manifest: ManifestV1,
    pub theme: ResolvedTheme,
    pub has_viz: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viz_js: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_data_url: Option<String>,
    #[serde(default)]
    pub dev_local: bool,
}

impl CommunityDescriptor {
    pub fn from_verified(pkg: &VerifiedPackage) -> Self {
        Self::from_verified_with_origin(pkg, false)
    }

    pub fn from_verified_with_origin(pkg: &VerifiedPackage, dev_local: bool) -> Self {
        let texture_data_url = pkg
            .texture_png
            .as_ref()
            .map(|bytes| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)));
        Self {
            sha256: pkg.sha256.clone(),
            manifest: pkg.manifest.clone(),
            theme: pkg.theme.clone(),
            has_viz: pkg.viz_js.is_some(),
            viz_js: pkg.viz_js.clone(),
            texture_data_url,
            dev_local,
        }
    }
}

/// Content-addressed local registry of verified Community effect `.zip` packages.
pub struct CommunityRegistry {
    dir: PathBuf,
    dev_dir: Option<PathBuf>,
    cache: RwLock<HashMap<String, (Arc<VerifiedPackage>, bool)>>,
    revoked: RwLock<HashSet<String>>,
}

impl CommunityRegistry {
    pub fn open(dir: PathBuf) -> Self {
        let dev_enabled = std::env::var("SYNKOPA_COMMUNITY_DEV").ok().as_deref() == Some("1");
        let dev_dir = dev_enabled
            .then(|| dir.parent().map(|p| p.join("community-dev-packages")).unwrap_or_else(|| PathBuf::from("community-dev-packages")));
        Self::open_with_dev(dir, dev_dir)
    }

    pub fn open_with_dev(dir: PathBuf, dev_dir: Option<PathBuf>) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let reg = Self { dir, dev_dir, cache: RwLock::new(HashMap::new()), revoked: RwLock::new(HashSet::new()) };
        reg.scan_disk();
        reg
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn dev_dir(&self) -> Option<&Path> {
        self.dev_dir.as_deref()
    }

    fn scan_dir(&self, dir: &Path, dev_local: bool) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut cache = self.cache.write();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("zip") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            if stem.len() != 64 || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                continue;
            }
            if dev_local && cache.contains_key(stem) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(pkg) = verify_package_zip(&bytes) {
                    if pkg.sha256 == stem {
                        cache.insert(pkg.sha256.clone(), (Arc::new(pkg), dev_local));
                    }
                }
            }
        }
    }

    fn scan_disk(&self) {
        self.scan_dir(&self.dir, false);
        if let Some(dev_dir) = &self.dev_dir {
            self.scan_dir(dev_dir, true);
        }
    }

    /// Verify and atomically install a `.zip` package under `<dir>/<sha256>.zip`.
    pub fn install_zip(&self, zip_bytes: &[u8]) -> Result<CommunityDescriptor, String> {
        let pkg = verify_package_zip(zip_bytes).map_err(|e| e.to_string())?;
        if self.is_revoked(&pkg.sha256) {
            return Err(format!("package {} ({}) is revoked", pkg.manifest.id, pkg.sha256));
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("create community dir: {e}"))?;
        let final_path = self.dir.join(format!("{}.zip", pkg.sha256));
        let tmp_path = self.dir.join(format!(".{}.tmp", pkg.sha256));
        std::fs::write(&tmp_path, zip_bytes).map_err(|e| format!("write staging zip: {e}"))?;
        std::fs::rename(&tmp_path, &final_path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("commit package zip: {e}")
        })?;
        let desc = CommunityDescriptor::from_verified(&pkg);
        self.cache.write().insert(pkg.sha256.clone(), (Arc::new(pkg), false));
        Ok(desc)
    }

    pub fn remove_digest(&self, sha256: &str) -> Result<bool, String> {
        self.cache.write().remove(sha256);
        let path = self.dir.join(format!("{sha256}.zip"));
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("remove package: {e}"))?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn set_revoked(&self, digests: impl IntoIterator<Item = String>) {
        let mut rev = self.revoked.write();
        rev.clear();
        for d in digests {
            rev.insert(d);
        }
        // Evict revoked entries from in-memory cache immediately.
        let mut cache = self.cache.write();
        cache.retain(|k, _| !rev.contains(k));
    }

    pub fn is_revoked(&self, sha256: &str) -> bool {
        self.revoked.read().contains(sha256)
    }

    /// Resolve a package by exact ZIP SHA-256 digest (never substitutes another version).
    pub fn resolve(&self, sha256: &str) -> Result<Arc<VerifiedPackage>, String> {
        self.resolve_with_origin(sha256).map(|(pkg, _)| pkg)
    }

    fn resolve_with_origin(&self, sha256: &str) -> Result<(Arc<VerifiedPackage>, bool), String> {
        if self.is_revoked(sha256) {
            return Err(format!("package {sha256} has been revoked"));
        }
        if let Some((pkg, dev_local)) = self.cache.read().get(sha256) {
            return Ok((pkg.clone(), *dev_local));
        }
        // Check disk in case another process installed it (production dir first, then dev dir if enabled).
        let candidates: Vec<(PathBuf, bool)> = std::iter::once((self.dir.join(format!("{sha256}.zip")), false))
            .chain(self.dev_dir.iter().map(|d| (d.join(format!("{sha256}.zip")), true)))
            .collect();
        for (path, dev_local) in candidates {
            if !path.exists() {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("read package {sha256}: {e}"))?;
            let pkg = verify_package_zip(&bytes).map_err(|e| format!("verify package {sha256}: {e}"))?;
            if pkg.sha256 != sha256 {
                return Err(format!("package digest mismatch on disk (expected {sha256}, got {})", pkg.sha256));
            }
            let arc = Arc::new(pkg);
            self.cache.write().insert(sha256.to_string(), (arc.clone(), dev_local));
            return Ok((arc, dev_local));
        }
        Err(format!("package {sha256} is not installed"))
    }

    pub fn descriptor(&self, sha256: &str) -> Option<CommunityDescriptor> {
        self.resolve_with_origin(sha256).ok().map(|(p, dev_local)| CommunityDescriptor::from_verified_with_origin(&p, dev_local))
    }

    pub fn list_installed(&self) -> Vec<CommunityDescriptor> {
        self.scan_disk();
        let rev = self.revoked.read();
        let cache = self.cache.read();
        let mut list: Vec<CommunityDescriptor> = cache
            .values()
            .filter(|(p, _)| !rev.contains(&p.sha256))
            .map(|(p, dev_local)| CommunityDescriptor::from_verified_with_origin(p, *dev_local))
            .collect();
        list.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name).then(a.manifest.version.cmp(&b.manifest.version)));
        list
    }

    pub fn param_ids(&self, community: &CommunityRef) -> Option<Vec<String>> {
        let pkg = self.resolve(&community.sha256).ok()?;
        Some(pkg.manifest.params.iter().map(|p| p.id.clone()).collect())
    }

    /// Create an engine [`Processor`] for `community` identified by exact `sha256`.
    pub fn create_processor(
        &self,
        fx_id: Id,
        community: &CommunityRef,
        sample_rate: f32,
        max_block: usize,
        live: bool,
    ) -> Result<Box<dyn Processor>, String> {
        let pkg = self.resolve(&community.sha256)?;
        let inst = CommunityDspInstance::from_package(&pkg, sample_rate, max_block)?;
        let fault_flag = Arc::new(AtomicU8::new(0));
        if !live {
            let f = fault_flag.clone();
            let sha = community.sha256.clone();
            watch_offline_failure(move || {
                let code = f.load(Ordering::Relaxed);
                (code != 0).then(|| format!("Community effect slot {fx_id} (sha256 {sha}) faulted during render (code {code})"))
            });
        }
        Ok(Box::new(CommunityProcessor { inst, param_count: pkg.manifest.params.len(), fault_flag }))
    }
}

fn fault_to_u8(code: FaultCode) -> u8 {
    match code {
        FaultCode::Trap => 1,
        FaultCode::FuelExhausted => 2,
        FaultCode::EpochExpired => 3,
        FaultCode::InvalidOutput => 4,
        FaultCode::InvalidFrames => 5,
        FaultCode::RuntimeError => 6,
    }
}

struct CommunityProcessor {
    inst: CommunityDspInstance,
    param_count: usize,
    fault_flag: Arc<AtomicU8>,
}

impl Processor for CommunityProcessor {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.inst.prepare(sample_rate, max_block);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &ProcessCtx) {
        if let ProcessOutcome::Fault(code) = self.inst.process_block(l, r) {
            self.fault_flag.store(fault_to_u8(code), Ordering::Relaxed);
        }
    }

    fn set_params(&mut self, params: &ParamBlock) {
        for (i, &v) in params.values.iter().enumerate().take(self.param_count) {
            self.inst.set_param_index(i, v);
        }
    }

    fn reset(&mut self) {
        self.inst.reset();
    }

    fn latency_samples(&self) -> usize {
        self.inst.latency_samples()
    }

    fn meters(&self, out: &mut [f32; METERS]) {
        const _: () = assert!(METERS == ENGINE_METERS);
        self.inst.meters(out);
    }
}
