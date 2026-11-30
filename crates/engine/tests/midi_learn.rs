//! MIDI learn: a learned CC binding drives its parameter through the shared automation
//! seam — FL-style pickup (the controller takes over only once its own position crosses
//! the value the parameter sits at, so linking never jumps the mix) and a short glide.

use std::sync::Arc;
use tempfile::tempdir;
use wave_engine::*;

const SR: f32 = 48000.0;
const BLOCK: usize = 256;
const CC: u8 = 7;

/// A routed project with a constant 440 Hz tone through the master (no limiter) and
/// CC 7 learned onto the master insert's volume, whose pickup anchor is `anchor`
/// (normalized fader position; unity gain sits at 0.7937). The transport plays; the
/// returned `Rt` is the live stream (every engine call after `create_rt` rides its ring).
fn tone_with_master_cc7(anchor: f32) -> (Arc<Engine>, Rt) {
    let dir = tempdir().unwrap();
    let wav = dir.path().join("a440.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for i in 0..SR as u32 {
        w.write_sample((i as f64 / SR as f64 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5).unwrap();
    }
    w.finalize().unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (srcs, ..) = e.import_audio(&[wav], None).unwrap();
    let p = e.project();
    let id = p.next_id;
    let ch = Channel {
        id,
        name: "A440".into(),
        color: "#47b8a8".into(),
        src: ChannelSrc::Sample { source: srcs[0], sampler: SamplerState::default(), slices: vec![] },
        vol: VOL_UNITY,
        pan: 0.0,
        mute: false,
        solo: false,
        insert: None,
        root: SAMPLE_ROOT,
        group: None,
    };
    let pat = Pattern {
        id: 50,
        name: "tone".into(),
        color: "#fff".into(),
        len: 16.0,
        min_len: 16.0,
        bar: 4.0,
        notes: vec![Note::new(id, 0.0, 8.0, None)],
        swing: 0.0,
        channel_loops: std::collections::BTreeMap::new(),
    };
    let lim: Vec<Op> = p.inserts[0].fx.iter().map(|f| Op::RemoveFx { fx_id: f.id }).collect();
    let clip = Clip {
        id: 60,
        track: 0,
        start: 0.0,
        len: 16.0,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: 50,
        muted: false,
        gain: 0.0,
        fade_in: 0.0,
        fade_out: 0.0,
        pan: 0.0,
        norm: false,
        rev: false,
        tune: None,
        stretch: 1.0,
        resample: false,
        follow_tempo: false,
        pitch: 0.0,
        insert: None,
        warp: Vec::new(),
        root: 60,
    };
    e.apply(
        &[
            lim.as_slice(),
            &[Op::PutChannel { channel: ch, index: None }, Op::PutPattern { pattern: pat }, Op::PutClips { clips: vec![clip] }],
        ]
        .concat(),
        false,
        None,
    )
    .unwrap();
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap { id: 1, cc: CC, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true }],
        }],
        false,
        None,
    )
    .unwrap();
    let rt = e.create_rt(SR, BLOCK);
    e.midi_configure(None, true);
    e.cc_learn_arm(CC, anchor, None);
    e.play(0.0);
    (e, rt)
}

/// The loudest sample of the next `blocks` output blocks.
fn peak_of(rt: &mut Rt, blocks: usize) -> f32 {
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut peak = 0f32;
    for _ in 0..blocks {
        rt.process(&mut l, &mut r, None);
        peak = peak.max(l.iter().fold(0f32, |a, &v| a.max(v.abs())));
    }
    peak
}

/// One controller move on CC 7.
fn cc(e: &Engine, val: u8) {
    e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: CC, value: val });
}

