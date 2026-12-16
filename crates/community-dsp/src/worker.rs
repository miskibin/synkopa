//! Prestarted Wasmi worker backend with preallocated SPSC job/result rings.
//!
//! Designed as the Phase 1 fallback if direct in-callback Wasm fails qualification:
//! - One prestarted worker thread per stream.
//! - Preallocated `rtrb` SPSC job and result rings keyed by `(slot_id, slot_gen, abs_sample_pos)`.
//! - Audio callback thread NEVER executes guest Wasm, NEVER allocates, NEVER locks, and NEVER
//!   waits for guest results.
//! - Fixed common delay chosen from `{256, 512, 1024}` samples (2, 4, or 8 blocks of 128 frames).
//! - Missed, late, stale, or faulted results fall back to exact aligned dry from a preallocated
//!   dry delay ring.
//! - Low-latency monitoring mode skips delayed slots with 0 added delay.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::direct::{DirectDsp, FaultCode, ProcessOutcome, WasmiDirect};
use crate::fixture::{MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS};

pub const MAX_WORKER_SLOTS: usize = 16;
const RING_CAP: usize = 256;
const MAX_DELAY_BLOCKS: usize = 8; // 1024 samples / 128 frames

#[derive(Clone, Copy)]
struct Job {
    slot_id: u16,
    slot_gen: u64,
    abs_sample_pos: u64,
    frames: u16,
    l: [f32; MAX_GUEST_FRAMES],
    r: [f32; MAX_GUEST_FRAMES],
    params: [f32; MAX_PARAMS],
}

#[derive(Clone, Copy)]
struct JobResult {
    slot_id: u16,
    slot_gen: u64,
    abs_sample_pos: u64,
    l: [f32; MAX_GUEST_FRAMES],
    r: [f32; MAX_GUEST_FRAMES],
    meters: [f32; MAX_METERS],
    fault: Option<FaultCode>,
}

enum ControlMsg {
    Install { slot_id: u16, slot_gen: u64, dsp: Box<WasmiDirect> },
    Reset { slot_id: u16, slot_gen: u64 },
    Shutdown,
}

struct DryDelayLine {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    delay_samples: usize,
}

impl DryDelayLine {
    fn new(delay_samples: usize) -> Self {
        let cap = delay_samples.max(MAX_GUEST_FRAMES) + MAX_GUEST_FRAMES;
        Self { buf_l: vec![0.0; cap], buf_r: vec![0.0; cap], write_pos: 0, delay_samples }
    }

    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
    }

    /// Push `in_l`/`in_r` into the delay line and read the sample delayed by `delay_samples` into `out_l`/`out_r`.
    #[inline]
    fn push_and_read(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        let cap = self.buf_l.len();
        let n = in_l.len();
        for i in 0..n {
            self.buf_l[self.write_pos] = in_l[i];
            self.buf_r[self.write_pos] = in_r[i];
            let read_pos = (self.write_pos + cap - self.delay_samples) % cap;
            out_l[i] = self.buf_l[read_pos];
            out_r[i] = self.buf_r[read_pos];
            self.write_pos = (self.write_pos + 1) % cap;
        }
    }
}

struct SlotState {
    gen: u64,
    dry: DryDelayLine,
    /// Small preallocated ring of completed results waiting for their exact `abs_sample_pos`.
    pending: [Option<JobResult>; MAX_DELAY_BLOCKS + 4],
    last_meters: [f32; MAX_METERS],
    faulted: Option<FaultCode>,
}

impl SlotState {
    fn new(delay_samples: usize) -> Self {
        Self {
            gen: 0,
            dry: DryDelayLine::new(delay_samples),
            pending: [None; MAX_DELAY_BLOCKS + 4],
            last_meters: [0.0; MAX_METERS],
            faulted: None,
        }
    }

    fn clear_pending(&mut self) {
        self.pending.fill(None);
    }

    fn store_result(&mut self, res: JobResult) {
        if res.slot_gen != self.gen {
            return;
        }
        // Overwrite oldest or empty slot.
        if let Some(empty) = self.pending.iter_mut().find(|p| p.is_none()) {
            *empty = Some(res);
            return;
        }
        // Evict the entry with the smallest abs_sample_pos.
        let mut oldest = 0;
        for i in 1..self.pending.len() {
            if let (Some(a), Some(b)) = (self.pending[i], self.pending[oldest]) {
                if a.abs_sample_pos < b.abs_sample_pos {
                    oldest = i;
                }
            }
        }
        self.pending[oldest] = Some(res);
    }

