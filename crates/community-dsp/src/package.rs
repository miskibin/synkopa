//! Community Effect ZIP package verifier and Wasm ABI v1 static validator.
//!
//! Package contract:
//! - Whole ZIP archive <= 2 MiB (`MAX_PACKAGE_BYTES`).
//! - Allowed members ONLY (exact root names, no subdirectories, no duplicates, no extras):
//!   - `manifest.json` (required, <= 64 KiB)
//!   - `dsp.wasm` (required, <= 1 MiB)
//!   - `viz.js` (optional, <= 64 KiB, valid UTF-8)
//!   - `texture.png` (optional, <= 256 KiB compressed, valid static PNG <= 256×256, no APNG)
//! - Wasm module static verification (`validate_wasm_abi_v1`):
//!   - Valid WebAssembly module (parsed by `wasmparser`).
//!   - No imports, no start function, no shared/64-bit memory, no memory growth (`memory.grow`),
//!     no atomic/thread instructions.
//!   - Single linear memory with `initial == maximum` (fixed size) and `maximum <= 64` pages (4 MiB),
//!     exported as `"memory"`.
//!   - Required typed exports: `prepare(f32, i32) -> i32`, `reset()`, `process(i32) -> i32`.

use std::collections::HashSet;
use std::io::{Cursor, Read};

use thiserror::Error;
use wasmparser::{Operator, Parser, Payload};

use crate::fixture::{reference_gain_sat, sha256_hex};
use crate::manifest::{ManifestError, ManifestV1, MAX_MANIFEST_BYTES};
use crate::theme::{validate_static_png, ResolvedTheme, ThemeError, MAX_TEXTURE_BYTES};

pub const MAX_PACKAGE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_WASM_BYTES: usize = 1024 * 1024;
pub const MAX_VIZ_JS_BYTES: usize = 64 * 1024;
pub const MAX_MEMORY_PAGES: u64 = 64; // 64 × 64 KiB = 4 MiB

