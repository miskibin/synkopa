use super::*;

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

/// Level change (dB) of a sine at `f` through the EQ, measured after it settled.
fn gain_at(p: StripEq, f: f32) -> f32 {
    let mut e = StripEqRt::new(p);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let (mut sin, mut sout) = (0.0f64, 0.0f64);
    let mut ph = 0usize;
    for blk in 0..200 {
        for i in 0..BLOCK {
            let x = ((2.0 * std::f64::consts::PI * f as f64 * (ph + i) as f64 / SR as f64).sin() * 0.25) as f32;
            l[i] = x;
            r[i] = x;
        }
        if blk >= 100 {
            sin += l.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        }
        e.process(&mut l, &mut r, BLOCK, SR);
        if blk >= 100 {
            sout += l.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        }
        ph += BLOCK;
    }
    (10.0 * (sout / sin).log10()) as f32
}

fn eq(f: impl FnOnce(&mut StripEq)) -> StripEq {
    let mut p = StripEq::default();
    f(&mut p);
    p
}

#[test]
fn default_and_off_are_bit_exact() {
    for p in [
        StripEq::default(),
        eq(|p| {
            p.on = false;
            p.lo = 12.0;
            p.hp = 400.0;
        }),
    ] {
        let mut e = StripEqRt::new(p);
        assert!(e.idle());
        let mut l: Vec<f32> = (0..BLOCK).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut r = l.clone();
        let (l0, r0) = (l.clone(), r.clone());
        e.process(&mut l, &mut r, BLOCK, SR);
        assert_eq!(l, l0);
        assert_eq!(r, r0);
    }
}

#[test]
fn bands_lift_and_cut_where_they_should() {
    let lo = eq(|p| p.lo = 6.0);
    assert!((gain_at(lo, 30.0) - 6.0).abs() < 0.5, "low shelf at 30 Hz: {}", gain_at(lo, 30.0));
    assert!(gain_at(lo, 3000.0).abs() < 0.2);
    let mid = eq(|p| p.mid = -9.0);
    assert!((gain_at(mid, 1000.0) + 9.0).abs() < 0.3, "bell at its centre: {}", gain_at(mid, 1000.0));
    assert!(gain_at(mid, 60.0).abs() < 1.0);
    let hi = eq(|p| p.hi = 12.0);
    assert!((gain_at(hi, 16_000.0) - 12.0).abs() < 1.0, "high shelf at 16 kHz: {}", gain_at(hi, 16_000.0));
    assert!(gain_at(hi, 200.0).abs() < 0.2);
}

#[test]
fn slopes_cut_12_24_48_db_per_octave() {
    for (slope, per_oct) in [(FilterSlope::Gentle, 12.0), (FilterSlope::Normal, 24.0), (FilterSlope::Hard, 48.0)] {
        let hp = eq(|p| {
            p.hp = 1000.0;
            p.slope = slope;
        });
        // two octaves under the corner: close to the asymptote
        let at = gain_at(hp, 250.0);
        assert!((at + 2.0 * per_oct).abs() < 4.0, "{slope:?} high-pass two octaves down: {at}");
        assert!(gain_at(hp, 8000.0).abs() < 0.3, "{slope:?} passband");
        let lp = eq(|p| {
            p.lp = 1000.0;
            p.slope = slope;
        });
        let at = gain_at(lp, 4000.0);
        assert!((at + 2.0 * per_oct).abs() < 4.0, "{slope:?} low-pass two octaves up: {at}");
        assert!(gain_at(lp, 125.0).abs() < 0.3, "{slope:?} passband");
    }
}

/// The largest second difference of a 100 Hz sine run through `steps` (block, settings): a
/// steady sine's is tiny (A·(2π·100/48000)² ≈ 1.7e-4·A); a click is a spike far above it.
fn worst_kink(p0: StripEq, steps: &[(usize, StripEq)]) -> f32 {
    let mut e = StripEqRt::new(p0);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let (mut y1, mut y2, mut worst) = (0.0f32, 0.0f32, 0.0f32);
    for blk in 0..120 {
        if let Some((_, p)) = steps.iter().find(|(b, _)| *b == blk) {
            e.set(*p);
        }
        for i in 0..BLOCK {
            let x = ((2.0 * std::f64::consts::PI * 100.0 * (blk * BLOCK + i) as f64 / SR as f64).sin() * 0.5) as f32;
            l[i] = x;
            r[i] = x;
        }
        e.process(&mut l, &mut r, BLOCK, SR);
        for &y in &l {
            assert!(y.is_finite());
            if blk > 0 {
                worst = worst.max((y - 2.0 * y1 + y2).abs());
            }
            (y2, y1) = (y1, y);
        }
    }
    worst
}