    fn take_exact(&mut self, expected_pos: u64) -> Option<JobResult> {
        let mut found = None;
        for entry in &mut self.pending {
            if let Some(res) = *entry {
                if res.slot_gen != self.gen || res.abs_sample_pos < expected_pos {
                    // Discard stale work.
                    *entry = None;
                } else if res.abs_sample_pos == expected_pos {
                    found = entry.take();
                }
            }
        }
        found
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct WorkerStats {
    pub enqueued: u64,
    pub enqueue_drops: u64,
    pub hits: u64,
    pub misses: u64,
    pub stale_discarded: u64,
    pub faults: u64,
}

/// One prestarted Wasmi worker per audio stream, with strict RT producer/consumer separation.
pub struct WasmiWorkerStream {
    delay_samples: usize,
    job_tx: rtrb::Producer<Job>,
    res_rx: rtrb::Consumer<JobResult>,
    ctrl_tx: rtrb::Producer<ControlMsg>,
    slots: Vec<SlotState>,
    dry_l: [f32; MAX_GUEST_FRAMES],
    dry_r: [f32; MAX_GUEST_FRAMES],
    stats: WorkerStats,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WasmiWorkerStream {
    pub fn new(delay_samples: usize) -> Self {
        assert!(matches!(delay_samples, 256 | 512 | 1024), "worker delay must be 256, 512, or 1024 samples");
        let (job_tx, mut job_rx) = rtrb::RingBuffer::<Job>::new(RING_CAP);
        let (mut res_tx, res_rx) = rtrb::RingBuffer::<JobResult>::new(RING_CAP);
        let (ctrl_tx, mut ctrl_rx) = rtrb::RingBuffer::<ControlMsg>::new(64);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();

        let thread = thread::Builder::new()
            .name("synkopa-community-dsp".into())
            .spawn(move || {
                let mut instances: Vec<Option<(u64, Box<WasmiDirect>)>> = (0..MAX_WORKER_SLOTS).map(|_| None).collect();
                while !stop_bg.load(Ordering::Relaxed) {
                    let mut did_work = false;
                    while let Ok(msg) = ctrl_rx.pop() {
                        did_work = true;
                        match msg {
                            ControlMsg::Install { slot_id, slot_gen, dsp } => {
                                if let Some(slot) = instances.get_mut(slot_id as usize) {
                                    *slot = Some((slot_gen, dsp));
                                }
                            }
                            ControlMsg::Reset { slot_id, slot_gen } => {
                                if let Some(Some((g, dsp))) = instances.get_mut(slot_id as usize) {
                                    *g = slot_gen;
                                    dsp.clear_fault();
                                    dsp.reset();
                                }
                            }
                            ControlMsg::Shutdown => return,
                        }
                    }
                    while let Ok(mut job) = job_rx.pop() {
                        did_work = true;
                        let n = (job.frames as usize).min(MAX_GUEST_FRAMES);
                        let mut meters = [0.0f32; MAX_METERS];
                        let fault = match instances.get_mut(job.slot_id as usize).and_then(|s| s.as_mut()) {
                            Some((g, dsp)) if *g == job.slot_gen => {
                                match dsp.process(&mut job.l[..n], &mut job.r[..n], &job.params, &mut meters) {
                                    ProcessOutcome::Ok => None,
                                    ProcessOutcome::Fault(code) => Some(code),
                                }
                            }
                            _ => {
                                // Stale generation or removed slot: drop silently.
                                continue;
                            }
                        };
                        let res = JobResult {
                            slot_id: job.slot_id,
                            slot_gen: job.slot_gen,
                            abs_sample_pos: job.abs_sample_pos,
                            l: job.l,
                            r: job.r,
                            meters,
                            fault,
                        };
                        let _ = res_tx.push(res);
                    }
                    if !did_work {
                        thread::park_timeout(std::time::Duration::from_micros(50));
                    }
                }
            })
            .expect("spawn community dsp worker");

        let slots = (0..MAX_WORKER_SLOTS).map(|_| SlotState::new(delay_samples)).collect();
        Self {
            delay_samples,
            job_tx,
            res_rx,
            ctrl_tx,
            slots,
            dry_l: [0.0; MAX_GUEST_FRAMES],
            dry_r: [0.0; MAX_GUEST_FRAMES],
            stats: WorkerStats::default(),
            stop,
            thread: Some(thread),
        }
    }

    pub fn delay_samples(&self) -> usize {
        self.delay_samples
    }

    pub fn stats(&self) -> WorkerStats {
        self.stats
    }

    /// Install a precompiled Wasmi instance into `slot_id` (off-callback).
    pub fn install_slot(&mut self, slot_id: u16, dsp: Box<WasmiDirect>) -> u64 {
        let slot = &mut self.slots[slot_id as usize];
        slot.gen = slot.gen.wrapping_add(1).max(1);
        slot.dry.reset();
        slot.clear_pending();
        slot.faulted = None;
        let gen = slot.gen;
        let _ = self.ctrl_tx.push(ControlMsg::Install { slot_id, slot_gen: gen, dsp });
        if let Some(t) = &self.thread {
            t.thread().unpark();
        }
        gen
    }

    /// Reset a slot (bumps generation to invalidate any in-flight stale work).
    pub fn reset_slot(&mut self, slot_id: u16) {
        let slot = &mut self.slots[slot_id as usize];
        slot.gen = slot.gen.wrapping_add(1).max(1);
        slot.dry.reset();
        slot.clear_pending();
        slot.faulted = None;
        let _ = self.ctrl_tx.push(ControlMsg::Reset { slot_id, slot_gen: slot.gen });
        if let Some(t) = &self.thread {
            t.thread().unpark();
        }
    }

    /// Drain all available results from the worker ring on the audio callback thread (non-blocking).
    fn drain_results(&mut self) {
        while let Ok(res) = self.res_rx.pop() {
            if let Some(slot) = self.slots.get_mut(res.slot_id as usize) {
                if res.slot_gen != slot.gen {
                    self.stats.stale_discarded += 1;
                } else {
                    slot.store_result(res);
                }
            }
        }
    }

    /// Process one audio block on the audio callback thread (zero alloc, zero lock, zero wait).
    ///
    /// If `low_latency_monitoring` is true, delayed slots are skipped cleanly (pass-through dry,
    /// 0 added delay).
    #[allow(clippy::too_many_arguments)]
    pub fn process_slot(
        &mut self,
        slot_id: u16,
        abs_sample_pos: u64,
        l: &mut [f32],
        r: &mut [f32],
        params: &[f32; MAX_PARAMS],
        meters: &mut [f32; MAX_METERS],
        low_latency_monitoring: bool,
    ) {
        if low_latency_monitoring {
            meters.fill(0.0);
            return;
        }
        let n = l.len().min(MAX_GUEST_FRAMES);
        self.drain_results();

        let slot = &mut self.slots[slot_id as usize];
        // 1. Push current dry input into the aligned dry delay line and obtain the delayed dry block.
        slot.dry.push_and_read(&l[..n], &r[..n], &mut self.dry_l[..n], &mut self.dry_r[..n]);

        // 2. Enqueue current block for the worker (non-blocking; drop on full ring).
        if slot.faulted.is_none() {
            let mut job = Job {
                slot_id,
                slot_gen: slot.gen,
                abs_sample_pos,
                frames: n as u16,
                l: [0.0; MAX_GUEST_FRAMES],
                r: [0.0; MAX_GUEST_FRAMES],
                params: *params,
            };
            job.l[..n].copy_from_slice(&l[..n]);
            job.r[..n].copy_from_slice(&r[..n]);
            if self.job_tx.push(job).is_ok() {
                self.stats.enqueued += 1;
                if let Some(t) = &self.thread {
                    t.thread().unpark();
                }
            } else {
                self.stats.enqueue_drops += 1;
            }
        }

        // 3. Look up the result for the delayed position `abs_sample_pos - delay_samples`.
        let delay = self.delay_samples as u64;
        if abs_sample_pos < delay {
            // Priming period: output aligned dry (zeros before stream start).
            l[..n].copy_from_slice(&self.dry_l[..n]);
            r[..n].copy_from_slice(&self.dry_r[..n]);
            meters.fill(0.0);
            return;
        }
        let target_pos = abs_sample_pos - delay;
        if let Some(res) = slot.take_exact(target_pos) {
            if let Some(code) = res.fault {
                slot.faulted = Some(code);
                self.stats.faults += 1;
                l[..n].copy_from_slice(&self.dry_l[..n]);
                r[..n].copy_from_slice(&self.dry_r[..n]);
                meters.fill(0.0);
            } else {
                self.stats.hits += 1;
                l[..n].copy_from_slice(&res.l[..n]);
                r[..n].copy_from_slice(&res.r[..n]);
                slot.last_meters = res.meters;
                *meters = res.meters;
            }
        } else {
            // Miss (worker did not finish in time or slot faulted): output aligned dry, NEVER wait.
            self.stats.misses += 1;
            l[..n].copy_from_slice(&self.dry_l[..n]);
            r[..n].copy_from_slice(&self.dry_r[..n]);
            *meters = slot.last_meters;
        }
    }
}

impl Drop for WasmiWorkerStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.ctrl_tx.push(ControlMsg::Shutdown);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
