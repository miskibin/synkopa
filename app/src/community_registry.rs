//! Content-addressed Community Effect package registry (by exact ZIP SHA-256).
//!
//! Shared between desktop (`App`) and headless/CLI (`Headless`) so desktop and CLI use the
//! exact same verifier, digest resolution, revocation checks, and ABI v1 Wasmi DSP instance.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::SystemTime;

use base64::Engine as _;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use wave_community_dsp::{
    verify_package_zip, CommunityDspInstance, FaultCode, LiveCommunity, ManifestV1, ProcessOutcome, ResolvedTheme, VerifiedPackage,
    ENGINE_METERS,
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

/// What a scan last saw of one package file: its size and modification time, and the digest
/// it verified as (`None`: it did not verify). A file whose size and time are unchanged is not
/// read again.
#[derive(Clone, Debug, PartialEq)]
struct Scanned {
    size: u64,
    mtime: Option<SystemTime>,
    sha256: Option<String>,
}

/// A live instance's fault flag, for [`CommunityRegistry::failures`].
struct LiveSlot {
    label: String,
    flag: Arc<AtomicU8>,
    reported: bool,
    /// The instance's latency as it changes (its delay follows the device callback).
    latency: Arc<AtomicUsize>,
}

/// Content-addressed local registry of verified Community effect `.zip` packages.
pub struct CommunityRegistry {
    dir: PathBuf,
    dev_dir: Option<PathBuf>,
    cache: RwLock<HashMap<String, (Arc<VerifiedPackage>, bool)>>,
    revoked: RwLock<HashSet<String>>,
    /// Package files already verified (or rejected), by path.
    scanned: Mutex<HashMap<PathBuf, Scanned>>,
    /// Digests looked for on disk and not found: not probed again until the next scan, install
    /// or removal (a missing package's parameter edits would otherwise touch the disk each time).
    missing: RwLock<HashSet<String>>,
    /// Live instances by effect id, whose faults the UI is told about.
    live: Mutex<HashMap<Id, LiveSlot>>,
    /// Package files read and verified (tests: what the scan cache saves).
    verified_reads: AtomicUsize,
}

impl CommunityRegistry {
    pub fn open(dir: PathBuf) -> Self {
        Self::open_with_revoked(dir, Vec::new())
    }

    /// [`CommunityRegistry::open`] with `revoked` digests in force from the start.
    pub fn open_with_revoked(dir: PathBuf, revoked: Vec<String>) -> Self {
        let dev_enabled = std::env::var("SYNKOPA_COMMUNITY_DEV").ok().as_deref() == Some("1");
        let dev_dir = dev_enabled
            .then(|| dir.parent().map(|p| p.join("community-dev-packages")).unwrap_or_else(|| PathBuf::from("community-dev-packages")));
        Self::open_with(dir, dev_dir, revoked)
    }

    pub fn open_with_dev(dir: PathBuf, dev_dir: Option<PathBuf>) -> Self {
        Self::open_with(dir, dev_dir, Vec::new())
    }

    /// Opens the registry with `revoked` digests already in force (the verified, cached store
    /// index's revocations: enforced from the start, before any project loads a slot).
    pub fn open_with(dir: PathBuf, dev_dir: Option<PathBuf>, revoked: Vec<String>) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let reg = Self {
            dir,
            dev_dir,
            cache: RwLock::new(HashMap::new()),
            revoked: RwLock::new(revoked.into_iter().collect()),
            scanned: Mutex::new(HashMap::new()),
            missing: RwLock::new(HashSet::new()),
            live: Mutex::new(HashMap::new()),
            verified_reads: AtomicUsize::new(0),
        };
        reg.scan_disk();
        reg
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn dev_dir(&self) -> Option<&Path> {
        self.dev_dir.as_deref()
    }

    /// Package files read and verified so far.
    pub fn verified_reads(&self) -> usize {
        self.verified_reads.load(Ordering::Relaxed)
    }

    /// Verifies the packages in `dir` that are new or changed since the last scan (by path,
    /// size and modification time) and forgets the ones that are gone.
    fn scan_dir(&self, dir: &Path, dev_local: bool) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut seen = HashSet::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("zip") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else { continue };
            if stem.len() != 64 || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                continue;
            }
            seen.insert(path.clone());
            let meta = entry.metadata().ok();
            let (size, mtime) = (meta.as_ref().map_or(0, |m| m.len()), meta.as_ref().and_then(|m| m.modified().ok()));
            let known = self.scanned.lock().get(&path).cloned();
            if let Some(k) = known.as_ref().filter(|k| k.size != size || k.mtime != mtime) {
                // changed on disk: what it verified as before no longer stands
                if let Some(sha) = &k.sha256 {
                    let mut cache = self.cache.write();
                    if cache.get(sha).is_some_and(|(_, dev)| *dev == dev_local) {
                        cache.remove(sha);
                    }
                }
            }
            if let Some(k) = known.filter(|k| k.size == size && k.mtime == mtime) {
                // unchanged: still in the cache unless revoked or evicted meanwhile
                if let Some(sha) = k.sha256.filter(|sha| !self.is_revoked(sha)) {
                    if !self.cache.read().contains_key(&sha) {
                        self.scanned.lock().remove(&path);
                        self.scan_file(&path, &stem, size, mtime, dev_local);
                    }
                }
                continue;
            }
            if dev_local && self.cache.read().contains_key(&stem) {
                continue;
            }
            self.scan_file(&path, &stem, size, mtime, dev_local);
        }
        // files that disappeared take their packages with them
        let gone: Vec<(PathBuf, Option<String>)> = self
            .scanned
            .lock()
            .iter()
            .filter(|(p, _)| p.parent() == Some(dir) && !seen.contains(*p))
            .map(|(p, k)| (p.clone(), k.sha256.clone()))
            .collect();
        for (path, sha) in gone {
            self.scanned.lock().remove(&path);
            if let Some(sha) = sha {
                let mut cache = self.cache.write();
                if cache.get(&sha).is_some_and(|(_, dev)| *dev == dev_local) {
                    cache.remove(&sha);
                }
            }
        }
    }

    fn scan_file(&self, path: &Path, stem: &str, size: u64, mtime: Option<SystemTime>, dev_local: bool) {
        // a revoked digest is not read (and not remembered: it is looked at again once lifted)
        if self.is_revoked(stem) {
            return;
        }
        let mut sha256 = None;
        if let Ok(bytes) = std::fs::read(path) {
            self.verified_reads.fetch_add(1, Ordering::Relaxed);
            if let Ok(pkg) = verify_package_zip(&bytes) {
                if pkg.sha256 == stem {
                    sha256 = Some(pkg.sha256.clone());
                    self.cache.write().insert(pkg.sha256.clone(), (Arc::new(pkg), dev_local));
                }
            }
        }
        self.scanned.lock().insert(path.to_path_buf(), Scanned { size, mtime, sha256 });
    }

    fn scan_disk(&self) {
        self.scan_dir(&self.dir, false);
        if let Some(dev_dir) = &self.dev_dir {
            self.scan_dir(dev_dir, true);
        }
        self.missing.write().clear();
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
        if let Ok(meta) = std::fs::metadata(&final_path) {
            self.scanned
                .lock()
                .insert(final_path, Scanned { size: meta.len(), mtime: meta.modified().ok(), sha256: Some(pkg.sha256.clone()) });
        }
        self.missing.write().remove(&pkg.sha256);
        self.cache.write().insert(pkg.sha256.clone(), (Arc::new(pkg), false));
        Ok(desc)
    }

    /// Removes digest `sha256` from the package folder (and the local development folder, where
    /// `synkopa community install-local` puts packages). Whether a file was removed.
    pub fn remove_digest(&self, sha256: &str) -> Result<bool, String> {
        self.cache.write().remove(sha256);
        self.missing.write().clear();
        let mut removed = false;
        let paths: Vec<PathBuf> = std::iter::once(self.dir.join(format!("{sha256}.zip")))
            .chain(self.dev_dir.iter().map(|d| d.join(format!("{sha256}.zip"))))
            .collect();
        for path in paths {
            self.scanned.lock().remove(&path);
            if path.exists() {
                std::fs::remove_file(&path).map_err(|e| format!("remove package: {e}"))?;
                removed = true;
            }
        }
        Ok(removed)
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
        // a digest revoked earlier and no longer listed is scanned again
        self.scanned.lock().retain(|_, k| k.sha256.as_ref().is_none_or(|sha| !rev.contains(sha)));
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
        if self.missing.read().contains(sha256) {
            return Err(format!("package {sha256} is not installed"));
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
            self.verified_reads.fetch_add(1, Ordering::Relaxed);
            let pkg = verify_package_zip(&bytes).map_err(|e| format!("verify package {sha256}: {e}"))?;
            if pkg.sha256 != sha256 {
                return Err(format!("package digest mismatch on disk (expected {sha256}, got {})", pkg.sha256));
            }
            let arc = Arc::new(pkg);
            self.cache.write().insert(sha256.to_string(), (arc.clone(), dev_local));
            return Ok((arc, dev_local));
        }
        self.missing.write().insert(sha256.to_string());
        Err(format!("package {sha256} is not installed"))
    }

    pub fn descriptor(&self, sha256: &str) -> Option<CommunityDescriptor> {
        self.resolve_with_origin(sha256).ok().map(|(p, dev_local)| CommunityDescriptor::from_verified_with_origin(&p, dev_local))
    }

    /// The installed, not revoked packages. Rescans the package folders, verifying only files
    /// that are new or changed since the last scan.
    pub fn list_installed(&self) -> Vec<CommunityDescriptor> {
        self.scan_disk();
        let rev = self.revoked.read();
        let cache = self.cache.read();
        let mut list: Vec<CommunityDescriptor> = cache
            .values()
            .filter(|(p, _)| !rev.contains(&p.sha256))
            .map(|(p, dev_local)| CommunityDescriptor::from_verified_with_origin(p, *dev_local))
            .collect();
        list.sort_by(|a, b| {
            a.manifest.name.cmp(&b.manifest.name).then(a.manifest.version.cmp(&b.manifest.version)).then(a.sha256.cmp(&b.sha256))
        });
        list
    }

    pub fn param_ids(&self, community: &CommunityRef) -> Option<Vec<String>> {
        let pkg = self.resolve(&community.sha256).ok()?;
        Some(pkg.manifest.params.iter().map(|p| p.id.clone()).collect())
    }

    /// Create an engine [`Processor`] for `community` identified by exact `sha256`.
    ///
    /// `live` (the audio stream's instance): the guest runs on a worker thread of its own
    /// ([`LiveCommunity`]) and the slot reports the worker's fixed delay as latency, so the
    /// audio callback never runs guest code. Offline (render, export, bounce): it runs
    /// synchronously on the render thread, with no added delay.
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
        let param_count = pkg.manifest.params.len();
        let fault_flag = Arc::new(AtomicU8::new(0));
        if live {
            let label = if community.label.is_empty() { pkg.manifest.name.clone() } else { community.label.clone() };
            let lane = LiveCommunity::start(inst, param_count, max_block, fault_flag.clone())?;
            let latency = lane.latency_handle();
            self.live.lock().insert(fx_id, LiveSlot { label, flag: fault_flag, reported: false, latency });
            return Ok(Box::new(CommunityProcessor { body: Body::Live(Box::new(lane)), param_count }));
        }
        let f = fault_flag.clone();
        let sha = community.sha256.clone();
        watch_offline_failure(move || {
            FaultCode::from_u8(f.load(Ordering::Relaxed))
                .map(|code| format!("Community effect slot {fx_id} (sha256 {sha}) faulted during render: {}", code.describe()))
        });
        Ok(Box::new(CommunityProcessor { body: Body::Direct { inst: Box::new(inst), fault_flag }, param_count }))
    }

    /// Live instances that faulted since the last call: `(effect id, the sentence for its
    /// slot)`, each fault once. The sentence carries `marker` (the UI's "stopped, reload" cue).
    pub fn failures(&self, marker: &str) -> Vec<(Id, String)> {
        let mut out = Vec::new();
        for (id, slot) in self.live.lock().iter_mut() {
            if slot.reported {
                continue;
            }
            if let Some(code) = FaultCode::from_u8(slot.flag.load(Ordering::Relaxed)) {
                slot.reported = true;
                log::warn!("community effect {id} ({}) faulted: {code:?}", slot.label);
                out.push((
                    *id,
                    format!(
                        "{}: {marker}stopped because {}. Synkopa plays the slot dry (unprocessed) until you reload it.",
                        slot.label,
                        code.describe()
                    ),
                ));
            }
        }
        out
    }

    /// The current latency of live instance `fx_id` (it grows when the device delivers
    /// callbacks longer than its delay was planned for), for the engine's latency polling.
    pub fn latency(&self, fx_id: Id) -> Option<usize> {
        self.live.lock().get(&fx_id).map(|s| s.latency.load(Ordering::Relaxed))
    }

    /// The effect left the project (or the engine is rebuilding it): stop watching its faults.
    pub fn release(&self, fx_id: Id) {
        self.live.lock().remove(&fx_id);
    }
}

