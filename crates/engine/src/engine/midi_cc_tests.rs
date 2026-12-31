//! Tests for the MIDI-CC bindings: slot assignment, pickup values and the project
//! write-back (the same value laws the audio thread's `rt::write_target` uses).

use super::*;
use crate::catalog::new_fx;
use crate::model::{CcControl, Channel, ChannelSrc, Track};
use crate::{FxKind, NoPlugins};
use std::sync::Arc;
use std::time::Instant;

// ---------------------------------------------------------------- fixtures

fn map(id: Id, cc: u8, target: AutoTarget) -> MidiMap {
    MidiMap {
        id,
        cc,
        channel: None,
        control: CcControl::Knob,
        target,
        min: 0.0,
        max: 1.0,
        enabled: true,
        curve: Default::default(),
        time_ms: 0,
    }
}

fn vol_map(id: Id, cc: u8, chan: Id) -> MidiMap {
    map(id, cc, AutoTarget::ChanVol { id: chan })
}

/// A project with one insert fx, one track and four channels of different kinds.
fn project() -> Project {
    let mut p = Project::empty();
    let fx_id = p.alloc_id();
    let mut fx = new_fx(fx_id, FxKind::Delay, p.bpm);
    fx.bands = Some(vec![crate::model::EqBand {
        on: true,
        kind: crate::model::BandType::Peak,
        f: 1000.0,
        g: 6.0,
        q: 1.0,
        slope: 0,
        place: crate::model::Placement::default(),
        dynamic: None,
    }]);
    p.inserts[0].fx.push(fx);
    let tid = p.alloc_id();
    p.tracks.push(Track::new(tid, "T", "#888888", p.inserts[0].id));
    p.channels.push(Channel::new(101, "Synth", "#ff0000", ChannelSrc::Synth { synth: Default::default() }));
    p.channels.push(Channel::new(102, "Keys", "#00ff00", ChannelSrc::Keys { keys: Default::default() }));
    p.channels.push(Channel::new(103, "Box", "#0000ff", ChannelSrc::MusicBox { music_box: Default::default() }));
    p.channels.push(Channel::new(104, "Res", "#ffff00", ChannelSrc::Resonator { resonator: Default::default() }));
    p.channels.push(Channel::new(105, "Grand", "#ffff00", ChannelSrc::Piano { piano: Default::default() }));
    p.channels.push(Channel::new(106, "Choir", "#ffff00", ChannelSrc::Choir { choir: Default::default() }));
    p.channels.push(Channel::new(107, "Guitar", "#ffff00", ChannelSrc::Guitar { guitar: Default::default() }));
    p.channels.push(Channel::new(108, "Flute", "#ffff00", ChannelSrc::Flute { flute: Default::default() }));
    let synth = p.channels.iter_mut().find(|c| c.id == 101).unwrap();
    synth.vol = 0.8;
    synth.pan = 0.5;
    p.inserts[0].vol = 0.7;
    p.inserts[0].pan = 0.0;
    p.inserts[0].width = 1.0;
    p.tracks[0].vol = 0.6;
    p
}

/// The id of the delay the fixture pushed (the master insert arrives with a limiter of
/// its own, so the chains are found by kind, not by position).
fn delay_fx_id(p: &Project) -> Id {
    p.inserts[0].fx.iter().find(|x| x.kind == FxKind::Delay).unwrap().id
}

/// A parameter of the synth that a controller may move continuously (not a layer, not a
/// stepped choice), found at runtime so the catalog can change under the test.
fn synth_param() -> (usize, String) {
    let idx = (0..crate::poly::params::PARAMS.len())
        .find(|&i| !crate::poly::params::is_layer(i) && crate::poly::params::PARAMS[i].options.is_none())
        .expect("the synth has continuous parameters");
    (idx, crate::poly::params::PARAMS[idx].id.to_string())
}

/// Every parameter name a Keys channel automates.
const KEYS_PARAMS: [&str; 13] = [
    "release",
    "dynamics",
    "attack",
    "tone",
    "width",
    "tune",
    "noise",
    "space",
    "body",
    "ensemble",
    "vibrato",
    "vibratoRate",
    "vibratoDelay",
];

