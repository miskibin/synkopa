use std::sync::Arc;

use wave_engine::flute::{params, FluteInst};
use wave_engine::*;

const SR: u32 = 48_000;
const CH: Id = 4100;
/// Where the notes go: only the bank reads it.
const DEST: synth::Dest = synth::Dest::Track(0);

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, &b| a.max(b.abs()))
}

fn dry(set: impl FnOnce(&mut FluteState)) -> FluteInst {
    let mut s = FluteState { space: 0.0, ..Default::default() };
    set(&mut s);
    build(&s, SR as f32)
}

fn build(s: &FluteState, sr: f32) -> FluteInst {
    FluteInst::from_knobs(CH, &s.values(), sr, piano::hall::Ir::none())
}

/// Renders `s` seconds, the left side.
fn run(c: &mut FluteInst, s: f64) -> Vec<f32> {
    let n = (s * SR as f64) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    c.render_into(&mut l, &mut r);
    l
}

#[test]
fn tuning_and_evenness_over_the_range() {
    let mut levels = Vec::new();
    for key in 60..=96 {
        let mut c = dry(|s| s.vibrato = 0.0);
        c.key_down(key, 0.64, DEST);
        run(&mut c, 0.25);
        let x = run(&mut c, 0.25);
        let hz = 440.0 * 2.0_f64.powf((key as f64 - 69.0) / 12.0);
        // Compare the phase of the fundamental in adjacent 100 ms windows.
        let phase = |offset: usize| {
            let mut z = (0.0, 0.0);
            for (i, sample) in x.iter().enumerate().skip(offset).take(4800) {
                let (a, b) = (i as f64 * std::f64::consts::TAU * hz / SR as f64).sin_cos();
                let w = (std::f64::consts::PI * (i - offset) as f64 / 4800.0).sin().powi(2) * *sample as f64;
                z.0 += w * a;
                z.1 += w * b;
            }
            assert!(z.0.hypot(z.1) > 2.0, "missing fundamental on {key}");
            z.1.atan2(z.0)
        };
        let diff = phase(4800) - phase(0);
        let cents = 1200.0 * (1.0 + diff.sin().atan2(diff.cos()) / (0.1 * std::f64::consts::TAU * hz)).log2();
        assert!(cents.abs() < 9.0, "key {key}: {cents}");
        levels.push(20.0 * rms(&x).log10());
    }
    levels.sort_by(f64::total_cmp);
    assert!(levels[36] - levels[0] < 3.0, "{levels:?}");
}

#[test]
fn overlap_carries_the_air_while_a_gap_or_repeat_tongues() {
    let line = |key, delay, legato| {
        let mut c = dry(|s| s.legato = legato);
        c.note(0, 24000, 69, 0.8, DEST, 0.0, 1.0, 0.0);
        c.note(delay, 24000, key, 0.8, DEST, 0.0, 1.0, 0.0);
        run(&mut c, delay as f64 / SR as f64 + 0.01);
        let m = c.motion();
        let air = m.as_chunks::<2>().0.iter().filter(|x| x[0] == key).map(|x| x[1]).max().unwrap();
        let x = run(&mut c, 0.08);
        (air, rms(&x[..1200]))
    };
    let slur = line(71, 23040, 68.0);
    let gap = line(71, 31000, 68.0);
    assert!(slur.0 > 100 && slur.1 > gap.1 * 2.5);
    assert_ne!(slur, line(71, 23040, 0.0));
    assert_ne!(slur, line(69, 23040, 68.0));
}

#[test]
fn live_range_pedal_and_motion() {
    let mut c = dry(|_| {});
    c.key_down(2, 0.7, DEST);
    c.key_down(125, 0.7, DEST);
    run(&mut c, 0.2);
    let keys = c.motion();
    assert_eq!((keys[0], keys[2]), (60, 96));
    assert!(keys[1] > 80 && keys[3] > 80);
    c.sustain(true);
    c.key_up(2);
    c.key_up(125);
    run(&mut c, 0.6);
    assert_ne!(c.motion(), [0; 8]);
    c.sustain(false);
    run(&mut c, 1.0);
    assert_eq!(c.motion(), [0; 8]);
}

