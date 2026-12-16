//! Phase 1 DSP backend qualification harness.
//!
//! Compares direct in-callback Wasm execution (Wasmi eager fuel vs Wasmtime/Cranelift fuel and
//! epoch) against a prestarted Wasmi SPSC worker per stream at 256 / 512 / 1024 sample delays.
//!
//! Usage:
//!   cargo run --release -p wave-perf --example community_dsp -- [--secs 10] [--json report.json]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

use serde::Serialize;
use std::sync::atomic::AtomicU8;
use std::sync::Arc;
use wave_community_dsp::fixture::{
    infinite_loop_on_demand, invalid_output_on_demand, large_allowed_program, reference_gain_sat, trap_on_demand, MAX_GUEST_FRAMES,
    MAX_METERS, MAX_PARAMS,
};
use wave_community_dsp::{CommunityDspInstance, LiveCommunity};
use wave_community_dsp::{
    DirectDsp, EpochTicker, FaultCode, ProcessOutcome, StartupTimings, WasmiDirect, WasmtimeDirect, WasmtimeInterrupt, WorkerStats,
    DEFAULT_FUEL_PER_BLOCK,
};

// ---- Global counting allocator for audio-callback thread (alloc + dealloc) ----
static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTING.load(SeqCst) && ARMED.with(Cell::get) {
            ALLOC_COUNT.fetch_add(1, SeqCst);
        }
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if COUNTING.load(SeqCst) && ARMED.with(Cell::get) {
            ALLOC_COUNT.fetch_add(1, SeqCst);
        }
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if COUNTING.load(SeqCst) && ARMED.with(Cell::get) {
            DEALLOC_COUNT.fetch_add(1, SeqCst);
        }
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if COUNTING.load(SeqCst) && ARMED.with(Cell::get) {
            ALLOC_COUNT.fetch_add(1, SeqCst);
        }
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    ALLOC_COUNT.store(0, SeqCst);
    DEALLOC_COUNT.store(0, SeqCst);
    ARMED.with(|a| a.set(true));
    COUNTING.store(true, SeqCst);
    let r = f();
    COUNTING.store(false, SeqCst);
    ARMED.with(|a| a.set(false));
    (r, ALLOC_COUNT.load(SeqCst), DEALLOC_COUNT.load(SeqCst))
}

const SR: f32 = 48_000.0;
const BLOCK: usize = MAX_GUEST_FRAMES; // 128 frames -> 2.6667 ms period
const PERIOD_US: f64 = (BLOCK as f64 / SR as f64) * 1e6;
const INSTANCES: usize = 8;

#[derive(Serialize)]
struct LatencyStats {
    blocks: usize,
    p50_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_pct: f64,
    p99_pct: f64,
    max_pct: f64,
    late_blocks: usize,
    allocs: u64,
    deallocs: u64,
}

#[derive(Serialize)]
struct FaultPathReport {
    trap_us: f64,
    trap_allocs: u64,
    trap_deallocs: u64,
    trap_code: String,
    invalid_output_us: f64,
    invalid_output_allocs: u64,
    invalid_output_deallocs: u64,
    infinite_loop_us: f64,
    infinite_loop_allocs: u64,
    infinite_loop_deallocs: u64,
    infinite_loop_code: String,
    reset_allocs: u64,
    reset_deallocs: u64,
}

#[derive(Serialize)]
struct DirectReport {
    backend: String,
    ref_startup: StartupTimings,
    large_wasm_bytes: usize,
    large_startup: StartupTimings,
    large_block_p50_us: f64,
    eight_instances_ref: LatencyStats,
    faults: FaultPathReport,
}

#[derive(Serialize)]
struct EpochCheckReport {
    active_ticker_us: f64,
    active_ticker_code: String,
    stalled_ticker_note: String,
}

#[derive(Serialize)]
struct WorkerDelayReport {
    block_frames: usize,
    delay_samples: usize,
    callback: LatencyStats,
    stats: WorkerStats,
}

#[derive(Serialize)]
struct FullReport {
    sample_rate: f32,
    block_frames: usize,
    period_us: f64,
    instances: usize,
    duration_secs: f64,
    ref_fixture_sha256: String,
    ref_fixture_bytes: usize,
    large_fixture_sha256: String,
    wasmi_direct: DirectReport,
    wasmtime_fuel: DirectReport,
    wasmtime_epoch: EpochCheckReport,
    wasmi_worker: Vec<WorkerDelayReport>,
}