#[test]
fn a_learned_cc_takes_over_only_after_crossing_then_glide_lands() {
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    assert!(base > 0.05, "the tone reached the master: {base}");
    // first event arms the controller (direction reference), the second moves up but its
    // position (45/127 = 0.354) is far below the parameter (0.8): pickup refuses — the mix
    // must not jump
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 45);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "a CC below the parameter must not move it");
    // still below after the refused step
    cc(&e, 50);
    assert!((peak_of(&mut rt, 6) - base).abs() < base * 0.03, "no creep from refused CCs");
    // past the anchor (110/127 = 0.866 > 0.8): the controller takes over and glides —
    // the master gain lands at fader_gain(0.866) = 2·0.866³ ≈ 1.30× the unity baseline
    cc(&e, 110);
    let mut last = 0f32;
    for _ in 0..12 {
        last = peak_of(&mut rt, 1);
    }
    assert!(last > base * 1.2, "the glide is on its way up: {last} vs {base}");
    let landed = peak_of(&mut rt, 24);
    assert!((landed - base * 1.30).abs() < base * 0.06, "the fader lands at the mapped CC position: {landed} vs {}", base * 1.30);
    e.stop().unwrap();
}

#[test]
fn a_controller_below_the_parameter_must_not_drag_it_down() {
    let (e, mut rt) = tone_with_master_cc7(0.7937);
    let base = peak_of(&mut rt, 20);
    assert!(base > 0.05, "the tone reached the master: {base}");
    // moving down from below the parameter (100→90→60, positions 0.709 / 0.472) refuses:
    // FL pickup — the knob never drags the fader down to meet itself
    cc(&e, 100);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 90);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "a downward CC below the parameter refuses");
    cc(&e, 60);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "more downward travel keeps refusing");
    // a small step up from below still refuses (60→61, 0.480 < 0.79)
    cc(&e, 61);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "upward travel below the parameter refuses too");
    // crossing the parameter takes over, and the glide must never dip below where it was
    cc(&e, 105);
    let mut floor = f32::MAX;
    for _ in 0..30 {
        floor = floor.min(peak_of(&mut rt, 1));
    }
    // 105/127 = 0.827 → fader gain 2·0.827³ ≈ 1.13× the unity baseline
    assert!(
        (peak_of(&mut rt, 4) - base * 1.13).abs() < base * 0.06,
        "the fader lands at the mapped position: {} vs {}",
        peak_of(&mut rt, 1),
        base * 1.13
    );
    assert!(floor > base * 0.95, "the glide never dips: floor {floor} vs base {base}");
    e.stop().unwrap();
}

#[test]
fn an_unrelated_edit_keeps_a_running_glide_going() {
    // a timeline swap (here: a loop change) must not cut a glide that is mid-flight on an
    // unchanged binding — only a replaced binding re-arms
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 110); // crossing engages: the glide is now on its way to 0.866
    let _ = peak_of(&mut rt, 3);
    // an unrelated project edit lands mid-glide (a loop change swaps the timeline)
    e.apply(&[Op::SetLoop { range: Some(LoopRange { a: 0.0, b: 8.0 }) }], false, None).unwrap();
    let landed = peak_of(&mut rt, 30);
    assert!(
        (landed - base * 1.30).abs() < base * 0.08,
        "the glide survived the unrelated swap and still lands: {landed} vs {}",
        base * 1.30
    );
    e.stop().unwrap();
}