/// Every parameter name a Music Box automates.
const MBOX_PARAMS: [&str; 6] = ["release", "ring", "brightness", "body", "mechanical", "spread"];

/// Every parameter name a Resonator automates.
const RES_PARAMS: [&str; 15] = [
    "exciter",
    "hardness",
    "grit",
    "sustain",
    "material",
    "structure",
    "position",
    "brightness",
    "decay",
    "dynamics",
    "motion",
    "motionTarget",
    "life",
    "ensemble",
    "space",
];

// ---------------------------------------------------------------- pure: lists, links, tags

#[test]
fn active_cc_maps_lists_project_maps_first_then_unshadowed_globals() {
    let mut p = Project::empty();
    p.cc_maps = vec![map(1, 7, AutoTarget::ChanVol { id: 3 }), {
        let mut m = map(2, 8, AutoTarget::ChanVol { id: 3 });
        m.enabled = false;
        m
    }];
    let globals = vec![
        map(9, 7, AutoTarget::TrackVol { id: 1 }), // same key as the project's: shadowed
        map(10, 9, AutoTarget::TrackVol { id: 1 }),
        {
            let mut m = map(11, 10, AutoTarget::TrackVol { id: 1 });
            m.enabled = false;
            m
        },
    ];
    let out = active_cc_maps(&p, &globals);
    assert_eq!(out.len(), 2, "disabled and shadowed maps stay out");
    assert_eq!((out[0].0, out[0].1.id), (false, 1), "the project's map first");
    assert_eq!((out[1].0, out[1].1.id), (true, 10), "the unshadowed global after it");
}

#[test]
fn same_link_compares_the_identity_but_not_the_formula_or_smoothing() {
    let a = map(1, 7, AutoTarget::ChanVol { id: 3 });
    assert!(same_link(&a, &a.clone()));
    // the travel formula and the smoothing are read live: changing them keeps the link
    let mut b = a.clone();
    b.curve = match a.curve {
        CcCurve::Linear => CcCurve::Inverted,
        _ => CcCurve::Linear,
    };
    b.time_ms = a.time_ms + 40;
    assert!(same_link(&a, &b), "curve and time are not part of the identity");
    for mutate in [
        |m: &mut MidiMap| m.id += 1,
        |m: &mut MidiMap| m.cc += 1,
        |m: &mut MidiMap| m.channel = Some(3),
        |m: &mut MidiMap| m.control = CcControl::Encoder { mode: crate::model::EncoderMode::TwosComplement },
        |m: &mut MidiMap| m.target = AutoTarget::ChanPan { id: 3 },
        |m: &mut MidiMap| m.min = 0.2,
        |m: &mut MidiMap| m.max = 0.8,
        |m: &mut MidiMap| m.enabled = false,
    ] {
        let mut c = a.clone();
        mutate(&mut c);
        assert!(!same_link(&a, &c), "a changed {:?} hands the slot over", c.target);
    }
}

#[test]
fn tag_of_names_the_selection_for_selected_channel_targets() {
    let sel = map(1, 7, AutoTarget::SelChanVol);
    let chan = map(2, 8, AutoTarget::ChanVol { id: 5 });
    assert_eq!(tag_of(&sel, Some(42), false), 42, "a selected-channel tag names the selection");
    assert_eq!(tag_of(&sel, None, false), u64::MAX, "dormant without a selection");
    assert_eq!(tag_of(&chan, Some(42), false), 2, "everything else names the map id");
    assert_eq!(tag_of(&chan, None, true), 2 ^ GLOBAL_TAG, "a global map carries its own bit");
    assert_ne!(tag_of(&sel, Some(42), false), tag_of(&sel, Some(42), true), "global and project tags differ");
}

