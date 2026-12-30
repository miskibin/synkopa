//! Optional, shared private Python runtime. Only explicit installs may use the network.
//! One cancellable process per job, with a private temporary directory for audio.
mod catalog;

use crate::models::{self, DOWNLOAD_CANCELLED};
use crate::stems_actions::StemModelStatus;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

struct Asset {
    url: &'static str,
    sha: &'static str,
    bytes: u64,
}

pub(super) struct Spec {
    pub id: &'static str,
    name: &'static str,
    model: &'static str,
    files: &'static [Asset],
}

fn root() -> PathBuf {
    wave_rmvpe::models_dir().join("StemFission-v1")
}
fn python() -> PathBuf {
    root().join(if cfg!(windows) { "env/Scripts/python.exe" } else { "env/bin/python" })
}
fn ready() -> bool {
    python().is_file()
        && root().join("ready").is_file()
        && models::reused_is_good(&root().join("source.zip"), catalog::CODE.sha, catalog::CODE.bytes)
}

pub fn models() -> &'static [Spec] {
    if catalog::uv().is_some() {
        catalog::MODELS
    } else {
        &[]
    }
}

fn err(e: impl std::fmt::Display) -> String {
    format!("Stem Fission: {e}")
}

// Desktop instances and offline CLI jobs share one runtime. Keep the file in place
// so concurrent installers always lock the same inode, even after a crash.
fn lock_install(dir: &std::path::Path) -> Result<fs::File, String> {
    fs::create_dir_all(dir).map_err(err)?;
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(".install.lock")).map_err(err)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(err("another Synkopa instance is installing a model. Try again when it finishes.")),
        Err(fs::TryLockError::Error(e)) => Err(err(e)),
    }
}

impl Asset {
    fn path(&self) -> PathBuf {
        root().join(self.url.rsplit('/').next().unwrap())
    }
    fn fetch(&self, dst: PathBuf, cancel: &AtomicBool, progress: impl Fn(u64, u64)) -> Result<(), String> {
        if dst.is_file() && !models::reused_is_good(&dst, self.sha, self.bytes) {
            fs::remove_file(&dst).map_err(err)?;
        }
        models::fetch(&models::Download { url: self.url, bytes: self.bytes, sha256: self.sha, dst }, Some(cancel), progress)
    }
}

impl Spec {
    pub fn status(&self) -> StemModelStatus {
        let runtime_needed = !ready();
        StemModelStatus {
            id: self.id,
            name: self.name,
            bytes: self.files.iter().map(|f| f.bytes).sum(),
            installed: !runtime_needed && self.files.iter().all(|f| fs::metadata(f.path()).is_ok_and(|m| m.len() == f.bytes)),
            license_note: "Stem Fission and PupuM2D (MIT)",
            license_url: "https://github.com/facebookresearch/stem-fission#license",
            path: root().display().to_string(),
            stems: if self.id == "dereverb" { vec!["vocals", "reverb"] } else { wave_stems::STEMS.to_vec() },
            runtime_needed,
        }
    }

    pub fn install(&self, cancel: &AtomicBool, progress: impl Fn(u64, u64)) -> Result<(), String> {
        let _install = lock_install(&root())?;
        if !ready() {
            progress(0, 0);
            setup(cancel)?;
        }
        let total = self.status().bytes;
        let mut done = 0;
        for f in self.files {
            if cancel.load(Ordering::Relaxed) {
                return Err(DOWNLOAD_CANCELLED.into());
            }
            f.fetch(f.path(), cancel, |n, _| progress(done + n, total))?;
            done += f.bytes;
            progress(done, total);
        }
        Ok(())
    }

    pub fn separate(
        &self,
        data: &[f32],
        rate: u32,
        outputs: &[(&str, PathBuf)],
        cancel: &AtomicBool,
        progress: &dyn Fn(&'static str, f64),
    ) -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(err)?;
        wave_engine::sources::write_wav(&tmp.path().join("input.wav"), data, rate)?;
        let mut cmd = worker()?;
        cmd.current_dir(tmp.path()).arg(self.model).args(outputs.iter().map(|(name, _)| name));
        run(&mut cmd, cancel, |f| progress("separate", f))?;
        for (name, path) in outputs {
            if cancel.load(Ordering::Relaxed) {
                return Err(DOWNLOAD_CANCELLED.into());
            }
            let src = tmp.path().join(format!("{name}.wav"));
            let reader = hound::WavReader::open(&src).map_err(err)?;
            if reader.duration() as usize != data.len() / 2 || reader.spec().sample_rate != rate || reader.spec().channels != 2 {
                return Err(err("unexpected stem duration or format"));
            }
            fs::copy(src, path).map_err(err)?;
        }
        Ok(())
    }
}

