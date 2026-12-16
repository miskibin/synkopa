//! Pinned private Wasm DSP reference fixtures for Phase 1 qualification.
//!
//! All fixtures share the exact memory layout and export ABI:
//! - Linear memory `"memory"`: 1 page (64 KiB, fixed, no growth).
//! - Disjoint, 16-byte aligned buffers:
//!   - `IN_L_OFF  = 0x0100` (128 × f32 = 512 B)
//!   - `IN_R_OFF  = 0x0300` (128 × f32 = 512 B)
//!   - `OUT_L_OFF = 0x0500` (128 × f32 = 512 B)
//!   - `OUT_R_OFF = 0x0700` (128 × f32 = 512 B)
//!   - `PARAMS_OFF = 0x0900` (16 × f32 = 64 B)
//!   - `METERS_OFF = 0x0940` (8 × f32 = 32 B)
//!   - `STATE_OFF  = 0x0980` (internal state)
//! - Exports:
//!   - `prepare(sample_rate: f32, max_block: i32) -> i32`
//!   - `reset()`
//!   - `process(frames: i32) -> i32`

use sha2::{Digest, Sha256};

pub const MAX_GUEST_FRAMES: usize = 128;
pub const MAX_PARAMS: usize = 16;
pub const MAX_METERS: usize = 8;

pub const IN_L_OFF: usize = 0x0100;
pub const IN_R_OFF: usize = 0x0300;
pub const OUT_L_OFF: usize = 0x0500;
pub const OUT_R_OFF: usize = 0x0700;
pub const PARAMS_OFF: usize = 0x0900;
pub const METERS_OFF: usize = 0x0940;