#[test]
fn slot_maps_and_plain_slots_carry_their_slot_fresh_and_scope() {
    let m = map(1, 7, AutoTarget::ChanVol { id: 3 });
    let slots = vec![Some(CcSlot { global: false, link: m.clone(), tag: 1 }), None, Some(CcSlot { global: true, link: m.clone(), tag: 2 })];
    let fresh = [true, false, false];
    let out = slot_maps(&slots, &fresh);
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].slot, out[0].fresh, out[0].global), (0, true, false));
    assert_eq!((out[1].slot, out[1].fresh, out[1].global), (2, false, true));
    let plain = plain_slots(&[m.clone(), m]);
    assert_eq!(plain.iter().map(|s| (s.slot, s.fresh, s.global)).collect::<Vec<_>>(), vec![(0, false, false), (1, false, false)]);
}

#[test]
fn resolve_scope_target_resolves_selected_channel_targets_against_the_project() {
    let p = project();
    let sel = p.channels[0].id;
    assert_eq!(resolve_scope_target(&p, &AutoTarget::SelChanVol, Some(sel)), Some(AutoTarget::ChanVol { id: sel }));
    assert_eq!(resolve_scope_target(&p, &AutoTarget::SelChanPan, Some(sel)), Some(AutoTarget::ChanPan { id: sel }));
    assert_eq!(resolve_scope_target(&p, &AutoTarget::SelChanVol, None), None, "dormant without a selection");
    assert_eq!(resolve_scope_target(&p, &AutoTarget::SelChanPan, Some(9999)), None, "dormant when the channel is gone");
    let own = AutoTarget::ChanVol { id: sel };
    assert_eq!(resolve_scope_target(&p, &own, Some(sel)), Some(own), "everything else is itself");
}

// ---------------------------------------------------------------- pure: values

#[test]
fn project_value_reads_every_parameter_family() {
    let p = project();
    let f = delay_fx_id(&p);
    let (_si, sparam) = synth_param();
    // mixer insert
    assert_eq!(project_value(&p, &AutoTarget::InsertVol { id: p.inserts[0].id }), Some(0.7));
    assert_eq!(project_value(&p, &AutoTarget::InsertPan { id: p.inserts[0].id }), Some(0.5), "pan 0.0 centres");
    assert_eq!(project_value(&p, &AutoTarget::InsertWidth { id: p.inserts[0].id }), Some(0.5), "width 1.0 is the middle of 0..2");
    assert!(project_value(&p, &AutoTarget::InsertEq { id: p.inserts[0].id, param: "lo".into() }).is_some());
    // track and channel
    assert_eq!(project_value(&p, &AutoTarget::TrackVol { id: p.tracks[0].id }), Some(0.6));
    assert_eq!(project_value(&p, &AutoTarget::ChanVol { id: 101 }), Some(0.8));
    assert_eq!(project_value(&p, &AutoTarget::ChanPan { id: 101 }), Some(0.75), "pan 0.5 maps to 0.75");
    // fx: mix, a parameter and the three band fields
    assert!(project_value(&p, &AutoTarget::Mix { fx_id: f }).is_some());
    let param = crate::catalog::params(FxKind::Delay)[0].id.to_string();
    assert!(project_value(&p, &AutoTarget::Fx { fx_id: f, param }).is_some());
    for param in ["band:0:f", "band:0:g", "band:0:q"] {
        assert!(project_value(&p, &AutoTarget::Fx { fx_id: f, param: param.into() }).is_some(), "{param}");
    }
    // the instruments: every name a channel kind automates resolves
    for param in KEYS_PARAMS {
        assert!(project_value(&p, &AutoTarget::Keys { chan_id: 102, param: param.into() }).is_some(), "keys {param}");
    }
    for param in MBOX_PARAMS {
        assert!(project_value(&p, &AutoTarget::MusicBox { chan_id: 103, param: param.into() }).is_some(), "musicbox {param}");
    }
    for param in RES_PARAMS {
        assert!(project_value(&p, &AutoTarget::Resonator { chan_id: 104, param: param.into() }).is_some(), "resonator {param}");
    }
    for k in crate::piano::params::KNOBS.iter() {
        let v = project_value(&p, &AutoTarget::Piano { chan_id: 105, param: k.id.into() });
        assert_eq!(v.is_some(), k.live, "piano {}", k.id);
    }
    for k in crate::choir::params::KNOBS.iter() {
        let v = project_value(&p, &AutoTarget::Choir { chan_id: 106, param: k.id.into() });
        assert_eq!(v.is_some(), k.live, "choir {}", k.id);
    }
    for k in crate::guitar::params::KNOBS.iter() {
        let v = project_value(&p, &AutoTarget::Guitar { chan_id: 107, param: k.id.into() });
        assert_eq!(v.is_some(), k.live, "guitar {}", k.id);
    }
    for k in crate::flute::params::KNOBS.iter() {
        let v = project_value(&p, &AutoTarget::Flute { chan_id: 108, param: k.id.into() });
        assert_eq!(v.is_some(), k.live, "flute {}", k.id);
    }
    assert!(project_value(&p, &AutoTarget::Synth { chan_id: 101, param: sparam }).is_some());
    // nothing outside the project: raw selected-channel targets, hosted plugins, gone ids
    assert_eq!(project_value(&p, &AutoTarget::SelChanVol), None);
    assert_eq!(project_value(&p, &AutoTarget::SelChanPan), None);
    assert_eq!(project_value(&p, &AutoTarget::Plugin { fx_id: f, param_id: 0 }), None);
    assert_eq!(project_value(&p, &AutoTarget::PluginInst { chan_id: 101, param_id: 0 }), None);
    assert_eq!(project_value(&p, &AutoTarget::ChanVol { id: 9999 }), None);
    assert_eq!(project_value(&p, &AutoTarget::InsertVol { id: 9999 }), None);
    assert_eq!(project_value(&p, &AutoTarget::TrackVol { id: 9999 }), None);
    assert_eq!(project_value(&p, &AutoTarget::Mix { fx_id: 9999 }), None);
    assert_eq!(project_value(&p, &AutoTarget::Keys { chan_id: 101, param: "release".into() }), None, "wrong channel kind");
    assert_eq!(project_value(&p, &AutoTarget::Keys { chan_id: 102, param: "nope".into() }), None, "unknown parameter");
    assert_eq!(project_value(&p, &AutoTarget::Fx { fx_id: f, param: "band:9:f".into() }), None, "band past the end");
}

