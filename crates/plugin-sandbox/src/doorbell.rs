//! Waking the other process when a 32-bit counter in shared memory changes.
//!
//! The audio path is a counter per direction (`req`, `done`, see `block.rs`): the writer bumps
//! it with `Release` and rings; the reader waits until it differs from the value it last saw.
//! Waiting spins briefly (the other side usually answers within microseconds), then sleeps in
//! the kernel until the deadline:
//!
//! - Linux: `futex` on the counter itself (shared, not `FUTEX_PRIVATE`: the two mappings are
//!   different virtual addresses of the same page).
//! - macOS: `__ulock_wait` / `__ulock_wake` with `UL_COMPARE_AND_WAIT_SHARED`, the primitive
//!   libc++'s `std::atomic::wait` and Rust's own `std` use there.
//! - Windows: a named auto-reset event per direction (`WaitOnAddress` only works inside one
//!   process). The counter stays the truth; the event only ends the sleep. A plain timed wait
//!   ends on the system timer's tick (15.6 ms unless some process asked for finer), far past a
//!   block's budget, so the deadline is a high-resolution waitable timer waited on together
//!   with the event (what `std::thread::sleep` uses too); without one (before Windows 10
//!   1803) the last 2 ms yield instead of sleeping.
//!
//! Neither side allocates, locks or does I/O here, so the audio thread may ring and wait.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long a waiter spins before it sleeps in the kernel. Long enough to catch a block a
/// light plugin renders at once, short enough not to burn a core on a heavy one.
const SPIN: Duration = Duration::from_micros(30);

pub struct Doorbell {
    #[cfg(windows)]
    event: windows_sys::Win32::Foundation::HANDLE,
    /// The deadline of a wait; null when the system has no high-resolution timers.
    #[cfg(windows)]
    timer: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
fn high_resolution_timer() -> windows_sys::Win32::Foundation::HANDLE {
    use windows_sys::Win32::System::Threading::{CreateWaitableTimerExW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS};
    // SAFETY: an unnamed timer with default security; null when the flag is unknown
    unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) }
}

// SAFETY: an event handle (Windows) may be used from any thread; elsewhere the doorbell is empty
unsafe impl Send for Doorbell {}
unsafe impl Sync for Doorbell {}

impl Doorbell {
    /// The doorbell for a counter named `name` (Windows: an event of that name, created).
    pub fn create(_name: &str) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::CreateEventW;
            let w = crate::shm::wide(_name);
            // SAFETY: an unnamed security descriptor, auto-reset, initially unsignalled
            let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, w.as_ptr()) };
            if event.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { event, timer: high_resolution_timer() })
        }
        #[cfg(not(windows))]
        Ok(Self {})
    }

    /// The other process's doorbell `name`, created by [`Doorbell::create`].
    pub fn open(_name: &str) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{OpenEventW, EVENT_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE};
            let w = crate::shm::wide(_name);
            // SAFETY: as in `create`
            let event = unsafe { OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE, 0, w.as_ptr()) };
            if event.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { event, timer: high_resolution_timer() })
        }
        #[cfg(not(windows))]
        Ok(Self {})
    }

    /// Wake whoever waits on `word` (after it was changed with `Release`).
    pub fn ring(&self, word: &AtomicU32) {
        #[cfg(target_os = "linux")]
        // SAFETY: `word` is a live, aligned u32; FUTEX_WAKE only reads its address
        unsafe {
            libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE, i32::MAX, std::ptr::null::<libc::timespec>());
        }
        #[cfg(target_os = "macos")]
        // SAFETY: as above
        unsafe {
            mac::__ulock_wake(mac::UL_COMPARE_AND_WAIT_SHARED | mac::ULF_WAKE_ALL | mac::ULF_NO_ERRNO, word.as_ptr().cast(), 0);
        }
        #[cfg(windows)]
        {
            let _ = word;
            // SAFETY: an event handle owned by self
            unsafe { windows_sys::Win32::System::Threading::SetEvent(self.event) };
        }
    }

    /// Wait until `word` differs from `seen` (true) or `timeout` passes (false).
    pub fn wait_change(&self, word: &AtomicU32, seen: u32, timeout: Duration) -> bool {
        let start = Instant::now();
        let mut spins = 0u32;
        loop {
            if word.load(Ordering::Acquire) != seen {
                return true;
            }
            let elapsed = start.elapsed();
            if elapsed >= timeout {
                return false;
            }
            if elapsed < SPIN {
                std::hint::spin_loop();
                spins = spins.wrapping_add(1);
                continue;
            }
            self.sleep(word, seen, timeout - elapsed);
        }
    }

    fn sleep(&self, word: &AtomicU32, seen: u32, left: Duration) {
        #[cfg(target_os = "linux")]
        {
            let ts = libc::timespec { tv_sec: left.as_secs() as libc::time_t, tv_nsec: left.subsec_nanos() as libc::c_long };
            // SAFETY: a live aligned u32 and a valid relative timeout; returns at once when
            // `word` no longer holds `seen` (EAGAIN), on a wake, a signal or the timeout
            unsafe {
                libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAIT, seen, &ts as *const libc::timespec);
            }
        }
        #[cfg(target_os = "macos")]
        {
            let us = left.as_micros().clamp(1, u128::from(u32::MAX)) as u32;
            // SAFETY: as above; the kernel compares `word` with `seen` before sleeping
            unsafe {
                mac::__ulock_wait(mac::UL_COMPARE_AND_WAIT_SHARED | mac::ULF_NO_ERRNO, word.as_ptr().cast(), u64::from(seen), us);
            }
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{SetWaitableTimer, WaitForMultipleObjects, WaitForSingleObject};
            let _ = (word, seen);
            let ms = |d: Duration| d.as_millis().min(u128::from(u32::MAX - 1)) as u32;
            if !self.timer.is_null() {
                // relative, in 100 ns units
                let due = -((left.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
                // SAFETY: the timer and event are handles owned by self; no completion routine
                unsafe {
                    if SetWaitableTimer(self.timer, &due, 0, None, std::ptr::null(), 0) != 0 {
                        // the timeout only guards against a timer that never fires
                        WaitForMultipleObjects(2, [self.event, self.timer].as_ptr(), 0, ms(left) + 20);
                        return;
                    }
                }
            }
            if left <= Duration::from_millis(2) {
                // a tick-length sleep would overshoot the deadline many times over
                std::thread::yield_now();
                return;
            }
            // SAFETY: an event handle owned by self
            unsafe { WaitForSingleObject(self.event, ms(left - Duration::from_millis(2)).max(1)) };
        }
    }
}

