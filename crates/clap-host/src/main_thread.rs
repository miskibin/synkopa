//! Routing CLAP main-thread work onto the application's UI thread.
//!
//! CLAP requires plugin creation, activation, state save/load, GUI calls and
//! `on_main_thread()` callbacks to run on the host's main thread. Without an
//! installed executor (tests, headless CLI), work runs directly on the calling
//! thread.

use std::cell::Cell;
use std::sync::OnceLock;

/// A one-shot job for the UI thread.
pub type MainThreadJob = Box<dyn FnOnce() + Send + 'static>;

type Executor = Box<dyn Fn(MainThreadJob) + Send + Sync + 'static>;

static EXECUTOR: OnceLock<Executor> = OnceLock::new();

thread_local! {
    static ON_MAIN: Cell<bool> = const { Cell::new(false) };
    static ON_AUDIO: Cell<bool> = const { Cell::new(false) };
}

/// Register the application's UI-thread dispatcher (e.g. `app.run_on_main_thread`).
/// Returns `false` if already installed.
pub fn set_main_thread_executor(post: impl Fn(MainThreadJob) + Send + Sync + 'static) -> bool {
    EXECUTOR.set(Box::new(post)).is_ok()
}

/// Mark the current thread as the audio thread for the duration of `f` (used by
/// `clap_host_thread_check::is_audio_thread`).
pub(crate) fn in_audio_thread<R>(f: impl FnOnce() -> R) -> R {
    let prev = ON_AUDIO.with(|c| c.replace(true));
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            ON_AUDIO.with(|c| c.set(self.0));
        }
    }
    let _guard = Guard(prev);
    f()
}

pub(crate) fn is_audio_thread() -> bool {
    ON_AUDIO.with(|c| c.get())
}

pub(crate) fn is_main_thread() -> bool {
    if ON_AUDIO.with(|c| c.get()) {
        return false;
    }
    if EXECUTOR.get().is_none() {
        return true;
    }
    ON_MAIN.with(|c| c.get())
}

/// Run `f` on the UI thread and wait for its result. If already on the main
/// thread (or no executor is installed), runs inline.
pub fn on_main_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    if ON_MAIN.with(|c| c.get()) {
        return f();
    }
    let Some(post) = EXECUTOR.get() else {
        let prev = ON_MAIN.with(|c| c.replace(true));
        struct Guard(bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                ON_MAIN.with(|c| c.set(self.0));
            }
        }
        let _g = Guard(prev);
        return f();
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    post(Box::new(move || {
        let prev = ON_MAIN.with(|c| c.replace(true));
        struct Guard(bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                ON_MAIN.with(|c| c.set(self.0));
            }
        }
        let _g = Guard(prev);
        let _ = tx.send(f());
    }));
    rx.recv().expect("CLAP main-thread executor dropped job before running it")
}

/// Fire-and-forget post to the UI thread (used by `clap_host::request_callback`).
pub(crate) fn post_main_thread(f: impl FnOnce() + Send + 'static) {
    if let Some(post) = EXECUTOR.get() {
        post(Box::new(move || {
            let prev = ON_MAIN.with(|c| c.replace(true));
            struct Guard(bool);
            impl Drop for Guard {
                fn drop(&mut self) {
                    ON_MAIN.with(|c| c.set(self.0));
                }
            }
            let _g = Guard(prev);
            f();
        }));
    } else if !is_audio_thread() {
        let prev = ON_MAIN.with(|c| c.replace(true));
        struct Guard(bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                ON_MAIN.with(|c| c.set(self.0));
            }
        }
        let _g = Guard(prev);
        f();
    }
}
