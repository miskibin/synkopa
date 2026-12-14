//! A real crash in a child process (this test binary, run again as the crashing session): the
//! record it leaves names the module and the thread the fault happened in, and the crash itself
//! is unchanged (the process still dies of its signal).
#![cfg(target_os = "linux")]

use std::os::unix::process::ExitStatusExt;
use std::process::Command;

const CHILD: &str = "WAVE_CRASH_RECORD_TEST_CHILD";

/// Runs in the child: arms the recorder, then faults in a named thread.
#[test]
fn child_entry() {
    let Some(file) = std::env::var_os(CHILD) else { return };
    let prev = wave_crash_record::install(std::path::Path::new(&file));
    assert_eq!(prev.map(|r| r.crashed()), Some(false), "the parent left a session without a crash");
    std::thread::Builder::new()
        .name("plugin-worker".into())
        .spawn(|| {
            // SAFETY: none: a deliberate fault, as a crashing plugin would make
            unsafe { std::ptr::write_volatile(16 as *mut u32, 1) };
        })
        .unwrap()
        .join()
        .ok();
    unreachable!("the fault ends the process");
}

fn run_child(file: &std::path::Path) -> std::process::ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_entry", "--nocapture", "--test-threads=1"])
        .env(CHILD, file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
}

#[test]
fn a_crash_names_its_module_and_thread_and_still_crashes() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("wave-crash-record-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("crash-record.txt");
    std::fs::write(&file, "pid 1\n").unwrap();
    let status = run_child(&file);
    assert_eq!(status.signal(), Some(libc::SIGSEGV), "the crash is unchanged: {status:?}");

    let text = std::fs::read_to_string(&file).unwrap();
    let r = wave_crash_record::parse(&text).unwrap();
    assert!(r.crashed(), "{text:.400}");
    assert_eq!(r.what.as_deref(), Some("segmentation fault"));
    assert_eq!(r.thread.as_deref(), Some("plugin-worker"));
    let me = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(r.site.as_deref(), Some(me.to_str().unwrap()), "the fault was in this binary's code");
    assert!(r.stack.iter().any(|m| m.contains("libc")), "callers seen on the stack: {:?}", r.stack);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn install_hands_back_the_last_session_and_starts_a_new_one() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("wave-crash-record-prev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("crash-record.txt");
    std::fs::write(
        &file,
        "pid 77
--- crash
signal 6
",
    )
    .unwrap();
    let prev = wave_crash_record::install(&file).unwrap();
    assert_eq!((prev.pid, prev.what.as_deref()), (77, Some("abort")));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("pid {}\n", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
}
