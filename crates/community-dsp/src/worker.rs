//! Live (real-time) Community DSP: guest Wasm never runs on the audio callback.
//!
//! Each live effect instance ([`LiveCommunity`]) owns one prestarted worker thread that runs
//! its [`CommunityDspInstance`], and preallocated `rtrb` SPSC rings between the two:
//!
//! - The audio side cuts whatever block it gets (any size) into 128-frame chunks of its own
//!   running sample count, and pushes each full chunk (with a snapshot of the parameters) to the
//!   worker. It never runs guest code, never allocates, never locks and never waits.
//! - The worker processes chunks in order and pushes each result back, tagged with the
//!   chunk's sequence number and the instance's reset generation.
//! - The output is the wet signal delayed by a fixed [`LiveCommunity::delay_samples`] (reported
//!   as plugin latency, so the engine's delay compensation lines everything up): output sample
//!   `p` is wet sample `p - delay`. A chunk whose result has not arrived in time (or never
//!   will: a full ring) plays the exactly aligned dry signal from a dry delay line of the same
//!   length, and the wet signal fades back in over [`RAMP`] samples afterwards. Never garbage,
//!   never a wait.
//! - A fault (trap, fuel exhaustion, invalid audio) latches the instance dry: from the chunk
//!   that faulted on, the output is the aligned dry signal, reached by a [`FAULT_XFADE`]-sample
//!   crossfade over the end of the chunk before it. The fault is published through an atomic
//!   flag ([`LiveCommunity::fault_flag`]) for the UI. Only a new instance clears it.
//! - [`LiveCommunity::reset`] bumps the generation: chunks and results in flight are
//!   discarded, the delay lines restart from silence and the worker resets the guest before
//!   its next chunk. The engine calls it on a transport jump, and whenever the slot runs again
//!   after blocks it did not process (bypassed, Mix at 0, skipped by low-latency monitoring):
//!   the audio it holds from before that gap is stale.
//! - The worker skips chunks whose output time has already passed (they played dry): after a
//!   stall or a burst of blocks rendered ahead of the device clock it catches up at once
//!   instead of working through results nobody can hear.
//!
//! The delay is the smallest multiple of 128 frames that leaves the worker at least one full
//! device period for every chunk: [`live_delay_for`] the device callback (512 samples up to
//! 256-frame callbacks). A callback is cut into blocks of at most the engine's block size that
//! run back to back, so what counts is the callback's length, not the block's:
//! [`LiveCommunity::set_period`] grows the delay (up to [`MAX_PERIOD`]) when callbacks turn out
//! longer than planned, and the new latency is published for the engine's delay compensation.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::direct::{FaultCode, ProcessOutcome};
use crate::fixture::{MAX_GUEST_FRAMES, MAX_PARAMS};
use crate::runtime::{CommunityDspInstance, ENGINE_METERS};

/// Frames per guest call and per job.
pub const CHUNK: usize = MAX_GUEST_FRAMES;
/// The smallest live delay (and the one used up to 256-frame device buffers).
pub const MIN_LIVE_DELAY: usize = 512;
/// Samples over which the output crossfades from wet to dry before a faulted chunk.
pub const FAULT_XFADE: usize = 64;
/// Samples over which the wet signal fades back in after chunks that missed their deadline.
pub const RAMP: usize = 64;

/// The longest device callback (frames) the live delay follows: longer callbacks keep the
/// delay for this one, and the chunks the worker cannot have back in time play dry.
pub const MAX_PERIOD: usize = 8192;

/// Extra chunks the rings hold for blocks rendered faster than real time (a pre-roll).
const BURST_CHUNKS: usize = 36;

/// The live delay for device callbacks of at most `period` frames: the callback rounded up
/// to whole chunks plus two chunks (one for the chunk still filling, one of slack for the
/// worker), at least [`MIN_LIVE_DELAY`]. Output sample `p` needs the chunk holding input
/// `p - delay`, which is then complete more than a chunk before the callback that plays `p`
/// starts: the worker has had a whole period for it, however the callback is cut into blocks.
pub fn live_delay_for(period: usize) -> usize {
    let block = period.max(1).div_ceil(CHUNK) * CHUNK;
    (block + 2 * CHUNK).max(MIN_LIVE_DELAY)
}

// ---- proof that guest code runs only on live workers (or deliberately elsewhere: offline)

thread_local! {
    static IN_LIVE_WORKER: Cell<bool> = const { Cell::new(false) };
    static GUEST_CALLS_HERE: Cell<u64> = const { Cell::new(0) };
}
static GUEST_CALLS_OUTSIDE_WORKERS: AtomicU64 = AtomicU64::new(0);