#[test]
fn live_return_is_the_same_slur_as_playing_the_held_key_again() {
    let line = |lift| {
        let mut c = dry(|_| {});
        c.key_down(60, 0.45, DEST);
        run(&mut c, 0.2);
        c.key_down(62, 0.95, DEST);
        run(&mut c, 0.2);
        let air = c.motion()[1];
        if lift {
            c.key_up(62);
        } else {
            c.key_down(60, 0.45, DEST);
        }
        assert!(air > 60);
        assert_eq!(c.motion(), [60, air, 0, 0, 0, 0, 0, 0]);
        run(&mut c, 0.6)
    };
    assert_eq!(line(true), line(false));
}

#[test]
fn live_return_uses_physical_keys_in_press_order_on_the_original_body() {
    let mut c = dry(|_| {});
    c.sustain(true);
    for key in [50, 67, 62, 64] {
        c.key_down(key, 0.7, DEST);
        run(&mut c, 0.1);
    }
    c.set_knob(params::index_of("body").unwrap(), 3.0);
    c.key_up(62);
    assert_eq!(c.motion()[0], 64);
    c.key_up(64);
    assert_eq!(c.motion()[0], 67);
    run(&mut c, 0.1);
    c.key_up(67);
    assert_eq!(c.motion()[0], 60);
    c.key_up(50);
    run(&mut c, 0.8);
    assert_eq!(c.motion()[0], 60);
    c.sustain(false);
    run(&mut c, 1.0);
    assert_eq!(c.motion(), [0; 8]);
}

#[test]
fn stops_forget_even_hidden_keys_and_the_pedal() {
    for stop in [FluteInst::all_notes_off, FluteInst::stop_all, FluteInst::silence] {
        let mut c = dry(|_| {});
        c.sustain(true);
        c.key_down(60, 0.8, DEST);
        run(&mut c, 0.1);
        c.key_down(62, 0.8, DEST);
        run(&mut c, 0.1);
        stop(&mut c);
        c.key_up(62);
        c.key_down(64, 0.8, DEST);
        run(&mut c, 0.1);
        c.key_up(64);
        run(&mut c, 1.0);
        assert_eq!(c.motion(), [0; 8]);
    }
}

#[test]
fn zero_legato_keeps_chords_separate_and_disables_return() {
    for separate in [true, false] {
        let mut c = dry(|_| {});
        let legato = params::index_of("legato").unwrap();
        if separate {
            c.set_knob(legato, 0.0);
        }
        c.key_down(60, 0.7, DEST);
        run(&mut c, 0.1);
        c.key_down(62, 0.7, DEST);
        run(&mut c, 0.1);
        c.set_knob(legato, 0.0);
        c.key_up(62);
        run(&mut c, 1.0);
        assert_eq!(c.motion()[0], if separate { 60 } else { 0 });
        assert_eq!(c.motion()[2], 0);
    }
}

#[test]
fn bounded_chords_at_extremes() {
    for sr in [22050, 44100, 48000, 96000, 192000] {
        for high in [true, false] {
            let mut state = FluteState::default();
            for k in params::KNOBS {
                *state.get_mut(k.id).unwrap() = if high { k.max } else { k.min };
            }
            let mut c = build(&state, sr as f32);
            for key in 60..76 {
                c.key_down(key, 1.0, DEST);
            }
            let mut l = vec![0.0; sr];
            let mut r = l.clone();
            c.render_into(&mut l[..sr / 2], &mut r[..sr / 2]);
            c.stop_all();
            c.render_into(&mut l[sr / 2..], &mut r[sr / 2..]);
            for x in [&l, &r] {
                assert!(x.iter().all(|v| v.is_finite()));
                assert!(peak(x) < 1.0, "peak {} at {sr}", peak(x));
                assert!(x.windows(2).all(|p| (p[1] - p[0]).abs() < 0.45));
            }
            assert_eq!(c.motion(), [0; 8]);
        }
    }
}

#[test]
fn bodies_sound_at_concert_pitch_and_keep_held_notes() {
    let mut takes = Vec::new();
    for (body, lo, hi) in [(0.0, 60, 96), (1.0, 55, 91), (2.0, 62, 86), (3.0, 74, 108)] {
        let mut c = dry(|s| s.body = body);
        c.key_down(0, 0.8, DEST);
        c.key_down(127, 0.8, DEST);
        run(&mut c, 0.3);
        assert_eq!((c.motion()[0], c.motion()[2]), (lo, hi));
        c.set_knob(params::index_of("body").unwrap(), (body + 1.0) % 4.0);
        c.key_down(78, 0.8, DEST);
        run(&mut c, 0.1);
        assert_eq!((c.motion()[0], c.motion()[2], c.motion()[4]), (lo, hi, 78));
        let mut c = dry(|s| {
            s.body = body;
            s.vibrato = 0.0;
        });
        c.key_down(76, 0.83, DEST);
        let x = run(&mut c, 0.5);
        assert!(rms(&x[12000..]) > 0.02);
        for prev in &takes {
            assert_ne!(&x, prev);
        }
        takes.push(x);
    }
}

