//! Synkopa Piano: tuning, dampers and pedals, strings ringing along, touch, headroom, repeatable
//! renders, odd settings, the room, telemetry, and ops / serde / automation end to end.

use std::sync::Arc;

use wave_engine::piano::{self, params, PianoInst, KEYS};
use wave_engine::*;

const SR: u32 = 48_000;
const CH: Id = 4000;
/// Where the notes go: only the bank reads it.
const DEST: synth::Dest = synth::Dest::Track(0);

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, &b| a.max(b.abs()))
}

fn db(a: f64, b: f64) -> f64 {
    20.0 * (a / b).log10()
}

/// Level of `x` at `hz` (Hann-windowed DFT).
fn at(x: &[f32], hz: f64) -> f64 {
    let (w, n) = (std::f64::consts::TAU * hz / SR as f64, x.len() as f64);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let v = s as f64 * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos());
        re += v * (w * i as f64).cos();
        im -= v * (w * i as f64).sin();
    }
    re.hypot(im) / n
}

fn dry(set: impl FnOnce(&mut PianoState)) -> PianoInst {
    let mut s = PianoState { space: 0.0, ..Default::default() };
    set(&mut s);
    PianoInst::from_knobs(CH, &s.values(), SR as f32, piano::hall::Ir::none())
}

/// Renders `s` seconds, the left side.
fn run(p: &mut PianoInst, s: f64) -> Vec<f32> {
    let n = (s * SR as f64) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    p.render_into(&mut l, &mut r);
    l
}

fn secs(x: &[f32], a: f64, b: f64) -> &[f32] {
    &x[(a * SR as f64) as usize..(b * SR as f64) as usize]
}

#[test]
fn every_octave_is_in_tune() {
    for key in [28u8, 40, 52, 60, 69, 76, 88] {
        let mut p = dry(|_| {});
        p.note(0, SR * 2, key, 0.7, DEST, 0.0, 1.0, 0.0);
        let x = run(&mut p, 1.6);
        let want = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
        // the low strings barely move the air at their fundamental: look at the second partial
        let n = if key < 40 { 2.0 } else { 1.0 };
        let best = (-60..=60).max_by(|a, b| {
            let level = |c: i32| at(secs(&x, 0.2, 1.4), n * want * 2f64.powf(c as f64 / 1200.0));
            level(*a).total_cmp(&level(*b))
        });
        let cents = best.unwrap();
        assert!(cents.abs() <= 25, "key {key} sounds {cents} cents off");
    }
}

#[test]
fn a_damper_stops_the_string_and_the_pedal_does_not() {
    // without the other strings, whose undamped treble goes on ringing after any note
    let tail = |pedal: f32, from: f64, to: f64| {
        let mut p = dry(|s| {
            s.pedal = pedal;
            s.resonance = 0.0;
        });
        p.note(0, SR / 2, 60, 0.8, DEST, 0.0, 1.0, 0.0);
        let x = run(&mut p, 2.0);
        db(rms(secs(&x, from, to)), rms(secs(&x, 0.1, 0.4)))
    };
    let (dampened, open) = (tail(0.0, 1.5, 2.0), tail(100.0, 1.5, 2.0));
    assert!(dampened < -45.0, "a released note is still at {dampened:.1} dB");
    // the recorded C4 falls by 23 to 25 dB here
    assert!(open > -26.0, "the pedal lost the note: {open:.1} dB");
    // just after the key comes up, while the dampers are still at work
    let (dampened, half, open) = (tail(0.0, 0.7, 0.9), tail(50.0, 0.7, 0.9), tail(100.0, 0.7, 0.9));
    assert!(dampened < half - 3.0 && half < open - 1.0, "half pedal ({half:.1} dB) lies between {dampened:.1} and {open:.1}");
}

#[test]
fn undamped_strings_ring_along_with_the_struck_ones() {
    // C3 held down silently would answer a staccato C4: with the pedal down every string may
    let left = |resonance: f32| {
        let mut p = dry(|s| {
            s.pedal = 100.0;
            s.resonance = resonance;
        });
        p.note(0, SR / 5, 60, 0.9, DEST, 0.0, 1.0, 0.0);
        run(&mut p, 1.0);
        let mut m = [[0.0; KEYS]; 2];
        p.motion(&mut m);
        m[1]
    };
    let along = left(100.0);
    let i = |key: usize| key - 21;
    assert!(along[i(48)] > 1e-5, "the octave below does not answer");
    assert!(along[i(48)] > along[i(49)] * 1.5, "C3 shares partials with C4, C#3 does not");
    assert!(left(0.0).iter().all(|x| *x == 0.0));
}

