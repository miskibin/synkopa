//! CC mapping curves and smoothing (the mappings manager's formula presets — FL's
//! "mapping formula" menu — and its Time field): the curve bends the controller's travel
//! before the binding's range, the smoothing time sets how long the landed value takes to
//! arrive. A curve lands its mapped value in the project; the smoothing time slows the
//! audible landing.

use std::sync::Arc;
use wave_engine::*;

const SR: usize = 48000;
const BLOCK: usize = 256;
const CC: u8 = 7;

fn map(curve: CcCurve, time_ms: u32) -> MidiMap {
    MidiMap {
        channel: None,
        control: Default::default(),
        id: 1,
        cc: CC,
        target: AutoTarget::InsertVol { id: 0 },
        min: 0.0,
        max: 1.0,
        enabled: true,
        curve,
        time_ms,
    }
}

/// The routed project with `map` learned on the master fader, anchored at `anchor`, and an
/// idle live stream to consume events (stopped: the landed value is read from the project,
/// and no audition is in the way). `cc(v)` + `run` moves the controller and plays `blocks`.
fn bound(curve: CcCurve, time_ms: u32, anchor: f32) -> (Arc<Engine>, Rt) {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    e.apply(&[Op::SetCcMaps { maps: vec![map(curve, time_ms)] }], false, None).unwrap();
    let rt = e.create_rt(SR as f32, BLOCK);
    e.midi_configure(None, true);
    e.cc_learn_arm(CC, None, anchor, None);
    (e, rt)
}

/// One controller move on CC 7.
fn cc(e: &Engine, val: u8) {
    e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: CC, value: val });
}

/// Plays `blocks` blocks so events are consumed, the glide advances and landed values
/// publish; returns the output peak (the routed project is silent when stopped — the
/// number only proves the callback ran).
fn run(rt: &mut Rt, blocks: usize) -> f32 {
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut peak = 0f32;
    for _ in 0..blocks {
        rt.process(&mut l, &mut r, None);
        peak = peak.max(l.iter().fold(0f32, |a, &v| a.max(v.abs())));
    }
    peak
}

/// The fader position the controller landed on (the engine commits landed values to the
/// project; the master insert is id 0).
fn landed(e: &Engine) -> f32 {
    e.flush_midi_cc();
    e.project().inserts[0].vol
}

#[test]
fn the_curves_hold_their_shape() {
    // endpoints of the continuous curves (the inverted one reverses them)
    for c in [CcCurve::Linear, CcCurve::LogScale, CcCurve::InvertedLog] {
        assert_eq!(c.apply(0.0), 0.0, "{c:?} starts at 0");
        assert_eq!(c.apply(1.0), 1.0, "{c:?} ends at 1");
    }
    assert_eq!(CcCurve::Inverted.apply(0.0), 1.0);
    assert_eq!(CcCurve::Inverted.apply(1.0), 0.0);
    // monotonic non-decreasing everywhere (the pickup's crossing test relies on it)
    for c in [
        CcCurve::Linear,
        CcCurve::Inverted,
        CcCurve::LogScale,
        CcCurve::InvertedLog,
        CcCurve::Switch,
        CcCurve::Steppy,
        CcCurve::FirstHalf,
        CcCurve::LastHalf,
    ] {
        let mut prev = if c == CcCurve::Inverted { 2.0 } else { -1.0 };
        for i in 0..=200 {
            let v = c.apply(i as f32 / 200.0);
            if c == CcCurve::Inverted {
                assert!(v <= prev + 1e-6, "{c:?} rises at {i}: {v} > {prev}");
            } else {
                assert!(v >= prev - 1e-6, "{c:?} dips at {i}: {v} < {prev}");
            }
            assert!((0.0..=1.0).contains(&v), "{c:?} leaves 0..1 at {i}: {v}");
            prev = v;
        }
    }
    // FL "Log scale": sensitive low, less in the upper range — concave, so it rides above
    // the chord mid-travel and its slope falls toward the top
    assert!(CcCurve::LogScale.apply(0.25) > 0.25 + 0.05);
    assert!(CcCurve::LogScale.apply(0.75) > 0.75);
    assert!((CcCurve::LogScale.apply(0.315) - 0.584).abs() < 2e-3); // log10(1 + 9·0.315)
    let low_step = CcCurve::LogScale.apply(0.3) - CcCurve::LogScale.apply(0.2);
    let high_step = CcCurve::LogScale.apply(0.9) - CcCurve::LogScale.apply(0.8);
    assert!(low_step > high_step * 2.0, "the log curve flattens upward: {low_step} vs {high_step}");
    // FL "Inverted log scale": the mirror (convex, sensitive at the top)
    assert!(CcCurve::InvertedLog.apply(0.25) < 0.25);
    assert!(CcCurve::InvertedLog.apply(0.75) < 0.75);
    let low_step = CcCurve::InvertedLog.apply(0.3) - CcCurve::InvertedLog.apply(0.2);
    let high_step = CcCurve::InvertedLog.apply(0.9) - CcCurve::InvertedLog.apply(0.8);
    assert!(high_step > low_step * 2.0, "the inverted log steepens upward: {high_step} vs {low_step}");
    // FL "Switch": 0 under the halfway point, full past it (64/127 passes it)
    assert_eq!(CcCurve::Switch.apply(63.0 / 127.0), 0.0);
    assert_eq!(CcCurve::Switch.apply(64.0 / 127.0), 1.0);
    // FL "Steppy": ten levels (raw 100 → step 7 of 9)
    assert_eq!(CcCurve::Steppy.apply(100.0 / 127.0), 7.0 / 9.0);
    assert_eq!(CcCurve::Steppy.apply(1.0), 1.0);
    // FL "First half" / "Last half": half the range each
    assert_eq!(CcCurve::FirstHalf.apply(1.0), 0.5);
    assert_eq!(CcCurve::LastHalf.apply(0.0), 0.5);
    assert_eq!(CcCurve::LastHalf.apply(1.0), 1.0);
    assert_eq!(CcCurve::Inverted.apply(0.315), 0.685);
}

