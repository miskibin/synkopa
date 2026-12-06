use super::*;
use crate::model::FxKind;

const SR: f32 = 48000.0;
const SPB: usize = 24000; // samples per beat at 120 bpm

fn params(kv: &[(usize, f32)]) -> ParamBlock {
    let mut pb = ParamBlock::default();
    for (i, d) in crate::catalog::params(FxKind::Pump).iter().enumerate() {
        pb.values[i] = d.def as f32;
    }
    for &(i, v) in kv {
        pb.values[i] = v;
    }
    pb
}

fn make(kv: &[(usize, f32)]) -> Pump {
    let mut p = Pump::default();
    p.prepare(SR, 256);
    p.set_params(&params(kv));
    p
}

/// Runs `n` samples of constant 0.5 at 120 bpm from `beat0`; returns the left output.
fn run(p: &mut Pump, n: usize, playing: bool) -> Vec<f32> {
    let bps = 120.0 / 60.0 / SR as f64;
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let m = 256.min(n - i);
        let mut l = vec![0.5; m];
        let mut r = l.clone();
        p.process(&mut l, &mut r, &ProcessCtx { sample_rate: SR, bpm: 120.0, beat: i as f64 * bps, playing });
        out.extend_from_slice(&l);
        i += m;
    }
    out
}

#[test]
fn params_follow_idx() {
    let ids: Vec<&str> = crate::catalog::params(FxKind::Pump).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["curve", "len", "mix", "slope"]);
    assert_eq!(ids.len(), idx::COUNT);
}

#[test]
fn curves_are_valid() {
    let cs = curves();
    assert_eq!(cs.len(), 16);
    for c in &cs {
        assert!(c.points.windows(2).all(|w| w[0].t <= w[1].t), "{} sorted", c.name);
        assert!(c.points.iter().all(|p| (0.0..=1.0).contains(&p.t) && (0.0..=1.0).contains(&p.v)), "{}", c.name);
        assert!(c.knee > 0.0 && c.knee < 1.0, "{} knee", c.name);
    }
    let groups: Vec<&str> = cs.iter().map(|c| c.group.as_str()).collect();
    assert_eq!(groups.iter().filter(|g| **g == "Sidechain").count(), 8);
}

#[test]
fn ducks_on_every_beat_and_recovers() {
    // Classic at 1/4, full mix: silent on the beat, back to the input before the next one
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 100.0)]);
    let out = run(&mut p, SPB * 4, true);
    for b in 1..4 {
        assert!(out[b * SPB + 200].abs() < 0.02, "beat {b} ducked: {}", out[b * SPB + 200]);
        assert!((out[b * SPB + SPB * 3 / 4] - 0.5).abs() < 0.01, "beat {b} recovered");
    }
}

#[test]
fn mix_sets_the_depth() {
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 50.0)]);
    let out = run(&mut p, SPB * 2, true);
    assert!((out[SPB + 200] - 0.25).abs() < 0.02, "half depth: {}", out[SPB + 200]);
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 0.0)]);
    assert!(run(&mut p, SPB * 2, true).iter().all(|x| (x - 0.5).abs() < 1e-6), "mix 0 = untouched");
}

#[test]
fn length_sets_the_rate() {
    // 1/2: the second beat is mid-cycle (recovered), the third ducks again
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 100.0), (idx::LEN, 2.0)]);
    let out = run(&mut p, SPB * 4, true);
    assert!((out[SPB + 200] - 0.5).abs() < 0.01);
    assert!(out[SPB * 2 + 200].abs() < 0.02);
}

#[test]
fn slope_moves_the_knee() {
    // at the original knee time a longer slope is still on its way up, a shorter one is done
    let base = curves()[4].clone(); // Linear, knee 0.5
    let slot = WarpSlot { name: base.name, points: base.points };
    let at = 0.4;
    let (short, mid, long) =
        (curve_gain(&slot, base.knee, at, -0.5), curve_gain(&slot, base.knee, at, 0.0), curve_gain(&slot, base.knee, at, 0.5));
    assert!(short > mid && mid > long, "{short} {mid} {long}");
    assert!((short - 1.0).abs() < 1e-6, "short slope done by {at}");
    // the remap is continuous and covers the cycle
    for s in [-1.0, -0.3, 0.0, 0.7, 1.0] {
        let to = knee_at(0.5, s);
        assert!((remap(to, 0.5, to) - 0.5).abs() < 1e-9 && remap(0.0, 0.5, to) == 0.0 && (remap(1.0, 0.5, to) - 1.0).abs() < 1e-9);
    }
}

#[test]
fn no_clicks_on_gate_edges() {
    // Trim cuts from full to zero within the cycle: the smoothing keeps each step small
    let mut p = make(&[(idx::CURVE, 10.0), (idx::MIX, 100.0)]);
    let out = run(&mut p, SPB * 3, true);
    let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
    assert!(step < 0.5 / 40.0, "largest step {step}");
}

#[test]
fn stopped_passes_through_and_reports_no_phase() {
    let mut p = make(&[(idx::MIX, 100.0)]);
    let out = run(&mut p, 4800, false);
    assert!(out.iter().all(|x| (x - 0.5).abs() < 1e-6));
    let mut m = [0.0; METERS];
    p.meters(&mut m);
    assert_eq!(m[0], -1.0);
}

#[test]
fn output_is_finite_at_extremes() {
    for c in 0..16 {
        for len in 0..4 {
            let mut p = make(&[(idx::CURVE, c as f32), (idx::LEN, len as f32), (idx::SLOPE, 100.0), (idx::MIX, 100.0)]);
            assert!(run(&mut p, SPB, true).iter().all(|x| x.is_finite() && x.abs() <= 0.5 + 1e-6));
        }
    }
}
