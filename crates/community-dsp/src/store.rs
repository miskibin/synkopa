//! Signed Community Store index verification, monotonic revision & cumulative revocation rules.
//!
//! Enforces:
//! - Envelope bounds: decoded payload <= 1 MiB, detached Minisign signature <= 4 KiB.
//! - Exact-byte Minisign verification (`allow_legacy = false`) *before* parsing payload JSON.
//! - Monotonic revision (no rollback), equal-revision conflict rejection, idempotent same-payload
//!   acceptance, and cumulative revocation preservation.
//! - Strict release schema validation (stable SemVer, 40-char commit, approved HTTPS GitHub asset
//!   URL, size <= 2 MiB, unique `(id, version)` and `sha256`).

use std::collections::HashSet;

use base64::Engine as _;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

use crate::manifest::{is_valid_ident, is_valid_semver};
use crate::package::MAX_PACKAGE_BYTES;

pub const MAX_INDEX_PAYLOAD_BYTES: usize = 1024 * 1024;
pub const MAX_INDEX_SIG_BYTES: usize = 4096;
pub const INDEX_SCHEMA_VERSION: u32 = 1;

/// Wire envelope published at `https://miskibin.github.io/synkopa/community/v1/index.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignedIndexEnvelope {
    pub payload_base64: String,
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityIndexPayloadV1 {
    pub schema_version: u32,
    pub revision: u64,
    pub revoked: Vec<String>,
    pub releases: Vec<CommunityRelease>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityRelease {
    pub id: String,
    pub version: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub description: Option<String>,
    pub license: String,
    pub source_repo: String,
    pub source_commit: String,
    pub asset_url: String,
    pub size: u64,
    pub sha256: String,
    pub min_abi: u32,
    pub max_abi: u32,
    #[serde(default)]
    pub published_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct VerifiedIndex {
    pub envelope: SignedIndexEnvelope,
    pub payload_bytes: Vec<u8>,
    pub payload: CommunityIndexPayloadV1,
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_approved_github_repo_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else { return false };
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && !p.contains(".."))
}

pub fn is_approved_github_asset_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else { return false };
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() >= 6 && parts[2] == "releases" && parts[3] == "download" && url.ends_with(".zip") && !rest.contains("..")
}

pub fn is_approved_redirect_url(url: &str) -> bool {
    url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
        || is_approved_github_asset_url(url)
}

/// Parse stable SemVer `MAJOR.MINOR.PATCH` for ordering.
pub fn parse_semver(v: &str) -> Option<(u64, u64, u64)> {
    if !is_valid_semver(v) {
        return None;
    }
    let mut it = v.split('.');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    parse_semver(a).cmp(&parse_semver(b)).then_with(|| a.cmp(b))
}

/// Verify a signed index envelope JSON against a Minisign public key string (either a full
/// `.pub` file or raw base64 public key line). Rejects legacy signatures and enforces all bounds
/// before parsing the inner payload.
pub fn verify_signed_index(envelope_bytes: &[u8], pubkey_text: &str) -> Result<VerifiedIndex, String> {
    if envelope_bytes.len() > MAX_INDEX_PAYLOAD_BYTES * 2 + MAX_INDEX_SIG_BYTES + 1024 {
        return Err("signed index envelope exceeds maximum allowed size".into());
    }
    let envelope: SignedIndexEnvelope = serde_json::from_slice(envelope_bytes).map_err(|e| format!("invalid index envelope JSON: {e}"))?;
    if envelope.signature.len() > MAX_INDEX_SIG_BYTES {
        return Err(format!("index signature exceeds {} byte cap", MAX_INDEX_SIG_BYTES));
    }
    let payload_bytes = base64::engine::general_purpose::STANDARD
        .decode(envelope.payload_base64.trim())
        .map_err(|e| format!("invalid base64 payload: {e}"))?;
    if payload_bytes.len() > MAX_INDEX_PAYLOAD_BYTES {
        return Err(format!("decoded index payload exceeds {} byte cap", MAX_INDEX_PAYLOAD_BYTES));
    }

    let pk = PublicKey::decode(pubkey_text.trim())
        .or_else(|_| PublicKey::from_base64(pubkey_text.trim()))
        .map_err(|e| format!("invalid community public key: {e}"))?;
    let sig = Signature::decode(&envelope.signature).map_err(|e| format!("invalid Minisign signature: {e}"))?;
    // Verify exact decoded payload bytes before parsing; `allow_legacy = false` rejects legacy signatures.
    pk.verify(&payload_bytes, &sig, false).map_err(|e| format!("index signature verification failed: {e}"))?;

    let payload: CommunityIndexPayloadV1 =
        serde_json::from_slice(&payload_bytes).map_err(|e| format!("invalid index payload JSON: {e}"))?;
    validate_payload(&payload)?;

    Ok(VerifiedIndex { envelope, payload_bytes, payload })
}