#[test]
fn a_log_curve_lands_its_mapped_value() {
    let (e, mut rt) = bound(CcCurve::LogScale, 0, 0.8);
    run(&mut rt, 8);
    // first event arms the direction (log(40/127) ≈ 0.584, below the anchor — no pickup,
    // the fader still sits where the project left it)
    cc(&e, 40);
    run(&mut rt, 8);
    let before = landed(&e);
    assert!((before - VOL_UNITY).abs() < 1e-3, "below the anchor nothing engages: {before}");
    // raw 90: log(90/127) = log10(1 + 9·0.709) ≈ 0.868 — across the anchor: picked up.
    // A linear map would land 0.709; the curve must land 0.868.
    cc(&e, 90);
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.868).abs() < 5e-3, "the log curve lands its mapped value: {v}");
    // further down the same curve: raw 63 → log10(1 + 9·0.496) ≈ 0.737
    cc(&e, 63);
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.737).abs() < 5e-3, "the curve tracks the sweep: {v}");
}

#[test]
fn an_inverted_curve_matches_the_swapped_range() {
    let (e, mut rt) = bound(CcCurve::Inverted, 0, 0.3);
    run(&mut rt, 8);
    cc(&e, 10); // arms (inverted(10/127) ≈ 0.92, above the anchor)
    run(&mut rt, 8);
    // raw 100: 1 − 100/127 ≈ 0.213, below the anchor — the crossing hands over
    cc(&e, 100);
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - (1.0 - 100.0 / 127.0)).abs() < 5e-3, "the inverted curve lands 1−travel: {v}");
}

#[test]
fn the_halves_cover_half_the_range() {
    // first half: the whole travel stays in the lower half of the fader
    let (e, mut rt) = bound(CcCurve::FirstHalf, 0, 0.1);
    run(&mut rt, 8);
    cc(&e, 1); // arms (0.5·1/127 ≈ 0.004, below)
    run(&mut rt, 8);
    cc(&e, 127); // 0.5 — the top of this binding's reach
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.5).abs() < 5e-3, "the first half tops out at half: {v}");
    drop(rt);
    // last half: travel 0 already sits at half, travel 1 at full
    let (e, mut rt) = bound(CcCurve::LastHalf, 0, 0.6);
    run(&mut rt, 8);
    cc(&e, 1); // arms (0.5 + 0.5/127 ≈ 0.504, below)
    run(&mut rt, 8);
    cc(&e, 64); // 0.5 + 0.5·64/127 ≈ 0.752
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - (0.5 + 0.5 * 64.0 / 127.0)).abs() < 5e-3, "the last half rises from half: {v}");
}

