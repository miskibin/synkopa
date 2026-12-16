//! Direct in-callback Wasm DSP backends for Phase 1 qualification:
//! - [`WasmiDirect`]: pinned eager Wasmi interpreter with fuel metering.
//! - [`WasmtimeDirect`]: locally compiled Wasmtime/Cranelift with fuel or epoch interruption.
//!
//! Both backends compile, allocate, initialize, and warm off-callback. The hot path
//! (`process`) copies stereo audio and parameters into preallocated linear memory,
//! invokes the typed `process(frames)` export, validates finite outputs, and latches
//! aligned dry on any fault (trap, fuel exhaustion, epoch expiry, or non-finite output).

#[cfg(feature = "bench-wasmtime")]
use std::time::Duration;
use std::time::Instant;

use crate::fixture::{IN_L_OFF, IN_R_OFF, MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS, METERS_OFF, OUT_L_OFF, OUT_R_OFF, PARAMS_OFF};

/// Default per-block fuel budget (covers 128 frames of complex DSP while bounding infinite loops
/// well inside a 2.667 ms callback period at 48 kHz / 128 frames).
pub const DEFAULT_FUEL_PER_BLOCK: u64 = 250_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum FaultCode {
    Trap,
    FuelExhausted,
    EpochExpired,
    InvalidOutput,
    InvalidFrames,
    RuntimeError,
}

impl FaultCode {
    /// Non-zero code for an atomic flag shared with the UI side (0 = no fault).
    pub fn as_u8(self) -> u8 {
        match self {
            FaultCode::Trap => 1,
            FaultCode::FuelExhausted => 2,
            FaultCode::EpochExpired => 3,
            FaultCode::InvalidOutput => 4,
            FaultCode::InvalidFrames => 5,
            FaultCode::RuntimeError => 6,
        }
    }

    /// The code [`FaultCode::as_u8`] gave, `None` for 0 or an unknown value.
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => FaultCode::Trap,
            2 => FaultCode::FuelExhausted,
            3 => FaultCode::EpochExpired,
            4 => FaultCode::InvalidOutput,
            5 => FaultCode::InvalidFrames,
            6 => FaultCode::RuntimeError,
            _ => return None,
        })
    }

    /// What happened, in words for the effect slot's error line.
    pub fn describe(self) -> &'static str {
        match self {
            FaultCode::Trap => "its code crashed (a WebAssembly trap)",
            FaultCode::FuelExhausted | FaultCode::EpochExpired => "it took too long to process a block",
            FaultCode::InvalidOutput => "it produced invalid audio (NaN or infinity)",
            FaultCode::InvalidFrames => "it was given a block it cannot process",
            FaultCode::RuntimeError => "it returned an error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessOutcome {
    Ok,
    Fault(FaultCode),
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct StartupTimings {
    pub compile_us: f64,
    pub instantiate_us: f64,
    pub prepare_us: f64,
}

#[cfg(feature = "bench-wasmtime")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmtimeInterrupt {
    Fuel(u64),
    Epoch { deadline_ticks: u64 },
}

/// Copy `src` floats into little-endian bytes at `offset` in linear memory without allocation.
#[inline]
fn write_f32_slice(mem: &mut [u8], offset: usize, src: &[f32]) {
    let dst = &mut mem[offset..offset + src.len() * 4];
    for (chunk, &v) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.iter()) {
        *chunk = v.to_le_bytes();
    }
}

/// Read little-endian floats from `offset` in linear memory into `dst`, returning `false` if any
/// sample is non-finite (NaN or +/-Inf).
#[inline]
fn read_f32_slice_checked(mem: &[u8], offset: usize, dst: &mut [f32]) -> bool {
    let src = &mem[offset..offset + dst.len() * 4];
    let mut all_finite = true;
    for (chunk, out) in src.as_chunks::<4>().0.iter().zip(dst.iter_mut()) {
        let v = f32::from_le_bytes(*chunk);
        if !v.is_finite() {
            all_finite = false;
        }
        *out = v;
    }
    all_finite
}

