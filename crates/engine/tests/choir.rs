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
    let none = telemetry::frame(1, &s, &[], None, None, Some(&[]), None);
    let mut bank = choir::bank::ChoirBank::default();
    let mut c = dry(|s| {
        s.voices = 3.0;
        s.section = 1.0;
    });
    c.note(0, SR, 72, 0.9, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 0.6);
    assert!(bank.add(Box::new(c)).is_none());
    bank.publish(&s.choirs);
    let f = telemetry::frame(2, &s, &[], None, None, Some(&[]), None);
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

/// One soloist who sings `notes` = (step, length, key, syllable), in a dry room.
fn words(notes: &[(f32, f32, u8, Option<&str>)]) -> Project {
    let mut s = ChoirState { space: 0.0, lyrics: 1.0, ..Default::default() };
    plain(&mut s);
    let mut p = project(s);
    p.patterns[0].notes = notes
        .iter()
        .map(|(step, len, key, lyric)| Note { v: 0.8, lyric: lyric.map(str::to_string), ..Note::new(CH, *step, *len, Some(*key)) })
        .collect();
    p
}

/// Level between seconds `a` and `b` of an interleaved render: all of it, and what lies high, dB.
fn heard(x: &[f32], a: f64, b: f64) -> [f64; 2] {
    let at = |t: f64| (t * SR as f64) as usize;
    let y: Vec<f32> = x.iter().step_by(2).copied().collect();
    let high: Vec<f32> = y.windows(5).map(|w| (w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4]) / 16.0).collect();
    [rms(&y[at(a)..at(b)]), rms(&high[at(a)..at(b)])].map(|v| 20.0 * v.max(1e-9).log10())
}

/// At 120 beats a minute a step lasts 0.125 s: step 8 is one second in.
#[test]
fn consonants_come_before_the_beat_and_the_vowel_on_it() {
    // after a rest, and inside a phrase
    for lead in [&[][..], &[(0.0, 8.0, 57, Some("a-"))]] {
        let with = |s: &'static str| render(words(&[lead, &[(8.0, 6.0, 57, Some(s))]].concat()));
        let (sa, a) = (with("sa"), with("a"));
        assert!(heard(&sa, 0.90, 0.98)[1] > heard(&a, 0.90, 0.98)[1] + 15.0, "the s hisses before the beat");
        let (x, y) = (heard(&sa, 1.08, 1.5)[0], heard(&a, 1.08, 1.5)[0]);
        assert!((x - y).abs() < 3.0, "the vowel sounds from the beat on: {x:.1} against {y:.1} dB");
        assert!(heard(&sa, 1.08, 1.5)[1] < heard(&sa, 0.90, 0.98)[1] - 6.0, "the hiss is over");
    }
}

#[test]
fn a_syllable_ends_with_its_note_and_holds_through_a_melisma() {
    let x = render(words(&[(0.0, 4.0, 57, Some("pas")), (4.0, 4.0, 59, None)]));
    let hiss = |a: f64, b: f64| heard(&x, a, b)[1];
    assert!(hiss(0.90, 0.97) > hiss(0.42, 0.49) + 12.0, "the s waits for the last note of its syllable");
    assert!(heard(&x, 1.15, 1.3)[0] < heard(&x, 0.6, 0.8)[0] - 30.0, "and nothing sounds after it");
}

#[test]
fn a_rest_in_the_lyrics_is_silent_and_other_channels_do_not_read_them() {
    assert!(peak(&render(words(&[(0.0, 8.0, 57, Some("-"))]))) < 1e-6);
    let mut p = words(&[(0.0, 8.0, 57, Some("-"))]);
    p.channels[0].src = ChannelSrc::Piano { piano: PianoState::default() };
    assert!(peak(&render(p)) > 0.001);
}