#[test]
fn set_project_value_round_trips_the_normalized_value_through_project_value() {
    let mut p = project();
    let f = delay_fx_id(&p);
    let tid = p.tracks.iter().find(|t| t.name == "T").unwrap().id;
    let (_, sparam) = synth_param();
    let cases: Vec<(&str, AutoTarget)> = vec![
        ("insert vol", AutoTarget::InsertVol { id: p.inserts[0].id }),
        ("insert pan", AutoTarget::InsertPan { id: p.inserts[0].id }),
        ("insert width", AutoTarget::InsertWidth { id: p.inserts[0].id }),
        ("insert eq", AutoTarget::InsertEq { id: p.inserts[0].id, param: "lo".into() }),
        ("track vol", AutoTarget::TrackVol { id: tid }),
        ("chan vol", AutoTarget::ChanVol { id: 101 }),
        ("chan pan", AutoTarget::ChanPan { id: 101 }),
        ("fx mix", AutoTarget::Mix { fx_id: f }),
        ("fx param", AutoTarget::Fx { fx_id: f, param: crate::catalog::params(FxKind::Delay)[0].id.to_string() }),
        ("band f", AutoTarget::Fx { fx_id: f, param: "band:0:f".into() }),
        ("band g", AutoTarget::Fx { fx_id: f, param: "band:0:g".into() }),
        ("band q", AutoTarget::Fx { fx_id: f, param: "band:0:q".into() }),
        ("synth", AutoTarget::Synth { chan_id: 101, param: sparam }),
    ];
    for (name, t) in &cases {
        let v = 0.3;
        assert!(set_project_value(&mut p, t, v).is_some(), "{name}: a real change");
        let back = project_value(&p, t).unwrap_or_else(|| panic!("{name}: reads back"));
        assert!((back - v).abs() < 1e-4, "{name}: set 0.3, read {back}");
        assert!(set_project_value(&mut p, t, v).is_none(), "{name}: the same value again changes nothing");
    }
}

