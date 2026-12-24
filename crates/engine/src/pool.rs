//! Worker threads for the audio callback: one block's independent jobs (synth instances,
//! insert chains) spread over several cores, the way FL Studio's "multithreaded generator /
//! mixer processing" and Ableton's multicore support do.
//!
//! Real-time rules: a dispatch allocates nothing, takes no lock and makes no blocking call.
//! The calling thread (the audio callback) takes jobs from the same atomic counter as the
//! workers, so if no worker wakes up in time it simply does all the work itself: never slower
//! than single-threaded except for a few atomics. It waits only for jobs a worker has already
//! started. Idle workers spin for a short while (the next stage of the same block usually
//! follows within microseconds), then park; a dispatch unparks only the parked ones. Once the
//! block's last stage is done the owner calls [`RtPool::rest`]: nothing more comes until the
//! next callback, so the workers park at once instead of burning their spin on every block
//! (with small buffers that spin alone was several % of a core per worker, even in silence).
//!
//! The threads are spawned by [`RtPool::new`] (off the audio thread). Dropping the pool tells
//! them to exit and does not join them, so it is safe wherever the owner is dropped.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::thread::Thread;
use std::time::{Duration, Instant};

/// How long an idle worker spins before it parks.
const SPIN: Duration = Duration::from_micros(150);

type Job = *const (dyn Fn(usize) + Sync);

struct Inner {
    /// Bumped by every dispatch (and at shutdown): what wakes a worker.
    epoch: AtomicU64,
    /// Set by [`RtPool::rest`] (no dispatch before the next block), cleared by every dispatch:
    /// a waiting worker parks at once instead of spinning.
    rest: AtomicBool,
    /// The job may be read (set after `job`/`total` are written, cleared before they change).
    open: AtomicBool,
    /// Workers between "I may look at the job" and "I am done with it".
    active: AtomicUsize,
    next: AtomicUsize,
    done: AtomicUsize,
    total: AtomicUsize,
    job: UnsafeCell<Option<Job>>,
    quit: AtomicBool,
    /// Per worker: it is parked (or about to park) and needs an unpark.
    sleeping: Vec<AtomicBool>,
    threads: Vec<std::sync::OnceLock<Thread>>,
}

// `job` is written only by the dispatching thread while `open` is false and no worker is
// `active`; workers read it only while `active` with `open` true (see `run`).
unsafe impl Sync for Inner {}
unsafe impl Send for Inner {}

pub struct RtPool {
    inner: Arc<Inner>,
}

impl RtPool {
    /// A pool with `workers` threads besides the caller (0 = everything on the caller).
    /// Spawns and allocates: call off the audio thread.
    pub fn new(workers: usize) -> Self {
        let inner = Arc::new(Inner {
            epoch: AtomicU64::new(0),
            rest: AtomicBool::new(false),
            open: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            job: UnsafeCell::new(None),
            quit: AtomicBool::new(false),
            sleeping: (0..workers).map(|_| AtomicBool::new(false)).collect(),
            threads: (0..workers).map(|_| std::sync::OnceLock::new()).collect(),
        });
        for w in 0..workers {
            let inner2 = inner.clone();
            let h = std::thread::Builder::new()
                .name(format!("wave-audio-{w}"))
                .stack_size(1 << 20)
                .spawn(move || worker(&inner2, w))
                .expect("spawn audio worker");
            let _ = inner.threads[w].set(h.thread().clone());
        }
        RtPool { inner }
    }

    /// Threads besides the caller.
    pub fn workers(&self) -> usize {
        self.inner.sleeping.len()
    }

