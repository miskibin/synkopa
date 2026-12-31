//! Synkopa Choir: tuning, the pedal and live keys, slides and bends, one line, headroom, odd
//! settings, repeatable renders, telemetry, and ops / serde / automation end to end.

use std::sync::Arc;

use wave_engine::choir::{self, params, ChoirInst};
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

fn dry(set: impl FnOnce(&mut ChoirState)) -> ChoirInst {
    let mut s = ChoirState { space: 0.0, ..Default::default() };
    set(&mut s);
    build(&s, SR as f32)
}

fn build(s: &ChoirState, sr: f32) -> ChoirInst {
    ChoirInst::from_knobs(CH, &s.values(), choir::table::shapes(sr), piano::hall::Ir::none())
}

/// One steady voice: nothing strays, no vibrato.
fn plain(s: &mut ChoirState) {
    (s.voices, s.solo, s.vibrato, s.human, s.life, s.attack, s.inhale) = (1.0, 1.0, 0.0, 0.0, 0.0, 30.0, 0.0);
}

/// Renders `s` seconds, the left side.
fn run(c: &mut ChoirInst, s: f64) -> Vec<f32> {
    let n = (s * SR as f64) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    c.render_into(&mut l, &mut r);
    l
}

/// Pitch of `x` by autocorrelation, as a MIDI key with cents behind the point.
fn pitch(x: &[f32]) -> f64 {
    let n = x.len() / 2;
    let r = |lag: usize| x[..n].iter().zip(&x[lag..]).map(|(a, b)| (a * b) as f64).sum::<f64>();
    let all: Vec<f64> = (0..n).map(|lag| if lag < 40 { 0.0 } else { r(lag) }).collect();
    let top = all.iter().copied().fold(0.0, f64::max);
    let i = (41..n - 1).find(|&i| all[i] > 0.93 * top && all[i] >= all[i - 1] && all[i] >= all[i + 1]).unwrap();
    let (a, b, c) = (all[i - 1], all[i], all[i + 1]);
    69.0 + 12.0 * (SR as f64 / (i as f64 + 0.5 * (a - c) / (a - 2.0 * b + c)) / 440.0).log2()
}

fn sings(c: &mut ChoirInst) -> f64 {
    let x = run(c, 0.06);
    pitch(&x)
}

#[test]
fn every_voice_is_in_tune() {
    for (section, key) in [(3, 81u8), (3, 69), (4, 62), (5, 57), (6, 45)] {
        let mut c = dry(|s| {
            plain(s);
            s.section = section as f32;
        });
        c.note(0, SR * 2, key, 0.7, DEST, 0.0, 1.0, 0.0);
        run(&mut c, 1.0);
        let at = sings(&mut c);
        assert!((at - key as f64).abs() < 0.12, "section {section}: key {key} sounds at {at:.2}");
    }
}

/// High up only a few partials are left; without the second a soprano sounds hollow.
#[test]
fn a_high_soprano_is_not_hollow() {
    let mut under = 0.0;
    for (singer, key) in [1, 2, 3, 4].into_iter().flat_map(|s| [79u8, 81, 82].map(|k| (s, k))) {
        let mut c = dry(|s| {
            plain(s);
            s.section = 3.0;
            s.singer = singer as f32;
            s.front = 30.0;
            s.open = 100.0;
        });
        c.note(0, SR * 2, key, 0.7, DEST, 0.0, 1.0, 0.0);
        run(&mut c, 0.8);
        let x = run(&mut c, 0.5);
        let f0 = 440.0 * 2f64.powf((pitch(&x) - 69.0) / 12.0);
        let level = |f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, v) in x.iter().enumerate() {
                let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
                let (s, k) = (std::f64::consts::TAU * f * i as f64 / SR as f64).sin_cos();
                re += *v as f64 * hann * k;
                im += *v as f64 * hann * s;
            }
            10.0 * (re * re + im * im).log10()
        };
        under += (level(f0) - level(2.0 * f0)) / 12.0;
    }
    println!("second partial {under:.1} dB under the first");
    assert!(under < 14.0, "the second partial is {under:.1} dB under the first");
}