fn summarize(mut times_us: Vec<f64>, allocs: u64, deallocs: u64) -> LatencyStats {
    times_us.sort_by(f64::total_cmp);
    let n = times_us.len().max(1);
    let p50_us = times_us[n / 2];
    let p99_us = times_us[(n * 99) / 100];
    let max_us = *times_us.last().unwrap_or(&0.0);
    let mean_us = times_us.iter().sum::<f64>() / n as f64;
    let late_blocks = times_us.iter().filter(|&&t| t > PERIOD_US).count();
    LatencyStats {
        blocks: times_us.len(),
        p50_us,
        p99_us,
        max_us,
        mean_pct: (mean_us / PERIOD_US) * 100.0,
        p99_pct: (p99_us / PERIOD_US) * 100.0,
        max_pct: (max_us / PERIOD_US) * 100.0,
        late_blocks,
        allocs,
        deallocs,
    }
}

fn fill_sine(l: &mut [f32], r: &mut [f32], block_idx: usize) {
    for i in 0..l.len() {
        let t = (block_idx * BLOCK + i) as f32 / SR;
        l[i] = (t * 440.0 * std::f32::consts::TAU).sin() * 0.6;
        r[i] = (t * 554.37 * std::f32::consts::TAU).sin() * 0.6;
    }
}