#[test]
fn switching_and_slope_changes_do_not_click() {
    let boom = eq(|p| {
        p.lo = 18.0;
        p.hp = 60.0;
    });
    let off = eq(|p| {
        *p = boom;
        p.on = false;
    });
    let hard = eq(|p| {
        *p = boom;
        p.slope = FilterSlope::Hard;
    });
    // the boosted steady sine (≈ 8× louder) bends by ~1e-3 per sample; a click would be ≫ 0.01
    let steady = worst_kink(boom, &[]);
    let w = worst_kink(StripEq::default(), &[(10, boom), (40, off), (60, boom), (80, hard), (100, StripEq::default())]);
    assert!(w < 0.01, "worst kink {w} (steady boosted sine {steady})");
}

#[test]
fn a_filter_sweep_stays_finite_and_smooth() {
    let mut e = StripEqRt::new(eq(|p| p.lp = 20_000.0));
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut state = 1u32;
    for blk in 0..400 {
        // the low-pass swept 20 kHz → 40 Hz and back by an automation, a block at a time
        let t = (blk as f32 / 200.0 * PI).cos() * 0.5 + 0.5;
        e.set_param(7, StripEq::denorm(7, 0.1 + 0.9 * t));
        for i in 0..BLOCK {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (state >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
            l[i] = x;
            r[i] = x;
        }
        e.process(&mut l, &mut r, BLOCK, SR);
        assert!(l.iter().all(|x| x.is_finite() && x.abs() < 4.0));
    }
}

#[test]
fn params_round_trip_through_the_normalized_range() {
    for (i, p) in StripEq::PARAMS.iter().enumerate() {
        for v in [0.0, 0.25, 0.5, 1.0] {
            let x = StripEq::denorm(i, v);
            assert!(x >= p.min - 1e-3 && x <= p.max + 1e-3);
            assert!((StripEq::norm(i, x) - v).abs() < 1e-4, "{}", p.id);
        }
    }
    let wild = StripEq { lo: f32::NAN, hp: -5.0, lp: 1e9, ..StripEq::default() }.sanitized();
    assert_eq!(wild.lo, 0.0);
    assert_eq!(wild.hp, StripEq::HP_OFF);
    assert_eq!(wild.lp, StripEq::LP_OFF);
}

#[test]
fn a_filter_leaving_or_joining_an_active_eq_does_not_click() {
    // the high-pass goes off while a band keeps the section on: it must not drop out of the path
    // in one sample (a steep high-pass at its resting corner still shifts the bass's phase)
    let with_hp = eq(|p| {
        p.mid = 6.0;
        p.hp = 200.0;
        p.slope = FilterSlope::Hard;
    });
    let no_hp = eq(|p| {
        *p = with_hp;
        p.hp = StripEq::HP_OFF;
    });
    let with_lp = eq(|p| {
        *p = no_hp;
        p.lp = 300.0;
    });
    let w = worst_kink(no_hp, &[(10, with_hp), (40, no_hp), (70, with_lp), (100, no_hp)]);
    assert!(w < 0.01, "worst kink {w}");
}

/// The quietest and loudest block peak of a 1 kHz sine from block 5 on, `p0` → `p1` at block 20.
fn peak_range(p0: StripEq, p1: StripEq) -> (f32, f32) {
    let mut e = StripEqRt::new(p0);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let (mut lo, mut hi) = (f32::MAX, 0.0f32);
    for blk in 0..60 {
        if blk == 20 {
            e.set(p1);
        }
        for i in 0..BLOCK {
            let x = ((2.0 * std::f64::consts::PI * 1000.0 * (blk * BLOCK + i) as f64 / SR as f64).sin() * 0.25) as f32;
            l[i] = x;
            r[i] = x;
        }
        e.process(&mut l, &mut r, BLOCK, SR);
        if blk >= 5 {
            let pk = l.iter().fold(0.0f32, |a, &y| a.max(y.abs()));
            lo = lo.min(pk);
            hi = hi.max(pk);
        }
    }
    (lo, hi)
}

#[test]
fn a_slope_change_leaves_the_bands_alone() {
    // a +12 dB mid at 1 kHz, no filter on: changing the slope must not dip the boost
    let boost = eq(|p| {
        p.mid = 12.0;
        p.mid_f = 1000.0;
    });
    let hard = eq(|p| {
        *p = boost;
        p.slope = FilterSlope::Hard;
    });
    let (lo, hi) = peak_range(boost, hard);
    assert!(lo > hi * 0.97, "boost dipped: {lo} .. {hi}");
    // with a high-pass on, the slope change crossfades the filters only: the boost stays
    let boost_hp = eq(|p| {
        *p = boost;
        p.hp = 100.0;
    });
    let hard_hp = eq(|p| {
        *p = boost_hp;
        p.slope = FilterSlope::Hard;
    });
    let (lo, hi) = peak_range(boost_hp, hard_hp);
    assert!(lo > hi * 0.95, "boost dipped with a high-pass: {lo} .. {hi}");
}