/// Called by the interpreter wrapper before each guest `process` call.
#[inline]
pub(crate) fn note_guest_call() {
    GUEST_CALLS_HERE.with(|c| c.set(c.get() + 1));
    if !IN_LIVE_WORKER.with(|w| w.get()) {
        GUEST_CALLS_OUTSIDE_WORKERS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Guest `process` calls made so far on threads other than live workers (offline renders,
/// tools). Tests read it around live playback to show the audio threads never ran guest code.
pub fn guest_calls_outside_live_workers() -> u64 {
    GUEST_CALLS_OUTSIDE_WORKERS.load(Ordering::Relaxed)
}

/// Guest `process` calls made so far on the calling thread.
pub fn guest_calls_on_this_thread() -> u64 {
    GUEST_CALLS_HERE.with(|c| c.get())
}

#[derive(Clone, Copy)]
struct Job {
    gen: u32,
    seq: u64,
    l: [f32; CHUNK],
    r: [f32; CHUNK],
    params: [f32; MAX_PARAMS],
}

#[derive(Clone, Copy)]
struct Done {
    gen: u32,
    seq: u64,
    l: [f32; CHUNK],
    r: [f32; CHUNK],
    meters: [f32; ENGINE_METERS],
    fault: Option<FaultCode>,
}

#[derive(Clone, Copy)]
struct WetChunk {
    /// The chunk this holds (`u64::MAX`: none).
    seq: u64,
    l: [f32; CHUNK],
    r: [f32; CHUNK],
    meters: [f32; ENGINE_METERS],
}

const EMPTY: WetChunk = WetChunk { seq: u64::MAX, l: [0.0; CHUNK], r: [0.0; CHUNK], meters: [0.0; ENGINE_METERS] };

/// What the audio side and the worker share besides the rings.
struct Shared {
    stop: AtomicBool,
    /// The generation the audio side is at: the worker resets the guest when it changes.
    gen: AtomicU32,
    /// Jobs the worker has finished with (processed or skipped), whatever their generation.
    done: AtomicU64,
    /// The oldest chunk (of the current generation) whose output has not played yet: older
    /// ones played dry already, and the worker skips them.
    due: AtomicU64,
    /// Chunks the worker skipped because their output time had passed.
    skipped: AtomicU64,
    /// Tests: the worker does not touch the job ring while set (a worker that gets no CPU).
    #[cfg(any(test, feature = "test-hooks"))]
    hold: AtomicBool,
}

/// Counters of one live instance (audio side).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct WorkerStats {
    /// Chunks sent to the worker.
    pub enqueued: u64,
    /// Chunks the job ring had no room for (they play dry).
    pub enqueue_drops: u64,
    /// Output chunks that played the worker's result.
    pub hits: u64,
    /// Output samples that played aligned dry because their result was not there in time.
    pub missed_samples: u64,
    /// One past the position (samples since the last reset) of the latest such sample; 0: none.
    pub missed_until: u64,
    /// Results that arrived for an older generation (before a reset) and were dropped.
    pub stale_discarded: u64,
    /// Faults reported by the worker (0 or 1: the instance latches).
    pub faults: u64,
    /// Chunks the worker skipped because they were already due (they played dry).
    pub skipped: u64,
    /// Resets ([`LiveCommunity::reset`], including those of a delay change).
    pub resets: u64,
}

/// One live Community effect instance: the audio-side half (see the module documentation).
pub struct LiveCommunity {
    delay: usize,
    max_block: usize,
    /// The device callback length the delay is planned for.
    period: usize,
    /// [`LiveCommunity::latency_samples`], for the host's latency polling off the audio thread.
    latency: Arc<AtomicUsize>,
    gen: u32,
    shared: Arc<Shared>,
    job_tx: rtrb::Producer<Job>,
    res_rx: rtrb::Consumer<Done>,
    /// Samples taken in since the last reset (the position of the next input sample).
    pos: u64,
    /// The chunk being filled (its `gen` / `seq` / `params` are set when it is sent).
    acc: Job,
    acc_n: usize,
    next_seq: u64,
    /// Jobs pushed since the start (for [`LiveCommunity::wait_idle`]).
    pushed: u64,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    dry_w: usize,
    wet: Vec<WetChunk>,
    params: [f32; MAX_PARAMS],
    param_count: usize,
    fault: Option<FaultCode>,
    /// The first chunk (of this generation) that plays dry because of the fault.
    fault_seq: u64,
    fault_flag: Arc<AtomicU8>,
    /// Weight of the wet signal (fades back in after a miss).
    gain: f32,
    meters: [f32; ENGINE_METERS],
    stats: WorkerStats,
    thread: Option<JoinHandle<CommunityDspInstance>>,
    manifest_latency: usize,
}

impl LiveCommunity {
    /// Start a worker thread for `inst` (prepared for `max_block`, as the stream's blocks are
    /// at most that long) with `param_count` parameters. Off the audio thread: allocates and
    /// spawns. `fault_flag` receives [`FaultCode::as_u8`] when the instance faults.
    pub fn start(inst: CommunityDspInstance, param_count: usize, max_block: usize, fault_flag: Arc<AtomicU8>) -> Result<Self, String> {
        let max_block = max_block.max(1);
        let delay = live_delay_for(max_block);
        // everything is sized for the longest callback the delay can grow to, so a longer
        // callback is followed on the audio thread without allocating
        let cap = MAX_PERIOD.max(max_block);
        let max_delay = live_delay_for(cap);
        let manifest_latency = inst.latency_samples();
        let param_count = param_count.min(MAX_PARAMS);
        // chunks between the one being read and the newest one sent, plus room for a burst of
        // blocks rendered ahead of the device clock (the engine's pre-roll after Play)
        let slots = (max_delay + cap).div_ceil(CHUNK) + BURST_CHUNKS;
        let (job_tx, mut job_rx) = rtrb::RingBuffer::<Job>::new(slots);
        let (mut res_tx, res_rx) = rtrb::RingBuffer::<Done>::new(slots);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            gen: AtomicU32::new(0),
            done: AtomicU64::new(0),
            due: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            #[cfg(any(test, feature = "test-hooks"))]
            hold: AtomicBool::new(false),
        });
        let bg = shared.clone();
        let mut inst = inst;
        let thread = thread::Builder::new()
            .name("synkopa-community-dsp".into())
            .spawn(move || {
                IN_LIVE_WORKER.with(|w| w.set(true));
                let mut applied = 0u32;
                let mut l = [0.0f32; CHUNK];
                let mut r = [0.0f32; CHUNK];
                loop {
                    if bg.stop.load(Ordering::Acquire) {
                        return inst;
                    }
                    #[cfg(any(test, feature = "test-hooks"))]
                    if bg.hold.load(Ordering::Acquire) {
                        thread::park_timeout(Duration::from_millis(1));
                        continue;
                    }
                    let mut worked = false;
                    while let Ok(job) = job_rx.pop() {
                        worked = true;
                        // the generation is stored before the jobs that carry it are pushed
                        // (and `due` is cleared before a new generation is stored)
                        let want = bg.gen.load(Ordering::Acquire);
                        if want != applied {
                            inst.reset();
                            applied = want;
                        }
                        let late = job.gen == applied && job.seq < bg.due.load(Ordering::Acquire);
                        if late {
                            bg.skipped.fetch_add(1, Ordering::Relaxed);
                        } else if job.gen == applied {
                            for (i, &v) in job.params.iter().enumerate().take(param_count) {
                                inst.set_param_index(i, v);
                            }
                            l.copy_from_slice(&job.l);
                            r.copy_from_slice(&job.r);
                            let fault = match inst.process_block(&mut l, &mut r) {
                                ProcessOutcome::Ok => None,
                                ProcessOutcome::Fault(code) => Some(code),
                            };
                            let mut meters = [0.0f32; ENGINE_METERS];
                            inst.meters(&mut meters);
                            // a full ring (the audio side stopped draining): the chunk plays dry
                            let _ = res_tx.push(Done { gen: job.gen, seq: job.seq, l, r, meters, fault });
                        }
                        bg.done.fetch_add(1, Ordering::Release);
                        if bg.stop.load(Ordering::Acquire) {
                            return inst;
                        }
                    }
                    if !worked {
                        // woken by the audio side after each push; the timeout only bounds a
                        // stop that races with parking
                        thread::park_timeout(Duration::from_millis(50));
                    }
                }
            })
            .map_err(|e| format!("could not start the Community effect worker: {e}"))?;
        Ok(Self {
            delay,
            max_block,
            period: max_block,
            latency: Arc::new(AtomicUsize::new(delay + manifest_latency)),
            gen: 0,
            shared,
            job_tx,
            res_rx,
            pos: 0,
            acc: Job { gen: 0, seq: 0, l: [0.0; CHUNK], r: [0.0; CHUNK], params: [0.0; MAX_PARAMS] },
            acc_n: 0,
            next_seq: 0,
            pushed: 0,
            dry_l: vec![0.0; max_delay],
            dry_r: vec![0.0; max_delay],
            dry_w: 0,
            wet: vec![EMPTY; slots],
            params: [0.0; MAX_PARAMS],
            param_count,
            fault: None,
            fault_seq: 0,
            fault_flag,
            gain: 1.0,
            meters: [0.0; ENGINE_METERS],
            stats: WorkerStats::default(),
            thread: Some(thread),
            manifest_latency,
        })
    }

    /// The fixed delay this instance adds (wet sample `p - delay` plays at `p`).
    pub fn delay_samples(&self) -> usize {
        self.delay
    }

    /// What to report as plugin latency: the live delay plus the package's own latency.
    pub fn latency_samples(&self) -> usize {
        self.delay + self.manifest_latency
    }

    /// [`LiveCommunity::latency_samples`] as it changes, readable from any thread (the host
    /// polls it to re-plan delay compensation after [`LiveCommunity::set_period`]).
    pub fn latency_handle(&self) -> Arc<AtomicUsize> {
        self.latency.clone()
    }

    /// The largest block [`LiveCommunity::process`] was prepared for.
    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// The device callback length the delay is planned for.
    pub fn period(&self) -> usize {
        self.period
    }

    pub fn stats(&self) -> WorkerStats {
        WorkerStats { skipped: self.shared.skipped.load(Ordering::Relaxed), ..self.stats }
    }

    /// The device callback about to be processed is `frames` long (its blocks follow back to
    /// back, and the worker gets time only between callbacks). A callback longer than the one
    /// the delay is planned for grows the delay to [`live_delay_for`] it (at most
    /// [`MAX_PERIOD`]), restarting the instance like [`LiveCommunity::reset`] and publishing
    /// the new latency. The delay never shrinks while the stream runs. Audio thread: no
    /// allocation, bounded work.
    pub fn set_period(&mut self, frames: usize) {
        if frames <= self.period {
            return;
        }
        self.period = frames;
        let delay = live_delay_for(frames.min(MAX_PERIOD.max(self.max_block)));
        if delay > self.delay {
            self.delay = delay;
            self.latency.store(self.latency_samples(), Ordering::Relaxed);
            self.reset();
        }
    }

    pub fn fault(&self) -> Option<FaultCode> {
        self.fault
    }

    pub fn fault_flag(&self) -> &Arc<AtomicU8> {
        &self.fault_flag
    }

    /// Set parameter `idx` (normalized 0..1) for the chunks sent from now on. Audio thread.
    pub fn set_param_index(&mut self, idx: usize, value: f32) {
        if idx < self.param_count && value.is_finite() {
            self.params[idx] = value.clamp(0.0, 1.0);
        }
    }

    /// The meters of the chunk playing now (zeros while dry after a fault).
    pub fn meters(&self, out: &mut [f32; ENGINE_METERS]) {
        *out = self.meters;
    }

    /// Re-prepare for another sample rate or block size: stops the worker, prepares the
    /// instance and starts a new worker (the delay may change with `max_block`). Off the audio
    /// thread. A worker that panicked leaves the instance latched dry.
    pub fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        let Some(mut inst) = self.stop_worker() else {
            self.latch(FaultCode::RuntimeError, 0);
            return;
        };
        inst.prepare(sample_rate, max_block);
        let (fault, params) = (self.fault, self.params);
        match Self::start(inst, self.param_count, max_block, self.fault_flag.clone()) {
            Ok(mut fresh) => {
                fresh.params = params;
                fresh.fault = fault;
                fresh.stats.faults = self.stats.faults;
                // whoever polls the latency keeps reading this instance's
                self.latency.store(fresh.latency_samples(), Ordering::Relaxed);
                fresh.latency = self.latency.clone();
                *self = fresh;
            }
            Err(_) => self.latch(FaultCode::RuntimeError, 0),
        }
    }

    fn stop_worker(&mut self) -> Option<CommunityDspInstance> {
        let t = self.thread.take()?;
        self.shared.stop.store(true, Ordering::Release);
        t.thread().unpark();
        t.join().ok()
    }

    fn latch(&mut self, code: FaultCode, seq: u64) {
        if self.fault.is_none() {
            self.fault = Some(code);
            self.fault_seq = seq;
            self.stats.faults += 1;
            self.fault_flag.store(code.as_u8(), Ordering::Relaxed);
        }
    }

    /// Forget everything in flight (transport jump, bypass toggled): the output restarts from
    /// silence, delayed as always. Audio thread: no allocation, bounded work.
    pub fn reset(&mut self) {
        self.stats.resets += 1;
        self.gen = self.gen.wrapping_add(1);
        // before the generation: a worker that sees the new one never skips by the old `due`
        self.shared.due.store(0, Ordering::Release);
        self.shared.gen.store(self.gen, Ordering::Release);
        while self.res_rx.pop().is_ok() {
            self.stats.stale_discarded += 1;
        }
        self.pos = 0;
        self.acc_n = 0;
        self.next_seq = 0;
        self.dry_l[..self.delay].fill(0.0);
        self.dry_r[..self.delay].fill(0.0);
        self.dry_w = 0;
        for w in &mut self.wet {
            w.seq = u64::MAX;
        }
        self.gain = 1.0;
        self.meters = [0.0; ENGINE_METERS];
        if self.fault.is_some() {
            self.fault_seq = 0;
        }
        if let Some(t) = &self.thread {
            t.thread().unpark();
        }
    }

    fn drain(&mut self) {
        let len = self.wet.len() as u64;
        while let Ok(done) = self.res_rx.pop() {
            if done.gen != self.gen {
                self.stats.stale_discarded += 1;
                continue;
            }
            if let Some(code) = done.fault {
                self.latch(code, done.seq);
                continue;
            }
            let slot = &mut self.wet[(done.seq % len) as usize];
            slot.seq = done.seq;
            slot.l = done.l;
            slot.r = done.r;
            slot.meters = done.meters;
        }
    }

    fn send_chunk(&mut self) {
        self.acc_n = 0;
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.fault.is_some() || self.thread.is_none() {
            return;
        }
        self.acc.gen = self.gen;
        self.acc.seq = seq;
        self.acc.params = self.params;
        if self.job_tx.push(self.acc).is_ok() {
            self.stats.enqueued += 1;
            self.pushed += 1;
        } else {
            self.stats.enqueue_drops += 1;
        }
    }

    /// Process `l.len()` frames in place (any length). Audio thread: never runs guest code,
    /// never allocates, never locks, never waits.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.drain();
        let n = l.len().min(r.len());
        let sent = self.pushed;
        let len = self.wet.len() as u64;
        let delay = self.delay as u64;
        for i in 0..n {
            let (xl, xr) = (l[i], r[i]);
            self.acc.l[self.acc_n] = xl;
            self.acc.r[self.acc_n] = xr;
            self.acc_n += 1;
            if self.acc_n == CHUNK {
                self.send_chunk();
            }
            // the input exactly `delay` samples ago
            let (dl, dr) = (self.dry_l[self.dry_w], self.dry_r[self.dry_w]);
            self.dry_l[self.dry_w] = xl;
            self.dry_r[self.dry_w] = xr;
            self.dry_w += 1;
            if self.dry_w == self.delay {
                self.dry_w = 0;
            }
            let p = self.pos;
            self.pos += 1;
            if p < delay {
                // before the first chunk: what a delay line holds after a reset (silence)
                (l[i], r[i]) = (dl, dr);
                continue;
            }
            let q = p - delay;
            let c = q / CHUNK as u64;
            let off = (q % CHUNK as u64) as usize;
            if self.fault.is_some() && c >= self.fault_seq {
                (l[i], r[i]) = (dl, dr);
                self.meters = [0.0; ENGINE_METERS];
                continue;
            }
            let slot = &self.wet[(c % len) as usize];
            if slot.seq != c {
                // not processed in time (or dropped): the aligned dry, never a wait
                self.stats.missed_samples += 1;
                self.stats.missed_until = p + 1;
                self.gain = 0.0;
                (l[i], r[i]) = (dl, dr);
                continue;
            }
            let (mut wl, mut wr) = (slot.l[off], slot.r[off]);
            if off == 0 {
                self.meters = slot.meters;
                self.stats.hits += 1;
            }
            if self.fault.is_some() && c + 1 == self.fault_seq && off >= CHUNK - FAULT_XFADE {
                let t = (off + 1 - (CHUNK - FAULT_XFADE)) as f32 / FAULT_XFADE as f32;
                wl += (dl - wl) * t;
                wr += (dr - wr) * t;
            }
            if self.gain < 1.0 {
                self.gain = (self.gain + 1.0 / RAMP as f32).min(1.0);
                wl = dl + (wl - dl) * self.gain;
                wr = dr + (wr - dr) * self.gain;
            }
            (l[i], r[i]) = (wl, wr);
        }
        // the chunk playing now: the ones before it are past use
        if self.pos > delay {
            self.shared.due.store((self.pos - 1 - delay) / CHUNK as u64, Ordering::Release);
        }
        if self.pushed != sent {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }

    /// Wait until the worker has finished every chunk sent so far, at most `timeout`. For
    /// tests and offline tools only: never call it on the audio thread.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let t0 = Instant::now();
        while self.shared.done.load(Ordering::Acquire) < self.pushed {
            if t0.elapsed() > timeout {
                return false;
            }
            thread::sleep(Duration::from_micros(100));
        }
        true
    }
}