fn validate_payload(p: &CommunityIndexPayloadV1) -> Result<(), String> {
    if p.schema_version != INDEX_SCHEMA_VERSION {
        return Err(format!("unsupported community index schemaVersion {}", p.schema_version));
    }
    if p.revision == 0 {
        return Err("index revision must be >= 1".into());
    }
    for d in &p.revoked {
        if !is_hex(d, 64) {
            return Err(format!("invalid revoked SHA-256 digest: {d}"));
        }
    }
    let mut seen_id_ver: HashSet<(&str, &str)> = HashSet::new();
    let mut seen_sha: HashSet<&str> = HashSet::new();
    for r in &p.releases {
        if !is_valid_ident(&r.id) {
            return Err(format!("invalid release id '{}'", r.id));
        }
        if !is_valid_semver(&r.version) {
            return Err(format!("invalid release semver '{}' for '{}'", r.version, r.id));
        }
        if r.name.trim().is_empty() || r.name.len() > 64 {
            return Err(format!("invalid release name for '{}'", r.id));
        }
        if r.author.trim().is_empty() || r.author.len() > 64 {
            return Err(format!("invalid release author for '{}'", r.id));
        }
        if r.license.trim().is_empty() || r.license.len() > 64 {
            return Err(format!("invalid release license for '{}'", r.id));
        }
        if !is_approved_github_repo_url(&r.source_repo) {
            return Err(format!("unapproved sourceRepo '{}' for '{}'", r.source_repo, r.id));
        }
        if !is_hex(&r.source_commit, 40) {
            return Err(format!("invalid 40-char git commit '{}' for '{}'", r.source_commit, r.id));
        }
        if !is_approved_github_asset_url(&r.asset_url) {
            return Err(format!("unapproved assetUrl '{}' for '{}'", r.asset_url, r.id));
        }
        if r.size == 0 || r.size as usize > MAX_PACKAGE_BYTES {
            return Err(format!("invalid release size {} for '{}'", r.size, r.id));
        }
        if !is_hex(&r.sha256, 64) {
            return Err(format!("invalid release sha256 '{}' for '{}'", r.sha256, r.id));
        }
        if r.min_abi == 0 || r.max_abi < r.min_abi {
            return Err(format!("invalid ABI range {}..={} for '{}'", r.min_abi, r.max_abi, r.id));
        }
        if !seen_id_ver.insert((r.id.as_str(), r.version.as_str())) {
            return Err(format!("duplicate release identity {}@{}", r.id, r.version));
        }
        if !seen_sha.insert(r.sha256.as_str()) {
            return Err(format!("duplicate release sha256 {}", r.sha256));
        }
    }
    Ok(())
}