#[test]
fn loud_low_c_has_a_complete_upper_spectrum() {
    let mut c = dry(|s| s.vibrato = 0.0);
    c.key_down(60, 1.0, DEST);
    run(&mut c, 0.55);
    let x = run(&mut c, 0.24);
    let power = |h: usize| {
        x.as_chunks::<1920>()
            .0
            .iter()
            .map(|w| {
                let mut z = (0.0, 0.0);
                for (i, s) in w.iter().enumerate() {
                    let t = std::f64::consts::TAU * i as f64 / 1920.0;
                    let (a, b) = (t * 261.6256 * h as f64 / 25.0).sin_cos();
                    let v = *s as f64 * (1.0 - t.cos());
                    z.0 += a * v;
                    z.1 += b * v;
                }
                z.0 * z.0 + z.1 * z.1
            })
            .sum::<f64>()
    };
    let p = power(1);
    for (h, target) in [(2, 1.0), (3, -1.0), (4, 0.0), (7, -10.0), (8, -15.0), (9, -16.0)] {
        let db = 10.0 * (power(h) / p).log10();
        assert!((db - target).abs() < 6.0, "H{h} {db}");
    }
    assert!(power(16) > p * 1e-5);
}

#[test]
fn presets_and_edits_round_trip() {
    let e = Engine::new(project(FluteState::default()), Arc::new(NoPlugins));
    let initial = e.project().channels[0].clone();
    for (name, _) in params::PRESETS {
        let s = params::preset(name).unwrap();
        s.check().unwrap();
        let mut c = initial.clone();
        c.src = ChannelSrc::Flute { flute: s };
        e.apply(&[Op::PutChannel { channel: c.clone(), index: None }], false, None).unwrap();
        let p: Project = serde_json::from_slice(&serde_json::to_vec(&e.project()).unwrap()).unwrap();
        assert_eq!(p.channels[0].src, c.src);
        assert!(e.undo());
        assert_eq!(e.project().channels[0].src, initial.src);
    }
}
fn clip(id: Id, kind: ClipKind, source: Id) -> Clip {
    let v = serde_json::json!({
        "id": id, "track": 0, "start": 0.0, "len": 4.0, "offset": 0.0, "kind": kind, "ref": source, "muted": false,
        "gain": 0.0, "fadeIn": 0.0, "fadeOut": 0.0, "pan": 0.0, "norm": false, "rev": false,
    });
    serde_json::from_value(v).unwrap()
}

fn project(flute: FluteState) -> Project {
    let notes = [60u8, 64, 67, 72].map(|k| Note { v: 0.8, ..Note::new(CH, 0.0, 12.0, Some(k)) }).to_vec();
    let json = serde_json::json!({
        "id": 1, "name": "P", "color": "#77cabc", "len": 4.0, "minLen": 4.0, "bar": 4.0, "notes": notes,
    });
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.inserts[0].fx.clear();
    p.channels = vec![Channel::new(CH, "Flute", "#77cabc", ChannelSrc::Flute { flute })];
    p.patterns = vec![serde_json::from_value(json).unwrap()];
    p.clips = vec![clip(1, ClipKind::Pat, 1)];
    p
}

fn render(p: Project) -> Vec<f32> {
    Engine::new(p, Arc::new(NoPlugins)).render(0.0, 4.0, 0.0, SR).unwrap()
}

#[test]
fn a_song_renders_the_same_every_time_with_its_room() {
    let of = |set: fn(&mut FluteState)| {
        let mut s = FluteState { ..Default::default() };
        set(&mut s);
        render(project(s))
    };
    let (a, b) = (of(|_| {}), of(|_| {}));
    assert!(peak(&a) > 0.02);
    assert_eq!(a, b);
    for (what, other) in [("Room", of(|s| s.space = 0.0)), ("Flutter", of(|s| s.flutter = 90.0))] {
        let diff: Vec<f32> = a.iter().zip(&other).map(|(x, y)| x - y).collect();
        assert!(rms(&diff) > 1e-4, "{what} does nothing");
    }
}

