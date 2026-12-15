//! Plugin shapes from issue #631, through the real loader, scan worker and host.
//!
//! `crates/vst3-fixture` is built here (its own target directory, so it does not wait on
//! the outer `cargo test`) and laid out as a bundle. It copies two plugins that failed:
//!
//! - NULL JSFX (DPF): the component is its own edit controller but names a controller class
//!   the factory refuses. It must load with its parameter, not with "No parameters".
//! - WaveShell: a shell factory lists its plugins only after `setHostContext`, so the scan
//!   must give it a host before reading classes.
//! - WaveShell / JS_Inflator: the module answers the scan, then crashes while the worker
//!   process exits (`WAVE_VST3_FIXTURE_CRASH_AT_EXIT=1`). It must be listed, not blocked.
//!
//! One test, run in order: the environment switch is process-wide, and the in-process load
//! at the end must not plant the crash in this test process.
#![cfg(any(windows, target_os = "linux"))]

use std::path::{Path, PathBuf};
use std::process::Command;

use wave_engine::{ProcessCtx, Processor};
use wave_vst3::testing::{instantiate_effect, scan_roots};

const WORKER: &str = env!("CARGO_BIN_EXE_wave-vst3-scan-worker");
const CRASH_AT_EXIT: &str = "WAVE_VST3_FIXTURE_CRASH_AT_EXIT";

#[cfg(windows)]
const LAYOUT: (&str, &str, &str) = ("x86_64-win", "wave_vst3_fixture.dll", "vst3");
#[cfg(target_os = "linux")]
const LAYOUT: (&str, &str, &str) = ("x86_64-linux", "libwave_vst3_fixture.so", "so");

/// Build the fixture and return its library.
fn build_fixture() -> PathBuf {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| workspace.join("target"), PathBuf::from).join("vst3-fixture");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--quiet", "-p", "wave-vst3-fixture"])
        .current_dir(&workspace)
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the fixture plugin builds");
    target.join("debug").join(LAYOUT.1)
}

/// `<root>/<name>.vst3/Contents/<arch>/<name>.<ext>`
fn bundle(library: &Path, root: &Path, name: &str) -> PathBuf {
    let bundle = root.join(format!("{name}.vst3"));
    let arch = bundle.join("Contents").join(LAYOUT.0);
    std::fs::create_dir_all(&arch).unwrap();
    std::fs::copy(library, arch.join(format!("{name}.{}", LAYOUT.2))).unwrap();
    bundle
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wave-vst3-shapes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn plugins_shaped_like_null_jsfx_and_waveshell_scan_and_load() {
    let library = build_fixture();

    // WaveShell / JS_Inflator: read fine, crash on the way out of the worker.
    let crashing = scratch("crash-at-exit");
    let module = bundle(&library, &crashing, "CrashesAtExit");
    std::env::set_var(CRASH_AT_EXIT, "1");
    let (effects, children, blocked) = scan_roots(std::slice::from_ref(&crashing), Some(Path::new(WORKER)));
    std::env::remove_var(CRASH_AT_EXIT);
    assert_eq!(children, 1, "the module was opened in a worker");
    assert!(blocked.is_empty(), "a crash after the answer must not block the module: {blocked:?}");
    assert!(effects.iter().any(|effect| Path::new(&effect.path) == module), "its effect is listed: {effects:?}");

    // NULL JSFX (DPF): the component is its own controller.
    let dpf = scratch("dpf");
    let module = bundle(&library, &dpf, "DpfShape");
    let (effects, _, blocked) = scan_roots(std::slice::from_ref(&dpf), Some(Path::new(WORKER)));
    assert!(blocked.is_empty(), "{blocked:?}");
    let info = effects.into_iter().find(|effect| Path::new(&effect.path) == module && effect.name == "Fixture DPF Gain").expect("listed");
    assert_eq!(info.name, "Fixture DPF Gain");

    let (mut effect, handle) = instantiate_effect(&info.path, &info.cid, None, 48_000.0, 64).expect("it loads");
    let params = handle.params();
    assert_eq!(params.len(), 1, "the component's own controller lists its parameter: {params:?}");
    assert_eq!(params[0].name, "Gain");
    assert_eq!(params[0].value, 1.0);

    handle.set_param(params[0].id, 0.5).unwrap();
    let input: Vec<f32> = (0..64).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let (mut l, mut r) = (input.clone(), input.clone());
    effect.process(&mut l, &mut r, &ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true });
    for (out, inp) in l.iter().zip(&input) {
        assert!((out - inp * 0.5).abs() < 1e-6, "a parameter set through the controller reaches the audio");
    }
    drop(effect);
    drop(handle);
    let _ = std::fs::remove_dir_all(crashing);
    let _ = std::fs::remove_dir_all(dpf);
}
