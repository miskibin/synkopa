//! Curated Community Store client with Minisign-verified index, monotonic revisions,
//! cumulative revocations, side-by-side digest installs, and removal usage inspection.

use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wave_community_dsp::package::{verify_package_zip, MAX_PACKAGE_BYTES};
use wave_community_dsp::store::{
    compare_semver, is_approved_github_asset_url, is_approved_redirect_url, validate_transition, verify_signed_index, CommunityRelease,
    VerifiedIndex,
};
use wave_engine::model::{FxKind, Project};

use crate::community_registry::{CommunityDescriptor, CommunityRegistry};

pub const COMMUNITY_INDEX_URL: &str = "https://miskibin.github.io/synkopa/community/v1/index.json";
pub const COMMUNITY_CATALOG_PUBKEY: &str = include_str!("../resources/community/catalog.pub");
const CACHE_FILE: &str = "community-index-cache.json";
const MAX_RECENT_INSPECT: usize = 10;
const MAX_PROJECT_INSPECT_BYTES: usize = 4 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityStoreCatalogView {
    pub revision: u64,
    pub verified: bool,
    pub offline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_error: Option<String>,
    pub revoked: Vec<String>,
    pub releases: Vec<CommunityReleaseView>,
    pub installed: Vec<CommunityDescriptor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityReleaseView {
    #[serde(flatten)]
    pub release: CommunityRelease,
    pub installed: bool,
    pub revoked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityUsageReport {
    pub sha256: String,
    pub open_project: bool,
    pub recent_projects: Vec<String>,
    pub unreadable_count: usize,
}

pub struct CommunityStore {
    cache_path: PathBuf,
    pubkey: String,
    index_url: String,
    lock: Mutex<Option<VerifiedIndex>>,
}

impl CommunityStore {
    pub fn default_store() -> Self {
        Self::new(wave_plugin_scan::data_file(CACHE_FILE), COMMUNITY_CATALOG_PUBKEY.to_string(), COMMUNITY_INDEX_URL.to_string())
    }

    pub fn new(cache_path: PathBuf, pubkey: String, index_url: String) -> Self {
        let store = Self { cache_path, pubkey, index_url, lock: Mutex::new(None) };
        let _ = store.load_verified_cache();
        store
    }

    /// Re-read and cryptographically re-verify the persisted index cache.
    fn load_verified_cache(&self) -> Option<VerifiedIndex> {
        let bytes = std::fs::read(&self.cache_path).ok()?;
        let verified = verify_signed_index(&bytes, &self.pubkey).ok()?;
        let mut guard = self.lock.lock().ok()?;
        if validate_transition(guard.as_ref(), &verified).is_ok() {
            *guard = Some(verified.clone());
            Some(verified)
        } else {
            guard.clone()
        }
    }

    /// Accept and atomically persist a verified signed envelope under the cache lock.
    pub fn accept_envelope(&self, envelope_bytes: &[u8], registry: &CommunityRegistry) -> Result<VerifiedIndex, String> {
        let verified = verify_signed_index(envelope_bytes, &self.pubkey)?;
        let mut guard = self.lock.lock().map_err(|_| "community store lock poisoned".to_string())?;
        validate_transition(guard.as_ref(), &verified)?;
        if let Some(parent) = self.cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.cache_path.with_extension("json.tmp");
        std::fs::write(&tmp, envelope_bytes).map_err(|e| format!("write community index staging: {e}"))?;
        std::fs::rename(&tmp, &self.cache_path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("commit community index cache: {e}")
        })?;
        // Immediately enforce cumulative revocations in the live registry.
        registry.set_revoked(verified.payload.revoked.iter().cloned());
        *guard = Some(verified.clone());
        Ok(verified)
    }

    /// Return the current verified view, optionally refreshing from the signed Pages endpoint.
    pub fn catalog(&self, registry: &CommunityRegistry, refresh: bool) -> CommunityStoreCatalogView {
        let mut refresh_error: Option<String> = None;
        let mut offline = false;

        if refresh || self.lock.lock().ok().and_then(|g| g.clone()).is_none() {
            match fetch_bounded(&self.index_url, 2 * 1024 * 1024) {
                Ok(bytes) => {
                    if let Err(e) = self.accept_envelope(&bytes, registry) {
                        refresh_error = Some(e);
                        offline = true;
                    }
                }
                Err(e) => {
                    refresh_error = Some(e);
                    offline = true;
                }
            }
        }

        let cached = self.load_verified_cache();
        if let Some(idx) = &cached {
            registry.set_revoked(idx.payload.revoked.iter().cloned());
        }
        build_view(cached.as_ref(), registry, offline, refresh_error)
    }

    /// Download, verify (SHA-256 + manifest ID/version + package verifier), and install an exact
    /// release from the accepted signed index side-by-side with any already-installed digests.
    pub fn install(&self, registry: &CommunityRegistry, id: &str, sha256: &str) -> Result<CommunityStoreCatalogView, String> {
        let idx = self.load_verified_cache().ok_or_else(|| "no verified Community Store index cached yet; refresh first".to_string())?;
        let revoked_set: HashSet<&str> = idx.payload.revoked.iter().map(|s| s.as_str()).collect();
        if revoked_set.contains(sha256) {
            return Err(format!("package {id} ({sha256}) has been revoked and cannot be installed"));
        }
        let release = idx
            .payload
            .releases
            .iter()
            .find(|r| r.id == id && r.sha256 == sha256)
            .ok_or_else(|| format!("release {id} ({sha256}) is not in the verified Community Store index"))?
            .clone();
        if !is_approved_github_asset_url(&release.asset_url) {
            return Err(format!("unapproved asset URL {}", release.asset_url));
        }

        let bytes = fetch_github_asset(&release.asset_url, release.size as usize)?;
        if bytes.len() as u64 != release.size {
            return Err(format!("download size mismatch: expected {} bytes, got {}", release.size, bytes.len()));
        }
        let digest = sha256_hex(&bytes);
        if digest != release.sha256 {
            return Err(format!("download SHA-256 mismatch: expected {}, got {digest}", release.sha256));
        }
        let pkg = verify_package_zip(&bytes).map_err(|e| format!("package verification failed: {e}"))?;
        if pkg.manifest.id != release.id || pkg.manifest.version != release.version {
            return Err(format!(
                "manifest identity mismatch: index has {}@{}, package has {}@{}",
                release.id, release.version, pkg.manifest.id, pkg.manifest.version
            ));
        }
        // Recheck revocation right before commit.
        if let Some(latest) = self.load_verified_cache() {
            if latest.payload.revoked.iter().any(|r| r == sha256) {
                return Err(format!("package {id} ({sha256}) was revoked during download"));
            }
        }
        registry.install_zip(&bytes)?;
        Ok(build_view(self.load_verified_cache().as_ref(), registry, false, None))
    }

    pub fn remove(&self, registry: &CommunityRegistry, sha256: &str) -> Result<CommunityStoreCatalogView, String> {
        registry.remove_digest(sha256)?;
        Ok(build_view(self.load_verified_cache().as_ref(), registry, false, None))
    }
}

fn build_view(
    idx: Option<&VerifiedIndex>,
    registry: &CommunityRegistry,
    offline: bool,
    refresh_error: Option<String>,
) -> CommunityStoreCatalogView {
    let installed = registry.list_installed();
    let installed_set: HashSet<&str> = installed.iter().map(|d| d.sha256.as_str()).collect();
    let Some(idx) = idx else {
        return CommunityStoreCatalogView {
            revision: 0,
            verified: false,
            offline,
            refresh_error,
            revoked: vec![],
            releases: vec![],
            installed,
        };
    };
    let revoked_set: HashSet<&str> = idx.payload.revoked.iter().map(|s| s.as_str()).collect();
    let mut releases: Vec<CommunityReleaseView> = idx
        .payload
        .releases
        .iter()
        .map(|r| CommunityReleaseView {
            installed: installed_set.contains(r.sha256.as_str()),
            revoked: revoked_set.contains(r.sha256.as_str()),
            release: r.clone(),
        })
        .collect();
    releases.sort_by(|a, b| {
        a.release
            .name
            .to_lowercase()
            .cmp(&b.release.name.to_lowercase())
            .then_with(|| compare_semver(&b.release.version, &a.release.version))
    });
    CommunityStoreCatalogView {
        revision: idx.payload.revision,
        verified: true,
        offline,
        refresh_error,
        revoked: idx.payload.revoked.clone(),
        releases,
        installed,
    }
}

/// Inspect the open project snapshot and up to 10 recent project files (bounded read, no media
/// loading) to warn the user before removing an installed Community effect digest.
pub fn inspect_digest_usage(project: &Project, recent_paths: &[String], sha256: &str) -> CommunityUsageReport {
    let open_project = project_uses_digest(project, sha256);
    let mut recent_projects = Vec::new();
    let mut unreadable_count = 0usize;

    for raw in recent_paths.iter().take(MAX_RECENT_INSPECT) {
        let p = Path::new(raw);
        match file_uses_digest(p, sha256) {
            Ok(true) => {
                let label = p.file_name().and_then(|n| n.to_str()).unwrap_or(raw).to_string();
                recent_projects.push(label);
            }
            Ok(false) => {}
            Err(()) => unreadable_count += 1,
        }
    }
    CommunityUsageReport { sha256: sha256.to_string(), open_project, recent_projects, unreadable_count }
}

fn project_uses_digest(project: &Project, sha256: &str) -> bool {
    project
        .mixer
        .inserts
        .iter()
        .any(|ins| ins.fx.iter().any(|fx| fx.kind == FxKind::Community && fx.community.as_ref().is_some_and(|c| c.sha256 == sha256)))
}

fn file_uses_digest(path: &Path, sha256: &str) -> Result<bool, ()> {
    let meta = std::fs::metadata(path).map_err(|_| ())?;
    if meta.len() as usize > MAX_PROJECT_INSPECT_BYTES {
        return Err(());
    }
    let bytes = std::fs::read(path).map_err(|_| ())?;
    if bytes.starts_with(b"PK\x03\x04") {
        let cursor = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor).map_err(|_| ())?;
        let mut entry = archive.by_name("project.json").map_err(|_| ())?;
        if entry.size() as usize > MAX_PROJECT_INSPECT_BYTES {
            return Err(());
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(|_| ())?;
        return Ok(text.contains(sha256));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| ())?;
    Ok(text.contains(sha256))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn fetch_bounded(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let resp = crate::net::verified_agent().get(url).call().map_err(|e| crate::net::explain(&e))?;
    let mut out = Vec::new();
    resp.into_body().into_reader().take((max_bytes + 1) as u64).read_to_end(&mut out).map_err(|e| format!("read response: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!("response exceeded {max_bytes} byte cap"));
    }
    Ok(out)
}

/// Download a GitHub release asset with strict TLS and bounded redirect validation only to
/// approved GitHub asset hosts.
fn fetch_github_asset(initial_url: &str, expected_size: usize) -> Result<Vec<u8>, String> {
    if expected_size == 0 || expected_size > MAX_PACKAGE_BYTES {
        return Err(format!("asset size {expected_size} exceeds {MAX_PACKAGE_BYTES} byte cap"));
    }
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).disable_verification(false).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).max_redirects(0).build().into();
    let mut current = initial_url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let resp = agent.get(&current).call().map_err(|e| crate::net::explain(&e))?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "redirect missing Location header".to_string())?;
            if !is_approved_redirect_url(loc) {
                return Err(format!("blocked redirect to unapproved host: {loc}"));
            }
            current = loc.to_string();
            continue;
        }
        if status != 200 {
            return Err(format!("unexpected HTTP status {status}"));
        }
        let mut out = Vec::new();
        resp.into_body()
            .into_reader()
            .take((MAX_PACKAGE_BYTES + 1) as u64)
            .read_to_end(&mut out)
            .map_err(|e| format!("read asset: {e}"))?;
        if out.len() > MAX_PACKAGE_BYTES {
            return Err(format!("asset exceeded {MAX_PACKAGE_BYTES} byte cap"));
        }
        return Ok(out);
    }
    Err("too many redirects downloading Community asset".into())
}