#[test]
fn a_late_anchor_arms_a_restored_binding_after_a_reload() {
    // a project with a binding lands in a running Rt (reload/undo): the UI arms the
    // parameter's position afterwards, and pickup must hold to THAT value, not to the
    // 0.5 a stateless binding would guess
    let dir = tempdir().unwrap();
    let wav = dir.path().join("a440.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for i in 0..SR as u32 {
        w.write_sample((i as f64 / SR as f64 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5).unwrap();
    }
    w.finalize().unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (srcs, ..) = e.import_audio(&[wav], None).unwrap();
    let p = e.project();
    let id = p.next_id;
    let ch = Channel {
        id,
        name: "A440".into(),
        color: "#47b8a8".into(),
        src: ChannelSrc::Sample { source: srcs[0], sampler: SamplerState::default(), slices: vec![] },
        vol: VOL_UNITY,
        pan: 0.0,
        mute: false,
        solo: false,
        insert: None,
        root: SAMPLE_ROOT,
        group: None,
    };
    let pat = Pattern {
        id: 50,
        name: "tone".into(),
        color: "#fff".into(),
        len: 16.0,
        min_len: 16.0,
        bar: 4.0,
        notes: vec![Note::new(id, 0.0, 8.0, None)],
        swing: 0.0,
        channel_loops: std::collections::BTreeMap::new(),
    };
    let clip = Clip {
        id: 60,
        track: 0,
        start: 0.0,
        len: 16.0,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: 50,
        muted: false,
        gain: 0.0,
        fade_in: 0.0,
        fade_out: 0.0,
        pan: 0.0,
        norm: false,
        rev: false,
        tune: None,
        stretch: 1.0,
        resample: false,
        follow_tempo: false,
        pitch: 0.0,
        insert: None,
        warp: Vec::new(),
        root: 60,
    };
    let lim: Vec<Op> = p.inserts[0].fx.iter().map(|f| Op::RemoveFx { fx_id: f.id }).collect();
    e.apply(
        &[
            lim.as_slice(),
            &[Op::PutChannel { channel: ch, index: None }, Op::PutPattern { pattern: pat }, Op::PutClips { clips: vec![clip] }],
        ]
        .concat(),
        false,
        None,
    )
    .unwrap();
    // the binding comes with the project (loaded), the Rt runs, THEN the UI arms the
    // parameter's true position (0.9 — above unity)
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap { id: 1, cc: CC, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true }],
        }],
        false,
        None,
    )
    .unwrap();
    let mut rt = e.create_rt(SR, BLOCK);
    e.midi_configure(None, true);
    e.cc_learn_arm(CC, 0.9, None);
    e.play(0.0);
    let base = peak_of(&mut rt, 20);
    assert!(base > 0.05, "the tone reached the master: {base}");
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    // 70/127 = 0.551: past the 0.5 a stateless binding would guess, far below the true 0.9
    cc(&e, 70);
    assert!((peak_of(&mut rt, 10) - base).abs() < base * 0.03, "the late anchor holds: no engage at the guessed crossing");
    // crossing the real 0.9 (120/127 = 0.945) engages and lands at 2·0.945³ ≈ 1.69×
    cc(&e, 120);
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.69).abs() < base * 0.1, "the controller takes over from the real position: {landed} vs {}", base * 1.69);
    e.stop().unwrap();
}

#[test]
fn a_repeated_controller_value_engages_nothing() {
    // a wiggle that comes back to the same value is not a crossing: engaging on it would
    // drag the parameter to a far knob position without ever sweeping across it
    let (e, mut rt) = tone_with_master_cc7(0.7937);
    let base = peak_of(&mut rt, 20);
    cc(&e, 40); // arms the controller (direction reference only)
    let _ = peak_of(&mut rt, 6);
    cc(&e, 40); // the same value again: d == 0 engages nothing
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "a repeated value must not engage");
    // one step up from there still refuses (40 -> 41 sweeps nowhere near the anchor)
    cc(&e, 41);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "no engagement from a far step");
    // the real crossing still takes over
    cc(&e, 110);
    let landed = peak_of(&mut rt, 30);
    assert!(landed > base * 1.2, "the crossing engages: {landed} vs {base}");
    e.stop().unwrap();
}