#[test]
fn a_harder_strike_is_louder_and_brighter() {
    let hit = |vel: f32| {
        let mut p = dry(|_| {});
        p.note(0, SR, 60, vel, DEST, 0.0, 1.0, 0.0);
        let x = run(&mut p, 0.6);
        let x = secs(&x, 0.05, 0.55).to_vec();
        let high: f64 = (8..=14).map(|n| at(&x, 261.63 * n as f64 * (1.0 + 0.0002 * (n * n) as f64)).powi(2)).sum::<f64>().sqrt();
        (rms(&x), high / at(&x, 261.63))
    };
    let (soft, hard) = (hit(0.25), hit(0.95));
    assert!(db(hard.0, soft.0) > 12.0, "only {:.1} dB louder", db(hard.0, soft.0));
    assert!(hard.1 > soft.1 * 2.0, "not brighter: {} against {}", hard.1, soft.1);
}

#[test]
fn full_chords_keep_headroom_and_every_setting_stays_finite() {
    let mut p = dry(|s| s.pedal = 100.0);
    for key in [29, 36, 41, 48, 53, 60, 65, 68, 72, 77] {
        p.note(0, SR, key, 1.0, DEST, 0.0, 1.0, 0.0);
    }
    let pk = peak(&run(&mut p, 1.5));
    assert!((0.1..1.0).contains(&pk), "a fortissimo chord peaks at {pk}");
    for top in [false, true] {
        let v: [f32; params::N] = std::array::from_fn(|i| if top { params::KNOBS[i].max } else { params::KNOBS[i].min });
        let mut p = PianoInst::from_knobs(CH, &v, SR as f32, piano::hall::Ir::none());
        for (i, key) in [0u8, 21, 60, 108, 127].into_iter().enumerate() {
            p.note(i as u32 * 400, SR / 4, key, 1.0, DEST, 0.0, 1.0, 0.0);
        }
        let x = run(&mut p, 1.0);
        assert!(x.iter().all(|s| s.is_finite()) && peak(&x) < 4.0, "extreme settings (top: {top}) peak at {}", peak(&x));
    }
}

#[test]
fn the_top_of_the_keyboard_does_not_alias_at_a_low_rate() {
    let mut p = PianoInst::from_knobs(CH, &PianoState { space: 0.0, ..Default::default() }.values(), 22_050.0, piano::hall::Ir::none());
    p.note(0, 22_050, 108, 1.0, DEST, 0.0, 1.0, 0.0);
    let (mut l, mut r) = (vec![0.0; 22_050], vec![0.0; 22_050]);
    p.render_into(&mut l, &mut r);
    assert!(l.iter().all(|x| x.is_finite()) && peak(&l) > 1e-4);
}

fn project(piano: PianoState, notes: Vec<Note>) -> Project {
    let json = serde_json::json!({
        "id": 1, "name": "P", "color": "#d8a657", "len": 8.0, "minLen": 4.0, "bar": 4.0, "notes": notes,
    });
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.inserts[0].fx.clear();
    p.channels = vec![Channel { name: "Piano".into(), ..Channel::new(CH, "", "#d8a657", ChannelSrc::Piano { piano }) }];
    p.patterns = vec![serde_json::from_value(json).unwrap()];
    p.clips = vec![clip(1, ClipKind::Pat, 1)];
    p
}

fn clip(id: Id, kind: ClipKind, source: Id) -> Clip {
    let v = serde_json::json!({
        "id": id, "track": 0, "start": 0.0, "len": 8.0, "offset": 0.0, "kind": kind, "ref": source, "muted": false,
        "gain": 0.0, "fadeIn": 0.0, "fadeOut": 0.0, "pan": 0.0, "norm": false, "rev": false,
    });
    serde_json::from_value(v).unwrap()
}

fn chord() -> Vec<Note> {
    [48u8, 55, 60, 64].map(|k| Note { v: 0.8, ..Note::new(CH, 0.0, 6.0, Some(k)) }).to_vec()
}

fn render(p: Project) -> Vec<f32> {
    Engine::new(p, Arc::new(NoPlugins)).render(0.0, 6.0, 0.0, SR).unwrap()
}