#[test]
fn a_slide_note_and_the_wheel_bend_a_sounding_voice() {
    let mut c = dry(plain);
    c.note(0, SR * 3, 60, 0.7, DEST, 0.0, 1.0, 0.0);
    c.slide(SR, 64, SR / 2);
    run(&mut c, 0.9);
    assert!((sings(&mut c) - 60.0).abs() < 0.12);
    run(&mut c, 0.2);
    let on_the_way = sings(&mut c);
    assert!((60.2..63.8).contains(&on_the_way), "jumped to {on_the_way}");
    run(&mut c, 0.6);
    assert!((sings(&mut c) - 64.0).abs() < 0.12);
    c.set_bend(-2.0);
    run(&mut c, 0.05);
    assert!((sings(&mut c) - 62.0).abs() < 0.12);
}

#[test]
fn stop_puts_the_wheel_back() {
    let mut c = dry(plain);
    c.set_bend(-2.0);
    c.all_notes_off();
    c.note(0, SR * 2, 60, 0.7, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 0.9);
    assert!((sings(&mut c) - 60.0).abs() < 0.12);
}

#[test]
fn another_cast_takes_over_with_the_next_note() {
    for solo in [0.0, 1.0] {
        let mut s = ChoirState { space: 0.0, voices: 12.0, solo, ..Default::default() };
        let mut c = build(&s, SR as f32);
        c.note(0, SR, 72, 0.8, DEST, 0.0, 1.0, 0.0);
        c.note(SR, SR * 2, 74, 0.8, DEST, 0.0, 1.0, 0.0);
        run(&mut c, 0.5);
        assert_eq!(c.sounding(), 12);
        let mut places = vec![];
        c.singers(|x| places.push(x[1]));
        assert_eq!(places, (0..12).collect::<Vec<u8>>(), "every singer has a number of their own");
        (s.voices, s.section, s.singer) = (1.0, 3.0, 2.0);
        c.set_knobs(&s.values());
        run(&mut c, 2.0);
        assert_eq!(c.sounding(), 1, "solo {solo}: the old singers went on");
        c.singers(|x| assert_eq!(x[0] & 15, 1, "solo {solo}: not the voice asked for"));
    }
}

#[test]
fn live_keys_hold_until_let_go_and_the_pedal_holds_longer() {
    let mut c = dry(|s| s.voices = 2.0);
    c.key_down(60, 0.8, DEST);
    run(&mut c, 1.0);
    assert_eq!(c.sounding(), 2);
    c.sustain(true);
    c.key_up(60);
    run(&mut c, 1.0);
    assert_eq!(c.sounding(), 2, "the pedal lost the note");
    c.sustain(false);
    run(&mut c, 2.0);
    assert_eq!(c.sounding(), 0, "the note hangs");
    // pressed and let go within one block
    c.key_down(64, 0.8, DEST);
    c.key_up(64);
    assert!(peak(&run(&mut c, 0.5)) > 1e-4, "a tap is not heard");
    run(&mut c, 2.0);
    assert_eq!(c.sounding(), 0);
    // pressed twice within one block, by two keyboards
    c.key_down(64, 0.8, DEST);
    c.key_down(64, 0.8, DEST);
    run(&mut c, 0.5);
    c.key_up(64);
    run(&mut c, 2.0);
    assert_eq!(c.sounding(), 0, "the first of two presses hangs");
}

#[test]
fn a_restart_does_not_wait_for_a_long_release() {
    let mut c = dry(|s| s.release = 4000.0);
    c.key_down(60, 0.9, DEST);
    run(&mut c, 1.0);
    c.stop_all();
    assert!(peak(&run(&mut c, 0.5)[SR as usize / 4..]) < 1e-4, "still singing");
}

