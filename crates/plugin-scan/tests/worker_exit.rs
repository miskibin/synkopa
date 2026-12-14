//! A module that reads fine but crashes when the process tears down still scans.
//!
//! Waves' WaveShell VST3 modules and JS_Inflator (issue #631) answer the scan and then
//! crash in their own unload code as the worker exits, which used to block them as
//! "crashed". This binary is its own scan worker: the handler plants code that aborts
//! during process teardown (a fiber-local-storage callback on Windows, which runs inside
//! `ExitProcess` like a DLL's `DLL_PROCESS_DETACH`; an `atexit` handler elsewhere), and
//! the parent must still get the plugin list with a clean exit.
//!
//! `harness = false`: re-executing a libtest binary as a worker would run the suite.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use wave_plugin_scan::worker::{scan_in_child, FORMAT_ENV, MODULE_ENV};
use wave_plugin_scan::{run_worker_if_requested, WorkerHandler, WorkerOutcome, WorkerSpawn};

const FORMAT: &str = "teardown-crash";

#[cfg(windows)]
fn crash_at_teardown() {
    #[link(name = "kernel32")]
    extern "system" {
        fn FlsAlloc(callback: extern "system" fn(*mut std::ffi::c_void)) -> u32;
        fn FlsSetValue(index: u32, value: *mut std::ffi::c_void) -> i32;
    }
    extern "system" fn boom(_: *mut std::ffi::c_void) {
        std::process::abort();
    }
    // SAFETY: a valid callback; the value is an opaque non-null token.
    unsafe {
        let index = FlsAlloc(boom);
        assert_ne!(index, u32::MAX, "FlsAlloc failed");
        FlsSetValue(index, std::ptr::NonNull::<u8>::dangling().as_ptr().cast());
    }
}

#[cfg(unix)]
fn crash_at_teardown() {
    extern "C" fn boom() {
        std::process::abort();
    }
    // SAFETY: a valid `extern "C"` function with no arguments.
    unsafe {
        libc::atexit(boom);
    }
}

fn scan(_module: &Path) -> Result<serde_json::Value, String> {
    crash_at_teardown();
    Ok(serde_json::json!([{ "name": "Survivor" }]))
}

fn main() {
    run_worker_if_requested(&[WorkerHandler { format: FORMAT, scan }]);

    let exe = std::env::current_exe().expect("own path");
    let spawn = WorkerSpawn::Custom(Arc::new(move |format: &str, module: &Path| {
        Command::new(&exe)
            .env(FORMAT_ENV, format)
            .env(MODULE_ENV, module)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    }));
    let outcome = scan_in_child(&spawn, FORMAT, Path::new("Teardown.vst3"), Duration::from_secs(60));
    match outcome {
        Some(WorkerOutcome::Scanned(plugins)) => {
            assert_eq!(plugins[0]["name"], "Survivor");
            println!("test a_module_that_crashes_at_process_teardown_still_scans ... ok");
        }
        other => panic!("a crash in module teardown after the answer must not cost the scan: {other:?}"),
    }
}
