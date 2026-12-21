//! Controller kinds and channels: a binding listens to one MIDI channel (or any), and to a
//! knob (absolute, FL-style pickup), an endless encoder (relative steps, no pickup) or a
//! button (toggle / follow). The engine keeps each active binding in a runtime slot of its
//! own, so the same CC on two channels drives two parameters and an unrelated rebuild keeps
//! a binding's pickup.

use std::sync::Arc;
use wave_engine::*;

const SR: f32 = 48000.0;
const BLOCK: usize = 256;
const CC: u8 = 20;

fn map(id: Id, channel: Option<u8>, control: CcControl, target: AutoTarget) -> MidiMap {
    MidiMap { id, cc: CC, channel, control, target, min: 0.0, max: 1.0, enabled: true, curve: CcCurve::Linear, time_ms: 0 }
}

const VOL: AutoTarget = AutoTarget::InsertVol { id: 0 };
const PAN: AutoTarget = AutoTarget::InsertPan { id: 0 };

/// A project with `maps` and a live stream; nothing is armed.
fn live(maps: Vec<MidiMap>) -> (Arc<Engine>, Rt) {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    e.apply(&[Op::SetCcMaps { maps }], false, None).unwrap();
    let rt = e.create_rt(SR, BLOCK);
    e.midi_configure(None, true);
    (e, rt)
}

/// Lets the glide land (≈ 0.25 s) and commits what landed to the project.
fn settle(e: &Engine, rt: &mut Rt) {
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    for _ in 0..50 {
        rt.process(&mut l, &mut r, None);
    }
    e.flush_midi_cc();
}

fn send(e: &Engine, rt: &mut Rt, ch: u8, value: u8) {
    e.midi_event(midi::MidiMsg::Controller { ch, cc: CC, value });
    settle(e, rt);
}

fn vol(e: &Engine) -> f32 {
    e.project().inserts[0].vol
}
/// The master pan as the normalized automation value (0 = hard left, 1 = hard right).
fn pan(e: &Engine) -> f32 {
    (e.project().inserts[0].pan + 1.0) * 0.5
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn the_same_cc_on_two_channels_drives_two_parameters() {
    let (e, mut rt) = live(vec![map(1, Some(0), CcControl::Knob, VOL), map(2, Some(1), CcControl::Knob, PAN)]);
    let (v0, p0) = (vol(&e), pan(&e));
    e.cc_learn_arm(CC, Some(0), v0, None);
    e.cc_learn_arm(CC, Some(1), p0, None);
    // channel 2 sweeps across the pan (0.5): the pan follows, the volume stays
    send(&e, &mut rt, 1, 40);
    send(&e, &mut rt, 1, 127);
    assert!(near(pan(&e), 1.0), "channel 2 drives the pan: {}", pan(&e));
    assert_eq!(vol(&e), v0, "channel 2 leaves the volume alone");
    // channel 1 sweeps across the fader
    send(&e, &mut rt, 0, 60);
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 1.0), "channel 1 drives the volume: {}", vol(&e));
    assert!(near(pan(&e), 1.0), "and leaves the pan where channel 2 put it");
}

#[test]
fn a_channels_own_map_wins_and_any_channel_hears_the_rest() {
    let (e, mut rt) = live(vec![map(1, None, CcControl::Knob, VOL), map(2, Some(3), CcControl::Knob, PAN)]);
    let (v0, p0) = (vol(&e), pan(&e));
    e.cc_learn_arm(CC, None, v0, None);
    e.cc_learn_arm(CC, Some(3), p0, None);
    // channel 4 has its own map: only the pan moves
    send(&e, &mut rt, 3, 10);
    send(&e, &mut rt, 3, 0);
    send(&e, &mut rt, 3, 127);
    assert!(near(pan(&e), 1.0), "channel 4's own map: {}", pan(&e));
    assert_eq!(vol(&e), v0);
    // channel 6 has none: the any-channel map hears it
    send(&e, &mut rt, 5, 60);
    send(&e, &mut rt, 5, 127);
    assert!(near(vol(&e), 1.0), "the any-channel map: {}", vol(&e));
}

/// One step up and one step down in each encoder encoding.
fn steps(mode: EncoderMode) -> (u8, u8) {
    match mode {
        EncoderMode::TwosComplement => (1, 127),
        EncoderMode::BinaryOffset => (65, 63),
        EncoderMode::SignedBit => (1, 65),
    }
}