    /// Runs `f(i)` for every `i < total`, spread over the workers and this thread; returns
    /// when every call has returned. Real-time safe (see the module docs). Not reentrant.
    pub fn run(&self, total: usize, f: &(dyn Fn(usize) + Sync)) {
        let s = &*self.inner;
        if total == 0 {
            return;
        }
        if total == 1 || s.sleeping.is_empty() {
            for i in 0..total {
                f(i);
            }
            return;
        }
        // the lifetime is erased: the job is unreachable again before this returns
        let job: Job = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(f) };
        // SAFETY: `open` is false and `active` is 0 here (the previous `run` ended that way)
        unsafe { *s.job.get() = Some(job) };
        s.total.store(total, SeqCst);
        s.next.store(0, SeqCst);
        s.done.store(0, SeqCst);
        s.rest.store(false, SeqCst);
        s.open.store(true, SeqCst);
        s.epoch.fetch_add(1, SeqCst);
        // wake only as many parked workers as there are jobs beyond this thread's first
        let mut want = total - 1;
        for (w, sl) in s.sleeping.iter().enumerate() {
            if want == 0 {
                break;
            }
            if sl.load(SeqCst) {
                if let Some(t) = s.threads[w].get() {
                    t.unpark();
                }
            }
            want -= 1;
        }
        loop {
            let i = s.next.fetch_add(1, SeqCst);
            if i >= total {
                break;
            }
            f(i);
            s.done.fetch_add(1, SeqCst);
        }
        // jobs a worker already took are running: wait for them (bounded by one job)
        while s.done.load(SeqCst) < total {
            std::hint::spin_loop();
        }
        s.open.store(false, SeqCst);
        while s.active.load(SeqCst) != 0 {
            std::hint::spin_loop();
        }
        unsafe { *s.job.get() = None };
    }

    /// No dispatch follows until the next block: waiting workers park now instead of spinning.
    /// A worker that misses it only spins out its usual [`SPIN`]. Real-time safe (one store).
    pub fn rest(&self) {
        if !self.inner.sleeping.is_empty() {
            self.inner.rest.store(true, SeqCst);
        }
    }

    /// `f(i, &mut items[i])` for every item, in parallel (each item to exactly one call).
    pub fn for_each_mut<T: Send>(&self, items: &mut [T], f: &(dyn Fn(usize, &mut T) + Sync)) {
        struct P<T>(*mut T);
        unsafe impl<T: Send> Sync for P<T> {}
        let base = P(items.as_mut_ptr());
        let len = items.len();
        let base = &base;
        // SAFETY: `run` hands every index below `len` to exactly one call, so the `&mut`s
        // never alias, and `items` stays borrowed until `run` returns
        self.run(len, &move |i| f(i, unsafe { &mut *base.0.add(i) }));
    }

    /// [`RtPool::for_each_mut`] with one more job, `first`, running beside them (it is handed
    /// out before the items). Returns when all of them have.
    pub fn beside<T: Send>(&self, first: impl FnOnce() + Send, items: &mut [T], f: &(dyn Fn(usize, &mut T) + Sync)) {
        struct P<T, F>(*mut T, std::cell::UnsafeCell<Option<F>>);
        unsafe impl<T: Send, F: Send> Sync for P<T, F> {}
        let shared = P(items.as_mut_ptr(), std::cell::UnsafeCell::new(Some(first)));
        let len = items.len();
        let shared = &shared;
        // SAFETY: `run` hands every index to exactly one call: 0 alone touches `first`, and
        // `i` alone touches item `i - 1`; both stay borrowed until `run` returns
        self.run(len + 1, &move |i| match i {
            0 => {
                if let Some(first) = unsafe { (*shared.1.get()).take() } {
                    first();
                }
            }
            _ => f(i - 1, unsafe { &mut *shared.0.add(i - 1) }),
        });
    }
}

impl Drop for RtPool {
    fn drop(&mut self) {
        let s = &*self.inner;
        s.quit.store(true, SeqCst);
        s.epoch.fetch_add(1, SeqCst);
        for t in s.threads.iter().filter_map(|t| t.get()) {
            t.unpark();
        }
    }
}

fn worker(s: &Inner, w: usize) {
    boost_priority();
    // the epoch the pool was created with: a dispatch (or the drop) that happened before this
    // thread got going is seen at once instead of being waited for
    let mut seen = 0;
    loop {
        // wait for the next dispatch: spin, then park
        let t0 = Instant::now();
        let mut spins = 0u32;
        while s.epoch.load(SeqCst) == seen {
            std::hint::spin_loop();
            spins += 1;
            if spins.is_multiple_of(64) && (s.rest.load(SeqCst) || t0.elapsed() > SPIN) {
                s.sleeping[w].store(true, SeqCst);
                if s.epoch.load(SeqCst) == seen {
                    std::thread::park();
                }
                s.sleeping[w].store(false, SeqCst);
            }
        }
        seen = s.epoch.load(SeqCst);
        if s.quit.load(SeqCst) {
            return;
        }
        s.active.fetch_add(1, SeqCst);
        if s.open.load(SeqCst) {
            // SAFETY: `open` with this thread counted in `active`: the dispatcher keeps the
            // job alive and unchanged until `active` drops back to 0
            if let Some(job) = unsafe { *s.job.get() } {
                let total = s.total.load(SeqCst);
                let _no_denormals = crate::processor::NoDenormals::new();
                loop {
                    let i = s.next.fetch_add(1, SeqCst);
                    if i >= total {
                        break;
                    }
                    unsafe { (*job)(i) };
                    s.done.fetch_add(1, SeqCst);
                }
            }
        }
        s.active.fetch_sub(1, SeqCst);
    }
}