#[test]
fn set_project_value_discretizes_the_resonator_choices_and_clears_its_preset() {
    let mut p = project();
    let res_id = 104;
    let chan = p.channels.iter_mut().find(|c| c.id == res_id).unwrap();
    let ChannelSrc::Resonator { resonator: r } = &mut chan.src else { unreachable!() };
    r.preset = Some("Preset".into());
    let exciter = AutoTarget::Resonator { chan_id: res_id, param: "exciter".into() };
    set_project_value(&mut p, &exciter, 0.9).unwrap();
    let ChannelSrc::Resonator { resonator: r } = &p.channels.iter().find(|c| c.id == res_id).unwrap().src else { unreachable!() };
    assert_eq!(r.exciter, 3, "0.9 of the 0..3 choice range rounds to 3");
    assert_eq!(r.preset, None, "a hand-picked parameter is no longer a preset");
    assert_eq!(project_value(&p, &exciter), Some(1.0), "the choice's top reads back as 1.0");
    let motion = AutoTarget::Resonator { chan_id: res_id, param: "motionTarget".into() };
    set_project_value(&mut p, &motion, 0.9).unwrap();
    let ChannelSrc::Resonator { resonator: r } = &p.channels.iter().find(|c| c.id == res_id).unwrap().src else { unreachable!() };
    assert_eq!(r.motion_target, 2, "0.9 of the 0..2 choice range rounds to 2");
}

#[test]
fn set_project_value_leaves_what_lives_outside_the_project_alone() {
    let mut p = project();
    let f = p.inserts[0].fx[0].id;
    assert_eq!(set_project_value(&mut p, &AutoTarget::SelChanVol, 0.5), None);
    assert_eq!(set_project_value(&mut p, &AutoTarget::SelChanPan, 0.5), None);
    assert_eq!(set_project_value(&mut p, &AutoTarget::Plugin { fx_id: f, param_id: 0 }, 0.5), None);
    assert_eq!(set_project_value(&mut p, &AutoTarget::ChanVol { id: 9999 }, 0.5), None);
    assert_eq!(set_project_value(&mut p, &AutoTarget::Mix { fx_id: 9999 }, 0.5), None);
}

// ---------------------------------------------------------------- Core: slots and pickup

fn engine_with(maps: Vec<MidiMap>) -> Arc<Engine> {
    let mut p = project();
    p.cc_maps = maps;
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.create_rt(48_000.0, 512);
    e
}

#[test]
fn assign_slots_keeps_frees_and_marks_fresh_slots() {
    let e = engine_with(vec![]);
    let mut c = e.core.lock();
    c.project.cc_maps = vec![vol_map(1, 7, 101)];
    assign_slots(&mut c);
    assert_eq!(c.cc_slots.iter().filter(|s| s.is_some()).count(), 1);
    assert!(c.cc_fresh.iter().any(|f| *f), "a new binding is fresh");
    let slot = c.cc_slots.iter().position(|s| s.is_some()).unwrap();
    assert_eq!(c.cc_slots[slot].as_ref().unwrap().link.id, 1);
    // a sync rebuilds the timeline and hands the fresh slot to the audio thread, which
    // resets its pickup: the flag is consumed there, and an unchanged link stays consumed
    drop(c);
    e.apply(&[crate::Op::SetBpm { bpm: 130.0 }], false, None).unwrap();
    let mut c = e.core.lock();
    assign_slots(&mut c);
    assert!(!c.cc_fresh[slot], "the timeline consumed the fresh slot; an unchanged link leaves it");
    // the same key, a different target: the link changed, the slot is marked fresh
    let mut c2_map = vol_map(1, 7, 101);
    c2_map.target = AutoTarget::ChanPan { id: 101 };
    c.project.cc_maps = vec![c2_map];
    assign_slots(&mut c);
    assert!(c.cc_fresh[slot], "a changed target hands the pickup over");
    // the binding is gone: the slot frees
    c.project.cc_maps.clear();
    assign_slots(&mut c);
    assert!(c.cc_slots[slot].is_none(), "a binding that went frees its slot");
    // a global map takes a slot of its own
    c.global_cc_maps = vec![vol_map(5, 9, 101)];
    assign_slots(&mut c);
    assert_eq!(c.cc_slots.iter().filter(|s| s.is_some()).count(), 1);
    assert!(c.cc_slots.iter().any(|s| s.as_ref().is_some_and(|s| s.global)), "the global map is slotted");
}