/// Tests of the code around a live instance (`test-hooks` feature): stalls its worker, as a
/// worker that gets no CPU time while the audio thread renders.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone)]
pub struct WorkerStall(Arc<Shared>, thread::Thread);

#[cfg(any(test, feature = "test-hooks"))]
impl WorkerStall {
    pub fn set(&self, stalled: bool) {
        self.0.hold.store(stalled, Ordering::Release);
        if !stalled {
            self.1.unpark();
        }
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl LiveCommunity {
    pub fn worker_stall(&self) -> Option<WorkerStall> {
        self.thread.as_ref().map(|t| WorkerStall(self.shared.clone(), t.thread().clone()))
    }
}

impl Drop for LiveCommunity {
    fn drop(&mut self) {
        let _ = self.stop_worker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    const SR: f32 = 48_000.0;
    /// Generous: a loaded CI runner can deschedule the worker for a long time.
    const WAIT: Duration = Duration::from_secs(30);

    fn reference(max_block: usize) -> CommunityDspInstance {
        let fx = fixture::reference_gain_sat();
        let params: Vec<(String, f32)> =
            [("drive", 0.6), ("mix", 0.9), ("out", 0.5), ("tone", 0.3)].iter().map(|(k, v)| (k.to_string(), *v)).collect();
        CommunityDspInstance::from_wasm(&fx.bytes, &params, &[(0.0, 1.0); 5], 0, SR, max_block).unwrap()
    }

    fn start(max_block: usize) -> LiveCommunity {
        let mut live = LiveCommunity::start(reference(max_block), 4, max_block, Arc::new(AtomicU8::new(0))).unwrap();
        for (i, v) in [0.6, 0.9, 0.5, 0.3].into_iter().enumerate() {
            live.set_param_index(i, v);
        }
        live
    }

    fn signal(n: usize, seed: f32) -> (Vec<f32>, Vec<f32>) {
        let l = (0..n).map(|i| ((i as f32 + seed) * 0.031).sin() * 0.8).collect();
        let r = (0..n).map(|i| ((i as f32 + seed) * 0.017).cos() * 0.6).collect();
        (l, r)
    }

    /// The signal through the direct (synchronous) instance, delayed by `delay`.
    fn direct_delayed(l: &[f32], r: &[f32], delay: usize) -> (Vec<f32>, Vec<f32>) {
        let mut inst = reference(CHUNK);
        let (mut wl, mut wr) = (l.to_vec(), r.to_vec());
        for (cl, cr) in wl.chunks_mut(CHUNK).zip(wr.chunks_mut(CHUNK)) {
            assert_eq!(inst.process_block(cl, cr), ProcessOutcome::Ok);
        }
        let n = l.len();
        let mut out_l = vec![0.0; n];
        let mut out_r = vec![0.0; n];
        out_l[delay..].copy_from_slice(&wl[..n - delay]);
        out_r[delay..].copy_from_slice(&wr[..n - delay]);
        (out_l, out_r)
    }

    /// Plays `l`/`r` through a live instance in blocks of `block`, waiting for the worker after
    /// each block (a worker that always keeps up: the deterministic case).
    fn play(live: &mut LiveCommunity, l: &[f32], r: &[f32], block: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut ol, mut or) = (l.to_vec(), r.to_vec());
        for (bl, br) in ol.chunks_mut(block).zip(or.chunks_mut(block)) {
            live.process(bl, br);
            assert!(live.wait_idle(WAIT), "the worker did not finish in time");
        }
        (ol, or)
    }

    fn assert_bits(a: &[f32], b: &[f32], what: &str) {
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "{what}: sample {i} differs ({x} vs {y})");
        }
    }

