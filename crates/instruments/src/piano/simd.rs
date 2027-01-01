//! The piano's two inner loops eight modes at a time, for processors with AVX2 and FMA. They
//! compute what the portable loops beside their callers do, but for the rounding of the last bits.

use std::arch::x86_64::*;

use wide::f32x4;

use super::CHUNK;

#[inline(always)]
pub fn available() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

#[inline]
#[target_feature(enable = "avx2,fma")]
fn sum(x: __m256) -> f32 {
    let x = _mm_add_ps(_mm256_castps256_ps128(x), _mm256_extractf128_ps::<1>(x));
    let x = _mm_add_ps(x, _mm_movehl_ps(x, x));
    _mm_cvtss_f32(_mm_add_ss(x, _mm_movehdup_ps(x)))
}

/// Two neighbouring groups of four as one vector.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn load(a: &[f32x4], i: usize) -> __m256 {
    let a: &[f32x4; 2] = a[i..i + 2].first_chunk().unwrap_or(&[f32x4::ZERO; 2]);
    // SAFETY: two `f32x4` are eight `f32`s and nothing else
    unsafe { _mm256_loadu_ps(a.as_ptr().cast()) }
}

#[inline]
#[target_feature(enable = "avx2,fma")]
fn store(a: &mut [f32x4], i: usize, x: __m256) {
    if let Some(a) = a[i..i + 2].first_chunk_mut::<2>() {
        // SAFETY: two `f32x4` are eight `f32`s and nothing else
        unsafe { _mm256_storeu_ps(a.as_mut_ptr().cast(), x) }
    }
}

/// Runs `n` groups (a multiple of four) of damped rotations for `m` samples, adding both sides
/// to `l` and `r`. `rot` is their step, `out` the left and right gains (real, imaginary).
///
/// # Safety
/// The processor must have AVX2 and FMA.
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn modes(
    re: &mut [f32x4],
    im: &mut [f32x4],
    rot: [&[f32x4]; 2],
    out: [&[f32x4]; 4],
    n: usize,
    l: &mut [f32; CHUNK],
    r: &mut [f32; CHUNK],
    m: usize,
) {
    let mut a = [_mm256_setzero_ps(); CHUNK];
    let mut b = [_mm256_setzero_ps(); CHUNK];
    let m = m.min(CHUNK);
    for i in (0..n).step_by(4) {
        let j = i + 2;
        let (mut x, mut y, mut x2, mut y2) = (load(re, i), load(im, i), load(re, j), load(im, j));
        let (cr, ci, cr2, ci2) = (load(rot[0], i), load(rot[1], i), load(rot[0], j), load(rot[1], j));
        let [lr, li, rr, ri] = out.map(|o| load(o, i));
        let [lr2, li2, rr2, ri2] = out.map(|o| load(o, j));
        for (a, b) in a[..m].iter_mut().zip(&mut b[..m]) {
            *a = _mm256_fnmadd_ps(y2, li2, _mm256_fmadd_ps(x2, lr2, _mm256_fnmadd_ps(y, li, _mm256_fmadd_ps(x, lr, *a))));
            *b = _mm256_fnmadd_ps(y2, ri2, _mm256_fmadd_ps(x2, rr2, _mm256_fnmadd_ps(y, ri, _mm256_fmadd_ps(x, rr, *b))));
            (x, y) = (_mm256_fnmadd_ps(y, ci, _mm256_mul_ps(x, cr)), _mm256_fmadd_ps(y, cr, _mm256_mul_ps(x, ci)));
            (x2, y2) = (_mm256_fnmadd_ps(y2, ci2, _mm256_mul_ps(x2, cr2)), _mm256_fmadd_ps(y2, cr2, _mm256_mul_ps(x2, ci2)));
        }
        store(re, i, x);
        store(im, i, y);
        store(re, j, x2);
        store(im, j, y2);
    }
    for k in 0..m {
        l[k] += sum(a[k]);
        r[k] += sum(b[k]);
    }
}

/// One string's eight resonators fed by `x`: adds their sum to `out`, returns their energy.
///
/// # Safety
/// The processor must have AVX2 and FMA.
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn string(
    re: &mut [f32x4; 2],
    im: &mut [f32x4; 2],
    rot: [&[f32x4; 2]; 2],
    g: &[f32x4; 2],
    damp: f32,
    feed: f32,
    x: &[f32],
    out: &mut [f32; CHUNK],
) -> f32 {
    let d = _mm256_set1_ps(damp);
    let (mut a, mut b) = (_mm256_mul_ps(load(re, 0), d), _mm256_mul_ps(load(im, 0), d));
    let (cr, ci, g) = (load(rot[0], 0), load(rot[1], 0), _mm256_mul_ps(load(g, 0), _mm256_set1_ps(feed)));
    for (o, x) in out.iter_mut().zip(x) {
        let t = _mm256_fmadd_ps(g, _mm256_set1_ps(*x), _mm256_mul_ps(a, cr));
        (a, b) = (_mm256_fnmadd_ps(b, ci, t), _mm256_fmadd_ps(b, cr, _mm256_mul_ps(a, ci)));
        *o += sum(a);
    }
    store(re, 0, a);
    store(im, 0, b);
    sum(_mm256_fmadd_ps(a, a, _mm256_mul_ps(b, b)))
}