fn bench_direct<D: DirectDsp>(name: &str, make: impl Fn(&[u8]) -> (D, StartupTimings), secs: f64) -> DirectReport {
    let fx_ref = reference_gain_sat();
    let fx_large = large_allowed_program();
    let fx_trap = trap_on_demand();
    let fx_inv = invalid_output_on_demand();
    let fx_inf = infinite_loop_on_demand();

    // 1. Create 8 instances off-callback.
    let mut instances = Vec::with_capacity(INSTANCES);
    let mut ref_startup = StartupTimings { compile_us: 0.0, instantiate_us: 0.0, prepare_us: 0.0 };
    for i in 0..INSTANCES {
        let (dsp, st) = make(&fx_ref.bytes);
        if i == 0 {
            ref_startup = st;
        }
        instances.push(dsp);
    }

    let params = [0.65, 0.8, 0.5, 0.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut l = [0.0f32; BLOCK];
    let mut r = [0.0f32; BLOCK];
    let mut meters = [0.0f32; MAX_METERS];

    // Warm up off measurement (first use).
    for blk in 0..32 {
        fill_sine(&mut l, &mut r, blk);
        for dsp in &mut instances {
            assert_eq!(dsp.process(&mut l, &mut r, &params, &mut meters), ProcessOutcome::Ok);
        }
    }

    // Exercise reset allocation check.
    let (_, reset_allocs, reset_deallocs) = measure_allocs(|| {
        for dsp in &mut instances {
            dsp.reset();
        }
    });

    // 2. Sustained 8-instance throughput run (equivalent to `secs` of 48 kHz / 128-frame audio).
    let total_blocks = ((secs * SR as f64) / BLOCK as f64).round() as usize;
    let mut times_us = Vec::with_capacity(total_blocks);
    let mut total_allocs = 0u64;
    let mut total_deallocs = 0u64;

    for blk in 0..total_blocks {
        fill_sine(&mut l, &mut r, blk);
        let (elapsed_us, a, d) = measure_allocs(|| {
            let t0 = Instant::now();
            for dsp in &mut instances {
                let _ = dsp.process(&mut l, &mut r, &params, &mut meters);
            }
            t0.elapsed().as_secs_f64() * 1e6
        });
        times_us.push(elapsed_us);
        total_allocs += a;
        total_deallocs += d;
    }
    let eight_instances_ref = summarize(times_us, total_allocs, total_deallocs);

    // 3. Large allowed program (~200+ KiB Wasm).
    let (mut large_dsp, large_startup) = make(&fx_large.bytes);
    fill_sine(&mut l, &mut r, 0);
    let _ = large_dsp.process(&mut l, &mut r, &params, &mut meters);
    let mut large_times = Vec::with_capacity(200);
    for blk in 0..200 {
        fill_sine(&mut l, &mut r, blk);
        let t0 = Instant::now();
        let _ = large_dsp.process(&mut l, &mut r, &params, &mut meters);
        large_times.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    large_times.sort_by(f64::total_cmp);
    let large_block_p50_us = large_times[large_times.len() / 2];

    // 4. Fault paths (first trap, invalid output, infinite loop).
    let mut fault_params = [0.0f32; MAX_PARAMS];
    fault_params[0] = 1.0;

    let (mut trap_dsp, _) = make(&fx_trap.bytes);
    fill_sine(&mut l, &mut r, 0);
    // Warm up non-trapping path first.
    let _ = trap_dsp.process(&mut l, &mut r, &[0.0; MAX_PARAMS], &mut meters);
    let ((trap_out, trap_us), trap_allocs, trap_deallocs) = measure_allocs(|| {
        let t0 = Instant::now();
        let out = trap_dsp.process(&mut l, &mut r, &fault_params, &mut meters);
        (out, t0.elapsed().as_secs_f64() * 1e6)
    });

    let (mut inv_dsp, _) = make(&fx_inv.bytes);
    let _ = inv_dsp.process(&mut l, &mut r, &[0.0; MAX_PARAMS], &mut meters);
    let ((_, invalid_output_us), invalid_output_allocs, invalid_output_deallocs) = measure_allocs(|| {
        let t0 = Instant::now();
        let out = inv_dsp.process(&mut l, &mut r, &fault_params, &mut meters);
        assert_eq!(out, ProcessOutcome::Fault(FaultCode::InvalidOutput));
        (out, t0.elapsed().as_secs_f64() * 1e6)
    });

    let (mut inf_dsp, _) = make(&fx_inf.bytes);
    let _ = inf_dsp.process(&mut l, &mut r, &[0.0; MAX_PARAMS], &mut meters);
    let ((inf_out, infinite_loop_us), infinite_loop_allocs, infinite_loop_deallocs) = measure_allocs(|| {
        let t0 = Instant::now();
        let out = inf_dsp.process(&mut l, &mut r, &fault_params, &mut meters);
        (out, t0.elapsed().as_secs_f64() * 1e6)
    });

    DirectReport {
        backend: name.into(),
        ref_startup,
        large_wasm_bytes: fx_large.bytes.len(),
        large_startup,
        large_block_p50_us,
        eight_instances_ref,
        faults: FaultPathReport {
            trap_us,
            trap_allocs,
            trap_deallocs,
            trap_code: format!("{trap_out:?}"),
            invalid_output_us,
            invalid_output_allocs,
            invalid_output_deallocs,
            infinite_loop_us,
            infinite_loop_allocs,
            infinite_loop_deallocs,
            infinite_loop_code: format!("{inf_out:?}"),
            reset_allocs,
            reset_deallocs,
        },
    }
}

fn bench_wasmtime_epoch() -> EpochCheckReport {
    let fx_inf = infinite_loop_on_demand();
    let (mut dsp, _) = WasmtimeDirect::compile_and_instantiate(&fx_inf.bytes, SR, BLOCK, WasmtimeInterrupt::Epoch { deadline_ticks: 1 })
        .expect("wasmtime epoch");

    let ticker = EpochTicker::start(dsp.engine().clone(), Duration::from_millis(1));
    let mut l = [0.0f32; BLOCK];
    let mut r = [0.0f32; BLOCK];
    let mut meters = [0.0f32; MAX_METERS];
    let mut fault_params = [0.0f32; MAX_PARAMS];
    fault_params[0] = 1.0;

    let t0 = Instant::now();
    let out = dsp.process(&mut l, &mut r, &fault_params, &mut meters);
    let active_ticker_us = t0.elapsed().as_secs_f64() * 1e6;

    // Stalled ticker test: pause ticker for 15 ms, then unpause from a helper thread to prove
    // epoch interruption cannot bound guest work while the ticker is stalled!
    dsp.clear_fault();
    ticker.set_paused(true);
    let eng_unblock = dsp.engine().clone();
    let unblocker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(15));
        eng_unblock.increment_epoch();
    });
    let t_stall = Instant::now();
    let out_stall = dsp.process(&mut l, &mut r, &fault_params, &mut meters);
    let stall_ms = t_stall.elapsed().as_secs_f64() * 1e3;
    let _ = unblocker.join();
    drop(ticker);

    EpochCheckReport {
        active_ticker_us,
        active_ticker_code: format!("{out:?}"),
        stalled_ticker_note: format!(
            "Blocked for {stall_ms:.2} ms until external epoch resumed ({out_stall:?}); fails ticker-independent finite work bound"
        ),
    }
}

