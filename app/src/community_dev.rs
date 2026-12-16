//! Local developer tooling for Community effects (`synkopa community ...`).
//!
//! Subcommands:
//! - `synkopa community check <package-or-dir> [--strict-viz]`
//! - `synkopa community dev <dir> [--once]`
//! - `synkopa community dev stop`
//! - `synkopa community install-local <package-or-dir>`

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use serde_json::json;
use wave_community_dsp::dev::{check_target, install_local_to_dev_registry, DevAuditionSession, ReloadOutcome, RECOGNIZED_FILES};

const STOP_MARKER_FILE: &str = "community-dev.stop";
const DEV_REGISTRY_DIR: &str = "community-dev-packages";
const POLL_INTERVAL: Duration = Duration::from_millis(150);

fn stop_marker_path() -> PathBuf {
    wave_plugin_scan::data_file(STOP_MARKER_FILE).unwrap_or_else(|| std::env::temp_dir().join(STOP_MARKER_FILE))
}

fn dev_registry_dir() -> PathBuf {
    wave_plugin_scan::data_file(DEV_REGISTRY_DIR).unwrap_or_else(|| std::env::temp_dir().join(DEV_REGISTRY_DIR))
}

fn print_json(val: &impl serde::Serialize) {
    match serde_json::to_string(val) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("json encode error: {e}"),
    }
}

fn dir_fingerprint(dir: &Path) -> Vec<(String, Option<SystemTime>, u64)> {
    RECOGNIZED_FILES
        .iter()
        .map(|name| {
            let p = dir.join(name);
            match std::fs::symlink_metadata(&p) {
                Ok(m) => (name.to_string(), m.modified().ok(), m.len()),
                Err(_) => (name.to_string(), None, 0),
            }
        })
        .collect()
}

/// Entry point for `synkopa community <subcommand> ...`.
pub fn run_community_cli(args: &[String]) -> ExitCode {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        eprintln!("usage: synkopa community <check|dev|install-local> ...");
        return ExitCode::from(1);
    };
    match sub {
        "check" => cmd_check(&args[1..]),
        "dev" => cmd_dev(&args[1..]),
        "install-local" => cmd_install_local(&args[1..]),
        "-h" | "--help" | "help" => {
            eprintln!(
                "synkopa community — local authoring tools for native Community effects\n\
                 \n\
                 USAGE:\n\
                   synkopa community check <package-or-dir> [--strict-viz]\n\
                   synkopa community dev <dir> [--once]\n\
                   synkopa community dev stop\n\
                   synkopa community install-local <package-or-dir>"
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown community subcommand: {other}");
            ExitCode::from(1)
        }
    }
}

fn cmd_check(args: &[String]) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut strict_viz = false;
    for a in args {
        match a.as_str() {
            "--strict-viz" => strict_viz = true,
            s if s.starts_with('-') => {
                eprintln!("unknown flag for community check: {s}");
                return ExitCode::from(1);
            }
            s => {
                if target.is_some() {
                    eprintln!("unexpected extra argument: {s}");
                    return ExitCode::from(1);
                }
                target = Some(s);
            }
        }
    }
    let Some(path) = target else {
        eprintln!("usage: synkopa community check <package-or-dir> [--strict-viz]");
        return ExitCode::from(1);
    };
    let report = check_target(Path::new(path), strict_viz);
    let ok = report.ok;
    print_json(&report);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_dev(args: &[String]) -> ExitCode {
    if args.first().map(|s| s.as_str()) == Some("stop") {
        let marker = stop_marker_path();
        if let Some(parent) = marker.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&marker, b"stop\n") {
            Ok(()) => {
                print_json(&json!({ "stopped": true, "marker": marker.display().to_string() }));
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("failed to write stop marker: {e}");
                return ExitCode::from(1);
            }
        }
    }

    let mut dir: Option<&str> = None;
    let mut once = false;
    for a in args {
        match a.as_str() {
            "--once" => once = true,
            s if s.starts_with('-') => {
                eprintln!("unknown flag for community dev: {s}");
                return ExitCode::from(1);
            }
            s => {
                if dir.is_some() {
                    eprintln!("unexpected extra argument: {s}");
                    return ExitCode::from(1);
                }
                dir = Some(s);
            }
        }
    }
    let Some(dir_str) = dir else {
        eprintln!("usage: synkopa community dev <dir> [--once] | synkopa community dev stop");
        return ExitCode::from(1);
    };
    let dir_path = Path::new(dir_str);
    if !dir_path.is_dir() {
        eprintln!("community dev target is not a directory: {dir_str}");
        return ExitCode::from(1);
    }

    let marker = stop_marker_path();
    let _ = std::fs::remove_file(&marker);

    let mut session = DevAuditionSession::new();
    let first = session.reload_dir(dir_path);
    print_json(&first);
    if once {
        return if matches!(first, ReloadOutcome::KeptLastGood { .. }) { ExitCode::from(1) } else { ExitCode::SUCCESS };
    }

    let mut last_fp = dir_fingerprint(dir_path);
    loop {
        std::thread::sleep(POLL_INTERVAL);
        if marker.exists() {
            let _ = std::fs::remove_file(&marker);
            print_json(&json!({
                "stopped": true,
                "generation": session.generation(),
                "disposable": true
            }));
            return ExitCode::SUCCESS;
        }
        let fp = dir_fingerprint(dir_path);
        if fp != last_fp {
            // Simple 150 ms debounce: wait one more tick to let multi-file writes settle.
            std::thread::sleep(POLL_INTERVAL);
            last_fp = dir_fingerprint(dir_path);
            let ev = session.reload_dir(dir_path);
            print_json(&ev);
        }
    }
}

fn cmd_install_local(args: &[String]) -> ExitCode {
    let Some(path) = args.first().map(|s| s.as_str()) else {
        eprintln!("usage: synkopa community install-local <package-or-dir>");
        return ExitCode::from(1);
    };
    if args.len() > 1 {
        eprintln!("unexpected extra argument: {}", args[1]);
        return ExitCode::from(1);
    }
    let dev_dir = dev_registry_dir();
    // the verified cached store index's revocations apply to local installs too
    let revoked: HashSet<String> = crate::community_store::cached_revocations().into_iter().collect();
    match install_local_to_dev_registry(Path::new(path), &dev_dir, &revoked) {
        Ok(report) => {
            print_json(&report);
            ExitCode::SUCCESS
        }
        Err(e) => {
            print_json(&json!({ "ok": false, "error": e }));
            ExitCode::from(1)
        }
    }
}