#[cfg(windows)]
impl Drop for Doorbell {
    fn drop(&mut self) {
        // SAFETY: the handles made in create/open, closed once
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.event);
            if !self.timer.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.timer);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(non_upper_case_globals)]
mod mac {
    pub const UL_COMPARE_AND_WAIT_SHARED: u32 = 3;
    pub const ULF_WAKE_ALL: u32 = 0x0000_0100;
    pub const ULF_NO_ERRNO: u32 = 0x0100_0000;
    extern "C" {
        // libsystem_kernel, macOS 10.12+
        pub fn __ulock_wait(operation: u32, addr: *mut core::ffi::c_void, value: u64, timeout_us: u32) -> core::ffi::c_int;
        pub fn __ulock_wake(operation: u32, addr: *mut core::ffi::c_void, wake_value: u64) -> core::ffi::c_int;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_wait_ends_when_the_counter_changes_and_times_out_when_it_does_not() {
        let name = crate::shm::unique_name();
        let bell = Arc::new(Doorbell::create(&format!("{name}-t")).unwrap());
        let word = Arc::new(AtomicU32::new(5));
        let t0 = Instant::now();
        assert!(!bell.wait_change(&word, 5, Duration::from_millis(20)));
        assert!(t0.elapsed() >= Duration::from_millis(20));
        assert!(bell.wait_change(&word, 4, Duration::from_millis(20)), "already different");
        let (b, w) = (bell.clone(), word.clone());
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            w.store(6, Ordering::Release);
            b.ring(&w);
        });
        let t0 = Instant::now();
        assert!(bell.wait_change(&word, 5, Duration::from_secs(5)));
        assert!(t0.elapsed() < Duration::from_secs(2), "woken, not timed out: {:?}", t0.elapsed());
        t.join().unwrap();
    }

    /// A block's budget is a millisecond or two: a wait must end near its deadline, not on the
    /// system timer's next tick (15.6 ms on Windows by default).
    #[test]
    fn a_short_wait_ends_near_its_deadline() {
        let name = crate::shm::unique_name();
        let bell = Doorbell::create(&format!("{name}-s")).unwrap();
        let word = AtomicU32::new(1);
        let mut took: Vec<Duration> = (0..20)
            .map(|_| {
                let t0 = Instant::now();
                assert!(!bell.wait_change(&word, 1, Duration::from_micros(1500)));
                t0.elapsed()
            })
            .collect();
        took.sort();
        assert!(took[0] >= Duration::from_micros(1500), "never early: {:?}", took[0]);
        assert!(took[10] < Duration::from_millis(6), "the median wait of 1.5 ms took {:?}", took[10]);
    }
}