#[test]
fn sync_manual_values_picks_up_anchors_and_releases_them() {
    let e = engine_with(vec![vol_map(1, 7, 101)]);
    let mut c = e.core.lock();
    assign_slots(&mut c);
    sync_manual_values(&mut c);
    let slot = c.cc_slots.iter().position(|s| s.is_some()).unwrap();
    assert!(c.cc_manual_values[slot].is_some(), "the first look records the pickup value");
    assert!(c.cc_anchors[slot].is_none(), "nothing to glide from yet");
    // the project value moves under the binding: an anchor appears and the value is sent
    let ch = c.project.channels.iter_mut().find(|ch| ch.id == 101).unwrap();
    ch.vol = 0.2;
    sync_manual_values(&mut c);
    let a = c.cc_anchors[slot].as_ref().expect("the moved value anchors the binding");
    assert_eq!((a.id, a.global), (1, false));
    assert!((a.value - 0.2).abs() < 1e-6, "the anchor sits at the project value");
    // a value the binding itself wrote keeps the pickup engaged without a new anchor value
    sync_manual_values(&mut c);
    assert!(c.cc_anchors[slot].is_some());
    // the binding goes: the manual value clears, a project binding's anchor survives the gap
    c.project.cc_maps.clear();
    assign_slots(&mut c);
    sync_manual_values(&mut c);
    assert!(c.cc_manual_values[slot].is_none());
    assert!(c.cc_anchors[slot].is_some(), "a project binding may come back through undo");
}

#[test]
fn a_selected_channel_binding_loses_its_anchor_when_dormant() {
    let e = engine_with(vec![]);
    let mut c = e.core.lock();
    c.project.cc_maps = vec![map(1, 7, AutoTarget::SelChanVol)];
    c.selected_channel = Some(101);
    assign_slots(&mut c);
    sync_manual_values(&mut c);
    let slot = c.cc_slots.iter().position(|s| s.is_some()).unwrap();
    assert!(c.cc_anchors[slot].is_none(), "the first look only records the pickup value");
    // the channel's volume moves under the binding: an anchor appears
    c.project.channels.iter_mut().find(|ch| ch.id == 101).unwrap().vol = 0.2;
    sync_manual_values(&mut c);
    let a = c.cc_anchors[slot].as_ref().expect("the moved value anchors the binding");
    assert!((a.value - 0.2).abs() < 1e-6, "the anchor sits at the moved value");
    // the selection goes: the manual value clears and the anchor must not re-engage for a
    // channel the binding never named
    c.selected_channel = None;
    sync_manual_values(&mut c);
    assert!(c.cc_manual_values[slot].is_none());
    assert!(c.cc_anchors[slot].is_none(), "a dormant selected-channel anchor is dropped");
}

#[test]
fn slot_of_key_prefers_the_project_map_then_the_global_one() {
    let e = engine_with(vec![vol_map(1, 7, 101)]);
    let mut c = e.core.lock();
    c.global_cc_maps = vec![vol_map(5, 9, 101)];
    assign_slots(&mut c);
    let project_slot = c.cc_slots.iter().position(|s| s.as_ref().is_some_and(|s| !s.global)).unwrap();
    let global_slot = c.cc_slots.iter().position(|s| s.as_ref().is_some_and(|s| s.global)).unwrap();
    assert_eq!(slot_of_key(&c, (None, 7)), Some(project_slot));
    assert_eq!(slot_of_key(&c, (None, 9)), Some(global_slot));
    assert_eq!(slot_of_key(&c, (None, 3)), None, "no binding on that controller");
}