#[test]
fn a_soloist_sings_one_line_and_goes_back_to_the_key_still_held() {
    let mut c = dry(plain);
    c.key_down(60, 0.8, DEST);
    run(&mut c, 0.5);
    c.key_down(67, 0.8, DEST);
    run(&mut c, 0.6);
    assert_eq!(c.sounding(), 1);
    assert!((sings(&mut c) - 67.0).abs() < 0.12);
    c.key_up(67);
    run(&mut c, 0.6);
    assert!((sings(&mut c) - 60.0).abs() < 0.12);
}

#[test]
fn stopping_a_choir_does_not_click_and_leaves_nobody() {
    let mut c = dry(|_| {});
    for k in [48, 55, 60, 64] {
        c.note(0, SR * 4, k, 0.9, DEST, 0.0, 1.0, 0.0);
    }
    let a = run(&mut c, 1.5);
    c.stop_all();
    let b = run(&mut c, 0.5);
    let step = |x: &[f32]| x.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let before = step(&a[SR as usize..]);
    let after = (b[0] - a[a.len() - 1]).abs().max(step(&b));
    assert!(after < before * 1.5, "a jump of {after} after steps of {before}");
    assert!(peak(&b[SR as usize / 4..]) < 1e-4, "still singing");
    assert_eq!(c.sounding(), 0);
}

#[test]
fn full_chords_keep_headroom_and_every_setting_stays_finite() {
    let mut c = dry(|s| s.voices = 16.0);
    for key in [36, 43, 48, 55, 60, 64, 67, 72] {
        c.note(0, SR, key, 1.0, DEST, 0.0, 1.0, 0.0);
    }
    let pk = peak(&run(&mut c, 1.0));
    assert!((0.1..1.0).contains(&pk), "a fortissimo chord peaks at {pk}");
    for top in [false, true] {
        let v: [f32; params::N] = std::array::from_fn(|i| if top { params::KNOBS[i].max } else { params::KNOBS[i].min });
        for sr in [22_050.0, 48_000.0] {
            let mut c = ChoirInst::from_knobs(CH, &v, choir::table::shapes(sr), piano::hall::Ir::none());
            for (i, key) in [0u8, 21, 60, 108, 127].into_iter().enumerate() {
                c.note(i as u32 * 400, SR / 4, key, 1.0, DEST, 0.0, 1.0, 0.0);
            }
            let x = run(&mut c, 0.7);
            assert!(x.iter().all(|s| s.is_finite()) && peak(&x) < 6.0, "extreme settings (top: {top}, {sr} Hz) peak at {}", peak(&x));
        }
    }
}

/// The partials of many trained voices beat against each other where each of them carries best.
#[test]
fn a_section_sings_with_less_edge_than_its_soloists() {
    // power below 900 Hz and between 1 and 4 kHz, over notes and time: voices together drift in and out of step
    let edge = |section: usize, singer: usize, voices: f32| {
        let mut sum = [0.0f64; 2];
        for up in [0, 2, 5] {
            let mut c = dry(|s| (s.section, s.singer, s.voices) = (section as f32, singer as f32, voices));
            c.note(0, SR * 4, [69u8, 62, 55, 48][section - 3] + up, 0.7, DEST, 0.0, 1.0, 0.0);
            run(&mut c, 0.6);
            for _ in 0..6 {
                let x = run(&mut c, 0.1);
                for f in (150..4000).step_by(10).filter(|f| !(900..1000).contains(f)) {
                    let (mut re, mut im) = (0.0, 0.0);
                    for (i, v) in x.iter().enumerate() {
                        let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
                        let (s, k) = (std::f64::consts::TAU * f as f64 * i as f64 / SR as f64).sin_cos();
                        re += *v as f64 * hann * k;
                        im += *v as f64 * hann * s;
                    }
                    sum[(f >= 1000) as usize] += re * re + im * im;
                }
                run(&mut c, 0.3);
            }
        }
        10.0 * (sum[1] / sum[0]).log10()
    };
    let mut less = 0.0;
    for section in 3..=6 {
        let alone = (1..=4).map(|s| edge(section, s, 1.0)).sum::<f64>() / 4.0;
        let together = edge(section, 1, 12.0);
        println!("section {section}: alone {alone:.1} dB, together {together:.1} dB");
        less += (alone - together) / 4.0;
    }
    assert!(less > 2.5, "a section has only {less:.1} dB less edge than its voices alone");
}

