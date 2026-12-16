//! Minimal, zero-dependency Synkopa Community Effect (ABI v1) template.
//!
//! Compile with:
//!   cargo build --target wasm32-unknown-unknown --release
//!   cp target/wasm32-unknown-unknown/release/synkopa_community_warm_drive.wasm ./dsp.wasm
//!
//! ABI v1 fixed linear-memory layout (16-byte aligned, <= 128 frames per call):
//!   0x0100..0x0300  IN_L    (128 × f32)
//!   0x0300..0x0500  IN_R    (128 × f32)
//!   0x0500..0x0700  OUT_L   (128 × f32)
//!   0x0700..0x0900  OUT_R   (128 × f32)
//!   0x0900..0x0940  PARAMS  (16 × f32, normalized 0.0..=1.0)
//!   0x0940..0x0960  METERS  (8 × f32)

#![no_std]

use core::panic::PanicInfo;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

const MAX_FRAMES: usize = 128;
const IN_L_PTR: *const f32 = 0x0100 as *const f32;
const IN_R_PTR: *const f32 = 0x0300 as *const f32;
const OUT_L_PTR: *mut f32 = 0x0500 as *mut f32;
const OUT_R_PTR: *mut f32 = 0x0700 as *mut f32;
const PARAMS_PTR: *const f32 = 0x0900 as *const f32;
const METERS_PTR: *mut f32 = 0x0940 as *mut f32;

static mut SAMPLE_RATE: f32 = 48_000.0;
static mut LP_L: f32 = 0.0;
static mut LP_R: f32 = 0.0;

#[inline(always)]
fn soft_clip(x: f32) -> f32 {
    // Smooth rational soft-clipper: x / (1 + |x|), finite for all finite inputs.
    let ax = if x < 0.0 { -x } else { x };
    x / (1.0 + ax)
}

#[no_mangle]
pub extern "C" fn prepare(sample_rate: f32, max_block: i32) -> i32 {
    if !sample_rate.is_finite() || sample_rate <= 0.0 || max_block <= 0 || max_block > MAX_FRAMES as i32 {
        return -1;
    }
    unsafe {
        SAMPLE_RATE = sample_rate;
        LP_L = 0.0;
        LP_R = 0.0;
    }
    0
}

#[no_mangle]
pub extern "C" fn reset() {
    unsafe {
        LP_L = 0.0;
        LP_R = 0.0;
    }
}

#[no_mangle]
pub extern "C" fn process(frames: i32) -> i32 {
    if frames <= 0 || frames > MAX_FRAMES as i32 {
        return -1;
    }
    let n = frames as usize;
    unsafe {
        let drive_norm = (*PARAMS_PTR.add(0)).clamp(0.0, 1.0);
        let tone_norm = (*PARAMS_PTR.add(1)).clamp(0.0, 1.0);
        let output_norm = (*PARAMS_PTR.add(2)).clamp(0.0, 1.0);

        let drive = 1.0 + drive_norm * 9.0;
        let out_gain = output_norm * 2.0;
        // One-pole low-pass tone smoothing coefficient (0.08..1.0).
        let alpha = (0.08 + tone_norm * 0.92).clamp(0.05, 1.0);

        let mut peak = 0.0f32;
        let mut lp_l = LP_L;
        let mut lp_r = LP_R;

        for i in 0..n {
            let dry_l = *IN_L_PTR.add(i);
            let dry_r = *IN_R_PTR.add(i);

            let sat_l = soft_clip(dry_l * drive);
            let sat_r = soft_clip(dry_r * drive);

            lp_l += alpha * (sat_l - lp_l);
            lp_r += alpha * (sat_r - lp_r);

            let y_l = lp_l * out_gain;
            let y_r = lp_r * out_gain;

            *OUT_L_PTR.add(i) = y_l;
            *OUT_R_PTR.add(i) = y_r;

            let al = if y_l < 0.0 { -y_l } else { y_l };
            let ar = if y_r < 0.0 { -y_r } else { y_r };
            if al > peak {
                peak = al;
            }
            if ar > peak {
                peak = ar;
            }
        }

        LP_L = lp_l;
        LP_R = lp_r;
        *METERS_PTR.add(0) = peak.clamp(0.0, 1.0);
        *METERS_PTR.add(1) = drive_norm;
    }
    0
}