#[derive(Clone, Debug)]
pub struct VerifiedPackage {
    pub sha256: String,
    pub manifest: ManifestV1,
    pub theme: ResolvedTheme,
    pub wasm_bytes: Vec<u8>,
    pub viz_js: Option<String>,
    pub texture_png: Option<Vec<u8>>,
}

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("package exceeds {MAX_PACKAGE_BYTES} bytes ({0} bytes)")]
    PackageTooLarge(usize),
    #[error("invalid ZIP archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("I/O error reading ZIP member: {0}")]
    Io(#[from] std::io::Error),
    #[error("disallowed or invalid ZIP member path: {0}")]
    DisallowedMember(String),
    #[error("duplicate ZIP member: {0}")]
    DuplicateMember(String),
    #[error("missing required member: {0}")]
    MissingMember(&'static str),
    #[error("member {name} exceeds {limit} byte cap")]
    MemberTooLarge { name: &'static str, limit: usize },
    #[error("viz.js is not valid UTF-8")]
    InvalidVizUtf8,
    #[error("manifest error: {0}")]
    Manifest(#[from] ManifestError),
    #[error("theme/texture error: {0}")]
    Theme(#[from] ThemeError),
    #[error("Wasm ABI v1 validation failed: {0}")]
    Wasm(String),
}

fn read_bounded<R: Read>(mut reader: R, name: &'static str, limit: usize) -> Result<Vec<u8>, PackageError> {
    let mut out = Vec::new();
    let mut limited = (&mut reader).take((limit + 1) as u64);
    limited.read_to_end(&mut out)?;
    if out.len() > limit {
        return Err(PackageError::MemberTooLarge { name, limit });
    }
    Ok(out)
}

/// Verify a raw `.zip` package buffer and return the validated [`VerifiedPackage`].
pub fn verify_package_zip(zip_bytes: &[u8]) -> Result<VerifiedPackage, PackageError> {
    if zip_bytes.len() > MAX_PACKAGE_BYTES {
        return Err(PackageError::PackageTooLarge(zip_bytes.len()));
    }
    let sha256 = sha256_hex(zip_bytes);
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))?;

    let mut seen = HashSet::new();
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut wasm_bytes: Option<Vec<u8>> = None;
    let mut viz_bytes: Option<Vec<u8>> = None;
    let mut texture_bytes: Option<Vec<u8>> = None;

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let raw_name = entry.name()?.into_owned();
        if raw_name.contains("..") || raw_name.contains('/') || raw_name.contains('\\') || entry.is_dir() {
            return Err(PackageError::DisallowedMember(raw_name));
        }
        if !seen.insert(raw_name.clone()) {
            return Err(PackageError::DuplicateMember(raw_name));
        }
        match raw_name.as_str() {
            "manifest.json" => {
                manifest_bytes = Some(read_bounded(entry, "manifest.json", MAX_MANIFEST_BYTES)?);
            }
            "dsp.wasm" => {
                wasm_bytes = Some(read_bounded(entry, "dsp.wasm", MAX_WASM_BYTES)?);
            }
            "viz.js" => {
                viz_bytes = Some(read_bounded(entry, "viz.js", MAX_VIZ_JS_BYTES)?);
            }
            "texture.png" => {
                texture_bytes = Some(read_bounded(entry, "texture.png", MAX_TEXTURE_BYTES)?);
            }
            _ => return Err(PackageError::DisallowedMember(raw_name)),
        }
    }

    let manifest_raw = manifest_bytes.ok_or(PackageError::MissingMember("manifest.json"))?;
    let wasm_raw = wasm_bytes.ok_or(PackageError::MissingMember("dsp.wasm"))?;

    if let Some(ref png) = texture_bytes {
        validate_static_png(png)?;
    }

    let viz_js = match viz_bytes {
        Some(b) => Some(String::from_utf8(b).map_err(|_| PackageError::InvalidVizUtf8)?),
        None => None,
    };

    let (manifest, theme) = ManifestV1::parse_and_validate(&manifest_raw, texture_bytes.is_some())?;
    validate_wasm_abi_v1(&wasm_raw)?;

    Ok(VerifiedPackage { sha256, manifest, theme, wasm_bytes: wasm_raw, viz_js, texture_png: texture_bytes })
}

/// Static Wasm ABI v1 validator:
/// - No imports, no start function, no threads/atomics, no `memory.grow` / bulk-memory abuse.
/// - Single fixed-size linear memory (`initial == maximum`, `1 <= maximum <= 64` pages = 4 MiB).
/// - Validates against `wasmi` eager compiler + checks exact typed exports (`memory`, `prepare`, `reset`, `process`).
pub fn validate_wasm_abi_v1(wasm_bytes: &[u8]) -> Result<(), PackageError> {
    if wasm_bytes.len() > MAX_WASM_BYTES {
        return Err(PackageError::MemberTooLarge { name: "dsp.wasm", limit: MAX_WASM_BYTES });
    }

    let mut mem_count = 0usize;
    for payload in Parser::new(0).parse_all(wasm_bytes) {
        let payload = payload.map_err(|e| PackageError::Wasm(e.to_string()))?;
        match payload {
            Payload::ImportSection(reader) => {
                if reader.count() > 0 {
                    return Err(PackageError::Wasm("Wasm imports are not allowed".into()));
                }
            }
            Payload::StartSection { .. } => {
                return Err(PackageError::Wasm("Wasm start function is not allowed".into()));
            }
            Payload::MemorySection(reader) => {
                for mem in reader {
                    let mem = mem.map_err(|e| PackageError::Wasm(e.to_string()))?;
                    mem_count += 1;
                    if mem_count > 1 {
                        return Err(PackageError::Wasm("multiple linear memories are not allowed".into()));
                    }
                    if mem.shared || mem.memory64 {
                        return Err(PackageError::Wasm("shared or 64-bit linear memory is not allowed".into()));
                    }
                    let Some(max) = mem.maximum else {
                        return Err(PackageError::Wasm("linear memory must declare a fixed maximum".into()));
                    };
                    if mem.initial == 0 || mem.initial != max || max > MAX_MEMORY_PAGES {
                        return Err(PackageError::Wasm(format!(
                            "linear memory must be fixed 1..={MAX_MEMORY_PAGES} pages (got initial={}, max={max})",
                            mem.initial
                        )));
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut ops = body.get_operators_reader().map_err(|e| PackageError::Wasm(e.to_string()))?;
                while !ops.eof() {
                    let op = ops.read().map_err(|e| PackageError::Wasm(e.to_string()))?;
                    match op {
                        Operator::MemoryGrow { .. } => {
                            return Err(PackageError::Wasm("memory.grow is not allowed".into()));
                        }
                        Operator::MemoryAtomicNotify { .. }
                        | Operator::MemoryAtomicWait32 { .. }
                        | Operator::MemoryAtomicWait64 { .. }
                        | Operator::AtomicFence => {
                            return Err(PackageError::Wasm("thread/atomic instructions are not allowed".into()));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if mem_count != 1 {
        return Err(PackageError::Wasm("module must define exactly one linear memory".into()));
    }

    // Verify full wasmi validation + exact typed exports.
    let mut cfg = wasmi::Config::default();
    cfg.consume_fuel(true);
    cfg.compilation_mode(wasmi::CompilationMode::Eager);
    let engine = wasmi::Engine::new(&cfg);
    let module = wasmi::Module::new(&engine, wasm_bytes).map_err(|e| PackageError::Wasm(e.to_string()))?;
    let mut store = wasmi::Store::new(&engine, ());
    store.set_fuel(10_000).map_err(|e| PackageError::Wasm(e.to_string()))?;
    let linker = <wasmi::Linker<()>>::new(&engine);
    let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| PackageError::Wasm(e.to_string()))?;
    instance.get_memory(&store, "memory").ok_or_else(|| PackageError::Wasm("missing 'memory' export".into()))?;
    instance
        .get_typed_func::<(f32, i32), i32>(&store, "prepare")
        .map_err(|_| PackageError::Wasm("missing or mistyped 'prepare(f32, i32) -> i32' export".into()))?;
    instance.get_typed_func::<(), ()>(&store, "reset").map_err(|_| PackageError::Wasm("missing or mistyped 'reset()' export".into()))?;
    instance
        .get_typed_func::<i32, i32>(&store, "process")
        .map_err(|_| PackageError::Wasm("missing or mistyped 'process(i32) -> i32' export".into()))?;

    Ok(())
}

/// Build a valid, deterministic ZIP package for the reference Gain + Saturation community effect.
pub fn build_reference_package_zip() -> Vec<u8> {
    use std::io::Write;
    let fx = reference_gain_sat();
    let manifest = serde_json::json!({
        "schemaVersion": 1,
        "abiVersion": 1,
        "id": "synkopa.ref.warm_drive",
        "version": "1.0.0",
        "name": "Warm Drive",
        "author": "Synkopa Reference",
        "description": "Reference community stereo gain and soft saturation effect.",
        "license": "MIT",
        "latencySamples": 0,
        "params": [
            { "id": "drive", "label": "Drive", "default": 0.35, "unit": "%", "kind": "knob" },
            { "id": "mix", "label": "Mix", "default": 0.85, "unit": "%", "kind": "knob" },
            { "id": "out", "label": "Output", "default": 0.5, "unit": "%", "kind": "knob" },
            { "id": "tone", "label": "Tone", "default": 0.75, "unit": "%", "kind": "knob" }
        ],
        "presets": [
            { "name": "Warm Tape", "values": { "drive": 0.35, "mix": 0.85, "out": 0.5, "tone": 0.75 } },
            { "name": "Hot Crunch", "values": { "drive": 0.8, "mix": 1.0, "out": 0.45, "tone": 0.6 } },
            { "name": "Subtle Glue", "values": { "drive": 0.15, "mix": 0.5, "out": 0.5, "tone": 0.9 } }
        ],
        "meters": [
            { "id": "in_peak", "label": "Input", "min": 0.0, "max": 1.0 },
            { "id": "out_peak", "label": "Output", "min": 0.0, "max": 1.0 },
            { "id": "sat", "label": "Drive", "min": 0.0, "max": 1.0 },
            { "id": "rms_l", "label": "RMS L", "min": 0.0, "max": 1.0 },
            { "id": "rms_r", "label": "RMS R", "min": 0.0, "max": 1.0 }
        ],
        "theme": {
            "plate": "#1c1a18",
            "ink": "#f2e9dc",
            "accent": "#e09f4a",
            "knob": "vintage",
            "font": "mono"
        }
    });
    let viz_js = r#"registerViz({
  update(fx, frame) { return true; },
  draw(g, W, H, fx, frame, extra) {
    const bg = (extra && extra.tokens && extra.tokens.plate) || '#1c1a18';
    const accent = (extra && extra.tokens && extra.tokens.accent) || '#e09f4a';
    const ink = (extra && extra.tokens && extra.tokens.ink) || '#f2e9dc';
    g.fillStyle = bg;
    g.fillRect(0, 0, W, H);
    const drive = (fx && fx.params && fx.params.drive != null) ? fx.params.drive : 0.35;
    const sat = (frame && frame.meters && frame.meters[2]) || 0;
    g.strokeStyle = accent;
    g.lineWidth = 2;
    g.beginPath();
    for (let x = 0; x < W; x++) {
      const t = (x / Math.max(1, W - 1)) * 2 - 1;
      const d = t * (1 + drive * 7);
      const y = d / (1 + Math.abs(d));
      const py = H * 0.5 - y * H * 0.42;
      if (x === 0) g.moveTo(x, py); else g.lineTo(x, py);
    }
    g.stroke();
    g.fillStyle = ink;
    g.fillRect(8, H - 10, Math.min(W - 16, Math.max(2, sat * (W - 16))), 4);
  }
});
"#;

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(serde_json::to_vec_pretty(&manifest).unwrap().as_slice()).unwrap();
        zip.start_file("dsp.wasm", opts).unwrap();
        zip.write_all(&fx.bytes).unwrap();
        zip.start_file("viz.js", opts).unwrap();
        zip.write_all(viz_js.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    buf.into_inner()
}
