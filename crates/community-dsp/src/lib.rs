//! Private Phase 1 DSP qualification crate for community Wasm effects.
//!
//! Compares direct in-callback Wasm execution (Wasmi eager interpreter vs locally compiled
//! Wasmtime/Cranelift with fuel and epoch interruption) against a prestarted SPSC Wasmi worker
//! per stream. No public ABI or plugin format is stabilized here.

pub mod direct;
pub mod fixture;
pub mod worker;

pub use direct::{
    DirectDsp, EpochTicker, FaultCode, ProcessOutcome, StartupTimings, WasmiDirect, WasmtimeDirect, WasmtimeInterrupt,
    DEFAULT_FUEL_PER_BLOCK,
};
pub use fixture::{WasmFixture, MAX_GUEST_FRAMES, MAX_METERS, MAX_PARAMS};
pub use worker::{WasmiWorkerStream, WorkerStats, MAX_WORKER_SLOTS};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasmi_and_wasmtime_produce_identical_reference_output() {
        let fx = fixture::reference_gain_sat();
        assert!(!fx.bytes.is_empty());

        let (mut wasmi, _) = WasmiDirect::compile_and_instantiate(&fx.bytes, 48000.0, 128, DEFAULT_FUEL_PER_BLOCK).unwrap();
        let (mut wt, _) =
            WasmtimeDirect::compile_and_instantiate(&fx.bytes, 48000.0, 128, WasmtimeInterrupt::Fuel(DEFAULT_FUEL_PER_BLOCK)).unwrap();

        let params = [0.6, 0.85, 0.5, 0.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut l1 = [0.0f32; 128];
        let mut r1 = [0.0f32; 128];
        for i in 0..128 {
            l1[i] = (i as f32 * 0.13).sin() * 0.75;
            r1[i] = (i as f32 * 0.17).cos() * 0.65;
        }
        let mut l2 = l1;
        let mut r2 = r1;
        let mut m1 = [0.0f32; MAX_METERS];
        let mut m2 = [0.0f32; MAX_METERS];

        assert_eq!(wasmi.process(&mut l1, &mut r1, &params, &mut m1), ProcessOutcome::Ok);
        assert_eq!(wt.process(&mut l2, &mut r2, &params, &mut m2), ProcessOutcome::Ok);

        for i in 0..128 {
            assert!((l1[i] - l2[i]).abs() < 1e-6, "L mismatch at {i}: {} vs {}", l1[i], l2[i]);
            assert!((r1[i] - r2[i]).abs() < 1e-6, "R mismatch at {i}: {} vs {}", r1[i], r2[i]);
        }
        for i in 0..5 {
            assert!((m1[i] - m2[i]).abs() < 1e-6, "meter {i} mismatch: {} vs {}", m1[i], m2[i]);
        }
        assert!(m1[0] > 0.5, "input peak meter should be populated");
        assert!(m1[1] > 0.1, "output peak meter should be populated");
    }

    #[test]
    fn fault_paths_latch_aligned_dry_on_both_backends() {
        let trap = fixture::trap_on_demand();
        let inv = fixture::invalid_output_on_demand();
        let inf = fixture::infinite_loop_on_demand();

        for (name, bytes, expected) in [
            ("trap", &trap.bytes, FaultCode::Trap),
            ("invalid", &inv.bytes, FaultCode::InvalidOutput),
            ("loop", &inf.bytes, FaultCode::FuelExhausted),
        ] {
            let (mut wasmi, _) = WasmiDirect::compile_and_instantiate(bytes, 48000.0, 128, 50_000).unwrap();
            let (mut wt, _) = WasmtimeDirect::compile_and_instantiate(bytes, 48000.0, 128, WasmtimeInterrupt::Fuel(50_000)).unwrap();

            let mut params = [0.0f32; MAX_PARAMS];
            params[0] = 1.0; // trigger fault
            let orig_l = [0.25f32; 128];
            let orig_r = [-0.5f32; 128];
            let mut l1 = orig_l;
            let mut r1 = orig_r;
            let mut l2 = orig_l;
            let mut r2 = orig_r;
            let mut m = [0.0f32; MAX_METERS];

            assert_eq!(wasmi.process(&mut l1, &mut r1, &params, &mut m), ProcessOutcome::Fault(expected), "wasmi {name}");
            assert_eq!(wt.process(&mut l2, &mut r2, &params, &mut m), ProcessOutcome::Fault(expected), "wasmtime {name}");
            // Aligned dry preserved:
            assert_eq!(l1, orig_l, "wasmi dry L {name}");
            assert_eq!(r1, orig_r, "wasmi dry R {name}");
            assert_eq!(l2, orig_l, "wasmtime dry L {name}");
            assert_eq!(r2, orig_r, "wasmtime dry R {name}");
        }
    }

    #[test]
    fn worker_stream_delivers_delayed_wet_and_monitoring_skips_delay() {
        let fx = fixture::reference_gain_sat();
        let (dsp, _) = WasmiDirect::compile_and_instantiate(&fx.bytes, 48000.0, 128, DEFAULT_FUEL_PER_BLOCK).unwrap();
        let mut stream = WasmiWorkerStream::new(512);
        stream.install_slot(0, Box::new(dsp));

        let params = [0.5, 1.0, 0.5, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut meters = [0.0f32; MAX_METERS];
        for blk in 0..16u64 {
            let mut l = [0.4f32; 128];
            let mut r = [-0.4f32; 128];
            stream.process_slot(0, blk * 128, &mut l, &mut r, &params, &mut meters, false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let st = stream.stats();
        assert!(st.hits >= 10, "expected hits after priming, got {st:?}");
        assert_eq!(st.faults, 0);

        // Low-latency monitoring passes dry untouched with 0 delay.
        let mut ml = [0.33f32; 128];
        let mut mr = [-0.22f32; 128];
        stream.process_slot(0, 16 * 128, &mut ml, &mut mr, &params, &mut meters, true);
        assert_eq!(ml, [0.33f32; 128]);
        assert_eq!(mr, [-0.22f32; 128]);
    }
}