#[test]
fn ops_serde_and_automation_work_end_to_end() {
    let bare: ChannelSrc = serde_json::from_str(r#"{"kind":"flute"}"#).unwrap();
    let ChannelSrc::Flute { flute } = &bare else { panic!("expected a flute") };
    assert_eq!(*flute, FluteState::default());
    let back: ChannelSrc = serde_json::from_str(&serde_json::to_string(&bare).unwrap()).unwrap();
    assert_eq!(back, bare);

    let mut p = Project::empty();
    let ch = |flute: FluteState| Channel::new(CH, "Flute", "#77cabc", ChannelSrc::Flute { flute });
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(FluteState::default()), index: None }).unwrap().timeline);
    let d =
        ops::apply(&mut p, &Op::PutChannel { channel: ch(FluteState { brightness: 20.0, ..Default::default() }), index: None }).unwrap();
    assert!(d.params && !d.timeline, "a turned knob keeps the notes that sound");
    for bad in [
        FluteState { body: 1.5, ..Default::default() },
        FluteState { body: 4.0, ..Default::default() },
        FluteState { rate: 0.0, ..Default::default() },
        FluteState { brightness: f32::NAN, ..Default::default() },
    ] {
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(bad), index: None }).is_err());
    }

    let quiet = FluteState { space: 0.0, flutter: 0.0, ..Default::default() };
    let mut soft = project(quiet.clone());
    soft.automations.push(Automation {
        id: 700,
        name: "Flutter".into(),
        color: "#77cabc".into(),
        target: AutoTarget::Flute { chan_id: CH, param: "flutter".into() },
        points: vec![AutoPoint::at(0.0, 1.0), AutoPoint::at(4.0, 1.0)],
    });
    soft.clips.push(clip(701, ClipKind::Auto, 700));
    let normal = render(project(quiet));
    let changed = render(soft);
    let diff: Vec<_> = normal.iter().zip(changed).map(|(a, b)| a - b).collect();
    assert!(rms(&diff) > 0.001);
}

#[test]
fn binary_frame_follows_live_air_and_clears_after_a_stop() {
    let shared = rt::Shared::new();
    let frame = || telemetry::frame(1, &shared, &[], None, None, Some(&[]), None);
    let empty = frame().len();
    let mut bank = wave_engine::flute::bank::FluteBank::default();
    let mut c = dry(|_| {});
    c.key_down(72, 0.9, DEST);
    run(&mut c, 0.3);
    let motion = c.motion();
    assert!(bank.add(Box::new(c)).is_none());
    bank.publish(&shared.flutes);
    let bytes = frame();
    assert_eq!(bytes.len(), empty + 16);
    assert_eq!(bytes[empty..empty + 4], 1_u32.to_le_bytes());
    assert_eq!(bytes[empty + 4..empty + 8], (CH as u32).to_le_bytes());
    assert_eq!(bytes[empty + 8..], motion);
    bank.each(|s| s.silence());
    bank.publish(&shared.flutes);
    assert_eq!(frame().len(), empty);
}

#[test]
fn a_full_queue_cannot_lose_note_offs() {
    let mut c = dry(|_| {});
    c.key_down(64, 0.7, DEST);
    for i in 0..600 {
        c.note(i * 16, 2000, (i % 37 + 60) as u8, 1.0, DEST, 0.0, 1.0, 0.0);
    }
    c.key_up(64);
    let x = run(&mut c, 1.0);
    assert!(x.iter().all(|v| v.is_finite()));
    assert_eq!(c.motion(), [0; 8]);
}

#[test]
fn a_slide_stays_on_the_body_the_note_began_on() {
    let mut c = dry(|_| {});
    c.key_down(69, 0.8, DEST);
    run(&mut c, 0.3);
    // the piccolo starts at 74, above the slide's target
    c.set_knob(12, 3.0);
    c.slide(0, 71, 2400);
    run(&mut c, 0.3);
    assert_eq!(c.motion()[0], 71);
}

#[test]
fn a_live_edit_and_a_slide_do_not_restart_the_jet() {
    let mut c = dry(|_| {});
    c.key_down(64, 0.8, DEST);
    let before = run(&mut c, 0.45);
    c.slide(0, 76, 4800);
    c.set_knobs(&params::preset("Three Flutes").unwrap().values());
    let after = run(&mut c, 0.3);
    assert_eq!(c.motion()[0], 76);
    assert!((before[before.len() - 1] - after[0]).abs() < 0.05);
    assert!(rms(&after[..240]) > 0.01);
    c.key_up(64);
    run(&mut c, 1.0);
    assert_eq!(c.motion(), [0; 8]);
}