#[test]
fn encoders_step_from_where_the_parameter_is_and_stop_at_the_range() {
    for mode in [EncoderMode::TwosComplement, EncoderMode::BinaryOffset, EncoderMode::SignedBit] {
        assert_eq!(mode.steps(steps(mode).0), 1, "{mode:?} up");
        assert_eq!(mode.steps(steps(mode).1), -1, "{mode:?} down");
        let (e, mut rt) = live(vec![map(1, None, CcControl::Encoder { mode }, VOL)]);
        let v0 = vol(&e);
        let (up, down) = steps(mode);
        // no anchor yet: the encoder engages nothing
        send(&e, &mut rt, 0, up);
        assert_eq!(vol(&e), v0, "{mode:?}: inert until armed");
        e.cc_learn_arm(CC, None, v0, None);
        // no pickup: the very first tick moves, one 127th of the range each
        for _ in 0..5 {
            send(&e, &mut rt, 0, up);
        }
        assert!(near(vol(&e), v0 + 5.0 / 127.0), "{mode:?}: five ticks up from {v0}: {}", vol(&e));
        send(&e, &mut rt, 0, down);
        assert!(near(vol(&e), v0 + 4.0 / 127.0), "{mode:?}: one back: {}", vol(&e));
        // far past the top: it stops at the range's end
        for _ in 0..60 {
            e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: CC, value: up });
        }
        settle(&e, &mut rt);
        assert!(near(vol(&e), 1.0), "{mode:?}: clamped at the top: {}", vol(&e));
        for _ in 0..200 {
            e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: CC, value: down });
        }
        settle(&e, &mut rt);
        assert!(near(vol(&e), 0.0), "{mode:?}: clamped at the bottom: {}", vol(&e));
    }
}

#[test]
fn an_encoder_tick_spans_a_partial_range() {
    let m = MidiMap { min: 0.2, max: 0.4, ..map(1, None, CcControl::Encoder { mode: EncoderMode::BinaryOffset }, PAN) };
    let (e, mut rt) = live(vec![m]);
    e.cc_learn_arm(CC, None, 0.3, None);
    // the pan sits at 0.5, outside the range: the anchor is where the UI says it is
    send(&e, &mut rt, 0, 64 + 10);
    assert!(near(pan(&e), 0.3 + 10.0 * 0.2 / 127.0), "ten ticks of the 0.2-wide range: {}", pan(&e));
    send(&e, &mut rt, 0, 127);
    assert!(near(pan(&e), 0.4), "stops at the range's top: {}", pan(&e));
}

#[test]
fn a_toggle_button_flips_between_the_range_ends_on_each_press() {
    let (e, mut rt) = live(vec![map(1, None, CcControl::Button { mode: ButtonMode::Toggle }, VOL)]);
    let v0 = vol(&e); // ≈ 0.79: farther from 0 than from 1
    e.cc_learn_arm(CC, None, v0, None);
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 0.0), "the first press goes to the far end: {}", vol(&e));
    send(&e, &mut rt, 0, 0);
    assert!(near(vol(&e), 0.0), "a release changes nothing");
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 1.0), "the next press flips back: {}", vol(&e));
    // a held button repeating its value is still one press
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 1.0), "no flip without a release");
}

#[test]
fn a_follow_button_holds_the_top_while_pressed() {
    let m = MidiMap { min: 0.1, max: 0.9, ..map(1, None, CcControl::Button { mode: ButtonMode::Follow }, PAN) };
    let (e, mut rt) = live(vec![m]);
    e.cc_learn_arm(CC, None, pan(&e), None);
    send(&e, &mut rt, 0, 127);
    assert!(near(pan(&e), 0.9), "pressed: the range's top: {}", pan(&e));
    send(&e, &mut rt, 0, 0);
    assert!(near(pan(&e), 0.1), "released: its bottom: {}", pan(&e));
    // a latched button sends 127 and 0 on alternate presses: the same switch
    send(&e, &mut rt, 0, 127);
    assert!(near(pan(&e), 0.9));
}