#[test]
fn a_song_renders_the_same_every_time_with_its_room() {
    let (a, b) = (render(project(PianoState::default(), chord())), render(project(PianoState::default(), chord())));
    assert!(peak(&a) > 0.02);
    assert_eq!(a, b);
    let no_room = render(project(PianoState { space: 0.0, ..Default::default() }, chord()));
    let diff: Vec<f32> = a.iter().zip(&no_room).map(|(x, y)| x - y).collect();
    assert!(rms(&diff) > 1e-4, "Room does nothing");
    let studio = render(project(PianoState { room: 20.0, ..Default::default() }, chord()));
    let diff: Vec<f32> = a.iter().zip(&studio).map(|(x, y)| x - y).collect();
    assert!(rms(&diff) > 1e-4, "Size does nothing");
}

#[test]
fn ops_serde_and_automation_work_end_to_end() {
    let bare: ChannelSrc = serde_json::from_str(r#"{"kind":"piano"}"#).unwrap();
    let ChannelSrc::Piano { piano } = &bare else { panic!("expected a piano") };
    assert_eq!(*piano, PianoState::default());
    let back: ChannelSrc = serde_json::from_str(&serde_json::to_string(&bare).unwrap()).unwrap();
    assert_eq!(back, bare);

    let mut p = Project::empty();
    let ch = |piano: PianoState| Channel::new(CH, "Piano", "#d8a657", ChannelSrc::Piano { piano });
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(PianoState::default()), index: None }).unwrap().timeline);
    let d = ops::apply(&mut p, &Op::PutChannel { channel: ch(PianoState { lid: 20.0, ..Default::default() }), index: None }).unwrap();
    assert!(d.params && !d.timeline, "a turned knob keeps the notes that sound");
    for bad in [PianoState { sustain: 5.0, ..Default::default() }, PianoState { lid: f32::NAN, ..Default::default() }] {
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(bad), index: None }).is_err());
    }

    let auto = |param: &str| {
        let mut p = project(PianoState { space: 0.0, ..Default::default() }, chord());
        p.automations.push(Automation {
            id: 700,
            name: "Lid".into(),
            color: "#d8a657".into(),
            target: AutoTarget::Piano { chan_id: CH, param: param.into() },
            points: vec![AutoPoint::at(0.0, 0.0), AutoPoint::at(8.0, 0.0)],
        });
        p.clips.push(clip(701, ClipKind::Auto, 700));
        p
    };
    let bright = |x: &[f32]| {
        let d: Vec<f32> = x.windows(3).map(|w| w[2] - w[0]).collect();
        rms(&d) / rms(x)
    };
    let open = render(project(PianoState { space: 0.0, ..Default::default() }, chord()));
    assert!(bright(&render(auto("lid"))) < bright(&open) * 0.95, "an envelope that shuts the lid darkens the piano");
}

#[test]
fn telemetry_shows_the_strings_that_move() {
    let s = rt::Shared::new();
    let none = telemetry::frame(1, &s, &[], None, None, Some(&[]), None);
    let mut bank = piano::bank::PianoBank::default();
    let mut p = dry(|s| s.pedal = 100.0);
    p.note(0, SR, 60, 0.9, DEST, 0.0, 1.0, 0.0);
    run(&mut p, 0.3);
    assert!(bank.add(Box::new(p)).is_none());
    bank.publish(&s.pianos);
    let f = telemetry::frame(2, &s, &[], None, None, Some(&[]), None);
    assert_eq!(f.len(), none.len() + 8 + 2 * KEYS);
    // the counts of choirs and guitars follow
    let end = f.len() - 8;
    let own = &f[end - 2 * KEYS..end - KEYS];
    let loudest = (0..KEYS).max_by_key(|i| own[*i]).unwrap();
    assert_eq!(loudest, 60 - 21);
    assert!(own[loudest] > 100 && own.iter().filter(|x| **x > 0).count() == 1);
    assert!(f[end - KEYS..end].iter().any(|x| *x > 0), "nothing rings along with the pedal down");
    assert_eq!(f32::from_le_bytes(f[end - 2 * KEYS - 4..end - 2 * KEYS].try_into().unwrap()), 1.0);
}

#[test]
fn a_tap_within_one_block_ends() {
    let mut p = dry(|_| {});
    p.key_down(33, 0.8, DEST);
    p.key_up(33);
    let x = run(&mut p, 3.0);
    let end = db(rms(secs(&x, 2.5, 3.0)), rms(secs(&x, 0.0, 0.2)));
    assert!(end < -35.0, "the tapped note still rings at {end:.1} dB");
}