#[inline]
fn read_meters_sanitized(mem: &[u8], offset: usize, dst: &mut [f32; MAX_METERS]) {
    let src = &mem[offset..offset + MAX_METERS * 4];
    for (chunk, out) in src.as_chunks::<4>().0.iter().zip(dst.iter_mut()) {
        let v = f32::from_le_bytes(*chunk);
        *out = if v.is_finite() { v } else { 0.0 };
    }
}

/// Common interface implemented by direct Wasm DSP instances.
pub trait DirectDsp: Send {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) -> Result<(), String>;
    fn reset(&mut self);
    fn clear_fault(&mut self);
    fn fault(&self) -> Option<FaultCode>;
    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &[f32; MAX_PARAMS], meters: &mut [f32; MAX_METERS]) -> ProcessOutcome;
}

// ============================================================================
// Wasmi (pinned eager interpreter, fuel-metered)
// ============================================================================

pub struct WasmiDirect {
    store: wasmi::Store<()>,
    memory: wasmi::Memory,
    fn_prepare: wasmi::TypedFunc<(f32, i32), i32>,
    fn_reset: wasmi::TypedFunc<(), ()>,
    fn_process: wasmi::TypedFunc<i32, i32>,
    fuel_per_block: u64,
    faulted: Option<FaultCode>,
    scratch_l: [f32; MAX_GUEST_FRAMES],
    scratch_r: [f32; MAX_GUEST_FRAMES],
}

impl WasmiDirect {
    pub fn compile_and_instantiate(
        wasm_bytes: &[u8],
        sample_rate: f32,
        max_block: usize,
        fuel_per_block: u64,
    ) -> Result<(Self, StartupTimings), String> {
        let mut cfg = wasmi::Config::default();
        cfg.consume_fuel(true);
        cfg.compilation_mode(wasmi::CompilationMode::Eager);
        let engine = wasmi::Engine::new(&cfg);

        let t0 = Instant::now();
        let module = wasmi::Module::new(&engine, wasm_bytes).map_err(|e| format!("wasmi compile: {e}"))?;
        let compile_us = t0.elapsed().as_secs_f64() * 1e6;

        let t1 = Instant::now();
        let mut store = wasmi::Store::new(&engine, ());
        store.set_fuel(fuel_per_block).map_err(|e| format!("wasmi fuel: {e}"))?;
        let linker = <wasmi::Linker<()>>::new(&engine);
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| format!("wasmi instantiate: {e}"))?;
        let memory = instance.get_memory(&store, "memory").ok_or("missing memory export")?;
        if memory.data(&store).len() < 0x1000 {
            return Err("linear memory too small".into());
        }
        let fn_prepare = instance.get_typed_func::<(f32, i32), i32>(&store, "prepare").map_err(|e| format!("missing prepare: {e}"))?;
        let fn_reset = instance.get_typed_func::<(), ()>(&store, "reset").map_err(|e| format!("missing reset: {e}"))?;
        let fn_process = instance.get_typed_func::<i32, i32>(&store, "process").map_err(|e| format!("missing process: {e}"))?;
        let instantiate_us = t1.elapsed().as_secs_f64() * 1e6;

        let mut dsp = Self {
            store,
            memory,
            fn_prepare,
            fn_reset,
            fn_process,
            fuel_per_block,
            faulted: None,
            scratch_l: [0.0; MAX_GUEST_FRAMES],
            scratch_r: [0.0; MAX_GUEST_FRAMES],
        };

        let t2 = Instant::now();
        dsp.prepare(sample_rate, max_block)?;
        let prepare_us = t2.elapsed().as_secs_f64() * 1e6;

        Ok((dsp, StartupTimings { compile_us, instantiate_us, prepare_us }))
    }
}

