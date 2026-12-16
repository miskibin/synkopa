//! Production ABI v1 Wasmi DSP instance wrapper.
//!
//! Handles:
//! - Splitting arbitrary host blocks (> 128 frames, e.g. 512-frame offline render) into
//!   <= 128-frame guest calls without moving the host automation boundary.
//! - Clearing meters each block, clamping finite meter values to their declared `[min, max]`,
//!   substituting clamped zero for invalid readings, and zero-padding the 32-float engine wire.
//! - Latching aligned dry and recording a fixed [`FaultCode`] on invalid audio, traps, or fuel
//!   exhaustion. A fault anywhere in a host block leaves the *whole* block dry (earlier guest
//!   chunks of that block are restored from a preallocated copy of the input), so a fault never
//!   leaves a block half wet, half dry.

use crate::direct::{DirectDsp, FaultCode, ProcessOutcome, WasmiDirect, DEFAULT_FUEL_PER_BLOCK};
use crate::fixture::{MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS};
use crate::package::VerifiedPackage;

/// Number of floats in Synkopa's `FxFrame.meters` wire (`wave_engine::processor::METERS`).
pub const ENGINE_METERS: usize = 32;

/// Synchronous ABI v1 Community DSP instance (used by offline/CLI render and inside the live
/// SPSC worker thread so desktop and CLI render bit-identically).
///
/// It runs guest code: never call [`CommunityDspInstance::process_block`] on the audio
/// callback thread (live playback goes through [`crate::worker::LiveCommunity`]).
pub struct CommunityDspInstance {
    dsp: WasmiDirect,
    /// Copy of the block's input, so a fault restores the whole block dry (sized in `prepare`).
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    param_ids: Vec<String>,
    params: [f32; MAX_PARAMS],
    meter_ranges: Vec<(f32, f32)>,
    meters_wire: [f32; ENGINE_METERS],
    latency_samples: usize,
    sample_rate: f32,
}

impl CommunityDspInstance {
    pub fn from_package(pkg: &VerifiedPackage, sample_rate: f32, max_block: usize) -> Result<Self, String> {
        let params: Vec<(String, f32)> = pkg.manifest.params.iter().map(|p| (p.id.clone(), p.default as f32)).collect();
        let meter_ranges: Vec<(f32, f32)> = pkg.manifest.meters.iter().map(|m| (m.min as f32, m.max as f32)).collect();
        Self::from_wasm(&pkg.wasm_bytes, &params, &meter_ranges, pkg.manifest.latency_samples, sample_rate, max_block)
    }

    /// An instance of ABI v1 module `wasm` (already validated) with parameters `(id, default)`
    /// and meter ranges, as a package's manifest declares them.
    pub fn from_wasm(
        wasm: &[u8],
        param_defaults: &[(String, f32)],
        meter_ranges: &[(f32, f32)],
        latency_samples: usize,
        sample_rate: f32,
        max_block: usize,
    ) -> Result<Self, String> {
        let (dsp, _) = WasmiDirect::compile_and_instantiate(wasm, sample_rate, max_block.min(MAX_GUEST_FRAMES), DEFAULT_FUEL_PER_BLOCK)?;
        let mut params = [0.0f32; MAX_PARAMS];
        let mut param_ids = Vec::with_capacity(param_defaults.len().min(MAX_PARAMS));
        for (i, (id, default)) in param_defaults.iter().take(MAX_PARAMS).enumerate() {
            params[i] = default.clamp(0.0, 1.0);
            param_ids.push(id.clone());
        }
        let block = max_block.max(MAX_GUEST_FRAMES);
        Ok(Self {
            dsp,
            dry_l: vec![0.0; block],
            dry_r: vec![0.0; block],
            param_ids,
            params,
            meter_ranges: meter_ranges.iter().take(MAX_METERS).copied().collect(),
            meters_wire: [0.0; ENGINE_METERS],
            latency_samples,
            sample_rate,
        })
    }

