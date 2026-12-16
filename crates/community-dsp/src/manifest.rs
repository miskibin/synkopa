//! Community Effect Manifest v1 model and strict validator.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::fixture::{MAX_METERS, MAX_PARAMS};
use crate::theme::{validate_theme, ResolvedTheme, ThemeError, ThemeSpec};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const ABI_VERSION: u32 = 1;
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_PRESETS: usize = 16;
pub const MAX_LATENCY_SAMPLES: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamKind {
    #[default]
    Knob,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestParam {
    pub id: String,
    pub label: String,
    pub default: f64,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub kind: ParamKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestPreset {
    pub name: String,
    pub values: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestMeter {
    pub id: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
    #[serde(default)]
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestV1 {
    pub schema_version: u32,
    pub abi_version: u32,
    pub id: String,
    pub version: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub latency_samples: usize,
    pub params: Vec<ManifestParam>,
    #[serde(default)]
    pub presets: Vec<ManifestPreset>,
    #[serde(default)]
    pub meters: Vec<ManifestMeter>,
    pub theme: ThemeSpec,
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("manifest exceeds {MAX_MANIFEST_BYTES} bytes ({0} bytes)")]
    TooLarge(usize),
    #[error("manifest JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported schemaVersion {0} (expected {MANIFEST_SCHEMA_VERSION})")]
    UnsupportedSchema(u32),
    #[error("unsupported abiVersion {0} (expected {ABI_VERSION})")]
    UnsupportedAbi(u32),
    #[error("invalid plugin id: {0}")]
    InvalidId(String),
    #[error("invalid SemVer version: {0}")]
    InvalidVersion(String),
    #[error("invalid field {field}: {reason}")]
    InvalidField { field: &'static str, reason: &'static str },
    #[error("too many parameters: {0} (max {MAX_PARAMS})")]
    TooManyParams(usize),
    #[error("duplicate parameter id: {0}")]
    DuplicateParam(String),
    #[error("too many presets: {0} (max {MAX_PRESETS})")]
    TooManyPresets(usize),
    #[error("preset {preset} references unknown param {param}")]
    UnknownPresetParam { preset: String, param: String },
    #[error("too many meters: {0} (max {MAX_METERS})")]
    TooManyMeters(usize),
    #[error("duplicate meter id: {0}")]
    DuplicateMeter(String),
    #[error("meter {id} has invalid range [{min}, {max}]")]
    InvalidMeterRange { id: String, min: f64, max: f64 },
    #[error("theme validation failed: {0}")]
    Theme(#[from] ThemeError),
}

fn is_valid_plugin_id(id: &str) -> bool {
    let b = id.as_bytes();
    if b.len() < 3 || b.len() > 64 {
        return false;
    }
    let ok_edge = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    let ok_mid = |c: u8| ok_edge(c) || matches!(c, b'.' | b'_' | b'-');
    ok_edge(b[0]) && ok_edge(b[b.len() - 1]) && b.iter().all(|&c| ok_mid(c))
}

pub(crate) fn is_valid_semver(v: &str) -> bool {
    let mut parts = v.split('.');
    let Some(maj) = parts.next() else { return false };
    let Some(min) = parts.next() else { return false };
    let Some(pat) = parts.next() else { return false };
    if parts.next().is_some() {
        return false;
    }
    let ok_num = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s.len() == 1 || !s.starts_with('0'));
    ok_num(maj) && ok_num(min) && ok_num(pat)
}

pub(crate) fn is_valid_ident(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 24 || !b[0].is_ascii_lowercase() {
        return false;
    }
    b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

impl ManifestV1 {
    pub fn parse_and_validate(bytes: &[u8], has_texture_file: bool) -> Result<(Self, ResolvedTheme), ManifestError> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::TooLarge(bytes.len()));
        }
        let m: Self = serde_json::from_slice(bytes)?;
        if m.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema(m.schema_version));
        }
        if m.abi_version != ABI_VERSION {
            return Err(ManifestError::UnsupportedAbi(m.abi_version));
        }
        if !is_valid_plugin_id(&m.id) {
            return Err(ManifestError::InvalidId(m.id.clone()));
        }
        if !is_valid_semver(&m.version) {
            return Err(ManifestError::InvalidVersion(m.version.clone()));
        }
        if m.name.trim().is_empty() || m.name.chars().count() > 48 {
            return Err(ManifestError::InvalidField { field: "name", reason: "must be 1..=48 characters" });
        }
        if m.author.trim().is_empty() || m.author.chars().count() > 64 {
            return Err(ManifestError::InvalidField { field: "author", reason: "must be 1..=64 characters" });
        }
        if m.description.chars().count() > 240 {
            return Err(ManifestError::InvalidField { field: "description", reason: "max 240 characters" });
        }
        if m.latency_samples > MAX_LATENCY_SAMPLES {
            return Err(ManifestError::InvalidField { field: "latencySamples", reason: "exceeds 4096 samples" });
        }

        if m.params.len() > MAX_PARAMS {
            return Err(ManifestError::TooManyParams(m.params.len()));
        }
        let mut param_ids = HashSet::new();
        for p in &m.params {
            if !is_valid_ident(&p.id) {
                return Err(ManifestError::InvalidField { field: "params[].id", reason: "must match ^[a-z][a-z0-9_]{0,23}$" });
            }
            if !param_ids.insert(p.id.as_str()) {
                return Err(ManifestError::DuplicateParam(p.id.clone()));
            }
            if p.label.trim().is_empty() || p.label.chars().count() > 24 {
                return Err(ManifestError::InvalidField { field: "params[].label", reason: "must be 1..=24 characters" });
            }
            if !p.default.is_finite() || !(0.0..=1.0).contains(&p.default) {
                return Err(ManifestError::InvalidField { field: "params[].default", reason: "must be finite in 0.0..=1.0" });
            }
            if p.unit.chars().count() > 8 {
                return Err(ManifestError::InvalidField { field: "params[].unit", reason: "max 8 characters" });
            }
        }

        if m.presets.len() > MAX_PRESETS {
            return Err(ManifestError::TooManyPresets(m.presets.len()));
        }
        for pr in &m.presets {
            if pr.name.trim().is_empty() || pr.name.chars().count() > 32 {
                return Err(ManifestError::InvalidField { field: "presets[].name", reason: "must be 1..=32 characters" });
            }
            for (k, &v) in &pr.values {
                if !param_ids.contains(k.as_str()) {
                    return Err(ManifestError::UnknownPresetParam { preset: pr.name.clone(), param: k.clone() });
                }
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err(ManifestError::InvalidField { field: "presets[].values", reason: "must be finite in 0.0..=1.0" });
                }
            }
        }

        if m.meters.len() > MAX_METERS {
            return Err(ManifestError::TooManyMeters(m.meters.len()));
        }
        let mut meter_ids = HashSet::new();
        for mt in &m.meters {
            if !is_valid_ident(&mt.id) {
                return Err(ManifestError::InvalidField { field: "meters[].id", reason: "must match ^[a-z][a-z0-9_]{0,23}$" });
            }
            if !meter_ids.insert(mt.id.as_str()) {
                return Err(ManifestError::DuplicateMeter(mt.id.clone()));
            }
            if !mt.min.is_finite() || !mt.max.is_finite() || mt.min >= mt.max {
                return Err(ManifestError::InvalidMeterRange { id: mt.id.clone(), min: mt.min, max: mt.max });
            }
            if mt.label.trim().is_empty() || mt.label.chars().count() > 24 {
                return Err(ManifestError::InvalidField { field: "meters[].label", reason: "must be 1..=24 characters" });
            }
        }

        let resolved_theme = validate_theme(&m.theme, has_texture_file)?;
        Ok((m, resolved_theme))
    }
}