    #[test]
    fn delay_follows_the_block_size() {
        assert_eq!(live_delay_for(64), 512);
        assert_eq!(live_delay_for(128), 512);
        assert_eq!(live_delay_for(256), 512);
        assert_eq!(live_delay_for(384), 640);
        assert_eq!(live_delay_for(1000), 1280);
        assert_eq!(live_delay_for(1024), 1280);
    }

    #[test]
    fn any_block_size_equals_the_direct_path_delayed_exactly() {
        let n = 48_000 / 2;
        let (l, r) = signal(n, 3.0);
        for block in [64usize, 128, 256, 1000, 1024] {
            let mut live = start(block);
            let delay = live.delay_samples();
            assert_eq!(delay, live_delay_for(block));
            assert_eq!(live.latency_samples(), delay);
            let (ol, or) = play(&mut live, &l, &r, block);
            let (el, er) = direct_delayed(&l, &r, delay);
            assert_bits(&ol, &el, &format!("L, block {block}"));
            assert_bits(&or, &er, &format!("R, block {block}"));
            let st = live.stats();
            assert_eq!(st.missed_samples, 0, "block {block}: {st:?}");
            assert_eq!(st.enqueue_drops, 0, "block {block}: {st:?}");
            assert_eq!(st.faults, 0);
            let mut m = [0.0; ENGINE_METERS];
            live.meters(&mut m);
            assert!(m[0] > 0.0, "meters follow the played chunk");
        }
    }