#[test]
fn a_soloist_has_as_wide_a_vibrato_low_as_high() {
    let width = |key: u8| {
        let mut sum = 0.0;
        for singer in 1..=4 {
            let mut c = dry(|s| {
                plain(s);
                (s.section, s.singer, s.vibrato) = (4.0, singer as f32, 60.0);
            });
            c.note(0, SR * 3, key, 0.7, DEST, 0.0, 1.0, 0.0);
            run(&mut c, 1.0);
            let at: Vec<f64> = (0..45).map(|_| pitch(&run(&mut c, 0.03))).collect();
            let mean = at.iter().sum::<f64>() / at.len() as f64;
            sum += (at.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / at.len() as f64).sqrt() * 141.4;
        }
        sum / 4.0
    };
    let (low, high) = (width(57), width(74));
    println!("vibrato {low:.0} cents low, {high:.0} cents high");
    assert!((0.75..1.25).contains(&(high / low)), "vibrato {low:.0} cents low, {high:.0} cents high");
}

#[test]
fn every_preset_is_valid_and_sings() {
    for (name, set) in params::PRESETS {
        let s = params::preset(name).unwrap();
        assert!(s.check().is_ok(), "{name}");
        assert!(set.iter().all(|(id, _)| params::index_of(id).is_some()), "{name} sets a knob that is not there");
        let mut c = build(&s, SR as f32);
        c.note(0, SR, 57, 0.7, DEST, 0.0, 1.0, 0.0);
        run(&mut c, 0.5);
        assert!(rms(&run(&mut c, 0.3)) > 0.003, "{name} is silent");
    }
}

fn clip(id: Id, kind: ClipKind, source: Id) -> Clip {
    let v = serde_json::json!({
        "id": id, "track": 0, "start": 0.0, "len": 4.0, "offset": 0.0, "kind": kind, "ref": source, "muted": false,
        "gain": 0.0, "fadeIn": 0.0, "fadeOut": 0.0, "pan": 0.0, "norm": false, "rev": false,
    });
    serde_json::from_value(v).unwrap()
}

fn project(choir: ChoirState) -> Project {
    let notes = [48u8, 55, 60, 64].map(|k| Note { v: 0.8, ..Note::new(CH, 0.0, 12.0, Some(k)) }).to_vec();
    let json = serde_json::json!({
        "id": 1, "name": "P", "color": "#e58f7b", "len": 4.0, "minLen": 4.0, "bar": 4.0, "notes": notes,
    });
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.inserts[0].fx.clear();
    p.channels = vec![Channel::new(CH, "Choir", "#e58f7b", ChannelSrc::Choir { choir })];
    p.patterns = vec![serde_json::from_value(json).unwrap()];
    p.clips = vec![clip(1, ClipKind::Pat, 1)];
    p
}

fn render(p: Project) -> Vec<f32> {
    Engine::new(p, Arc::new(NoPlugins)).render(0.0, 4.0, 0.0, SR).unwrap()
}

