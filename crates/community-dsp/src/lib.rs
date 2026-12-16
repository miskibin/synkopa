//! Synkopa Community Effects runtime and verifier (ABI v1).
//!
//! Selected backend from Phase 1 qualification:
//! - Eager, fuel-metered `wasmi` (2.0.6) running synchronously for offline/CLI render and
//!   on a prestarted SPSC worker per stream for live playback (0 callback locks/allocs).

pub mod dev;
pub mod direct;
pub mod fixture;
pub mod manifest;
pub mod package;
pub mod runtime;
pub mod store;
pub mod theme;
pub mod worker;

pub use direct::{DirectDsp, FaultCode, ProcessOutcome, StartupTimings, WasmiDirect, DEFAULT_FUEL_PER_BLOCK};
#[cfg(feature = "bench-wasmtime")]
pub use direct::{EpochTicker, WasmtimeDirect, WasmtimeInterrupt};
pub use fixture::{WasmFixture, MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS};
pub use manifest::{ManifestError, ManifestMeter, ManifestParam, ManifestPreset, ManifestV1, ParamKind};
pub use package::{
    build_reference_package_zip, validate_wasm_abi_v1, verify_package_zip, PackageError, VerifiedPackage, MAX_MEMORY_PAGES,
    MAX_PACKAGE_BYTES, MAX_VIZ_JS_BYTES, MAX_WASM_BYTES,
};
pub use runtime::{CommunityDspInstance, ENGINE_METERS};
pub use theme::{
    builtin_theme, contrast_ratio, validate_static_png, validate_theme, BuiltinFace, FontChoice, KnobStyle, ResolvedTheme, ThemeError,
    ThemeSpec, MIN_INDICATOR_CONTRAST, MIN_TEXT_CONTRAST,
};
pub use worker::{WasmiWorkerStream, WorkerStats, MAX_WORKER_SLOTS};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn make_minimal_png(width: u32, height: u32, include_actl: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let push_chunk = |buf: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]| {
            buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
            buf.extend_from_slice(tag);
            buf.extend_from_slice(data);
            buf.extend_from_slice(&0u32.to_be_bytes()); // CRC placeholder
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        push_chunk(&mut out, b"IHDR", &ihdr);
        if include_actl {
            push_chunk(&mut out, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
        }
        push_chunk(&mut out, b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        push_chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn reference_package_verifies_and_splits_512_frame_blocks_identically() {
        let zip_bytes = build_reference_package_zip();
        let pkg = verify_package_zip(&zip_bytes).expect("reference package must verify");
        assert_eq!(pkg.manifest.id, "synkopa.ref.warm_drive");
        assert_eq!(pkg.manifest.params.len(), 4);
        assert_eq!(pkg.manifest.presets.len(), 3);
        assert_eq!(pkg.manifest.meters.len(), 5);
        assert!(pkg.viz_js.is_some());

        let mut inst_512 = CommunityDspInstance::from_package(&pkg, 48_000.0, 512).unwrap();
        let mut inst_128 = CommunityDspInstance::from_package(&pkg, 48_000.0, 128).unwrap();

        let mut l1 = vec![0.0f32; 512];
        let mut r1 = vec![0.0f32; 512];
        for i in 0..512 {
            l1[i] = (i as f32 * 0.09).sin() * 0.7;
            r1[i] = (i as f32 * 0.11).cos() * 0.6;
        }
        let mut l2 = l1.clone();
        let mut r2 = r1.clone();

        assert_eq!(inst_512.process_block(&mut l1, &mut r1), ProcessOutcome::Ok);
        for blk in 0..4 {
            let s = blk * 128;
            assert_eq!(inst_128.process_block(&mut l2[s..s + 128], &mut r2[s..s + 128]), ProcessOutcome::Ok);
        }
        for i in 0..512 {
            assert_eq!(l1[i].to_bits(), l2[i].to_bits(), "L mismatch at {i}");
            assert_eq!(r1[i].to_bits(), r2[i].to_bits(), "R mismatch at {i}");
        }

        let mut wire = [99.0f32; ENGINE_METERS];
        inst_512.meters(&mut wire);
        assert!(wire[0] > 0.0 && wire[0] <= 1.0);
        // Unused wire slots 5..32 must be zero-padded.
        for &v in &wire[5..] {
            assert_eq!(v, 0.0);
        }
    }

    #[test]
    fn theme_contrast_and_png_validation_enforce_thresholds() {
        // Passing custom theme: #1c1a18 vs #f2e9dc (high contrast) and #e09f4a (> 3:1)
        let ok = ThemeSpec::Custom {
            plate: "#1c1a18".into(),
            ink: "#f2e9dc".into(),
            accent: "#e09f4a".into(),
            knob: KnobStyle::Vintage,
            font: FontChoice::Mono,
            texture: false,
        };
        assert!(validate_theme(&ok, false).is_ok());

        // Just-below-threshold text contrast (< 4.5:1): #1a1a1a vs #767676 (~3.8:1)
        let low_text = ThemeSpec::Custom {
            plate: "#1a1a1a".into(),
            ink: "#767676".into(),
            accent: "#ffffff".into(),
            knob: KnobStyle::Studio,
            font: FontChoice::Sans,
            texture: false,
        };
        assert!(matches!(validate_theme(&low_text, false), Err(ThemeError::LowTextContrast { .. })));

        // Just-below-threshold indicator contrast (< 3.0:1): #202020 vs #555555 (~2.1:1)
        let low_ind = ThemeSpec::Custom {
            plate: "#202020".into(),
            ink: "#ffffff".into(),
            accent: "#555555".into(),
            knob: KnobStyle::Minimal,
            font: FontChoice::Display,
            texture: false,
        };
        assert!(matches!(validate_theme(&low_ind, false), Err(ThemeError::LowIndicatorContrast { .. })));

        // Invalid hex (alpha / shorthand)
        let bad_hex = ThemeSpec::Custom {
            plate: "#11223344".into(),
            ink: "#ffffff".into(),
            accent: "#ffffff".into(),
            knob: KnobStyle::Studio,
            font: FontChoice::Sans,
            texture: false,
        };
        assert!(matches!(validate_theme(&bad_hex, false), Err(ThemeError::InvalidHex { .. })));

        // Static PNG valid, oversized > 256x256 rejected, animated APNG (acTL) rejected
        assert_eq!(validate_static_png(&make_minimal_png(64, 64, false)), Ok((64, 64)));
        assert!(matches!(
            validate_static_png(&make_minimal_png(257, 64, false)),
            Err(ThemeError::TextureDimensions { width: 257, height: 64 })
        ));
        assert!(matches!(validate_static_png(&make_minimal_png(64, 64, true)), Err(ThemeError::AnimatedPng)));
    }

    #[test]
    fn package_verifier_rejects_extra_members_and_disallowed_wasm_features() {
        // Extra member in ZIP rejected
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(b"{}").unwrap();
            zip.start_file("evil.sh", opts).unwrap();
            zip.write_all(b"echo hi").unwrap();
            zip.finish().unwrap();
        }
        assert!(matches!(verify_package_zip(&buf.into_inner()), Err(PackageError::DisallowedMember(_))));

        // Wasm with imports rejected
        let with_import = wat::parse_str(
            r#"(module (import "env" "f" (func)) (memory (export "memory") 1 1)
               (func (export "prepare") (param f32 i32) (result i32) (i32.const 0))
               (func (export "reset"))
               (func (export "process") (param i32) (result i32) (i32.const 0)))"#,
        )
        .unwrap();
        assert!(validate_wasm_abi_v1(&with_import).is_err());

        // Wasm with memory.grow rejected
        let with_grow = wat::parse_str(
            r#"(module (memory (export "memory") 1 1)
               (func (export "prepare") (param f32 i32) (result i32) (drop (memory.grow (i32.const 1))) (i32.const 0))
               (func (export "reset"))
               (func (export "process") (param i32) (result i32) (i32.const 0)))"#,
        )
        .unwrap();
        assert!(validate_wasm_abi_v1(&with_grow).is_err());

        // Wasm with memory > 64 pages (4 MiB) rejected
        let too_big_mem = wat::parse_str(
            r#"(module (memory (export "memory") 65 65)
               (func (export "prepare") (param f32 i32) (result i32) (i32.const 0))
               (func (export "reset"))
               (func (export "process") (param i32) (result i32) (i32.const 0)))"#,
        )
        .unwrap();
        assert!(validate_wasm_abi_v1(&too_big_mem).is_err());
    }

    #[test]
    fn fault_paths_latch_aligned_dry() {
        let trap = fixture::trap_on_demand();
        let inv = fixture::invalid_output_on_demand();
        let inf = fixture::infinite_loop_on_demand();

        for (name, bytes, expected) in [
            ("trap", &trap.bytes, FaultCode::Trap),
            ("invalid", &inv.bytes, FaultCode::InvalidOutput),
            ("loop", &inf.bytes, FaultCode::FuelExhausted),
        ] {
            let (mut wasmi, _) = WasmiDirect::compile_and_instantiate(bytes, 48000.0, 128, 50_000).unwrap();
            let mut params = [0.0f32; MAX_PARAMS];
            params[0] = 1.0;
            let orig_l = [0.25f32; 128];
            let orig_r = [-0.5f32; 128];
            let mut l1 = orig_l;
            let mut r1 = orig_r;
            let mut m = [0.0f32; MAX_METERS];
            assert_eq!(wasmi.process(&mut l1, &mut r1, &params, &mut m), ProcessOutcome::Fault(expected), "wasmi {name}");
            assert_eq!(l1, orig_l, "wasmi dry L {name}");
            assert_eq!(r1, orig_r, "wasmi dry R {name}");
        }
    }

    #[test]
    fn worker_stream_delivers_delayed_wet_and_monitoring_skips_delay() {
        let fx = fixture::reference_gain_sat();
        let (dsp, _) = WasmiDirect::compile_and_instantiate(&fx.bytes, 48000.0, 128, DEFAULT_FUEL_PER_BLOCK).unwrap();
        let mut stream = WasmiWorkerStream::new(512);
        stream.install_slot(0, Box::new(dsp));

        let params = [0.5, 1.0, 0.5, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut meters = [0.0f32; MAX_METERS];
        for blk in 0..16u64 {
            let mut l = [0.4f32; 128];
            let mut r = [-0.4f32; 128];
            stream.process_slot(0, blk * 128, &mut l, &mut r, &params, &mut meters, false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = stream.stats();
        assert!(st.hits >= 10, "expected hits after priming, got {st:?}");
        assert_eq!(st.faults, 0);

        let mut ml = [0.33f32; 128];
        let mut mr = [-0.22f32; 128];
        stream.process_slot(0, 16 * 128, &mut ml, &mut mr, &params, &mut meters, true);
        assert_eq!(ml, [0.33f32; 128]);
        assert_eq!(mr, [-0.22f32; 128]);
    }
}