#[test]
fn repeated_attacks_and_section_players_are_independent() {
    let mut c = dry(|s| s.section = 90.0);
    for delay in [0, SR] {
        c.note(delay, SR / 2, 69, 0.8, DEST, 0.0, 1.0, 0.0);
    }
    let mut l = vec![0.0; 2 * SR as usize];
    let mut r = l.clone();
    c.render_into(&mut l, &mut r);
    let diff = |a: &[f32], b: &[f32]| rms(&a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>());
    assert!(diff(&l, &r) > 0.004);
    assert!(diff(&l[..4800], &l[48000..52800]) > 0.004);
    assert!(rms(&l[24000..25440]) > rms(&l[28800..30240]) * 2.0);
}

#[test]
fn section_stays_bounded_at_four_parts() {
    let mut c = dry(|s| s.section = 100.0);
    for k in 55..80 {
        c.key_down(k, 1.0, DEST);
    }
    assert_eq!(c.motion().as_chunks::<2>().0.iter().filter(|v| v[0] != 0).count(), 4);
    let start = std::time::Instant::now();
    for _ in 0..10 {
        let x = run(&mut c, 0.1);
        assert!(peak(&x) < 1.0);
    }
    // Catch gross regressions. Offline CPU comparisons use the render example.
    assert!(start.elapsed().as_secs_f32() < 5.0);
}

#[test]
fn a_downward_slur_keeps_pressure_and_a_short_ring() {
    // A fifth down with the same 45 ms overlap as the Sarabande.
    let mut c = dry(|s| s.vibrato = 0.0);
    c.note(0, 50160, 74, 0.68, DEST, 0.0, 1.0, 0.0);
    c.note(48000, 30000, 67, 0.68, DEST, 0.0, 1.0, 0.0);
    let before = run(&mut c, 1.0);
    let pressure = c.motion()[1];
    let x = run(&mut c, 0.1);
    let m = c.motion();
    assert_eq!(m[0], 67);
    assert_eq!(m[2], 0);
    assert!(m[1].abs_diff(pressure) < 55);
    let level = rms(&before[45600..]);
    for w in x.as_chunks::<960>().0 {
        assert!((0.55..1.55).contains(&(rms(w) / level)));
    }
    // Old D5 lasts for several periods, then only G4 remains.
    let energy = |slice: &[f32]| {
        let (mut u, mut v) = (0.0, 0.0);
        for (i, s) in slice.iter().enumerate() {
            let (a, b) = (std::f64::consts::TAU * 587.33 * i as f64 / SR as f64).sin_cos();
            u += a * *s as f64;
            v += b * *s as f64;
        }
        u.hypot(v)
    };
    assert!(energy(&x[..480]) > 3.0 * energy(&x[3600..4080]));
}

#[test]
fn piccolo_joins_the_written_pairs() {
    let mut s = params::preset("Piccolo").unwrap();
    s.space = 0.0;
    let mut c = build(&s, SR as f32);
    c.note(0, 9360, 81, 0.65, DEST, 0.0, 1.0, 0.0);
    c.note(7200, 6480, 83, 0.65, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 0.17);
    let m = c.motion();
    assert_eq!(m[0], 83);
    assert!(m[1] > 75);
    assert_eq!(m[2], 0);
}

#[test]
fn sustained_note_tapers_before_lift_and_keeps_a_tail() {
    let mut c = dry(|s| s.vibrato = 0.0);
    c.note(0, 4 * SR, 72, 0.64, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 2.0);
    let body = rms(&run(&mut c, 0.5));
    run(&mut c, 1.4);
    let last = rms(&run(&mut c, 0.1));
    let tail = rms(&run(&mut c, 0.05));
    assert!(last < body * 0.70 && tail < last && tail > body * 0.05);
    run(&mut c, 1.0);
    assert_eq!(c.motion(), [0; 8]);
}

#[test]
fn short_tongues_leave_a_tone_in_every_preset() {
    for &(name, _) in params::PRESETS {
        let s = params::preset(name).unwrap();
        let mut c = build(&s, SR as f32);
        c.note(0, 2880, 75, 0.53, DEST, 0.0, 1.0, 0.0);
        let x = run(&mut c, 0.8);
        let body = rms(&x[1440..2880]);
        let tail = rms(&x[4320..5280]);
        assert!(body > 0.002 && tail > 0.13 * body, "{name} {body} {tail}");
        assert!(rms(&x[28800..]) < 0.02 * body, "{name}");
    }
}