fn bench_wasmi_worker(block: usize, secs: f64) -> WorkerDelayReport {
    let fx_ref = reference_gain_sat();
    let param_defaults: Vec<(String, f32)> = ["drive", "mix", "out", "tone"].iter().map(|k| (k.to_string(), 0.5)).collect();
    let mut lanes: Vec<LiveCommunity> = (0..INSTANCES)
        .map(|_| {
            let inst = CommunityDspInstance::from_wasm(&fx_ref.bytes, &param_defaults, &[(0.0, 1.0); 5], 0, SR, block)
                .expect("wasmi worker instance");
            let mut lane = LiveCommunity::start(inst, 4, block, Arc::new(AtomicU8::new(0))).expect("worker");
            for (i, v) in [0.65, 0.8, 0.5, 0.7].into_iter().enumerate() {
                lane.set_param_index(i, v);
            }
            lane
        })
        .collect();
    let delay_samples = lanes[0].delay_samples();

    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];

    // Paced at real 48 kHz / `block`-frame periods so worker turnaround is realistic.
    let total_blocks = ((secs * SR as f64) / block as f64).round() as usize;
    let period = Duration::from_secs_f64(block as f64 / SR as f64);
    let mut times_us = Vec::with_capacity(total_blocks);
    let mut total_allocs = 0u64;
    let mut total_deallocs = 0u64;
    let mut next_tick = Instant::now();

    for blk in 0..total_blocks {
        for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
            let t = (blk * block + i) as f32 / SR;
            *a = (t * 220.0 * std::f32::consts::TAU).sin() * 0.5;
            *b = (t * 330.0 * std::f32::consts::TAU).sin() * 0.5;
        }
        let (elapsed_us, a, d) = measure_allocs(|| {
            let t0 = Instant::now();
            for lane in lanes.iter_mut() {
                lane.process(&mut l, &mut r);
            }
            t0.elapsed().as_secs_f64() * 1e6
        });
        times_us.push(elapsed_us);
        total_allocs += a;
        total_deallocs += d;

        next_tick += period;
        let now = Instant::now();
        if next_tick > now {
            let rem = next_tick - now;
            if rem > Duration::from_micros(300) {
                std::thread::sleep(rem - Duration::from_micros(200));
            }
            while Instant::now() < next_tick {
                std::hint::spin_loop();
            }
        } else {
            next_tick = now;
        }
    }

    let mut stats = WorkerStats::default();
    for lane in &lanes {
        let s = lane.stats();
        stats.enqueued += s.enqueued;
        stats.enqueue_drops += s.enqueue_drops;
        stats.hits += s.hits;
        stats.missed_samples += s.missed_samples;
        stats.stale_discarded += s.stale_discarded;
        stats.faults += s.faults;
    }
    WorkerDelayReport { block_frames: block, delay_samples, callback: summarize(times_us, total_allocs, total_deallocs), stats }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut secs: f64 = 5.0;
    let mut json_out: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--secs" => {
                secs = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
                i += 2;
            }
            "--json" => {
                json_out = args.get(i + 1).cloned();
                i += 2;
            }
            _ => i += 1,
        }
    }

    let fx_ref = reference_gain_sat();
    let fx_large = large_allowed_program();
    println!("=== Synkopa Phase 1 Community DSP Qualification ===");
    println!("Sample rate: {SR} Hz | Block: {BLOCK} frames | Period: {PERIOD_US:.1} us | Instances: {INSTANCES} | Duration: {secs:.1} s");
    println!("Ref fixture:   {} bytes | sha256={}", fx_ref.bytes.len(), fx_ref.sha256);
    println!("Large fixture: {} bytes | sha256={}", fx_large.bytes.len(), fx_large.sha256);

    let wasmi_direct = bench_direct(
        "wasmi-2.0.6-eager-fuel",
        |bytes| WasmiDirect::compile_and_instantiate(bytes, SR, BLOCK, DEFAULT_FUEL_PER_BLOCK).expect("wasmi init"),
        secs,
    );

    let wasmtime_fuel = bench_direct(
        "wasmtime-41.0.4-cranelift-fuel",
        |bytes| {
            WasmtimeDirect::compile_and_instantiate(bytes, SR, BLOCK, WasmtimeInterrupt::Fuel(DEFAULT_FUEL_PER_BLOCK))
                .expect("wasmtime fuel init")
        },
        secs,
    );

    let wasmtime_epoch = bench_wasmtime_epoch();

    let mut wasmi_worker = Vec::new();
    for block in [128usize, 256, 512] {
        wasmi_worker.push(bench_wasmi_worker(block, secs.min(5.0)));
    }

    for r in [&wasmi_direct, &wasmtime_fuel] {
        println!("\n--- {} ---", r.backend);
        println!(
            "  Startup (ref):   compile={:.1} us, inst={:.1} us, prep={:.1} us",
            r.ref_startup.compile_us, r.ref_startup.instantiate_us, r.ref_startup.prepare_us
        );
        println!(
            "  Startup (large): compile={:.1} us, inst={:.1} us, p50={:.1} us",
            r.large_startup.compile_us, r.large_startup.instantiate_us, r.large_block_p50_us
        );
        let s = &r.eight_instances_ref;
        println!(
            "  8x Ref ({} blks): p50={:.1} us ({:.2}%), p99={:.1} us ({:.2}%), max={:.1} us ({:.2}%), late={}, allocs={}, deallocs={}",
            s.blocks, s.p50_us, s.mean_pct, s.p99_us, s.p99_pct, s.max_us, s.max_pct, s.late_blocks, s.allocs, s.deallocs
        );
        let f = &r.faults;
        println!(
            "  Faults: trap={:.1} us (a={} d={}) [{}], invalid={:.1} us (a={} d={}), loop={:.1} us (a={} d={}) [{}], reset(a={} d={})",
            f.trap_us,
            f.trap_allocs,
            f.trap_deallocs,
            f.trap_code,
            f.invalid_output_us,
            f.invalid_output_allocs,
            f.invalid_output_deallocs,
            f.infinite_loop_us,
            f.infinite_loop_allocs,
            f.infinite_loop_deallocs,
            f.infinite_loop_code,
            f.reset_allocs,
            f.reset_deallocs
        );
    }

    println!("\n--- wasmtime-41.0.4-cranelift-epoch ---");
    println!("  Active ticker: {:.1} us [{}]", wasmtime_epoch.active_ticker_us, wasmtime_epoch.active_ticker_code);
    println!("  Stalled ticker: {}", wasmtime_epoch.stalled_ticker_note);

    println!("\n--- wasmi-2.0.6 live worker per instance (paced 8 instances) ---");
    for w in &wasmi_worker {
        let s = &w.callback;
        let st = &w.stats;
        println!(
            "  block={:4} delay={:4} smp: cb p50={:.1} us, p99={:.1} us, max={:.1} us, late={}, a={}, d={} | hits={}, missed samples={}, drops={}, stale={}, faults={}",
            w.block_frames, w.delay_samples, s.p50_us, s.p99_us, s.max_us, s.late_blocks, s.allocs, s.deallocs,
            st.hits, st.missed_samples, st.enqueue_drops, st.stale_discarded, st.faults
        );
    }

    let report = FullReport {
        sample_rate: SR,
        block_frames: BLOCK,
        period_us: PERIOD_US,
        instances: INSTANCES,
        duration_secs: secs,
        ref_fixture_sha256: fx_ref.sha256,
        ref_fixture_bytes: fx_ref.bytes.len(),
        large_fixture_sha256: fx_large.sha256,
        wasmi_direct,
        wasmtime_fuel,
        wasmtime_epoch,
        wasmi_worker,
    };

    if let Some(path) = json_out {
        std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap()).expect("write json");
        println!("\nWrote JSON report to {path}");
    }
}