fn worker() -> Result<Command, String> {
    if !models::reused_is_good(&root().join("source.zip"), catalog::CODE.sha, catalog::CODE.bytes) {
        return Err(err("damaged model code, reinstall Stem Fission"));
    }
    let mut cmd = Command::new(python());
    cmd.args(["-I", "-c", include_str!("run.py")]).arg(root()).arg(wave_stems::default_threads().to_string());
    Ok(cmd)
}

const LEFTOVER: &str = ".tmp";

fn clear_leftovers(dir: &std::path::Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(LEFTOVER) && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Processes running now.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// At exit, once the jobs are cancelled: gives them a moment to stop their processes, which would outlive the app.
pub fn wait_stopped() {
    for _ in 0..20 {
        if RUNNING.load(Ordering::Acquire) == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn setup(cancel: &AtomicBool) -> Result<(), String> {
    let dir = root();
    let _ = fs::remove_file(dir.join("ready"));
    // what a setup left when the app was killed under it (the install lock is held: nobody else's)
    clear_leftovers(&dir);
    let tmp = tempfile::Builder::new().prefix(LEFTOVER).tempdir_in(&dir).map_err(err)?;
    let wheel = tmp.path().join("uv.whl");
    let uv = catalog::uv().ok_or_else(|| err("unsupported platform"))?;
    uv.fetch(wheel.clone(), cancel, |_, _| {})?;
    let mut zip = zip::ZipArchive::new(fs::File::open(wheel).map_err(err)?).map_err(err)?;
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    let suffix = format!(".data/scripts/{exe}");
    let i = zip.file_names().position(|name| name.is_ok_and(|s| s.ends_with(&suffix))).ok_or_else(|| err("missing uv"))?;
    let path = tmp.path().join(exe);
    std::io::copy(&mut zip.by_index(i).map_err(err)?, &mut fs::File::create(&path).map_err(err)?).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    catalog::CODE.fetch(dir.join("source.zip"), cancel, |_, _| {})?;
    let uv = || {
        let mut c = Command::new(&path);
        c.current_dir(&dir)
            .arg("--no-config")
            .env("UV_PYTHON_INSTALL_DIR", dir.join("python"))
            .env("UV_CACHE_DIR", tmp.path().join("cache"))
            .env("UV_LINK_MODE", "hardlink");
        c
    };
    run(uv().args(["venv", "--managed-python", "--python", "3.12", "--no-project", "--clear", "env"]), cancel, |_| {})?;
    let mut install = uv();
    install.args(["pip", "install", "--python"]).arg(python()).args(["--only-binary", ":all:"]);
    if !cfg!(target_os = "macos") {
        install.args(["--torch-backend", "auto"]);
    }
    run(install.args(["torch==2.11.0", "torchaudio==2.11.0"]), cancel, |_| {})?;
    run(&mut worker()?, cancel, |_| {})?;
    fs::write(dir.join("ready"), b"1").map_err(err)
}

// Drain stdout concurrently so even a long CPU pass is cancellable before its first update.
fn run(cmd: &mut Command, cancel: &AtomicBool, progress: impl Fn(f64)) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DOWNLOAD_CANCELLED.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let log = tempfile::NamedTempFile::new().map_err(err)?;
    struct Counted;
    impl Drop for Counted {
        fn drop(&mut self) {
            RUNNING.fetch_sub(1, Ordering::Release);
        }
    }
    RUNNING.fetch_add(1, Ordering::AcqRel);
    let _counted = Counted;
    let mut child = cmd.stdin(Stdio::null()).stderr(log.reopen().map_err(err)?).stdout(Stdio::piped()).spawn().map_err(err)?;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(f) = line.parse::<f64>() {
                let _ = tx.send(f);
            }
        }
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(DOWNLOAD_CANCELLED.into());
        }
        for f in rx.try_iter() {
            progress(f);
        }
        if let Some(status) = child.try_wait().map_err(err)? {
            if status.success() {
                return Ok(());
            }
            let details = fs::read_to_string(log.path()).unwrap_or_default();
            return Err(err(format!(
                "{status}: {}",
                details.trim().lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ")
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_killed_setup_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    for d in [".tmpAbC/cache", "python/bin"] {
        fs::create_dir_all(tmp.path().join(d)).unwrap();
    }
    fs::write(tmp.path().join("ready"), b"1").unwrap();
    clear_leftovers(tmp.path());
    assert!(!tmp.path().join(".tmpAbC").exists());
    assert!(tmp.path().join("python/bin").exists() && tmp.path().join("ready").exists());
}

#[test]
fn concurrent_installs_are_excluded_until_the_guard_drops() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("StemFission-v1");
    let first = lock_install(&dir).unwrap();
    assert!(lock_install(&dir).unwrap_err().contains("another Synkopa"));
    drop(first);
    lock_install(&dir).unwrap();
}