/// The calling thread's MMCSS "Pro Audio" registration, undone when the guard drops.
#[cfg(windows)]
struct ProAudio(isize);

#[cfg(windows)]
#[link(name = "avrt")]
extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> isize;
    fn AvSetMmThreadPriority(h: isize, priority: i32) -> i32;
    fn AvRevertMmThreadCharacteristics(h: isize) -> i32;
}

#[cfg(windows)]
impl Drop for ProAudio {
    fn drop(&mut self) {
        unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

#[cfg(windows)]
thread_local! {
    /// Lives until the thread exits, so the registration is reverted on the thread that made it.
    static PRO_AUDIO: std::cell::OnceCell<Option<ProAudio>> = const { std::cell::OnceCell::new() };
}

/// Registers the calling thread with MMCSS "Pro Audio" at high priority, once per thread, and
/// returns whether it is registered. Call it from the audio callback itself: the first call on a
/// thread goes to the MMCSS service, every later call is a thread-local read.
#[cfg(windows)]
pub fn pro_audio_thread() -> bool {
    const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
        let mut o = [0u16; N];
        let mut i = 0;
        while i < N {
            o[i] = s[i] as u16;
            i += 1;
        }
        o
    }
    const TASK: [u16; 10] = wide(b"Pro Audio\0");
    // AVRT_PRIORITY_HIGH
    const HIGH: i32 = 1;
    PRO_AUDIO.with(|c| {
        c.get_or_init(|| {
            let mut index = 0u32;
            let h = unsafe { AvSetMmThreadCharacteristicsW(TASK.as_ptr(), &mut index) };
            (h != 0).then(|| {
                unsafe { AvSetMmThreadPriority(h, HIGH) };
                ProAudio(h)
            })
        })
        .is_some()
    })
}

/// [`pro_audio_thread`] for a callback on a thread the driver made (ASIO): a thread the driver
/// already runs at real-time priority stays as it is, one left lower is registered, or any
/// program could interrupt it while the workers, which outrank it, wait. Decided once per thread.
#[cfg(windows)]
pub fn raise_driver_thread() {
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadPriority(h: isize) -> i32;
    }
    thread_local! {
        static SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    // THREAD_PRIORITY_TIME_CRITICAL; a thread under MMCSS reports more
    if !SEEN.replace(true) && unsafe { GetThreadPriority(GetCurrentThread()) } < 15 {
        pro_audio_thread();
    }
}

#[cfg(not(windows))]
pub fn raise_driver_thread() {}

/// Elsewhere than Windows there is no MMCSS: does nothing and returns false.
#[cfg(not(windows))]
pub fn pro_audio_thread() -> bool {
    false
}

/// Audio workers run at the audio thread's priority: a worker preempted mid-job makes the
/// callback wait for it. Public for the other threads the audio callback waits on (a plugin
/// host process's audio thread, `wave-plugin-sandbox`).
pub fn boost_priority() {
    #[cfg(windows)]
    unsafe {
        // THREAD_PRIORITY_TIME_CRITICAL, then MMCSS "Pro Audio" as the callback thread has
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h: isize, p: i32) -> i32;
        }
        SetThreadPriority(GetCurrentThread(), 15);
        pro_audio_thread();
    }
    // ALSA/JACK (rtkit) and CoreAudio callbacks run real-time: the workers ask for the same
    // class, or a worker preempted mid-job makes the callback wait past its deadline. Without
    // permission (no rtkit, no rtprio limit) they stay at normal priority.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    // the handle only matters for an explicit demotion: the worker keeps the class until it exits
    let _ = audio_thread_priority::promote_current_thread_to_real_time(512, 48_000);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// Needs the MMCSS service (Windows "Multimedia Class Scheduler") running.
    /// `cargo test -p wave-engine --lib pro_audio -- --ignored`
    #[cfg(windows)]
    #[test]
    #[ignore = "requires the Windows MMCSS service"]
    fn pro_audio_raises_thread_above_time_critical() {
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn GetThreadPriority(h: isize) -> i32;
        }
        // THREAD_PRIORITY_TIME_CRITICAL, the highest SetThreadPriority can give
        const TIME_CRITICAL: i32 = 15;
        std::thread::spawn(|| {
            let before = unsafe { GetThreadPriority(GetCurrentThread()) };
            assert_eq!(before, 0, "a new thread starts at THREAD_PRIORITY_NORMAL");
            assert!(pro_audio_thread(), "MMCSS refused the Pro Audio registration");
            let after = unsafe { GetThreadPriority(GetCurrentThread()) };
            assert!(after > TIME_CRITICAL, "priority after registration: {after}");
        })
        .join()
        .unwrap();
    }

    /// Needs the MMCSS service, as above.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires the Windows MMCSS service"]
    fn a_driver_thread_is_raised_only_when_the_driver_left_it_low() {
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn GetThreadPriority(h: isize) -> i32;
            fn SetThreadPriority(h: isize, p: i32) -> i32;
        }
        let after = |set: i32| {
            std::thread::spawn(move || unsafe {
                SetThreadPriority(GetCurrentThread(), set);
                raise_driver_thread();
                GetThreadPriority(GetCurrentThread())
            })
            .join()
            .unwrap()
        };
        assert!(after(0) > 15, "left at normal priority");
        assert_eq!(after(15), 15, "the driver's own real-time priority is kept");
    }

    #[test]
    fn every_index_runs_exactly_once() {
        let pool = RtPool::new(3);
        for total in [0usize, 1, 2, 3, 7, 64, 500] {
            let hits: Vec<AtomicU32> = (0..total).map(|_| AtomicU32::new(0)).collect();
            pool.run(total, &|i| {
                hits[i].fetch_add(1, SeqCst);
            });
            assert!(hits.iter().all(|h| h.load(SeqCst) == 1), "total {total}");
        }
    }

    #[test]
    fn a_job_beside_the_items_runs_once_and_so_does_every_item() {
        for workers in [0, 3] {
            let pool = RtPool::new(workers);
            for len in [0usize, 1, 5, 40] {
                let (mut first, mut v) = (0, vec![0u32; len]);
                pool.beside(|| first += 1, &mut v, &|i, x| *x += i as u32 + 1);
                assert_eq!(first, 1);
                assert!(v.iter().enumerate().all(|(i, x)| *x == i as u32 + 1), "{v:?}");
            }
        }
    }

    #[test]
    fn many_dispatches_in_a_row_stay_consistent() {
        // workers alternate between spinning and parking: no lost wake-up, no stale job
        let pool = RtPool::new(4);
        let mut v = vec![0u64; 37];
        for round in 0..20_000u64 {
            pool.for_each_mut(&mut v, &|i, x| *x += i as u64 + round);
            if round % 5000 == 0 {
                std::thread::sleep(Duration::from_millis(2)); // let them park
            }
        }
        for (i, x) in v.iter().enumerate() {
            assert_eq!(*x, 20_000 * i as u64 + (0..20_000u64).sum::<u64>());
        }
    }

    #[test]
    fn work_is_shared_between_threads() {
        let pool = RtPool::new(3);
        let ids = std::sync::Mutex::new(std::collections::HashSet::new());
        for _ in 0..50 {
            pool.run(16, &|_| {
                ids.lock().unwrap().insert(std::thread::current().id());
                let t = Instant::now();
                while t.elapsed() < Duration::from_micros(200) {}
            });
        }
        assert!(ids.lock().unwrap().len() >= 2, "only the caller worked");
    }

    #[test]
    fn rest_parks_the_workers_and_the_next_dispatch_wakes_them() {
        let pool = RtPool::new(2);
        let ids = std::sync::Mutex::new(std::collections::HashSet::new());
        for _ in 0..200 {
            pool.run(8, &|_| {
                ids.lock().unwrap().insert(std::thread::current().id());
                let t = Instant::now();
                while t.elapsed() < Duration::from_micros(100) {}
            });
            pool.rest();
            // parked (a loaded CI runner can deschedule a worker for tens of ms, so the bound is
            // generous: it only catches a worker that never parks)
            let t = Instant::now();
            while !pool.inner.sleeping.iter().all(|s| s.load(SeqCst)) {
                assert!(t.elapsed() < Duration::from_secs(2), "a worker never parked");
                std::hint::spin_loop();
            }
        }
        assert!(ids.lock().unwrap().len() >= 2, "parked workers were not woken");
    }

    #[test]
    fn no_workers_runs_on_the_caller() {
        let pool = RtPool::new(0);
        let me = std::thread::current().id();
        pool.run(5, &|_| assert_eq!(std::thread::current().id(), me));
    }

    #[test]
    fn dropping_the_pool_ends_its_threads() {
        let pool = RtPool::new(2);
        let weak = Arc::downgrade(&pool.inner);
        drop(pool);
        let t = Instant::now();
        while weak.strong_count() > 0 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(weak.strong_count(), 0);
    }
}