#[test]
fn removing_and_relearning_the_same_cc_starts_fresh() {
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    // engage and glide part-way, then remove the binding mid-flight
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 110);
    let _ = peak_of(&mut rt, 3);
    e.apply(&[Op::SetCcMaps { maps: vec![] }], false, None).unwrap();
    // re-learn the SAME CC onto the SAME target: the removed binding's glide and pickup
    // must be gone — the fresh arm (0.8) and a fresh direction recording govern
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap { id: 2, cc: CC, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true }],
        }],
        false,
        None,
    )
    .unwrap();
    e.cc_learn_arm(CC, 0.8, None);
    // the fader stays where the removed binding left it (its writes carried), but nothing
    // GLIDES: two windows read the same level without a new anchor or a knob move
    let p1 = peak_of(&mut rt, 10);
    let p2 = peak_of(&mut rt, 10);
    assert!((p1 - p2).abs() < p1 * 0.03, "no stale glide writes before pickup: {p1} vs {p2}");
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    // a step that would cross the OLD glide's 0.866 but not the new 0.8 anchor's reach
    // from below refuses (0.394..0.433 sweeps neither): the level stays frozen
    cc(&e, 55);
    assert!((peak_of(&mut rt, 8) - p1).abs() < p1 * 0.03, "pickup waits for the new anchor");
    // the real crossing takes over and lands at the mapped position
    cc(&e, 110);
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.30).abs() < base * 0.08, "the fresh binding engages: {landed} vs {}", base * 1.30);
    e.stop().unwrap();
}

#[test]
fn an_anchor_arriving_after_the_first_step_still_governs_pickup() {
    // a hosted plugin's value is fetched async: a CC step can land while the anchor is
    // still in flight — the late anchor must re-arm the unpicked binding, so the next
    // steps judge against the true position (a reused Rt, not a fresh one)
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    cc(&e, 40); // lands while the "lookup" is pending: arms the direction at the default
    let _ = peak_of(&mut rt, 6);
    e.cc_learn_arm(CC, 0.9, None); // the fetched anchor arrives: re-arms the unpicked binding
    let _ = peak_of(&mut rt, 2);
    cc(&e, 50); // fresh direction recording against 0.9
    let _ = peak_of(&mut rt, 6);
    cc(&e, 60); // sweeps 0.394..0.472, nowhere near 0.9: refuses
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "the late anchor governs: no engage at the guessed crossing");
    cc(&e, 120); // 0.945 crosses the true 0.9
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.69).abs() < base * 0.1, "the crossing engages from the true position: {landed} vs {}", base * 1.69);
    e.stop().unwrap();
}

#[test]
fn a_parked_binding_engages_nothing_until_its_anchor_arrives() {
    // a hosted plugin's value is fetched async: while parked, even a genuine crossing of
    // the guessed 0.5 anchor must not engage — only the real anchor un-parks the binding
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    e.cc_learn_park(CC);
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 70); // 0.551 crosses the 0.5 a stateless binding would guess: parked refuses
    assert!((peak_of(&mut rt, 10) - base).abs() < base * 0.03, "parked: no engage at the guessed crossing");
    cc(&e, 71);
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "parked: still nothing");
    // the fetched anchor arrives: the binding un-parks at the true 0.9 and judges from it
    e.cc_learn_arm(CC, 0.9, None);
    let _ = peak_of(&mut rt, 2);
    cc(&e, 50); // fresh direction recording against 0.9
    let _ = peak_of(&mut rt, 6);
    cc(&e, 60); // sweeps 0.394..0.472: far below 0.9, refuses
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "the true anchor governs after un-parking");
    cc(&e, 120); // 0.945 crosses the real 0.9
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.69).abs() < base * 0.1, "the crossing engages from the true position: {landed} vs {}", base * 1.69);
    e.stop().unwrap();
}

#[test]
fn an_anchor_for_a_project_the_engine_moved_past_is_dropped() {
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let rev = e.revision();
    let base = peak_of(&mut rt, 20);
    // the right revision arms; a stale one (any project but this one) is dropped at
    // execution time and the previous arm keeps governing
    e.cc_learn_arm(CC, 0.9, Some(rev));
    e.cc_learn_arm(CC, 0.2, Some(rev + 5));
    let _ = peak_of(&mut rt, 2);
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 60); // sweeps 0.394..0.472: crosses 0.2 (the stale arm) but not 0.9 (the live one)
    assert!((peak_of(&mut rt, 8) - base).abs() < base * 0.03, "the stale anchor was dropped: no engage at 0.2's crossing");
    cc(&e, 120); // crosses the live 0.9
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.69).abs() < base * 0.1, "the live anchor engages: {landed} vs {}", base * 1.69);
    e.stop().unwrap();
}