#[test]
fn breath_follows_the_attack_and_outlasts_the_tone() {
    let play = |breath| {
        let mut c = dry(|s| s.breath = breath);
        c.note(0, SR, 65, 0.5, DEST, 0.0, 1.0, 0.0);
        run(&mut c, 1.4)
    };
    // Same phases and drift. Subtraction isolates the wind.
    let tone = play(0.0);
    let wind: Vec<_> = play(70.0).iter().zip(&tone).map(|(a, b)| a - b).collect();
    let ratio = |r: std::ops::Range<usize>| rms(&wind[r.clone()]) / rms(&tone[r]);
    let body = ratio(12000..36000);
    assert!((0.018..0.12).contains(&body), "{body}");
    assert!(rms(&wind[..1200]) > 0.00005);
    assert!(ratio(58560..62400) > 1.4 * body);
}

#[test]
fn a_new_tongue_takes_over_without_erasing_the_previous_tail() {
    let play = |again| {
        let mut c = dry(|_| {});
        c.note(0, SR / 2, 65, 0.6, DEST, 0.0, 1.0, 0.0);
        if again {
            c.note(SR / 2, SR / 2, 65, 0.6, DEST, 0.0, 1.0, 0.0);
        }
        run(&mut c, 1.0)
    };
    let solo = play(false);
    let pair = play(true);
    assert_eq!(&solo[..24000], &pair[..24000]);
    assert!(rms(&pair[24000..24480]) > 0.65 * rms(&solo[24000..24480]));
    assert!(rms(&pair[36000..40800]) > 4.0 * rms(&solo[36000..40800]));
}

#[test]
fn repeated_chords_reuse_the_four_releasing_parts() {
    let mut c = dry(|s| s.release = 500.0);
    for root in [60, 64, 69, 72, 76] {
        for k in root..root + 4 {
            c.note(0, 3840, k, 0.7, DEST, 0.0, 1.0, 0.0);
        }
        let x = run(&mut c, 0.1);
        let mut keys = {
            let m = c.motion();
            [m[0], m[2], m[4], m[6]]
        };
        keys.sort_unstable();
        assert_eq!(keys, [root, root + 1, root + 2, root + 3]);
        assert!(rms(&x[2400..3840]) > 0.005);
    }
}

#[test]
fn fast_chords_always_admit_the_newest_four_keys() {
    // Thirty-seconds at 200 BPM, with a 7.5 ms gap between attacks.
    for body in 0..4 {
        for live in [false, true] {
            let mut c = dry(|s| {
                s.body = body as f32;
                s.release = 500.0;
            });
            for i in 0..16 {
                let root = 74 + (i % 2) * 6;
                let end = root + if i < 8 { 4 } else { 6 };
                for k in root..end {
                    if live {
                        c.key_down(k, 0.7, DEST);
                    } else {
                        c.note(0, 1440, k, 0.7, DEST, 0.0, 1.0, 0.0);
                    }
                }
                let x = run(&mut c, 0.030);
                let m = c.motion();
                let mut keys = [m[0], m[2], m[4], m[6]];
                keys.sort_unstable();
                assert_eq!(keys, [end - 4, end - 3, end - 2, end - 1], "body {body}, live {live}, chord {i}");
                assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
                if live {
                    for k in root..end {
                        c.key_up(k);
                    }
                }
                run(&mut c, 0.0075);
            }
        }
    }
}

#[test]
fn stealing_a_sounding_tail_keeps_its_first_sample() {
    let play = |steal| {
        let mut c = dry(|s| {
            s.release = 500.0;
            s.legato = 0.0;
        });
        for root in [60, 67] {
            for k in root..root + 4 {
                c.key_down(k, 0.85, DEST);
            }
            run(&mut c, 0.08);
            for k in root..root + 4 {
                c.key_up(k);
            }
        }
        if steal {
            c.key_down(76, 0.8, DEST);
            assert_eq!(c.motion()[0], 76);
        }
        let x = run(&mut c, 0.010);
        c.silence();
        assert_eq!(peak(&run(&mut c, 0.02)), 0.0);
        x
    };
    let a = play(false);
    let b = play(true);
    assert!((a[0] - b[0]).abs() < 0.0001, "{} {}", a[0], b[0]);
    assert!(rms(&b) > 0.001);
    assert_ne!(a, b);
}
