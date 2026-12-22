//! Spreads a test's loop over the processor's cores: a check of every preset or effect renders
//! minutes of audio, and one such loop on one core outlasts all the other tests together.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Runs `check` on every item and returns the results in no particular order. A panic in a check
/// fails the calling test.
pub fn map<T: Sync, R: Send>(items: &[T], check: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(items.len().max(1));
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                        out.push(check(item));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}