#[derive(Clone, Debug)]
pub struct WasmFixture {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub sha256: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn compile_wat(name: &'static str, src: &str) -> WasmFixture {
    let bytes = wat::parse_str(src).unwrap_or_else(|e| panic!("fixture {name} WAT failed: {e}"));
    let sha256 = sha256_hex(&bytes);
    WasmFixture { name, bytes, sha256 }
}

/// Reference stereo Gain + Soft Saturation + One-Pole Tone effect.
///
/// Params:
/// - `params[0]`: drive (0..1 -> 1x..8x)
/// - `params[1]`: mix (0..1)
/// - `params[2]`: out_gain (0..1 -> 0..2x)
/// - `params[3]`: tone (0..1 -> low-pass coefficient 0.05..1.0)
///
/// Meters:
/// - `meters[0]`: input peak
/// - `meters[1]`: output peak
/// - `meters[2]`: saturation depth (avg |wet - dry|)
/// - `meters[3]`: L RMS
/// - `meters[4]`: R RMS
pub fn reference_gain_sat() -> WasmFixture {
    const WAT: &str = r#"
(module
  (memory (export "memory") 1 1)

  (func (export "prepare") (param $sr f32) (param $max_block i32) (result i32)
    ;; store sample rate at 0x0988
    (f32.store (i32.const 0x0988) (local.get $sr))
    ;; zero filter state L/R at 0x0980, 0x0984
    (f32.store (i32.const 0x0980) (f32.const 0.0))
    (f32.store (i32.const 0x0984) (f32.const 0.0))
    (i32.const 0)
  )

  (func (export "reset")
    (f32.store (i32.const 0x0980) (f32.const 0.0))
    (f32.store (i32.const 0x0984) (f32.const 0.0))
  )

  (func (export "process") (param $frames i32) (result i32)
    (local $i i32)
    (local $off i32)
    (local $drive f32)
    (local $mix f32)
    (local $out_gain f32)
    (local $alpha f32)
    (local $xl f32)
    (local $xr f32)
    (local $dl f32)
    (local $dr f32)
    (local $wl f32)
    (local $wr f32)
    (local $yl f32)
    (local $yr f32)
    (local $st_l f32)
    (local $st_r f32)
    (local $in_pk f32)
    (local $out_pk f32)
    (local $sat_sum f32)
    (local $sq_l f32)
    (local $sq_r f32)
    (local $inv_n f32)

    ;; clamp frames to 0..128
    (if (i32.lt_s (local.get $frames) (i32.const 1))
      (then (return (i32.const 0)))
    )
    (if (i32.gt_s (local.get $frames) (i32.const 128))
      (then (local.set $frames (i32.const 128)))
    )

    ;; read params: drive = 1 + p0*7, mix = p1, out_gain = p2*2, alpha = 0.05 + p3*0.95
    (local.set $drive (f32.add (f32.const 1.0) (f32.mul (f32.load (i32.const 0x0900)) (f32.const 7.0))))
    (local.set $mix (f32.load (i32.const 0x0904)))
    (local.set $out_gain (f32.mul (f32.load (i32.const 0x0908)) (f32.const 2.0)))
    (local.set $alpha (f32.add (f32.const 0.05) (f32.mul (f32.load (i32.const 0x090C)) (f32.const 0.95))))

    (local.set $st_l (f32.load (i32.const 0x0980)))
    (local.set $st_r (f32.load (i32.const 0x0984)))

    (block $done
      (loop $lp
        (br_if $done (i32.ge_s (local.get $i) (local.get $frames)))
        (local.set $off (i32.shl (local.get $i) (i32.const 2)))

        (local.set $xl (f32.load (i32.add (i32.const 0x0100) (local.get $off))))
        (local.set $xr (f32.load (i32.add (i32.const 0x0300) (local.get $off))))

        ;; input peak
        (local.set $in_pk (f32.max (local.get $in_pk) (f32.max (f32.abs (local.get $xl)) (f32.abs (local.get $xr)))))

        ;; soft saturation: d = x * drive; sat = d / (1 + |d|)
        (local.set $dl (f32.mul (local.get $xl) (local.get $drive)))
        (local.set $dr (f32.mul (local.get $xr) (local.get $drive)))
        (local.set $wl (f32.div (local.get $dl) (f32.add (f32.const 1.0) (f32.abs (local.get $dl)))))
        (local.set $wr (f32.div (local.get $dr) (f32.add (f32.const 1.0) (f32.abs (local.get $dr)))))

        ;; one-pole tone filter on wet
        (local.set $st_l (f32.add (local.get $st_l) (f32.mul (local.get $alpha) (f32.sub (local.get $wl) (local.get $st_l)))))
        (local.set $st_r (f32.add (local.get $st_r) (f32.mul (local.get $alpha) (f32.sub (local.get $wr) (local.get $st_r)))))

        ;; accumulate saturation delta
        (local.set $sat_sum
          (f32.add (local.get $sat_sum)
            (f32.add (f32.abs (f32.sub (local.get $st_l) (local.get $xl)))
                     (f32.abs (f32.sub (local.get $st_r) (local.get $xr))))))

        ;; dry/wet blend + output gain
        (local.set $yl (f32.mul (f32.add (local.get $xl) (f32.mul (local.get $mix) (f32.sub (local.get $st_l) (local.get $xl)))) (local.get $out_gain)))
        (local.set $yr (f32.mul (f32.add (local.get $xr) (f32.mul (local.get $mix) (f32.sub (local.get $st_r) (local.get $xr)))) (local.get $out_gain)))

        (f32.store (i32.add (i32.const 0x0500) (local.get $off)) (local.get $yl))
        (f32.store (i32.add (i32.const 0x0700) (local.get $off)) (local.get $yr))

        ;; output peak & RMS accumulators
        (local.set $out_pk (f32.max (local.get $out_pk) (f32.max (f32.abs (local.get $yl)) (f32.abs (local.get $yr)))))
        (local.set $sq_l (f32.add (local.get $sq_l) (f32.mul (local.get $yl) (local.get $yl))))
        (local.set $sq_r (f32.add (local.get $sq_r) (f32.mul (local.get $yr) (local.get $yr))))

        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $lp)
      )
    )

    ;; persist filter state
    (f32.store (i32.const 0x0980) (local.get $st_l))
    (f32.store (i32.const 0x0984) (local.get $st_r))

    ;; publish meters
    (local.set $inv_n (f32.div (f32.const 1.0) (f32.convert_i32_s (local.get $frames))))
    (f32.store (i32.const 0x0940) (local.get $in_pk))
    (f32.store (i32.const 0x0944) (local.get $out_pk))
    (f32.store (i32.const 0x0948) (f32.mul (local.get $sat_sum) (f32.mul (local.get $inv_n) (f32.const 0.5))))
    (f32.store (i32.const 0x094C) (f32.sqrt (f32.mul (local.get $sq_l) (local.get $inv_n))))
    (f32.store (i32.const 0x0950) (f32.sqrt (f32.mul (local.get $sq_r) (local.get $inv_n))))
    (i32.const 0)
  )
)
"#;
    compile_wat("reference_gain_sat", WAT)
}