    #[test]
    fn delay_512_holds_for_blocks_up_to_256_frames_in_odd_sizes() {
        // block sizes that do not divide the delay or the chunk
        let (l, r) = signal(20_000, 11.0);
        for block in [64usize, 100, 128, 200, 256] {
            let mut live = start(block);
            assert_eq!(live.delay_samples(), 512);
            let (ol, _) = play(&mut live, &l, &r, block);
            let (el, _) = direct_delayed(&l, &r, 512);
            assert_bits(&ol, &el, &format!("block {block}"));
        }
    }

    #[test]
    fn a_reset_after_a_seek_restarts_cleanly_from_silence() {
        let block = 256;
        let (l, r) = signal(48_000 / 4, 0.0);
        let (l2, r2) = signal(48_000 / 4, 9_000.0);
        let mut live = start(block);
        let _ = play(&mut live, &l, &r, block);
        // part of a block, as a jump lands anywhere, with chunks still in flight
        let mut hl = l2[..100].to_vec();
        let mut hr = r2[..100].to_vec();
        live.process(&mut hl, &mut hr);
        live.reset();
        let (ol, or) = play(&mut live, &l2, &r2, block);
        // exactly what a fresh instance plays from the new position
        let (el, er) = direct_delayed(&l2, &r2, live.delay_samples());
        assert_bits(&ol, &el, "L after reset");
        assert_bits(&or, &er, "R after reset");
        assert_eq!(live.stats().missed_samples, 0);
    }