#[test]
fn a_switch_jumps_to_full_past_the_halfway_point() {
    let (e, mut rt) = bound(CcCurve::Switch, 0, 0.3);
    run(&mut rt, 8);
    cc(&e, 20); // arms (0, below)
    run(&mut rt, 8);
    cc(&e, 70); // 70/127 = 0.551 past the halfway point: the output jumps to full
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 1.0).abs() < 1e-4, "the switch lands full: {v}");
    // and back under it: full off
    cc(&e, 40);
    run(&mut rt, 60);
    let v = landed(&e);
    assert!(v < 1e-4, "the switch lands off: {v}");
}

#[test]
fn steppy_lands_on_its_levels() {
    let (e, mut rt) = bound(CcCurve::Steppy, 0, 0.3);
    run(&mut rt, 8);
    cc(&e, 10); // arms (step 0, below)
    run(&mut rt, 8);
    cc(&e, 100); // step 7 of 9 ≈ 0.778, across the anchor
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 7.0 / 9.0).abs() < 5e-3, "steppy lands on its step: {v}");
    cc(&e, 127); // the top of the travel is the top step
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 1.0).abs() < 5e-3, "steppy reaches full: {v}");
}

#[test]
fn a_smoothing_time_slows_the_landing() {
    // two identical setups, one with FL's Time field at 1 s, one with the default glide.
    // The fader position each commits is the glide mid-flight: shortly after the same
    // jump the fast one is nearly there, the slow one has barely left the anchor.
    let jump = |time_ms: u32| -> (f32, f32) {
        let (e, mut rt) = bound(CcCurve::Linear, time_ms, 0.5);
        run(&mut rt, 8);
        cc(&e, 10); // arms (0.079, below)
        run(&mut rt, 8);
        cc(&e, 120); // 0.945, across the anchor
        let soon = {
            run(&mut rt, 8); // ~43 ms in
            landed(&e)
        };
        run(&mut rt, 600); // ~3.2 s: both arrive by now (the snap holds at the target)
        let end = landed(&e);
        (soon, end)
    };
    let (fast_soon, fast_end) = jump(0);
    let (slow_soon, slow_end) = jump(2000);
    assert!(fast_soon > 0.8, "the default glide is nearly there within 43 ms: {fast_soon}");
    assert!(slow_soon < 0.56, "the 2 s smoothing barely moved in 43 ms: {slow_soon}");
    assert!((fast_end - 0.945).abs() < 5e-3, "the fast glide lands the jump: {fast_end}");
    assert!((slow_end - 0.945).abs() < 5e-3, "the slow glide lands it too, later: {slow_end}");
}

#[test]
fn the_op_clamps_an_out_of_range_smoothing_time() {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    e.apply(&[Op::SetCcMaps { maps: vec![map(CcCurve::Linear, 99_999)] }], false, None).unwrap();
    assert_eq!(e.project().cc_maps[0].time_ms, 2000, "the cap holds");
    e.apply(&[Op::SetCcMaps { maps: vec![map(CcCurve::Steppy, 250)] }], false, None).unwrap();
    assert_eq!(e.project().cc_maps[0].time_ms, 250);
    assert_eq!(e.project().cc_maps[0].curve, CcCurve::Steppy);
}

#[test]
fn a_half_range_picks_up_at_its_reachable_edge() {
    // the fader sits at unity (0.7937), outside the span First half can reach (0..0.5):
    // partial sweeps must not engage, a deliberate sweep to the edge hands over
    let (e, mut rt) = bound(CcCurve::FirstHalf, 0, VOL_UNITY);
    run(&mut rt, 8);
    cc(&e, 40); // arms (mapped 0.157, below)
    run(&mut rt, 8);
    cc(&e, 100); // mapped 0.394 — never crosses unity, and the edge is still far
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - VOL_UNITY).abs() < 1e-3, "a partial sweep of an out-of-reach binding engages nothing: {v}");
    cc(&e, 127); // the top of the travel IS the edge: the controller takes over here
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.5).abs() < 5e-3, "the sweep to the edge hands the binding over: {v}");
}