impl DirectDsp for WasmiDirect {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) -> Result<(), String> {
        self.store.set_fuel(self.fuel_per_block).map_err(|e| e.to_string())?;
        let rc = self
            .fn_prepare
            .call(&mut self.store, (sample_rate, max_block.min(MAX_GUEST_FRAMES) as i32))
            .map_err(|e| format!("wasmi prepare trap: {e}"))?;
        if rc != 0 {
            return Err(format!("wasmi prepare returned {rc}"));
        }
        Ok(())
    }

    fn reset(&mut self) {
        let _ = self.store.set_fuel(self.fuel_per_block);
        let _ = self.fn_reset.call(&mut self.store, ());
    }

    fn clear_fault(&mut self) {
        self.faulted = None;
    }

    fn fault(&self) -> Option<FaultCode> {
        self.faulted
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &[f32; MAX_PARAMS], meters: &mut [f32; MAX_METERS]) -> ProcessOutcome {
        if let Some(code) = self.faulted {
            meters.fill(0.0);
            return ProcessOutcome::Fault(code);
        }
        let n = l.len();
        if n == 0 || n != r.len() || n > MAX_GUEST_FRAMES {
            self.faulted = Some(FaultCode::InvalidFrames);
            meters.fill(0.0);
            return ProcessOutcome::Fault(FaultCode::InvalidFrames);
        }
        crate::worker::note_guest_call();

        // Set fuel budget before entering guest.
        if self.store.set_fuel(self.fuel_per_block).is_err() {
            self.faulted = Some(FaultCode::RuntimeError);
            meters.fill(0.0);
            return ProcessOutcome::Fault(FaultCode::RuntimeError);
        }

        // Write inputs & params into linear memory.
        {
            let mem = self.memory.data_mut(&mut self.store);
            write_f32_slice(mem, IN_L_OFF, l);
            write_f32_slice(mem, IN_R_OFF, r);
            write_f32_slice(mem, PARAMS_OFF, params);
            // Zero meters region before call.
            mem[METERS_OFF..METERS_OFF + MAX_METERS * 4].fill(0);
        }

        match self.fn_process.call(&mut self.store, n as i32) {
            Ok(0) => {
                let mem = self.memory.data(&self.store);
                let ok_l = read_f32_slice_checked(mem, OUT_L_OFF, &mut self.scratch_l[..n]);
                let ok_r = read_f32_slice_checked(mem, OUT_R_OFF, &mut self.scratch_r[..n]);
                if !ok_l || !ok_r {
                    // Latch aligned dry: leave l/r untouched.
                    self.faulted = Some(FaultCode::InvalidOutput);
                    meters.fill(0.0);
                    return ProcessOutcome::Fault(FaultCode::InvalidOutput);
                }
                l.copy_from_slice(&self.scratch_l[..n]);
                r.copy_from_slice(&self.scratch_r[..n]);
                read_meters_sanitized(mem, METERS_OFF, meters);
                ProcessOutcome::Ok
            }
            Ok(_) => {
                self.faulted = Some(FaultCode::RuntimeError);
                meters.fill(0.0);
                ProcessOutcome::Fault(FaultCode::RuntimeError)
            }
            Err(err) => {
                let code = match err.as_trap_code() {
                    Some(wasmi::TrapCode::OutOfFuel) => FaultCode::FuelExhausted,
                    Some(_) => FaultCode::Trap,
                    None => FaultCode::RuntimeError,
                };
                self.faulted = Some(code);
                meters.fill(0.0);
                ProcessOutcome::Fault(code)
            }
        }
    }
}

// ============================================================================
// Wasmtime / Cranelift (locally compiled, fuel or epoch interruption)
// ============================================================================

#[cfg(feature = "bench-wasmtime")]
mod wt_impl {
    use super::*;

    pub struct WasmtimeDirect {
        engine: wasmtime::Engine,
        store: wasmtime::Store<()>,
        memory: wasmtime::Memory,
        fn_prepare: wasmtime::TypedFunc<(f32, i32), i32>,
        fn_reset: wasmtime::TypedFunc<(), ()>,
        fn_process: wasmtime::TypedFunc<i32, i32>,
        interrupt: WasmtimeInterrupt,
        faulted: Option<FaultCode>,
        scratch_l: [f32; MAX_GUEST_FRAMES],
        scratch_r: [f32; MAX_GUEST_FRAMES],
    }