#[test]
fn a_project_map_shadows_only_the_global_map_with_its_key() {
    let (e, mut rt) = live(vec![map(1, Some(0), CcControl::Knob, VOL)]);
    e.set_global_cc_maps(vec![map(1, Some(0), CcControl::Knob, PAN), map(2, Some(1), CcControl::Knob, PAN)]).unwrap();
    let (v0, p0) = (vol(&e), pan(&e));
    e.cc_learn_arm(CC, Some(0), v0, None);
    e.cc_learn_arm(CC, Some(1), p0, None);
    send(&e, &mut rt, 0, 60);
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 1.0), "the project's map drives channel 1: {}", vol(&e));
    assert_eq!(pan(&e), p0, "its global twin (same id, same key) is shadowed");
    send(&e, &mut rt, 1, 10);
    send(&e, &mut rt, 1, 127);
    assert!(near(pan(&e), 1.0), "the global map on channel 2 is not shadowed: {}", pan(&e));
}

#[test]
fn a_rebuild_keeps_an_unchanged_bindings_pickup_and_an_edit_starts_it_over() {
    let a = map(1, None, CcControl::Knob, VOL);
    let (e, mut rt) = live(vec![a.clone()]);
    e.cc_learn_arm(CC, None, vol(&e), None);
    send(&e, &mut rt, 0, 60);
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 1.0), "picked up");
    // another binding joins AHEAD of it in the list and the tempo changes: two rebuilds; the
    // knob stays engaged, so the next move lands at once (no crossing needed)
    let b = MidiMap { id: 2, cc: 21, ..map(2, None, CcControl::Knob, PAN) };
    e.apply(&[Op::SetCcMaps { maps: vec![b.clone(), a.clone()] }], false, None).unwrap();
    e.apply(&[Op::SetBpm { bpm: 97.0 }], false, None).unwrap();
    send(&e, &mut rt, 0, 30);
    assert!(near(vol(&e), 30.0 / 127.0), "still picked up after the rebuilds: {}", vol(&e));
    // an edited range is another link: it waits for its anchor again
    let edited = MidiMap { max: 0.5, ..a };
    e.apply(&[Op::SetCcMaps { maps: vec![b, edited] }], false, None).unwrap();
    let before = vol(&e);
    send(&e, &mut rt, 0, 0);
    send(&e, &mut rt, 0, 127);
    assert_eq!(vol(&e), before, "an edited binding is inert until re-armed");
    e.cc_learn_arm(CC, None, before, None);
    send(&e, &mut rt, 0, 0);
    send(&e, &mut rt, 0, 127);
    assert!(near(vol(&e), 0.5), "re-armed, it drives its new range: {}", vol(&e));
}

#[test]
fn old_maps_load_as_any_channel_knobs_and_new_fields_round_trip() {
    let old = map(1, None, CcControl::Knob, VOL);
    let json = serde_json::to_string(&old).unwrap();
    assert!(!json.contains("channel") && !json.contains("control"), "a plain knob writes what files always held: {json}");
    let back: MidiMap = serde_json::from_str(&json).unwrap();
    assert_eq!(back, old);
    let enc = map(2, Some(9), CcControl::Encoder { mode: EncoderMode::SignedBit }, PAN);
    let json = serde_json::to_string(&enc).unwrap();
    assert!(json.contains(r#""channel":9"#) && json.contains(r#""control":{"kind":"encoder","mode":"signedBit"}"#), "{json}");
    assert_eq!(serde_json::from_str::<MidiMap>(&json).unwrap(), enc);
    let btn = map(3, None, CcControl::Button { mode: ButtonMode::Follow }, PAN);
    assert!(serde_json::to_string(&btn).unwrap().contains(r#""control":{"kind":"button","mode":"follow"}"#));
}

#[test]
fn the_op_keys_maps_by_channel_and_cc() {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let bad = map(1, Some(16), CcControl::Knob, VOL);
    assert!(e.apply(&[Op::SetCcMaps { maps: vec![bad] }], false, None).is_err(), "channel 17 does not exist");
    let maps = vec![
        map(1, None, CcControl::Knob, VOL),
        map(2, Some(0), CcControl::Knob, PAN),
        MidiMap { target: PAN, ..map(3, None, CcControl::Knob, VOL) },
    ];
    e.apply(&[Op::SetCcMaps { maps }], false, None).unwrap();
    let kept = e.project().cc_maps;
    assert_eq!(kept.len(), 2, "the repeat of (any, 20) replaced the first: {kept:?}");
    assert!(kept.iter().any(|m| m.id == 3 && m.channel.is_none()));
    assert!(kept.iter().any(|m| m.id == 2 && m.channel == Some(0)));
    // a hand-edited file with a channel past 15 loads as any channel
    let norm = normalize_cc_maps(vec![map(4, Some(40), CcControl::Knob, VOL)]);
    assert_eq!(norm[0].channel, None);
}