    #[test]
    fn results_that_miss_their_deadline_play_aligned_dry_without_waiting() {
        let block = 4096;
        let (l, r) = signal(block, 1.0);
        let mut live = start(256);
        // one long call: no result can be back for any chunk it needs
        let (mut ol, mut or) = (l.clone(), r.clone());
        live.process(&mut ol, &mut or);
        let delay = live.delay_samples();
        for p in 0..l.len() {
            let want = if p >= delay { (l[p - delay], r[p - delay]) } else { (0.0, 0.0) };
            assert_eq!((ol[p].to_bits(), or[p].to_bits()), (want.0.to_bits(), want.1.to_bits()), "sample {p}");
        }
        assert!(live.stats().missed_samples > 0);
        // the wet signal comes back, faded in, once results arrive in time again
        assert!(live.wait_idle(WAIT));
        let (nl, nr) = signal(2048, 4096.0 + 1.0);
        let _ = play(&mut live, &nl, &nr, 256);
        assert!(live.stats().hits > 0);
    }

    fn trap_instance(max_block: usize) -> CommunityDspInstance {
        let fx = fixture::trap_on_demand();
        CommunityDspInstance::from_wasm(&fx.bytes, &[("arm".into(), 0.0)], &[], 0, SR, max_block).unwrap()
    }