    impl WasmtimeDirect {
        pub fn compile_and_instantiate(
            wasm_bytes: &[u8],
            sample_rate: f32,
            max_block: usize,
            interrupt: WasmtimeInterrupt,
        ) -> Result<(Self, StartupTimings), String> {
            let mut cfg = wasmtime::Config::new();
            cfg.cranelift_opt_level(wasmtime::OptLevel::Speed);
            match interrupt {
                WasmtimeInterrupt::Fuel(_) => {
                    cfg.consume_fuel(true);
                }
                WasmtimeInterrupt::Epoch { .. } => {
                    cfg.epoch_interruption(true);
                }
            }
            let engine = wasmtime::Engine::new(&cfg).map_err(|e| format!("wasmtime engine: {e}"))?;

            let t0 = Instant::now();
            let module = wasmtime::Module::new(&engine, wasm_bytes).map_err(|e| format!("wasmtime compile: {e}"))?;
            let compile_us = t0.elapsed().as_secs_f64() * 1e6;

            let t1 = Instant::now();
            let mut store = wasmtime::Store::new(&engine, ());
            match interrupt {
                WasmtimeInterrupt::Fuel(f) => {
                    store.set_fuel(f).map_err(|e| format!("wasmtime set_fuel: {e}"))?;
                }
                WasmtimeInterrupt::Epoch { deadline_ticks } => {
                    store.set_epoch_deadline(deadline_ticks);
                }
            }
            let instance = wasmtime::Instance::new(&mut store, &module, &[]).map_err(|e| format!("wasmtime instantiate: {e}"))?;
            let memory = instance.get_memory(&mut store, "memory").ok_or("missing memory export")?;
            if memory.data(&store).len() < 0x1000 {
                return Err("linear memory too small".into());
            }
            let fn_prepare =
                instance.get_typed_func::<(f32, i32), i32>(&mut store, "prepare").map_err(|e| format!("missing prepare: {e}"))?;
            let fn_reset = instance.get_typed_func::<(), ()>(&mut store, "reset").map_err(|e| format!("missing reset: {e}"))?;
            let fn_process = instance.get_typed_func::<i32, i32>(&mut store, "process").map_err(|e| format!("missing process: {e}"))?;
            let instantiate_us = t1.elapsed().as_secs_f64() * 1e6;

            let mut dsp = Self {
                engine,
                store,
                memory,
                fn_prepare,
                fn_reset,
                fn_process,
                interrupt,
                faulted: None,
                scratch_l: [0.0; MAX_GUEST_FRAMES],
                scratch_r: [0.0; MAX_GUEST_FRAMES],
            };

            let t2 = Instant::now();
            dsp.prepare(sample_rate, max_block)?;
            let prepare_us = t2.elapsed().as_secs_f64() * 1e6;

            Ok((dsp, StartupTimings { compile_us, instantiate_us, prepare_us }))
        }

        pub fn engine(&self) -> &wasmtime::Engine {
            &self.engine
        }

        fn arm_interrupt(&mut self) -> Result<(), FaultCode> {
            match self.interrupt {
                WasmtimeInterrupt::Fuel(f) => self.store.set_fuel(f).map_err(|_| FaultCode::RuntimeError),
                WasmtimeInterrupt::Epoch { deadline_ticks } => {
                    self.store.set_epoch_deadline(deadline_ticks);
                    Ok(())
                }
            }
        }
    }

    impl DirectDsp for WasmtimeDirect {
        fn prepare(&mut self, sample_rate: f32, max_block: usize) -> Result<(), String> {
            self.arm_interrupt().map_err(|e| format!("{e:?}"))?;
            let rc = self
                .fn_prepare
                .call(&mut self.store, (sample_rate, max_block.min(MAX_GUEST_FRAMES) as i32))
                .map_err(|e| format!("wasmtime prepare trap: {e}"))?;
            if rc != 0 {
                return Err(format!("wasmtime prepare returned {rc}"));
            }
            Ok(())
        }

