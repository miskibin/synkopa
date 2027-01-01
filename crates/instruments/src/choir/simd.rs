//! The choir's two inner loops, with AVX2 and FMA where the processor has them.

/// Fused loops available on this machine (asked once, when an instrument is made).
pub fn fast() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// `out[i] += Σ c[j] · x[i + 3 − j]`: one voice pulse, shifted by a fraction of a sample. `x` holds
/// three samples more than `out`.
#[inline]
pub fn add_shifted(fast: bool, out: &mut [f32], x: &[f32], c: [f32; 4]) {
    assert!(x.len() >= out.len() + 3);
    #[cfg(target_arch = "x86_64")]
    if fast {
        // SAFETY: `fast` is only true when the processor has AVX2 and FMA; lengths checked above
        return unsafe { add_shifted_fma(out, x, c) };
    }
    let _ = fast;
    for (i, y) in out.iter_mut().enumerate() {
        *y += c[0] * x[i + 3] + c[1] * x[i + 2] + c[2] * x[i + 1] + c[3] * x[i];
    }
}

/// `out = Σ w · xs`, all of one length.
#[inline]
pub fn mix(fast: bool, out: &mut [f32], xs: &[&[f32]], w: &[f32]) {
    assert!(xs.len() == w.len() && xs.iter().all(|x| x.len() >= out.len()));
    #[cfg(target_arch = "x86_64")]
    if fast {
        // SAFETY: as above
        return unsafe { mix_fma(out, xs, w) };
    }
    let _ = fast;
    out.fill(0.0);
    for (x, w) in xs.iter().zip(w) {
        for (y, x) in out.iter_mut().zip(*x) {
            *y += w * x;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn add_shifted_fma(out: &mut [f32], x: &[f32], c: [f32; 4]) {
    use std::arch::x86_64::*;
    let n = out.len();
    let (o, p) = (out.as_mut_ptr(), x.as_ptr());
    let k = c.map(|v| _mm256_set1_ps(v));
    let mut i = 0;
    while i + 8 <= n {
        let mut y = _mm256_loadu_ps(o.add(i));
        y = _mm256_fmadd_ps(k[0], _mm256_loadu_ps(p.add(i + 3)), y);
        y = _mm256_fmadd_ps(k[1], _mm256_loadu_ps(p.add(i + 2)), y);
        y = _mm256_fmadd_ps(k[2], _mm256_loadu_ps(p.add(i + 1)), y);
        y = _mm256_fmadd_ps(k[3], _mm256_loadu_ps(p.add(i)), y);
        _mm256_storeu_ps(o.add(i), y);
        i += 8;
    }
    while i < n {
        *o.add(i) += c[0] * *p.add(i + 3) + c[1] * *p.add(i + 2) + c[2] * *p.add(i + 1) + c[3] * *p.add(i);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn mix_fma(out: &mut [f32], xs: &[&[f32]], w: &[f32]) {
    use std::arch::x86_64::*;
    let n = out.len();
    let o = out.as_mut_ptr();
    let mut i = 0;
    while i + 8 <= n {
        let mut y = _mm256_setzero_ps();
        for (x, w) in xs.iter().zip(w) {
            y = _mm256_fmadd_ps(_mm256_set1_ps(*w), _mm256_loadu_ps(x.as_ptr().add(i)), y);
        }
        _mm256_storeu_ps(o.add(i), y);
        i += 8;
    }
    while i < n {
        *o.add(i) = xs.iter().zip(w).map(|(x, w)| w * *x.as_ptr().add(i)).sum();
        i += 1;
    }
}
