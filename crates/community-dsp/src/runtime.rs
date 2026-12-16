//! Production ABI v1 Wasmi DSP instance wrapper.
//!
//! Handles:
//! - Splitting arbitrary host blocks (> 128 frames, e.g. 512-frame offline render) into
//!   <= 128-frame guest calls without moving the host automation boundary.
//! - Clearing meters each block, clamping finite meter values to their declared `[min, max]`,
//!   substituting clamped zero for invalid readings, and zero-padding the 32-float engine wire.
//! - Latching aligned dry and recording a fixed [`FaultCode`] on invalid audio, traps, or fuel
//!   exhaustion.

use crate::direct::{DirectDsp, FaultCode, ProcessOutcome, WasmiDirect, DEFAULT_FUEL_PER_BLOCK};
use crate::fixture::{MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS};
use crate::package::VerifiedPackage;

/// Number of floats in Synkopa's `FxFrame.meters` wire (`wave_engine::processor::METERS`).
pub const ENGINE_METERS: usize = 32;

/// Synchronous ABI v1 Community DSP instance (used by offline/CLI render and inside the live
/// SPSC worker thread so desktop and CLI render bit-identically).
pub struct CommunityDspInstance {
    dsp: WasmiDirect,
    param_ids: Vec<String>,
    params: [f32; MAX_PARAMS],
    meter_ranges: Vec<(f32, f32)>,
    meters_wire: [f32; ENGINE_METERS],
    latency_samples: usize,
    sample_rate: f32,
}

impl CommunityDspInstance {
    pub fn from_package(pkg: &VerifiedPackage, sample_rate: f32, max_block: usize) -> Result<Self, String> {
        let (dsp, _) =
            WasmiDirect::compile_and_instantiate(&pkg.wasm_bytes, sample_rate, max_block.min(MAX_GUEST_FRAMES), DEFAULT_FUEL_PER_BLOCK)?;
        let mut params = [0.0f32; MAX_PARAMS];
        let mut param_ids = Vec::with_capacity(pkg.manifest.params.len());
        for (i, p) in pkg.manifest.params.iter().enumerate() {
            params[i] = p.default.clamp(0.0, 1.0) as f32;
            param_ids.push(p.id.clone());
        }
        let meter_ranges = pkg.manifest.meters.iter().map(|m| (m.min as f32, m.max as f32)).collect();
        Ok(Self {
            dsp,
            param_ids,
            params,
            meter_ranges,
            meters_wire: [0.0; ENGINE_METERS],
            latency_samples: pkg.manifest.latency_samples,
            sample_rate,
        })
    }

    pub fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        let _ = self.dsp.prepare(sample_rate, max_block.min(MAX_GUEST_FRAMES));
    }

    pub fn reset(&mut self) {
        self.dsp.reset();
        self.meters_wire.fill(0.0);
    }

    pub fn fault(&self) -> Option<FaultCode> {
        self.dsp.fault()
    }

    pub fn latency_samples(&self) -> usize {
        self.latency_samples
    }

    /// Update normalized parameter values by string ID (0.0..=1.0).
    pub fn set_param_by_id(&mut self, id: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        if let Some(idx) = self.param_ids.iter().position(|p| p == id) {
            self.params[idx] = value.clamp(0.0, 1.0);
        }
    }

    /// Update normalized parameter value by positional index.
    pub fn set_param_index(&mut self, idx: usize, value: f32) {
        if idx < self.param_ids.len() && value.is_finite() {
            self.params[idx] = value.clamp(0.0, 1.0);
        }
    }

    /// Process an arbitrary-length stereo block in place, splitting into <= 128-frame guest calls.
    pub fn process_block(&mut self, l: &mut [f32], r: &mut [f32]) -> ProcessOutcome {
        self.meters_wire.fill(0.0);
        let n = l.len().min(r.len());
        if n == 0 {
            return ProcessOutcome::Ok;
        }
        let mut raw_meters = [0.0f32; MAX_METERS];
        let mut pos = 0;
        while pos < n {
            let chunk = (n - pos).min(MAX_GUEST_FRAMES);
            match self.dsp.process(&mut l[pos..pos + chunk], &mut r[pos..pos + chunk], &self.params, &mut raw_meters) {
                ProcessOutcome::Ok => {}
                ProcessOutcome::Fault(code) => {
                    self.meters_wire.fill(0.0);
                    return ProcessOutcome::Fault(code);
                }
            }
            pos += chunk;
        }

        // Clamp finite meter readings to declared [min, max], substitute clamped 0.0 for invalid.
        for (i, &(min, max)) in self.meter_ranges.iter().enumerate() {
            let v = raw_meters[i];
            let clean = if v.is_finite() { v.clamp(min, max) } else { 0.0f32.clamp(min, max) };
            self.meters_wire[i] = clean;
        }
        ProcessOutcome::Ok
    }

    pub fn meters(&self, out: &mut [f32; ENGINE_METERS]) {
        *out = self.meters_wire;
    }
}