/// Enforce monotonic revision, equal-revision conflict rejection, and cumulative revocations.
pub fn validate_transition(prev: Option<&VerifiedIndex>, next: &VerifiedIndex) -> Result<(), String> {
    let Some(prev) = prev else {
        return Ok(());
    };
    if next.payload.revision < prev.payload.revision {
        return Err(format!(
            "community index rollback rejected (cached revision {}, received {})",
            prev.payload.revision, next.payload.revision
        ));
    }
    if next.payload.revision == prev.payload.revision {
        if next.payload_bytes == prev.payload_bytes {
            return Ok(());
        }
        return Err(format!("community index conflict: different payload at equal revision {}", next.payload.revision));
    }
    let next_revoked: HashSet<&str> = next.payload.revoked.iter().map(|s| s.as_str()).collect();
    for old_rev in &prev.payload.revoked {
        if !next_revoked.contains(old_rev.as_str()) {
            return Err(format!("community index revision {} dropped previously revoked digest {old_rev}", next.payload.revision));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_and_semver_validators_enforce_boundaries() {
        assert!(is_approved_github_repo_url("https://github.com/miskibin/synkopa-warm-drive"));
        assert!(!is_approved_github_repo_url("http://github.com/miskibin/synkopa-warm-drive"));
        assert!(!is_approved_github_repo_url("https://evil.example/miskibin/repo"));

        assert!(is_approved_github_asset_url("https://github.com/miskibin/synkopa-warm-drive/releases/download/v1.0.0/warm-drive.zip"));
        assert!(!is_approved_github_asset_url("https://github.com/miskibin/repo/raw/main/a.zip"));
        assert!(is_approved_redirect_url("https://objects.githubusercontent.com/github-production-release-asset/123"));
        assert!(!is_approved_redirect_url("https://evil.example/a.zip"));

        assert_eq!(compare_semver("1.2.0", "1.10.0"), std::cmp::Ordering::Less);
        assert_eq!(compare_semver("2.0.0", "1.99.99"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn transition_rejects_rollback_equal_revision_conflict_and_dropped_revocation() {
        let make = |rev: u64, revoked: Vec<&str>, extra: &str| {
            let payload = CommunityIndexPayloadV1 {
                schema_version: 1,
                revision: rev,
                revoked: revoked.into_iter().map(String::from).collect(),
                releases: vec![],
            };
            let mut payload_bytes = serde_json::to_vec(&payload).unwrap();
            payload_bytes.extend_from_slice(extra.as_bytes());
            VerifiedIndex {
                envelope: SignedIndexEnvelope {
                    payload_base64: base64::engine::general_purpose::STANDARD.encode(&payload_bytes),
                    signature: String::new(),
                },
                payload_bytes,
                payload,
            }
        };
        let d1 = "a".repeat(64);
        let d2 = "b".repeat(64);
        let v2 = make(2, vec![&d1], "");
        // Rollback rejected
        assert!(validate_transition(Some(&v2), &make(1, vec![&d1], "")).is_err());
        // Identical equal revision accepted idempotently
        assert!(validate_transition(Some(&v2), &make(2, vec![&d1], "")).is_ok());
        // Equal revision with different bytes rejected
        assert!(validate_transition(Some(&v2), &make(2, vec![&d1], " ")).is_err());
        // Dropping previously revoked digest rejected
        assert!(validate_transition(Some(&v2), &make(3, vec![&d2], "")).is_err());
        // Cumulative revocation at higher revision accepted
        assert!(validate_transition(Some(&v2), &make(3, vec![&d1, &d2], "")).is_ok());
    }

    #[test]
    fn shipped_pilot_index_verifies_and_rejects_tamper_or_wrong_key() {
        let pubkey = include_str!("../../../app/resources/community/catalog.pub");
        let index_bytes = include_bytes!("../../../site/community/v1/index.json");
        let verified = verify_signed_index(index_bytes, pubkey).expect("shipped signed index must verify");
        assert_eq!(verified.payload.schema_version, 1);
        assert_eq!(verified.payload.revision, 1);

        // Tampering with payload bytes must fail signature verification before JSON parse.
        let mut tampered_env: SignedIndexEnvelope = serde_json::from_slice(index_bytes).unwrap();
        let mut raw = base64::engine::general_purpose::STANDARD.decode(tampered_env.payload_base64.trim()).unwrap();
        raw[0] ^= 0x01;
        tampered_env.payload_base64 = base64::engine::general_purpose::STANDARD.encode(&raw);
        let tampered_bytes = serde_json::to_vec(&tampered_env).unwrap();
        assert!(verify_signed_index(&tampered_bytes, pubkey).is_err());

        // Wrong public key must fail.
        let wrong_key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        assert!(verify_signed_index(index_bytes, wrong_key).is_err());
    }
}