#[test]
fn a_song_renders_the_same_every_time_with_its_room() {
    let of = |set: fn(&mut ChoirState)| {
        let mut s = ChoirState { voices: 4.0, ..Default::default() };
        set(&mut s);
        render(project(s))
    };
    let (a, b) = (of(|_| {}), of(|_| {}));
    assert!(peak(&a) > 0.02);
    assert_eq!(a, b);
    for (what, other) in
        [("Room", of(|s| s.space = 0.0)), ("Size", of(|s| s.room = 20.0)), ("The vowel", of(|s| (s.front, s.open) = (100.0, 0.0)))]
    {
        let diff: Vec<f32> = a.iter().zip(&other).map(|(x, y)| x - y).collect();
        assert!(rms(&diff) > 1e-4, "{what} does nothing");
    }
}

#[test]
fn ops_serde_and_automation_work_end_to_end() {
    let bare: ChannelSrc = serde_json::from_str(r#"{"kind":"choir"}"#).unwrap();
    let ChannelSrc::Choir { choir } = &bare else { panic!("expected a choir") };
    assert_eq!(*choir, ChoirState::default());
    let back: ChannelSrc = serde_json::from_str(&serde_json::to_string(&bare).unwrap()).unwrap();
    assert_eq!(back, bare);

    let mut p = Project::empty();
    let ch = |choir: ChoirState| Channel::new(CH, "Choir", "#e58f7b", ChannelSrc::Choir { choir });
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(ChoirState::default()), index: None }).unwrap().timeline);
    let d = ops::apply(&mut p, &Op::PutChannel { channel: ch(ChoirState { open: 20.0, ..Default::default() }), index: None }).unwrap();
    assert!(d.params && !d.timeline, "a turned knob keeps the notes that sound");
    for bad in [ChoirState { voices: 0.0, ..Default::default() }, ChoirState { open: f32::NAN, ..Default::default() }] {
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(bad), index: None }).is_err());
    }

    let quiet = ChoirState { space: 0.0, voices: 2.0, ..Default::default() };
    let mut soft = project(quiet.clone());
    soft.automations.push(Automation {
        id: 700,
        name: "Hum".into(),
        color: "#e58f7b".into(),
        target: AutoTarget::Choir { chan_id: CH, param: "hum".into() },
        points: vec![AutoPoint::at(0.0, 1.0), AutoPoint::at(4.0, 1.0)],
    });
    soft.clips.push(clip(701, ClipKind::Auto, 700));
    let bright = |x: &[f32]| rms(&x.windows(3).map(|w| w[2] - w[0]).collect::<Vec<_>>()) / rms(x);
    assert!(bright(&render(soft)) < bright(&render(project(quiet))) * 0.7, "an envelope that shuts the lips darkens the choir");
}

#[test]
fn telemetry_shows_every_singer() {
    let s = rt::Shared::new();
    let none = telemetry::frame(1, &s, &[], None, None, &[], None);
    let mut bank = choir::bank::ChoirBank::default();
    let mut c = dry(|s| {
        s.voices = 3.0;
        s.section = 1.0;
    });
    c.note(0, SR, 72, 0.9, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 0.6);
    assert!(bank.add(Box::new(c)).is_none());
    bank.publish(&s.choirs);
    let f = telemetry::frame(2, &s, &[], None, None, &[], None);
    assert_eq!(f.len(), none.len() + 8 + 3 * 8);
    let cast: Vec<&[u8]> = f[f.len() - 28..f.len() - 4].chunks(8).collect();
    for x in &cast {
        assert!(x[0] < 4, "a high note is for the sopranos, not singer {}", x[0]);
        assert!(x[2] > 100, "level {}", x[2]);
        let key = u16::from_le_bytes([x[3], x[4]]) as f32 / 100.0;
        assert!((key - 72.0).abs() < 0.6, "shown at {key}");
        assert!((x[5] as i32 - 128).abs() < 8 && x[6] > 230 && x[7] < 10, "the mouth is on the vowel asked for: {x:?}");
    }
    assert!(cast[0][1] < cast[1][1] && cast[1][1] < cast[2][1], "seats run from left to right");
}