/// A note begun early for its consonant is the same note when its beat comes, in the song and in
/// every pass of a loop, and one whose beat never comes falls silent.
#[test]
fn a_note_begun_early_sounds_once() {
    let mut c = dry(plain);
    let sung = choir::words::read(&words(&[(0.0, 8.0, 57, Some("sa"))]).patterns[0].notes, |_| true)[0].unwrap();
    let block = SR / 100;
    for k in (1..=30).rev() {
        c.coming(k * block, 57, 0.8, DEST, 0.0, 1.0, 0.0, sung);
        run(&mut c, 0.01);
    }
    assert_eq!(c.sounding(), 1);
    c.say(Some(sung));
    c.note(0, SR / 2, 57, 0.8, DEST, 0.0, 1.0, 0.0);
    run(&mut c, 0.3);
    assert_eq!(c.sounding(), 1, "not a second singer");
    run(&mut c, 0.9);
    assert_eq!(c.sounding(), 0, "it ends where the note does");

    c.coming(block, 57, 0.8, DEST, 0.0, 1.0, 0.0, sung);
    run(&mut c, 1.0);
    assert_eq!(c.sounding(), 0, "the note was taken back");
}

#[test]
fn every_lyric_a_note_can_carry_is_sung_without_harm() {
    for text in ["", "_", "br", "xxxxxxxxxxxxxxxxxxxxxxxx", "strengst", "aeiouaeiouaeiou", "\u{1F3B5}", "ccccch", "Ā-", "qu", "ti-"] {
        let x = render(words(&[(0.0, 1.0, 57, Some(text)), (1.0, 0.1, 81, Some(text)), (1.1, 4.0, 36, Some(text))]));
        assert!(x.iter().all(|v| v.is_finite()) && peak(&x) < 1.0, "{text:?}: peak {}", peak(&x));
    }
}

fn run_live(rt: &mut Rt, secs: f64) -> Vec<f32> {
    let mut out = Vec::new();
    for _ in 0..(SR as f64 * secs) as usize / 256 {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        rt.process(&mut l, &mut r, None);
        out.extend(l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]));
    }
    out
}