#[test]
fn a_key_struck_twice_within_one_block_ends() {
    let mut p = dry(|_| {});
    p.key_down(33, 0.8, DEST);
    p.key_down(33, 0.8, DEST);
    run(&mut p, 0.3);
    p.key_up(33);
    let x = run(&mut p, 3.0);
    let end = db(rms(secs(&x, 2.5, 3.0)), rms(secs(&x, 0.0, 0.02)));
    assert!(end < -35.0, "the first strike still rings at {end:.1} dB");
}

#[test]
fn ringing_strings_follow_the_tuning() {
    // a struck C4 in tune with the open strings, or with them left behind
    let answer = |tune: f32| {
        let mut p = dry(|s| {
            s.pedal = 100.0;
            s.tune = tune;
        });
        p.note(0, SR / 5, 60, 0.9, DEST, 0.0, 1.0, 0.0);
        run(&mut p, 1.0);
        let mut m = [[0.0; KEYS]; 2];
        p.motion(&mut m);
        rms(&m[1])
    };
    let (plain, tuned) = (answer(0.0), answer(50.0));
    assert!(db(tuned, plain).abs() < 2.0, "tuned strings answer {:.1} dB apart", db(tuned, plain));
}

#[test]
fn the_foot_pedal_belongs_to_the_piano_being_played() {
    let tail = |live: bool| {
        let mut p = dry(|s| s.resonance = 0.0);
        p.sustain(true);
        if live {
            p.key_down(60, 0.8, DEST);
            run(&mut p, 0.4);
            p.key_up(60);
        } else {
            p.note(0, SR * 2 / 5, 60, 0.8, DEST, 0.0, 1.0, 0.0);
            run(&mut p, 0.4);
        }
        rms(secs(&run(&mut p, 1.5), 1.0, 1.5))
    };
    let (played, sequenced) = (tail(true), tail(false));
    assert!(db(sequenced, played) < -20.0, "the pedal held a sequenced note: {:.1} dB", db(sequenced, played));
}

#[test]
fn silence_is_silent_with_the_pedal_down() {
    let mut p = dry(|_| ());
    let knob = piano::params::KNOBS.iter().position(|k| k.id == "pedal").unwrap();
    p.set_knob(knob, 100.0);
    p.key_down(48, 0.9, DEST);
    run(&mut p, 0.5);
    p.set_knob(knob, 0.0); // the dampers start to fall
    p.silence();
    p.key_down(84, 0.01, DEST);
    p.key_up(84);
    p.silence();
    assert_eq!(peak(&run(&mut p, 0.5)), 0.0);
}

#[test]
fn stopping_ringing_strings_does_not_click() {
    let mut p = dry(|s| {
        s.pedal = 100.0;
        s.resonance = 200.0;
    });
    for k in [36, 48, 55, 60] {
        p.note(0, SR / 5, k, 1.0, DEST, 0.0, 1.0, 0.0);
    }
    let a = run(&mut p, 1.0);
    p.stop_all();
    let b = run(&mut p, 0.1);
    let step = |x: &[f32]| x.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let (before, after) = (step(secs(&a, 0.8, 1.0)), (b[0] - a[a.len() - 1]).abs().max(step(&b)));
    assert!(after < before * 1.5, "a jump of {after} after steps of {before}");
    assert!(rms(secs(&b, 0.05, 0.1)) < 1e-4, "still ringing");
}

#[test]
fn a_note_is_struck_with_the_settings_of_its_own_block() {
    let soft = PianoState { space: 0.0, hammer: 0.0, ..Default::default() }.values();
    let first = |early: bool| {
        let mut p = dry(|_| {});
        if early {
            p.set_knobs(&soft);
        }
        p.note(0, SR, 48, 0.6, DEST, 0.0, 1.0, 0.0);
        run(&mut p, 0.5);
        p.note(0, SR, 72, 0.8, DEST, 0.0, 1.0, 0.0);
        p.set_knobs(&soft);
        run(&mut p, 0.3);
        let mut m = [[0.0; KEYS]; 2];
        p.motion(&mut m);
        m[0][72 - 21]
    };
    let (late, early) = (first(false), first(true));
    assert!((late / early - 1.0).abs() < 1e-3, "struck with the old hammer: {late} vs {early}");
}