#[test]
fn a_target_moved_between_ccs_and_back_starts_fresh() {
    // CC 7 mid-glide → the target moves to CC 8 → back to CC 7: the old CC 7 state
    // (glide, picked, seen) must be gone, or it would resume over the new learn
    let (e, mut rt) = tone_with_master_cc7(0.8);
    let base = peak_of(&mut rt, 20);
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 110);
    let _ = peak_of(&mut rt, 3);
    let map_on = |cc: u8, id: Id| MidiMap { id, cc, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true };
    e.apply(&[Op::SetCcMaps { maps: vec![map_on(8, 2)] }], false, None).unwrap();
    e.apply(&[Op::SetCcMaps { maps: vec![map_on(7, 3)] }], false, None).unwrap();
    e.cc_learn_arm(CC, 0.8, None);
    let p1 = peak_of(&mut rt, 10);
    let p2 = peak_of(&mut rt, 10);
    assert!((p1 - p2).abs() < p1 * 0.03, "no stale glide resumes: {p1} vs {p2}");
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 55); // sweeps 0.394..0.433: refuses against the fresh 0.8 anchor
    assert!((peak_of(&mut rt, 8) - p1).abs() < p1 * 0.03, "pickup waits for the fresh anchor");
    cc(&e, 110);
    let landed = peak_of(&mut rt, 30);
    assert!((landed - base * 1.30).abs() < base * 0.08, "the fresh binding engages: {landed} vs {}", base * 1.30);
    e.stop().unwrap();
}

#[test]
fn a_landed_value_holds_the_parameter_while_stopped() {
    // the hold is audible while STOPPED through the typing piano: the audition plays
    // through the master insert, whose fader the knob holds at its mapped position
    let dir = tempdir().unwrap();
    let wav = dir.path().join("a440.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for i in 0..SR as u32 {
        w.write_sample((i as f64 / SR as f64 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5).unwrap();
    }
    w.finalize().unwrap();
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let (srcs, ..) = e.import_audio(&[wav], None).unwrap();
    let p = e.project();
    let id = p.next_id;
    let ch = Channel {
        id,
        name: "A440".into(),
        color: "#47b8a8".into(),
        src: ChannelSrc::Sample { source: srcs[0], sampler: SamplerState::default(), slices: vec![] },
        vol: VOL_UNITY,
        pan: 0.0,
        mute: false,
        solo: false,
        insert: None,
        root: SAMPLE_ROOT,
        group: None,
    };
    let lim: Vec<Op> = p.inserts[0].fx.iter().map(|f| Op::RemoveFx { fx_id: f.id }).collect();
    e.apply(&[lim.as_slice(), &[Op::PutChannel { channel: ch, index: None }]].concat(), false, None).unwrap();
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap { id: 1, cc: CC, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true }],
        }],
        false,
        None,
    )
    .unwrap();
    let mut rt = e.create_rt(SR, BLOCK);
    e.midi_configure(None, true);
    e.cc_learn_arm(CC, 0.8, None);
    // stopped: an audition plays a short note through the unity master
    // (fader_gain(0.7937) = 1.0); its 0.35 s cut means each probe dies by itself
    e.note_audition(id, Some(60), 1.0, None).unwrap();
    let unity = peak_of(&mut rt, 30);
    let _ = peak_of(&mut rt, 80);
    assert!(unity > 0.05, "the audition sounds at unity: {unity}");
    // the knob crosses 0.8 and lands at 0.945: fader_gain = 2·0.945³ ≈ 1.69× the unity key
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 120);
    let _ = peak_of(&mut rt, 30);
    let _ = peak_of(&mut rt, 80);
    e.note_audition(id, Some(60), 1.0, None).unwrap();
    let held = peak_of(&mut rt, 30);
    assert!((held - unity * 1.69).abs() < unity * 0.12, "the stopped hold is audible: {held} vs {} (unity {unity})", unity * 1.69);
}