/// Plays `p` live. A choir is worked out in the background: this waits until it sings.
fn live(p: Project) -> (Arc<Engine>, Rt) {
    let e = Engine::new(p, Arc::new(NoPlugins));
    let mut rt = e.create_rt(SR as f32, 256);
    let from = std::time::Instant::now();
    loop {
        e.pattern_play(Some(1), 0.0, None).unwrap();
        if peak(&run_live(&mut rt, 0.4)) > 1e-3 {
            break;
        }
        assert!(from.elapsed().as_secs() < 60, "the choir never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    e.pattern_play(None, 0.0, None).unwrap();
    run_live(&mut rt, 2.0);
    (e, rt)
}

/// The same in a pattern that loops by itself: in its first pass and across the turn.
#[test]
fn a_looping_pattern_sings_its_consonants_ahead_too() {
    let play = |s: &str| {
        let (e, mut rt) = live(words(&[(0.0, 4.0, 57, Some(s))]));
        e.pattern_play(Some(1), 0.5, None).unwrap();
        run_live(&mut rt, 4.0)
    };
    // beat 0.5 of 4 at 120 a minute: the loop turns 1.75 s in
    let (sa, a) = (play("sa"), play("a"));
    assert!(heard(&sa, 1.65, 1.73)[1] > heard(&a, 1.65, 1.73)[1] + 15.0, "the s hisses before the turn");
    assert!((heard(&sa, 1.85, 2.1)[0] - heard(&a, 1.85, 2.1)[0]).abs() < 3.0, "the vowel sounds from it on");
}

/// Lyrics are off until they are turned on, also while a pattern plays.
#[test]
fn lyrics_are_sung_only_when_turned_on() {
    let song = |on: f32, text: Option<&str>| {
        let mut p = words(&[(0.0, 4.0, 57, text), (4.0, 4.0, 59, text.map(|_| "-"))]);
        let ChannelSrc::Choir { choir } = &mut p.channels[0].src else { panic!("expected a choir") };
        choir.lyrics = on;
        p
    };
    assert_eq!(ChoirState::default().lyrics, 0.0);
    assert_eq!(render(song(0.0, Some("sa"))), render(song(0.0, None)), "text without the switch changes nothing");

    let (e, mut rt) = live(song(0.0, Some("a")));
    e.pattern_play(Some(1), 0.0, None).unwrap();
    // a pass of four beats each
    let mut out = run_live(&mut rt, 2.0);
    e.apply(&[Op::PutChannel { channel: song(1.0, Some("a")).channels[0].clone(), index: None }], false, None).unwrap();
    out.extend(run_live(&mut rt, 2.0));
    let (off, on) = (heard(&out, 0.75, 0.95)[0], heard(&out, 2.8, 2.95)[0]);
    assert!(off > on + 20.0, "the rest is sung at {off:.0} dB without lyrics, {on:.0} dB with them");
}

/// A rest is the chord's, on whichever of its notes it stands.
#[test]
fn a_rest_silences_its_whole_chord() {
    let out = render(words(&[(0.0, 4.0, 57, Some("a")), (0.0, 4.0, 64, None), (4.0, 4.0, 57, None), (4.0, 4.0, 64, Some("-"))]));
    let (sung, rest) = (heard(&out, 0.2, 0.4)[0], heard(&out, 0.8, 0.95)[0]);
    assert!(rest < sung - 25.0, "{rest:.0} dB in the rest, {sung:.0} dB before it");
}

/// The consonants that the note before was to sing are sung after all when it is cut from the clip.
#[test]
fn a_trimmed_clip_does_not_lose_the_first_consonant() {
    let hiss = |text: &str| {
        let mut p = words(&[(0.0, 4.0, 57, Some("a")), (4.0, 4.0, 57, Some(text))]);
        (p.clips[0].offset, p.clips[0].len) = (1.0, 3.0);
        heard(&render(p), 0.0, 0.15)[1]
    };
    let (sa, a) = (hiss("sa"), hiss("a"));
    assert!(sa > a + 10.0, "the s at {sa:.0} dB, a vowel alone {a:.0} dB");
    // and where it did sing them, they are not sung again
    let whole = |text: &str| heard(&render(words(&[(0.0, 4.0, 57, Some("a")), (4.0, 4.0, 57, Some(text))])), 0.56, 0.7)[1];
    assert!(whole("sa") < whole("a") + 6.0, "the s is sung twice");
}

/// Of voices layered on one channel's notes, each sings the words by its own switch.
#[test]
fn layered_choirs_follow_their_own_switch() {
    let song = |on: [f32; 2], text: &str| {
        let mut p = words(&[(8.0, 4.0, 57, Some(text))]);
        let mut layer = p.channels[0].clone();
        layer.id = CH + 1;
        p.channels.push(layer);
        let bus = p.inserts[0].id;
        for (i, c) in p.channels.iter_mut().enumerate() {
            let ChannelSrc::Choir { choir } = &mut c.src else { panic!("expected a choir") };
            choir.lyrics = on[i];
            // only the second is heard
            let key_lo = if i == 0 { 127 } else { 0 };
            c.insert = Some(bus);
            c.func.layer = Some(NoteCable { input: CH, bus, key_lo, key_hi: 127, vel_lo: 1, vel_hi: 127, transpose: 0 });
        }
        render(p)
    };
    let ahead = |on: [f32; 2]| heard(&song(on, "sa"), 0.88, 0.97)[1];
    let (own, input) = (ahead([0.0, 1.0]), ahead([1.0, 0.0]));
    assert!(own > input + 15.0, "{own:.0} dB with its own switch on, {input:.0} dB with the input's");
    assert!(peak(&song([1.0, 0.0], "-")) > 0.01, "a rest is a note to a choir that does not read it");
}