        fn reset(&mut self) {
            let _ = self.arm_interrupt();
            let _ = self.fn_reset.call(&mut self.store, ());
        }

        fn clear_fault(&mut self) {
            self.faulted = None;
        }

        fn fault(&self) -> Option<FaultCode> {
            self.faulted
        }

        fn process(&mut self, l: &mut [f32], r: &mut [f32], params: &[f32; MAX_PARAMS], meters: &mut [f32; MAX_METERS]) -> ProcessOutcome {
            if let Some(code) = self.faulted {
                meters.fill(0.0);
                return ProcessOutcome::Fault(code);
            }
            let n = l.len();
            if n == 0 || n != r.len() || n > MAX_GUEST_FRAMES {
                self.faulted = Some(FaultCode::InvalidFrames);
                meters.fill(0.0);
                return ProcessOutcome::Fault(FaultCode::InvalidFrames);
            }

            if let Err(code) = self.arm_interrupt() {
                self.faulted = Some(code);
                meters.fill(0.0);
                return ProcessOutcome::Fault(code);
            }

            {
                let mem = self.memory.data_mut(&mut self.store);
                write_f32_slice(mem, IN_L_OFF, l);
                write_f32_slice(mem, IN_R_OFF, r);
                write_f32_slice(mem, PARAMS_OFF, params);
                mem[METERS_OFF..METERS_OFF + MAX_METERS * 4].fill(0);
            }

            match self.fn_process.call(&mut self.store, n as i32) {
                Ok(0) => {
                    let mem = self.memory.data(&self.store);
                    let ok_l = read_f32_slice_checked(mem, OUT_L_OFF, &mut self.scratch_l[..n]);
                    let ok_r = read_f32_slice_checked(mem, OUT_R_OFF, &mut self.scratch_r[..n]);
                    if !ok_l || !ok_r {
                        self.faulted = Some(FaultCode::InvalidOutput);
                        meters.fill(0.0);
                        return ProcessOutcome::Fault(FaultCode::InvalidOutput);
                    }
                    l.copy_from_slice(&self.scratch_l[..n]);
                    r.copy_from_slice(&self.scratch_r[..n]);
                    read_meters_sanitized(mem, METERS_OFF, meters);
                    ProcessOutcome::Ok
                }
                Ok(_) => {
                    self.faulted = Some(FaultCode::RuntimeError);
                    meters.fill(0.0);
                    ProcessOutcome::Fault(FaultCode::RuntimeError)
                }
                Err(err) => {
                    let code = match err.downcast_ref::<wasmtime::Trap>() {
                        Some(wasmtime::Trap::OutOfFuel) => FaultCode::FuelExhausted,
                        Some(wasmtime::Trap::Interrupt) => FaultCode::EpochExpired,
                        Some(_) => FaultCode::Trap,
                        None => FaultCode::RuntimeError,
                    };
                    self.faulted = Some(code);
                    meters.fill(0.0);
                    ProcessOutcome::Fault(code)
                }
            }
        }
    }

    /// Spawn an external epoch ticker thread for Wasmtime epoch-interruption comparison.
    /// Returns a handle that stops the ticker when dropped, plus a pause flag to simulate a stalled ticker.
    pub struct EpochTicker {
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl EpochTicker {
        pub fn start(engine: wasmtime::Engine, interval: Duration) -> Self {
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let s = stop.clone();
            let p = paused.clone();
            let thread = std::thread::Builder::new()
                .name("wasmtime-epoch-ticker".into())
                .spawn(move || {
                    while !s.load(std::sync::atomic::Ordering::Relaxed) {
                        std::thread::sleep(interval);
                        if !p.load(std::sync::atomic::Ordering::Relaxed) {
                            engine.increment_epoch();
                        }
                    }
                })
                .expect("spawn epoch ticker");
            Self { stop, paused, thread: Some(thread) }
        }

        pub fn set_paused(&self, paused: bool) {
            self.paused.store(paused, std::sync::atomic::Ordering::Relaxed);
        }
    }

    impl Drop for EpochTicker {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(feature = "bench-wasmtime")]
pub use wt_impl::*;