/// Fault fixture: traps (`unreachable`) when `params[0] > 0.5`.
pub fn trap_on_demand() -> WasmFixture {
    const WAT: &str = r#"
(module
  (memory (export "memory") 1 1)
  (func (export "prepare") (param f32 i32) (result i32) (i32.const 0))
  (func (export "reset"))
  (func (export "process") (param $frames i32) (result i32)
    (local $i i32)
    (local $off i32)
    (if (f32.gt (f32.load (i32.const 0x0900)) (f32.const 0.5))
      (then (unreachable))
    )
    (block $done
      (loop $lp
        (br_if $done (i32.ge_s (local.get $i) (local.get $frames)))
        (local.set $off (i32.shl (local.get $i) (i32.const 2)))
        (f32.store (i32.add (i32.const 0x0500) (local.get $off))
          (f32.load (i32.add (i32.const 0x0100) (local.get $off))))
        (f32.store (i32.add (i32.const 0x0700) (local.get $off))
          (f32.load (i32.add (i32.const 0x0300) (local.get $off))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $lp)
      )
    )
    (i32.const 0)
  )
)
"#;
    compile_wat("trap_on_demand", WAT)
}

/// Fault fixture: writes NaN/+Inf to output when `params[0] > 0.5`.
pub fn invalid_output_on_demand() -> WasmFixture {
    const WAT: &str = r#"
(module
  (memory (export "memory") 1 1)
  (func (export "prepare") (param f32 i32) (result i32) (i32.const 0))
  (func (export "reset"))
  (func (export "process") (param $frames i32) (result i32)
    (local $i i32)
    (local $off i32)
    (if (f32.gt (f32.load (i32.const 0x0900)) (f32.const 0.5))
      (then
        (f32.store (i32.const 0x0500) (f32.const nan))
        (f32.store (i32.const 0x0700) (f32.const inf))
        (return (i32.const 0))
      )
    )
    (block $done
      (loop $lp
        (br_if $done (i32.ge_s (local.get $i) (local.get $frames)))
        (local.set $off (i32.shl (local.get $i) (i32.const 2)))
        (f32.store (i32.add (i32.const 0x0500) (local.get $off))
          (f32.load (i32.add (i32.const 0x0100) (local.get $off))))
        (f32.store (i32.add (i32.const 0x0700) (local.get $off))
          (f32.load (i32.add (i32.const 0x0300) (local.get $off))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $lp)
      )
    )
    (i32.const 0)
  )
)
"#;
    compile_wat("invalid_output_on_demand", WAT)
}

/// Fault fixture: enters an infinite loop when `params[0] > 0.5`.
pub fn infinite_loop_on_demand() -> WasmFixture {
    const WAT: &str = r#"
(module
  (memory (export "memory") 1 1)
  (func (export "prepare") (param f32 i32) (result i32) (i32.const 0))
  (func (export "reset"))
  (func (export "process") (param $frames i32) (result i32)
    (local $i i32)
    (local $off i32)
    (if (f32.gt (f32.load (i32.const 0x0900)) (f32.const 0.5))
      (then
        (loop $spin
          (br $spin)
        )
      )
    )
    (block $done
      (loop $lp
        (br_if $done (i32.ge_s (local.get $i) (local.get $frames)))
        (local.set $off (i32.shl (local.get $i) (i32.const 2)))
        (f32.store (i32.add (i32.const 0x0500) (local.get $off))
          (f32.load (i32.add (i32.const 0x0100) (local.get $off))))
        (f32.store (i32.add (i32.const 0x0700) (local.get $off))
          (f32.load (i32.add (i32.const 0x0300) (local.get $off))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $lp)
      )
    )
    (i32.const 0)
  )
)
"#;
    compile_wat("infinite_loop_on_demand", WAT)
}

/// Large allowed program (~256 KiB Wasm binary, well within 1 MiB cap):
/// 64 helper DSP stage functions + chained processing loop to stress compilation,
/// instruction cache, and hot-path throughput.
pub fn large_allowed_program() -> WasmFixture {
    use std::fmt::Write as _;
    let mut wat = String::with_capacity(512 * 1024);
    wat.push_str("(module\n  (memory (export \"memory\") 1 1)\n");
    wat.push_str("  (func (export \"prepare\") (param f32 i32) (result i32) (i32.const 0))\n");
    wat.push_str("  (func (export \"reset\"))\n");
    // Generate 128 distinct non-trivial helper functions so the compiled Wasm binary is ~200 KiB+.
    for f in 0..128 {
        let _ = writeln!(&mut wat, "  (func $stage_{f} (param $x f32) (result f32)");
        wat.push_str("    (local $y f32)\n    (local.set $y (local.get $x))\n");
        for k in 0..48 {
            let c = 0.001 + ((f * 7 + k * 3) % 97) as f32 * 0.0001;
            let _ = writeln!(
                &mut wat,
                "    (local.set $y (f32.div (f32.mul (local.get $y) (f32.const {:.6})) (f32.add (f32.const 1.0) (f32.abs (f32.mul (local.get $y) (f32.const {:.6}))))))",
                1.0 + c,
                c
            );
        }
        wat.push_str("    (local.get $y)\n  )\n");
    }
    wat.push_str(
        r#"  (func (export "process") (param $frames i32) (result i32)
    (local $i i32)
    (local $off i32)
    (local $xl f32)
    (local $xr f32)
    (block $done
      (loop $lp
        (br_if $done (i32.ge_s (local.get $i) (local.get $frames)))
        (local.set $off (i32.shl (local.get $i) (i32.const 2)))
        (local.set $xl (f32.load (i32.add (i32.const 0x0100) (local.get $off))))
        (local.set $xr (f32.load (i32.add (i32.const 0x0300) (local.get $off))))
        (local.set $xl (call $stage_0 (local.get $xl)))
        (local.set $xl (call $stage_1 (local.get $xl)))
        (local.set $xr (call $stage_2 (local.get $xr)))
        (local.set $xr (call $stage_3 (local.get $xr)))
        (f32.store (i32.add (i32.const 0x0500) (local.get $off)) (local.get $xl))
        (f32.store (i32.add (i32.const 0x0700) (local.get $off)) (local.get $xr))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $lp)
      )
    )
    (i32.const 0)
  )
)
"#,
    );
    compile_wat("large_allowed_program", &wat)
}