    /// Allocates for blocks of at most `max_block` frames: off the audio thread.
    pub fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        let block = max_block.max(MAX_GUEST_FRAMES);
        if self.dry_l.len() < block {
            self.dry_l = vec![0.0; block];
            self.dry_r = vec![0.0; block];
        }
        let _ = self.dsp.prepare(sample_rate, max_block.min(MAX_GUEST_FRAMES));
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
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
    /// On a fault the whole block is left dry (as it came in) and the fault is latched.
    pub fn process_block(&mut self, l: &mut [f32], r: &mut [f32]) -> ProcessOutcome {
        self.meters_wire.fill(0.0);
        let n = l.len().min(r.len());
        if n == 0 {
            return ProcessOutcome::Ok;
        }
        // keep the dry block (up to the prepared size) for a fault part-way through it
        let kept = n.min(self.dry_l.len());
        self.dry_l[..kept].copy_from_slice(&l[..kept]);
        self.dry_r[..kept].copy_from_slice(&r[..kept]);
        let mut raw_meters = [0.0f32; MAX_METERS];
        let mut pos = 0;
        while pos < n {
            let chunk = (n - pos).min(MAX_GUEST_FRAMES);
            match self.dsp.process(&mut l[pos..pos + chunk], &mut r[pos..pos + chunk], &self.params, &mut raw_meters) {
                ProcessOutcome::Ok => {}
                ProcessOutcome::Fault(code) => {
                    // the chunks before this one were processed: put the dry input back
                    let back = pos.min(kept);
                    l[..back].copy_from_slice(&self.dry_l[..back]);
                    r[..back].copy_from_slice(&self.dry_r[..back]);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Passes audio through, doubled, and traps on its third call (a fault part-way through a
    /// 512-frame host block, i.e. in its third 128-frame guest chunk).
    fn traps_on_third_call() -> Vec<u8> {
        wat::parse_str(
            r#"(module (memory (export "memory") 1 1)
               (func (export "prepare") (param f32 i32) (result i32) (i32.store (i32.const 0x0F00) (i32.const 0)) (i32.const 0))
               (func (export "reset"))
               (func (export "process") (param $n i32) (result i32) (local $i i32)
                 (i32.store (i32.const 0x0F00) (i32.add (i32.load (i32.const 0x0F00)) (i32.const 1)))
                 (if (i32.ge_s (i32.load (i32.const 0x0F00)) (i32.const 3)) (then unreachable))
                 (block $d (loop $l
                   (br_if $d (i32.ge_s (local.get $i) (local.get $n)))
                   (f32.store (i32.add (i32.const 0x0500) (i32.shl (local.get $i) (i32.const 2)))
                     (f32.mul (f32.const 2) (f32.load (i32.add (i32.const 0x0100) (i32.shl (local.get $i) (i32.const 2))))))
                   (f32.store (i32.add (i32.const 0x0700) (i32.shl (local.get $i) (i32.const 2)))
                     (f32.mul (f32.const 2) (f32.load (i32.add (i32.const 0x0300) (i32.shl (local.get $i) (i32.const 2))))))
                   (local.set $i (i32.add (local.get $i) (i32.const 1)))
                   (br $l)))
                 (i32.const 0)))"#,
        )
        .unwrap()
    }

    #[test]
    fn a_fault_part_way_through_a_block_leaves_the_whole_block_dry() {
        let mut inst = CommunityDspInstance::from_wasm(&traps_on_third_call(), &[], &[], 0, 48_000.0, 512).unwrap();
        let dry_l: Vec<f32> = (0..512).map(|i| (i as f32 * 0.01).sin()).collect();
        let dry_r: Vec<f32> = (0..512).map(|i| (i as f32 * 0.02).cos()).collect();
        let (mut l, mut r) = (dry_l.clone(), dry_r.clone());
        assert_eq!(inst.process_block(&mut l, &mut r), ProcessOutcome::Fault(FaultCode::Trap));
        // chunks 0 and 1 were processed (doubled) before chunk 2 trapped: all of it is dry again
        assert_eq!(l, dry_l);
        assert_eq!(r, dry_r);
        assert_eq!(inst.fault(), Some(FaultCode::Trap));
        // and it stays latched dry
        let (mut l, mut r) = (dry_l.clone(), dry_r.clone());
        assert!(matches!(inst.process_block(&mut l, &mut r), ProcessOutcome::Fault(_)));
        assert_eq!(l, dry_l);
    }
}