enum Body {
    /// Offline: guest code on the render thread.
    Direct { inst: Box<CommunityDspInstance>, fault_flag: Arc<AtomicU8> },
    /// Live: guest code on the instance's worker thread.
    Live(Box<LiveCommunity>),
}

struct CommunityProcessor {
    body: Body,
    param_count: usize,
}

impl Processor for CommunityProcessor {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        match &mut self.body {
            Body::Direct { inst, .. } => inst.prepare(sample_rate, max_block),
            Body::Live(lane) => lane.prepare(sample_rate, max_block),
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &ProcessCtx) {
        match &mut self.body {
            Body::Direct { inst, fault_flag } => {
                if let ProcessOutcome::Fault(code) = inst.process_block(l, r) {
                    fault_flag.store(code.as_u8(), Ordering::Relaxed);
                }
            }
            Body::Live(lane) => lane.process(l, r),
        }
    }

    fn device_period(&mut self, frames: usize) {
        if let Body::Live(lane) = &mut self.body {
            lane.set_period(frames);
        }
    }

    fn set_params(&mut self, params: &ParamBlock) {
        for (i, &v) in params.values.iter().enumerate().take(self.param_count) {
            match &mut self.body {
                Body::Direct { inst, .. } => inst.set_param_index(i, v),
                Body::Live(lane) => lane.set_param_index(i, v),
            }
        }
    }