#[test]
fn a_last_half_binding_picks_up_from_below_its_floor() {
    // anchored below the half (0.2 < 0.5): nothing until the travel reaches the edge,
    // which for Last half is the BOTTOM of its travel
    let (e, mut rt) = bound(CcCurve::LastHalf, 0, 0.2);
    run(&mut rt, 8);
    cc(&e, 80); // arms (mapped 0.815, above)
    run(&mut rt, 8);
    cc(&e, 30); // mapped 0.618 — inside the span, but the crossing reads at the floor 0.5
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - VOL_UNITY).abs() < 1e-3, "still refused above the floor: {v}");
    cc(&e, 0); // the bottom of the travel is the reachable edge: hands over
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.5).abs() < 5e-3, "the sweep to the floor hands the binding over: {v}");
}

#[test]
fn a_loaded_map_clamps_its_smoothing_time_like_the_op() {
    // migrate is the load choke point: a hand-edited file cannot smuggle in a smoothing
    // time that would glide for weeks (the binding would read as dead)
    let mut p = Project::routed();
    p.cc_maps.push(map(CcCurve::LogScale, 99_999));
    let e = Engine::new(p, Arc::new(NoPlugins));
    assert_eq!(e.project().cc_maps[0].time_ms, 2000, "the load clamps like the op");
    assert_eq!(e.project().cc_maps[0].curve, CcCurve::LogScale);
}

#[test]
fn a_smoothing_time_is_how_long_the_landing_takes() {
    // 500 ms: well short of it the value is still on its way, a little after it, it is there
    let (e, mut rt) = bound(CcCurve::Linear, 500, 0.5);
    run(&mut rt, 8);
    cc(&e, 10);
    run(&mut rt, 8);
    cc(&e, 120); // 0.945
    run(&mut rt, 47); // ~250 ms
    let half = landed(&e);
    assert!(half < 0.93, "halfway through the time it is still gliding: {half}");
    run(&mut rt, 94); // ~750 ms in all
    let end = landed(&e);
    assert!((end - 0.945).abs() < 5e-3, "it lands within about the time: {end}");
}

#[test]
fn changing_or_undoing_a_formula_keeps_the_controller_engaged() {
    let (e, mut rt) = bound(CcCurve::Linear, 0, 0.5);
    run(&mut rt, 8);
    cc(&e, 10);
    run(&mut rt, 8);
    cc(&e, 100); // across the anchor: picked up
    run(&mut rt, 60);
    // a formula edit, then its undo: both rebuild the timeline with the same link
    e.apply(&[Op::SetCcMaps { maps: vec![map(CcCurve::LogScale, 0)] }], false, None).unwrap();
    run(&mut rt, 8);
    assert!(e.undo());
    run(&mut rt, 8);
    cc(&e, 40); // linear again: 40/127
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 40.0 / 127.0).abs() < 5e-3, "the controller still drives the fader: {v}");
}

#[test]
fn a_linear_partial_range_does_not_pick_up_a_parameter_outside_it() {
    // range 0.2..0.4, fader at 0.8: the knob resting at its top and nudged down must not
    // drag the fader down across the gap
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let m = MidiMap { min: 0.2, max: 0.4, ..map(CcCurve::Linear, 0) };
    e.apply(&[Op::SetCcMaps { maps: vec![m] }], false, None).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.midi_configure(None, true);
    let before = e.project().inserts[0].vol; // unity, 0.794: outside the range
    e.cc_learn_arm(CC, None, before, None);
    run(&mut rt, 8);
    cc(&e, 127);
    run(&mut rt, 8);
    cc(&e, 126);
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - before).abs() < 1e-4, "the fader stays where it was: {v}");
}

#[test]
fn a_half_curve_picks_up_on_arriving_at_its_edge_not_on_leaving_it() {
    // first half, fader at unity (0.794): its reach tops out at 0.5
    let (e, mut rt) = bound(CcCurve::FirstHalf, 0, 0.7937);
    let before = e.project().inserts[0].vol;
    run(&mut rt, 8);
    cc(&e, 127); // resting at the edge
    run(&mut rt, 8);
    cc(&e, 120); // leaving it: no hand-over
    run(&mut rt, 60);
    assert!((landed(&e) - before).abs() < 1e-4, "leaving the edge hands nothing over");
    cc(&e, 127); // arriving at it: the controller takes over
    run(&mut rt, 60);
    let v = landed(&e);
    assert!((v - 0.5).abs() < 5e-3, "arriving at the edge picks up: {v}");
}