#[test]
fn migrate_drops_reserved_maps_and_repairs_the_id_counter() {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let mut v = serde_json::to_value(e.project()).unwrap();
    // a hand-edited file: the pedal bound to a parameter, and a binding whose id the
    // project's counter never reached
    v["ccMaps"] = serde_json::json!([
        { "id": 70, "cc": 64, "target": { "kind": "insertVol", "id": 0 }, "min": 0.0, "max": 1.0, "enabled": true },
        { "id": 900, "cc": 7, "target": { "kind": "insertVol", "id": 0 }, "min": 0.0, "max": 1.0, "enabled": true }
    ]);
    let mut p = Project::from_json(v).unwrap();
    p.migrate();
    assert_eq!(p.cc_maps.len(), 1, "the reserved CC is dropped (a later learn must pass the op)");
    assert_eq!(p.cc_maps[0].cc, 7);
    assert!(p.next_id > 900, "the counter moves past the retained map's id: {}", p.next_id);
    // and a learn commit on the migrated project is accepted (the reserved map would have
    // poisoned the whole list)
    let e2 = Engine::new(p, Arc::new(NoPlugins));
    e2.apply(
        &[Op::SetCcMaps {
            maps: vec![
                MidiMap { id: 900, cc: 7, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true },
                MidiMap { id: 901, cc: 8, target: AutoTarget::InsertPan { id: 0 }, min: 0.0, max: 1.0, enabled: true },
            ],
        }],
        false,
        None,
    )
    .unwrap();
    assert_eq!(e2.project().cc_maps.len(), 2, "the learn lands on the migrated project");
}

#[test]
fn a_disabled_map_is_inert_and_the_op_validates_the_bindings() {
    let (e, mut rt) = tone_with_master_cc7(0.7937);
    // disable the map: the same controller now does nothing
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap { id: 1, cc: CC, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: false }],
        }],
        false,
        None,
    )
    .unwrap();
    let base = peak_of(&mut rt, 20);
    cc(&e, 40);
    let _ = peak_of(&mut rt, 6);
    cc(&e, 110);
    assert!((peak_of(&mut rt, 16) - base).abs() < base * 0.03, "a disabled map never drives");
    e.stop().unwrap();

    // op validation: reserved CCs and the map count are refused; ranges clamp; one map per CC
    let mk = |cc: u8, target: AutoTarget| MidiMap { id: cc as Id + 10, cc, target, min: 0.0, max: 1.0, enabled: true };
    let err = e.apply(&[Op::SetCcMaps { maps: vec![mk(64, AutoTarget::InsertVol { id: 0 })] }], false, None).unwrap_err();
    assert!(err.to_string().contains("reserved"), "the pedal CC is refused: {err}");
    let many: Vec<MidiMap> = (0u8..=127).filter(|c| !RESERVED_CCS.contains(c)).map(|c| mk(c, AutoTarget::InsertVol { id: 0 })).collect();
    assert_eq!(many.len(), 124);
    // the cap counts the raw list (like the tempo op's): 124 legal + 5 repeats = refused
    // before the per-CC dedupe collapses them
    let err = e
        .apply(
            &[Op::SetCcMaps { maps: many.into_iter().chain((0..5).map(|_| mk(CC, AutoTarget::InsertPan { id: 0 }))).collect() }],
            false,
            None,
        )
        .unwrap_err();
    assert!(err.to_string().contains("at most"), "over the cap refused: {err}");
    // a CC beyond 127 is refused (parse can never produce one; project data must not
    // reach the audio thread's 128-slot per-CC state)
    let err = e.apply(&[Op::SetCcMaps { maps: vec![mk(200, AutoTarget::InsertVol { id: 0 })] }], false, None).unwrap_err();
    assert!(err.to_string().contains("out of range"), "cc > 127 refused: {err}");
    // a non-finite endpoint reads as the default full range (clamp passes NaN through)
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![MidiMap {
                id: 120,
                cc: CC,
                target: AutoTarget::InsertVol { id: 0 },
                min: f32::NAN,
                max: f32::INFINITY,
                enabled: true,
            }],
        }],
        false,
        None,
    )
    .unwrap();
    let nan_maps = e.project().cc_maps.clone();
    assert_eq!(nan_maps.len(), 1);
    assert_eq!((nan_maps[0].min, nan_maps[0].max), (0.0, 1.0), "NaN/∞ normalize to the full range");
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![
                mk(CC, AutoTarget::InsertVol { id: 0 }),
                MidiMap { id: 99, cc: CC, target: AutoTarget::InsertPan { id: 0 }, min: 0.8, max: 0.2, enabled: true },
            ],
        }],
        false,
        None,
    )
    .unwrap();
    let maps = &e.project().cc_maps;
    assert_eq!(maps.len(), 1, "a repeated CC replaces (the learn moves a binding)");
    assert_eq!(maps[0].target, AutoTarget::InsertPan { id: 0 }, "the last map for a CC wins");
    assert_eq!((maps[0].min, maps[0].max), (0.2, 0.8), "an inverted range swaps, not collapses");
    // undo walks back every binding change (the disable set, then the learned one)
    while e.undo() {}
    assert!(e.project().cc_maps.is_empty(), "undo clears the bindings");
}