#[test]
fn close_cc_burst_pushes_one_undo_step_for_a_changed_project() {
    let e = engine_with(vec![vol_map(1, 7, 101)]);
    let mut c = e.core.lock();
    assert!(!close_cc_burst(&mut c), "nothing to close");
    let before = c.project.clone();
    c.cc_burst = Some(CcBurst { before: Some(before), last: Instant::now() });
    c.project.channels.iter_mut().find(|ch| ch.id == 101).unwrap().vol = 0.1;
    assert!(close_cc_burst(&mut c), "a burst with a real change becomes one undo step");
    assert_eq!(c.undo.len(), 1);
    assert_eq!(c.undo[0].label.as_deref(), Some("MIDI controller"));
    assert!(c.cc_burst.is_none(), "the burst is closed");
    // a burst whose before matches the project (nothing landed) closes without an undo step
    c.cc_burst = Some(CcBurst { before: Some(c.project.clone()), last: Instant::now() });
    assert!(!close_cc_burst(&mut c));
    assert_eq!(c.undo.len(), 1);
    // a burst without a project (a gesture owns the change) closes without an undo step
    c.cc_burst = Some(CcBurst { before: None, last: Instant::now() });
    assert!(!close_cc_burst(&mut c));
}

#[test]
fn plugin_param_manual_re_anchors_project_bindings_on_the_parameter() {
    let e = engine_with(vec![map(1, 7, AutoTarget::Plugin { fx_id: 55, param_id: 2 })]);
    e.plugin_param_manual(55, 2, 0.7);
    let slot = {
        let c = e.core.lock();
        c.cc_slots.iter().position(|s| s.is_some()).unwrap()
    };
    {
        let c = e.core.lock();
        let a = c.cc_anchors[slot].as_ref().expect("the hand's value anchors the binding");
        assert_eq!((a.id, a.global, a.min, a.max), (1, false, 0.0, 1.0));
        assert!((a.value - 0.7).abs() < 1e-6);
    }
    // a manual set on another parameter leaves the binding alone
    e.plugin_param_manual(55, 3, 0.5);
    {
        let c = e.core.lock();
        assert!((c.cc_anchors[slot].as_ref().unwrap().value - 0.7).abs() < 1e-6, "the anchor keeps the hand's value");
    }
    // a non-finite value is refused
    e.plugin_param_manual(55, 2, f64::NAN);
    {
        let c = e.core.lock();
        assert!((c.cc_anchors[slot].as_ref().unwrap().value - 0.7).abs() < 1e-6);
    }
}

#[test]
fn commit_cc_does_nothing_without_a_stream_and_flush_closes_cleanly() {
    let e = engine_with(vec![vol_map(1, 7, 101)]);
    {
        let mut c = e.core.lock();
        c.wires = None;
        assert!(!e.commit_cc(&mut c), "no audio stream: nothing to commit");
    }
    e.flush_midi_cc();
    {
        let c = e.core.lock();
        assert!(c.undo.is_empty(), "nothing landed: no undo step");
    }
}

#[test]
fn resend_unbound_resends_what_lost_its_binding() {
    let e = engine_with(vec![]);
    let mut c = e.core.lock();
    let f = c.project.inserts[0].fx[0].id;
    c.cc_bound = vec![AutoTarget::ChanVol { id: 101 }, AutoTarget::Mix { fx_id: f }];
    c.sent_params.insert(f, (None, 0.5));
    assert!(resend_unbound(&mut c), "mixer targets must take the fast path");
    assert!(!c.sent_params.contains_key(&f), "the fx's parameters are sent again");
    assert_eq!(c.cc_bound.len(), 0, "no bindings left");
    assert!(!resend_unbound(&mut c), "nothing bound: nothing to resend");
}