    fn reset(&mut self) {
        match &mut self.body {
            Body::Direct { inst, .. } => inst.reset(),
            Body::Live(lane) => lane.reset(),
        }
    }

    fn latency_samples(&self) -> usize {
        match &self.body {
            Body::Direct { inst, .. } => inst.latency_samples(),
            Body::Live(lane) => lane.latency_samples(),
        }
    }

    fn meters(&self, out: &mut [f32; METERS]) {
        const _: () = assert!(METERS == ENGINE_METERS);
        match &self.body {
            Body::Direct { inst, .. } => inst.meters(out),
            Body::Live(lane) => lane.meters(out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wave_community_dsp::{build_reference_package_zip, live_delay_for};

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("synkopa-community-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn reference() -> (Vec<u8>, String) {
        let zip = build_reference_package_zip();
        let sha = verify_package_zip(&zip).unwrap().sha256;
        (zip, sha)
    }

    fn community_ref(sha: &str) -> CommunityRef {
        CommunityRef { id: "synkopa.ref.warm_drive".into(), version: "1.0.0".into(), sha256: sha.into(), label: "Warm Drive".into() }
    }

    #[test]
    fn revocations_given_at_open_are_enforced_before_anything_resolves() {
        let dir = temp_dir("revoked-open");
        let (zip, sha) = reference();
        std::fs::write(dir.join(format!("{sha}.zip")), &zip).unwrap();
        // what `Plugins::open` passes: the verified cached index's revocations
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![sha.clone()]);
        assert!(reg.list_installed().is_empty(), "a revoked package is listed");
        assert!(reg.resolve(&sha).unwrap_err().contains("revoked"));
        assert!(reg.descriptor(&sha).is_none());
        assert!(reg.create_processor(1, &community_ref(&sha), 48_000.0, 256, true).is_err());
        assert!(reg.create_processor(1, &community_ref(&sha), 48_000.0, 256, false).is_err());
        assert!(reg.install_zip(&zip).is_err(), "a revoked package was installed again");
        // the same folder opened without revocations loads it
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![]);
        assert_eq!(reg.list_installed().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_live_slot_reports_the_latency_its_device_period_needs() {
        let dir = temp_dir("live-latency");
        let (zip, sha) = reference();
        std::fs::write(dir.join(format!("{sha}.zip")), &zip).unwrap();
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![]);
        let mut p = reg.create_processor(7, &community_ref(&sha), 48_000.0, 256, true).unwrap();
        assert_eq!(reg.latency(7), Some(live_delay_for(256)));
        assert_eq!(p.latency_samples(), live_delay_for(256));
        // the device turns out to deliver 2048 frames per callback: what the engine's latency
        // polling reads follows, so the compensation is re-planned
        p.device_period(2048);
        assert_eq!(reg.latency(7), Some(live_delay_for(2048)));
        assert_eq!(p.latency_samples(), live_delay_for(2048));
        // offline instances add no delay and are not polled
        let q = reg.create_processor(8, &community_ref(&sha), 48_000.0, 256, false).unwrap();
        assert_eq!(q.latency_samples(), 0);
        assert_eq!(reg.latency(8), None);
        reg.release(7);
        assert_eq!(reg.latency(7), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn listing_verifies_each_package_file_once_until_it_changes() {
        let dir = temp_dir("list-cache");
        let (zip, sha) = reference();
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![]);
        assert!(reg.list_installed().is_empty());
        let path = dir.join(format!("{sha}.zip"));
        // installed by another process (the CLI): found by the next listing
        std::fs::write(&path, &zip).unwrap();
        assert_eq!(reg.list_installed().len(), 1);
        let reads = reg.verified_reads();
        for _ in 0..5 {
            assert_eq!(reg.list_installed().len(), 1);
        }
        assert_eq!(reg.verified_reads(), reads, "an unchanged package was verified again");
        // a changed file (size differs) is verified again: here it no longer matches its name
        let mut broken = zip.clone();
        broken.extend_from_slice(b"junk");
        std::fs::write(&path, &broken).unwrap();
        assert!(reg.list_installed().is_empty(), "a changed, invalid package stayed listed");
        assert_eq!(reg.verified_reads(), reads + 1);
        // repaired, then deleted: listed again, then gone
        std::fs::write(&path, &zip).unwrap();
        assert_eq!(reg.list_installed().len(), 1);
        std::fs::remove_file(&path).unwrap();
        assert!(reg.list_installed().is_empty(), "a deleted package stayed listed");
        // revoking and un-revoking invalidates as well
        std::fs::write(&path, &zip).unwrap();
        assert_eq!(reg.list_installed().len(), 1);
        reg.set_revoked(vec![sha.clone()]);
        assert!(reg.list_installed().is_empty());
        reg.set_revoked(Vec::<String>::new());
        assert_eq!(reg.list_installed().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_package_is_probed_on_disk_once_until_the_next_scan() {
        let dir = temp_dir("missing-cache");
        let (zip, sha) = reference();
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![]);
        let c = community_ref(&sha);
        assert!(reg.param_ids(&c).is_none());
        assert!(reg.missing.read().contains(&sha));
        // written behind the registry's back: still unknown until a scan (no disk probe per edit)
        std::fs::write(dir.join(format!("{sha}.zip")), &zip).unwrap();
        assert!(reg.param_ids(&c).is_none());
        let _ = reg.list_installed();
        assert_eq!(reg.param_ids(&c).map(|p| p.len()), Some(4));
        // an install through the registry clears it at once
        reg.remove_digest(&sha).unwrap();
        assert!(reg.param_ids(&c).is_none());
        reg.install_zip(&zip).unwrap();
        assert_eq!(reg.param_ids(&c).map(|p| p.len()), Some(4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_live_instance_reports_the_worker_delay_and_its_fault_once() {
        let dir = temp_dir("live");
        let (zip, sha) = reference();
        let reg = CommunityRegistry::open_with(dir.clone(), None, vec![]);
        reg.install_zip(&zip).unwrap();
        let live = reg.create_processor(7, &community_ref(&sha), 48_000.0, 256, true).unwrap();
        assert_eq!(live.latency_samples(), live_delay_for(256));
        let offline = reg.create_processor(8, &community_ref(&sha), 48_000.0, 256, false).unwrap();
        assert_eq!(offline.latency_samples(), 0);
        assert!(reg.failures("M: ").is_empty());
        // the worker latches a fault: the flag the registry watches
        reg.live.lock().get(&7).unwrap().flag.store(FaultCode::Trap.as_u8(), Ordering::Relaxed);
        let f = reg.failures("M: ");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].0, 7);
        assert!(f[0].1.starts_with("Warm Drive: M: stopped because its code crashed"), "{}", f[0].1);
        assert!(reg.failures("M: ").is_empty(), "a fault is reported once");
        // a new instance (Reload) is watched afresh
        drop(live);
        let _again = reg.create_processor(7, &community_ref(&sha), 48_000.0, 256, true).unwrap();
        assert!(reg.failures("M: ").is_empty());
        reg.release(7);
        assert!(reg.live.lock().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