#[test]
fn bindings_survive_a_save_and_load_and_migrate_dedupes_a_hand_edited_file() {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    e.apply(
        &[Op::SetCcMaps {
            maps: vec![
                MidiMap { id: 1, cc: 7, target: AutoTarget::InsertVol { id: 0 }, min: 0.0, max: 1.0, enabled: true },
                MidiMap { id: 2, cc: 10, target: AutoTarget::Mix { fx_id: 5 }, min: 0.0, max: 1.0, enabled: true },
            ],
        }],
        false,
        None,
    )
    .unwrap();
    let mut v = serde_json::to_value(e.project()).unwrap();
    // a hand-edited file: a repeated CC (last wins), an out-of-range range and a CC
    // number no device can send (migrate drops it — a file is data, nothing refuses)
    v["ccMaps"].as_array_mut().unwrap().push(serde_json::json!({
        "id": 3, "cc": 7, "target": { "kind": "insertPan", "id": 0 }, "min": -3.0, "max": 5.0, "enabled": true
    }));
    v["ccMaps"].as_array_mut().unwrap().push(serde_json::json!({
        "id": 4, "cc": 200, "target": { "kind": "insertVol", "id": 0 }, "min": 0.9, "max": 0.1, "enabled": true
    }));
    let mut p = Project::from_json(v).unwrap();
    p.migrate();
    assert_eq!(p.cc_maps.len(), 2, "one map per CC after migrate; cc 200 is dropped");
    assert_eq!(p.cc_maps.iter().find(|m| m.cc == 7).unwrap().target, AutoTarget::InsertPan { id: 0 });
    let kept = p.cc_maps.iter().find(|m| m.cc == 7).unwrap();
    assert_eq!((kept.min, kept.max), (0.0, 1.0), "out-of-range endpoints clamp into 0..1");
    let cc10 = p.cc_maps.iter().find(|m| m.cc == 10).unwrap();
    assert_eq!((cc10.min, cc10.max), (0.0, 1.0), "the stored full range stays");
    assert!(p.cc_maps.iter().all(|m| m.cc <= 127), "no out-of-range CC survives migrate");
    assert_eq!(p.version, PROJECT_VERSION, "the loaded file carries the current format");
}