    #[test]
    fn a_guest_trap_latches_aligned_dry_and_raises_the_flag() {
        let block = 128;
        let flag = Arc::new(AtomicU8::new(0));
        let mut live = LiveCommunity::start(trap_instance(block), 1, block, flag.clone()).unwrap();
        let delay = live.delay_samples();
        let (l, r) = signal(48_000 / 8, 2.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        let arm_at = 10 * CHUNK; // the chunk that traps
        for (k, (bl, br)) in ol.chunks_mut(block).zip(or.chunks_mut(block)).enumerate() {
            if k * block == arm_at {
                live.set_param_index(0, 1.0);
            }
            live.process(bl, br);
            assert!(live.wait_idle(WAIT));
        }
        assert_eq!(flag.load(Ordering::Relaxed), FaultCode::Trap.as_u8());
        assert_eq!(live.fault(), Some(FaultCode::Trap));
        assert_eq!(live.stats().faults, 1);
        // the output after the fault is exactly the aligned dry signal
        let fault_at = delay + arm_at;
        for p in fault_at..l.len() {
            assert_eq!((ol[p].to_bits(), or[p].to_bits()), (l[p - delay].to_bits(), r[p - delay].to_bits()), "sample {p}");
        }
        // and it stays dry (no more jobs) after a reset
        let before = live.stats().enqueued;
        live.reset();
        let (mut bl, mut br) = signal(1024, 5.0);
        let (dl, _) = (bl.clone(), br.clone());
        live.process(&mut bl, &mut br);
        assert_eq!(live.stats().enqueued, before);
        assert!(bl[..delay].iter().all(|&x| x == 0.0));
        assert_eq!(bl[delay..], dl[..1024 - delay]);
    }

    #[test]
    fn a_fault_from_a_wet_effect_crossfades_into_dry_over_the_chunk_before() {
        let block = 256;
        let flag = Arc::new(AtomicU8::new(0));
        let mut live = start(block);
        live.fault_flag = flag.clone();
        let delay = live.delay_samples();
        let (l, r) = signal(8192, 4.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        // up to chunk 21 sent, chunk 19 not played yet
        let split = 22 * CHUNK;
        for (bl, br) in ol[..split].chunks_mut(block).zip(or[..split].chunks_mut(block)) {
            live.process(bl, br);
            assert!(live.wait_idle(WAIT));
        }
        // the worker reports chunk 20 faulted (what a fuel-exhausted guest returns)
        live.drain();
        live.latch(FaultCode::FuelExhausted, 20);
        for (bl, br) in ol[split..].chunks_mut(block).zip(or[split..].chunks_mut(block)) {
            live.process(bl, br);
            assert!(live.wait_idle(WAIT));
        }
        let (el, _) = direct_delayed(&l, &r, delay);
        let fault_at = delay + 20 * CHUNK;
        for p in delay..fault_at - FAULT_XFADE {
            assert_eq!(ol[p].to_bits(), el[p].to_bits(), "wet at {p}");
        }
        for p in fault_at..l.len() {
            assert_eq!(ol[p].to_bits(), l[p - delay].to_bits(), "dry at {p}");
        }
        // inside the crossfade every sample lies between the wet and the dry one
        for p in fault_at - FAULT_XFADE..fault_at {
            let (w, d) = (el[p], l[p - delay]);
            assert!(ol[p] >= w.min(d) - 1e-6 && ol[p] <= w.max(d) + 1e-6, "crossfade at {p}");
        }
        assert_eq!(flag.load(Ordering::Relaxed), FaultCode::FuelExhausted.as_u8());
    }

    #[test]
    fn prepare_restarts_the_worker_for_a_larger_block() {
        let mut live = start(256);
        live.prepare(SR, 1024);
        assert_eq!(live.delay_samples(), 1280);
        let (l, r) = signal(8192, 7.0);
        let (ol, _) = play(&mut live, &l, &r, 1024);
        let (el, _) = direct_delayed(&l, &r, 1280);
        assert_bits(&ol, &el, "L after prepare");
    }

    #[test]
    fn the_calling_thread_never_runs_guest_code() {
        let handle = std::thread::spawn(|| {
            let mut live = start(256);
            let (mut l, mut r) = signal(256, 0.0);
            for _ in 0..32 {
                live.process(&mut l, &mut r);
                assert!(live.wait_idle(WAIT));
            }
            (guest_calls_on_this_thread(), live.stats())
        });
        let (calls, stats) = handle.join().unwrap();
        assert_eq!(calls, 0, "guest code ran on the audio side");
        assert!(stats.enqueued == 64 && stats.hits > 0, "{stats:?}");
    }

    /// One device callback of `period` frames, cut into back-to-back blocks of at most
    /// `max_block` like the engine's `Rt::process`, while the worker gets no CPU at all; the
    /// worker runs only between callbacks.
    fn callback(live: &mut LiveCommunity, l: &mut [f32], r: &mut [f32], max_block: usize) {
        live.set_period(l.len());
        live.shared.hold.store(true, Ordering::Release);
        for (bl, br) in l.chunks_mut(max_block).zip(r.chunks_mut(max_block)) {
            live.process(bl, br);
        }
        live.shared.hold.store(false, Ordering::Release);
        if let Some(t) = &live.thread {
            t.thread().unpark();
        }
        assert!(live.wait_idle(WAIT), "the worker did not finish in time");
    }

    #[test]
    fn callbacks_longer_than_the_block_grow_the_delay_and_never_play_dry() {
        // the engine's block is 512 frames, the device delivers 1024 (and later 2048) at once
        let max_block = 512;
        let mut live = start(max_block);
        let latency = live.latency_handle();
        assert_eq!(live.delay_samples(), live_delay_for(512));
        let (l, r) = signal(48_000, 5.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        let mut at = 0;
        for period in [1024usize, 1024, 1024, 1024, 2048, 2048, 2048, 2048] {
            callback(&mut live, &mut ol[at..at + period], &mut or[at..at + period], max_block);
            at += period;
        }
        // the first 1024 callback planned 1280, the first 2048 callback 2304
        assert_eq!(live.delay_samples(), live_delay_for(2048));
        assert_eq!(live.period(), 2048);
        assert_eq!(latency.load(Ordering::Relaxed), live.latency_samples());
        let start_2048 = 4 * 1024;
        let resets = live.stats().resets;
        let missed = live.stats().missed_samples;
        // steady state at 2048: every chunk is back in time although the worker sleeps through
        // each callback
        while at + 2048 <= l.len() {
            callback(&mut live, &mut ol[at..at + 2048], &mut or[at..at + 2048], max_block);
            at += 2048;
        }
        let st = live.stats();
        assert_eq!(st.missed_samples, missed, "chunks played dry in steady state: {st:?}");
        assert_eq!(st.resets, resets);
        assert_eq!(st.enqueue_drops, 0, "{st:?}");
        // exactly the direct path, delayed by the grown delay, from the restart on
        let delay = live.delay_samples();
        let (el, er) = direct_delayed(&l[start_2048..at], &r[start_2048..at], delay);
        assert_bits(&ol[start_2048..at], &el, "L at 2048-frame callbacks");
        assert_bits(&or[start_2048..at], &er, "R at 2048-frame callbacks");
    }

    #[test]
    fn the_delay_planned_for_the_block_alone_misses_longer_callbacks() {
        // what the delay must cover: without following the callback, a 2048-frame callback of
        // 512-frame blocks finds the chunks it needs still unprocessed
        let max_block = 512;
        let mut live = start(max_block);
        let (mut l, mut r) = signal(16 * 2048, 6.0);
        live.period = 2048; // the callback is known, but the delay was not grown for it
        for (bl, br) in l.chunks_mut(2048).zip(r.chunks_mut(2048)) {
            callback(&mut live, bl, br, max_block);
        }
        assert_eq!(live.delay_samples(), live_delay_for(512));
        assert!(live.stats().missed_samples > 16 * 2048 / 4, "{:?}", live.stats());
    }

    #[test]
    fn a_longer_period_beyond_the_cap_keeps_the_largest_delay() {
        let mut live = start(256);
        live.set_period(4 * MAX_PERIOD);
        assert_eq!(live.delay_samples(), live_delay_for(MAX_PERIOD));
        // shorter callbacks later never shrink it (a varying device must not restart it)
        live.set_period(256);
        assert_eq!(live.delay_samples(), live_delay_for(MAX_PERIOD));
        assert_eq!(live.stats().resets, 1);
    }

    #[test]
    fn the_worker_skips_chunks_whose_output_time_has_passed() {
        let mut live = start(256);
        // a burst far ahead of what the worker can do while it gets no CPU (a pre-roll)
        live.shared.hold.store(true, Ordering::Release);
        let (mut l, mut r) = signal(8 * 1024, 2.0);
        for (bl, br) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            live.process(bl, br);
        }
        live.shared.hold.store(false, Ordering::Release);
        if let Some(t) = &live.thread {
            t.thread().unpark();
        }
        assert!(live.wait_idle(WAIT));
        let st = live.stats();
        // everything older than the chunk playing now was skipped, not processed
        let due = (8 * 1024 - 1 - live.delay_samples() as u64) / CHUNK as u64;
        assert_eq!(st.skipped, due, "{st:?}");
        // and the wet signal is back right after
        let (nl, nr) = signal(4096, 8.0 * 1024.0 + 2.0);
        let missed = st.missed_samples;
        let _ = play(&mut live, &nl, &nr, 256);
        assert!(live.stats().hits > 0);
        assert!(live.stats().missed_samples - missed <= live.delay_samples() as u64 + CHUNK as u64);
    }

    #[test]
    fn dropping_a_live_instance_stops_its_worker_promptly() {
        let live = start(256);
        let t0 = Instant::now();
        drop(live);
        assert!(t0.elapsed() < Duration::from_secs(5));
    }
}
