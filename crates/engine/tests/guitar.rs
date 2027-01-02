//! Synkopa Guitar: tuning, strings and hands, ways of playing, the coming stroke, headroom, odd
//! settings, telemetry, and ops / serde / automation end to end.

use std::sync::Arc;

use wave_engine::guitar::{self, art, bank, params, Coming, GuitarInst, STRINGS};
use wave_engine::*;

const SR: u32 = 48_000;
const CH: Id = 4000;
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

fn dry(set: impl FnOnce(&mut GuitarState)) -> GuitarInst {
    let mut s = GuitarState { space: 0.0, ..Default::default() };
    set(&mut s);
    GuitarInst::from_knobs(CH, &s.values(), SR as f32)
}

fn note(g: &mut GuitarInst, at: f64, secs: f64, key: u8, vel: f32) {
    g.note((at * SR as f64) as u32, (secs * SR as f64) as u32, key, vel, DEST, 0.0, 1.0, 0.0);
}

/// Renders `s` seconds, the left side.
fn run(g: &mut GuitarInst, s: f64) -> Vec<f32> {
    let n = (s * SR as f64) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    g.render_into(&mut l, &mut r);
    l
}

fn secs(x: &[f32], a: f64, b: f64) -> &[f32] {
    &x[(a * SR as f64) as usize..(b * SR as f64) as usize]
}

/// Cents from `key` to the strongest pitch within `reach` of it.
fn cents(x: &[f32], key: f64, reach: i32) -> i32 {
    let want = 440.0 * 2f64.powf((key - 69.0) / 12.0);
    let level = |c: i32| at(x, want * 2f64.powf(c as f64 / 1200.0));
    (-reach..=reach).step_by(4).max_by(|a, b| level(*a).total_cmp(&level(*b))).unwrap()
}

/// Level (0..255) and fret of a string.
fn seen(g: &GuitarInst, s: usize) -> (u8, f32) {
    let x = g.seen()[s];
    (x[0], x[1] as f32 / 10.0)
}

#[test]
fn every_string_is_in_tune() {
    for key in [40u8, 45, 52, 57, 64, 71, 76] {
        let mut g = dry(|s| s.vibrato = 0.0);
        note(&mut g, 0.0, 2.0, key, 0.7);
        let x = run(&mut g, 1.4);
        let c = cents(secs(&x, 0.2, 1.3), key as f64, 60);
        assert!(c.abs() <= 16, "key {key} sounds {c} cents off");
    }
}

#[test]
fn the_low_basses_carry_the_octave_and_settle_after_the_attack() {
    // Listen across frets so a single air resonance cannot carry the whole test.
    let mut octaves = Vec::new();
    let mut decay = Vec::new();
    for (string, low) in [(6, 40), (5, 45)] {
        for key in low..low + 8 {
            let mut g = dry(|s| {
                s.vibrato = 0.0;
                s.fingers = 0.0;
                s.width = 0.0;
            });
            g.choose(Some(string));
            note(&mut g, 0.0, 0.7, key, 86.0 / 127.0);
            let x = run(&mut g, 0.58);
            let f = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
            let attack = secs(&x, 0.03, 0.12);
            octaves.push(db(at(attack, 2.0 * f), at(attack, f)));
            decay.push(db(rms(attack), rms(secs(&x, 0.46, 0.55))));
        }
    }
    octaves.sort_by(f64::total_cmp);
    decay.sort_by(f64::total_cmp);
    assert!((-6.0..8.0).contains(&octaves[8]), "octave levels {octaves:?}");
    assert!((6.0..14.0).contains(&decay[8]), "bass decay {decay:?}");
}

#[test]
fn the_thumbnail_colours_the_string_beyond_the_initial_contact() {
    // First differences emphasize the brief edge of the attack. Keep
    // recorded hand sounds off so they cannot pass this test for us.
    let edge = |nail| {
        let mut g = dry(|s| {
            s.fingers = 0.0;
            s.nail = nail;
        });
        let mut levels = Vec::new();
        for (string, key) in [(6, 45), (5, 52), (4, 57), (4, 60), (2, 59)] {
            g.choose(Some(string));
            note(&mut g, 0.0, 0.38, key, 96.0 / 127.0);
            let x = run(&mut g, 0.6);
            let d: Vec<_> = x.windows(2).map(|w| w[1] - w[0]).collect();
            levels.push((rms(secs(&d, 0.0, 0.03)), rms(secs(&d, 0.03, 0.08)), rms(secs(&d, 0.1, 0.25))));
        }
        levels
    };
    let (normal, long) = (edge(50.0), edge(95.0));
    // A separate click would raise only the first 30 ms. Check the
    // following 50 ms on fretted A and D strings as well.
    for i in 0..4 {
        let attack = db(long[i].0, normal[i].0);
        let ring = db(long[i].1, normal[i].1);
        // Keep the added edge below a doubling in amplitude, even on hard strokes.
        assert!(attack < 5.0, "stroke {i} attack {attack} dB");
        if i > 0 {
            assert!((0.5..3.0).contains(&ring), "stroke {i} colour {ring} dB");
        }
        assert!(db(long[i].2, normal[i].2).abs() < 3.0);
    }
    assert!(db(long[4].0, normal[4].0).abs() < 4.0);
}

#[test]
fn the_bright_part_of_a_pluck_fades_before_the_note() {
    // Listen after the nail has gone. A long-lived upper midrange makes the
    // held note sound metallic even if its overall level falls fast enough.
    let keys = [45, 52, 55, 59, 64];
    let mut drop = 0.0;
    for key in keys {
        let mut g = dry(|s| {
            s.vibrato = 0.0;
            s.fingers = 0.0;
        });
        note(&mut g, 0.0, 1.0, key, 85.0 / 127.0);
        let x = run(&mut g, 0.75);
        let f = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
        let colour = |part: &[f32]| {
            let upper: f64 =
                (2..=24).map(|n| f * n as f64).filter(|hz| (1300.0..=2600.0).contains(hz)).map(|hz| at(part, hz).powi(2)).sum();
            db(upper.sqrt(), at(part, f))
        };
        drop += colour(secs(&x, 0.07, 0.23)) - colour(secs(&x, 0.54, 0.70));
    }
    let mean = drop / keys.len() as f64;
    assert!((4.0..18.0).contains(&mean), "upper partials faded {mean:.1} dB relative to the fundamental");
}

#[test]
fn a_short_treble_string_keeps_its_fundamental() {
    let mut g = dry(|s| s.vibrato = 0.0);
    g.choose(Some(1));
    note(&mut g, 0.0, 0.5, 76, 0.72);
    let x = run(&mut g, 0.25);
    let tone = secs(&x, 0.045, 0.185);
    let balance = db(at(tone, 659.26), at(tone, 1318.51));
    assert!(balance > 3.0, "fundamental relative to octave {balance:.1} dB");
}

#[test]
fn the_bridge_gives_a_quiet_pulse_to_free_basses() {
    let tail = |resonance| {
        let mut g = dry(|s| {
            s.resonance = resonance;
            s.fingers = 0.0;
            s.vibrato = 0.0;
        });
        g.choose(Some(1));
        note(&mut g, 0.0, 0.65, 72, 0.74);
        let x = run(&mut g, 0.42);
        let y = secs(&x, 0.18, 0.41);
        db(at(y, 220.0), at(y, 523.25))
    };
    let (on, off) = (tail(100.0), tail(0.0));
    assert!((-65.0..-24.0).contains(&on) && on > off + 10.0, "with resonance {on:.1}, without {off:.1}");
}

#[test]
fn a_chord_takes_one_string_a_note_and_a_chosen_string_is_kept() {
    let mut g = dry(|_| {});
    for k in [40, 47, 52, 56, 59, 64] {
        note(&mut g, 0.0, 1.0, k, 0.8);
    }
    run(&mut g, 0.3);
    let frets: Vec<f32> = (0..STRINGS).map(|s| seen(&g, s).1).collect();
    assert!(g.seen().iter().all(|x| x[2] & bank::HELD != 0), "an open E chord sounds on all six strings");
    assert_eq!(frets, [0.0, 2.0, 2.0, 1.0, 0.0, 0.0]);

    // E4 is the open first string, or the fifth fret of the second
    for (string, at, fret) in [(None, 5, 0.0), (Some(2), 4, 5.0), (Some(6), 5, 0.0)] {
        let mut g = dry(|_| {});
        g.choose(string);
        note(&mut g, 0.0, 1.0, 64, 0.8);
        run(&mut g, 0.2);
        let (level, f) = seen(&g, at);
        assert!(level > 100 && f == fret, "string {string:?}: fret {f} at level {level}");
    }
}

#[test]
fn the_first_automatic_sweep_starts_on_the_bass_even_after_a_single_note() {
    for lead in [false, true] {
        let mut g = dry(|s| s.strum = 100.0);
        if lead {
            note(&mut g, 0.0, 0.08, 55, 0.7);
            run(&mut g, 0.18);
        }
        for k in [43, 47, 50, 55, 59, 67] {
            note(&mut g, 0.0, 0.5, k, 0.8);
        }
        run(&mut g, 0.045);
        assert_eq!((seen(&g, 0).1, seen(&g, 5).1), (3.0, 0.0));
        run(&mut g, 0.09);
        assert_eq!(seen(&g, 5).1, 3.0);
    }
}

#[test]
fn a_preview_keeps_the_treble_ringing_up_to_a_quick_shift() {
    let tail = |duration, preview| {
        let mut g = dry(|s| s.fingers = 0.0);
        g.choose(Some(1));
        note(&mut g, 0.0, duration, 69, 0.8);
        run(&mut g, 0.15);
        if preview {
            let mut next = Coming::default();
            next.add(2160, 76);
            g.coming(&next);
        }
        let x = run(&mut g, 0.045);
        rms(secs(&x, 0.035, 0.045))
    };
    assert_eq!(tail(0.195, true), tail(0.195, false));
    assert_eq!(tail(0.6, true), tail(0.6, false));
}

#[test]
fn a_slide_note_carries_the_sounding_string() {
    let mut g = dry(|s| s.vibrato = 0.0);
    note(&mut g, 0.0, 1.8, 60, 0.8);
    g.slide((0.5 * SR as f64) as u32, 64, (0.15 * SR as f64) as u32);
    let x = run(&mut g, 1.6);
    assert!(cents(secs(&x, 0.15, 0.48), 60.0, 60).abs() <= 16);
    assert!(cents(secs(&x, 0.8, 1.5), 64.0, 60).abs() <= 20, "the slide did not arrive");
}

#[test]
fn travel_obeys_sample_boundaries_and_stops_with_the_note() {
    for rate in [22_050, 48_000, 96_000] {
        let mut g = GuitarInst::new(CH, guitar::Params::default(), rate as f32);
        g.choose(Some(1));
        g.note(0, rate / 2, 67, 0.8, DEST, 0.0, 1.0, 0.0);
        // Same instant as the pluck, shorter than the old minimum duration.
        let len = rate / 85 + 7;
        g.slide(0, 72, len);
        let advance = |g: &mut GuitarInst, n| {
            g.process(n as usize, 1.0, 1.0, |_, a, b| {
                assert!(a.iter().chain(b).all(|s| s.is_finite()));
            })
        };
        advance(&mut g, len - 1);
        assert_ne!(g.seen()[5][2] & bank::MOVING, 0);
        advance(&mut g, 1);
        assert_eq!(g.seen()[5][2], bank::HELD);
        assert_eq!(seen(&g, 5).1, 8.0);
        g.slide(0, 65, rate);
        advance(&mut g, rate / 2 - len + 1);
        assert_eq!(g.seen()[5][2] & (bank::MOVING | bank::HELD), 0);
        assert!(seen(&g, 5).1 > 2.0);
    }
}

#[test]
fn a_stationary_slide_is_silent_and_a_wound_slide_keeps_its_low_note() {
    let play = |target| {
        let mut g = dry(|s| s.vibrato = 0.0);
        g.choose(Some(6));
        note(&mut g, 0.0, 1.8, 45, 0.8);
        if let Some(key) = target {
            g.slide(24_000, key, 7680);
        }
        run(&mut g, 1.4)
    };
    let plain = play(None);
    assert_eq!(play(Some(45)), plain);
    let slide = play(Some(52));
    assert_eq!(&slide[..24_000], &plain[..24_000]);
    let ring = secs(&slide, 0.72, 1.16);
    assert!(cents(ring, 52.0, 60).abs() <= 20);
    assert!(at(ring, 164.81) > 0.0001);
    assert_eq!(slide, play(Some(52)));
}

#[test]
fn the_destination_of_a_descending_slide_rings_after_the_finger_stops() {
    let mut g = dry(|s| s.vibrato = 0.0);
    g.choose(Some(1));
    note(&mut g, 0.0, 1.5, 76, 0.7);
    g.slide(24_960, 69, 8640);
    let x = run(&mut g, 1.1);
    let ring = secs(&x, 0.78, 1.04);
    assert!(cents(ring, 69.0, 60).abs() <= 20);
    let ratio = db(at(ring, 440.0), at(secs(&x, 0.06, 0.24), 659.26));
    assert!((-25.0..0.0).contains(&ratio), "arrival relative to attack {ratio} dB");
}

#[test]
fn entrance_and_release_move_at_opposite_ends() {
    let mut g = dry(|_| {});
    for key in [art::SLIDE_IN, art::SLIDE_OUT] {
        note(&mut g, 0.0, 0.1, key, 0.8);
    }
    g.choose(Some(5));
    note(&mut g, 0.0, 0.5, 52, 0.77);
    run(&mut g, 0.05);
    assert_eq!(g.seen()[1][2], bank::HELD | bank::MOVING);
    assert!((4.0..7.0).contains(&seen(&g, 1).1));
    run(&mut g, 0.3);
    assert_eq!(g.seen()[1][2], bank::HELD);
    assert_eq!(seen(&g, 1).1, 7.0);
    run(&mut g, 0.25);
    assert_eq!(g.seen()[1][2], bank::MOVING);
    assert!((1.0..7.0).contains(&seen(&g, 1).1));
    run(&mut g, 0.2);
    assert_eq!(g.seen()[1][2], 0);
}

#[test]
fn a_bend_changes_pitch_without_traversing_frets() {
    let mut g = dry(|s| s.vibrato = 0.0);
    note(&mut g, 0.0, 1.2, art::BEND, 0.8);
    g.choose(Some(2));
    note(&mut g, 0.0, 1.2, 60, 0.84);
    g.slide(4800, 62, 9600);
    run(&mut g, 0.35);
    assert_eq!(seen(&g, 4).1, 1.0);
    assert_eq!(g.seen()[4][3], 228);
    assert!(cents(&run(&mut g, 0.5), 62.0, 60).abs() <= 20);
    g.slide(0, 60, 4800);
    run(&mut g, 0.15);
    assert_eq!(g.seen()[4][3], 128);
}

#[test]
fn shift_uses_the_previous_string_and_ends_before_the_stroke() {
    let render = |string, key, fingers, preview| {
        let mut g = dry(|s| s.fingers = fingers);
        g.choose(Some(string));
        note(&mut g, 0.0, 0.38, key, 0.8);
        let mut out = Vec::new();
        for block in 0..100 {
            if preview {
                let mut next = Coming::default();
                next.add(24_000 - block * 240, 76);
                g.coming(&next);
            }
            out.extend(run(&mut g, 0.005));
        }
        out
    };
    let diff = |s, k, f| -> Vec<f32> { render(s, k, f, true).iter().zip(render(s, k, f, false)).map(|(a, b)| a - b).collect() };
    let bass = diff(6, 43, 100.0);
    let bare = diff(1, 67, 100.0);
    assert_eq!(peak(secs(&bass, 0.0, 0.29)), 0.0);
    assert!(rms(&bare) > 0.00001);
    assert!(rms(&bass) > 2.0 * rms(&bare));
    assert_eq!(peak(&diff(6, 43, 0.0)), 0.0);
    assert!(rms(secs(&bass, 0.495, 0.5)) < 0.2 * rms(&bass));
}

#[test]
fn harmonics_keep_the_written_note_and_knocks_follow_velocity() {
    for key in [45, 67, 71, 76] {
        let mut g = dry(|s| s.vibrato = 0.0);
        note(&mut g, 0.0, 1.0, art::HARMONIC, 0.9);
        note(&mut g, 0.0, 1.0, key, 0.8);
        let x = run(&mut g, 0.75);
        let ring = secs(&x, 0.1, 0.7);
        let hz = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
        assert!(cents(ring, key as f64, 50).abs() <= 18);
        assert!(at(ring, hz) > at(ring, hz / 2.0), "key {key}");
    }
    let knock = |v| {
        let mut g = dry(|_| {});
        note(&mut g, 0.0, 0.1, art::KNOCK, v);
        rms(&run(&mut g, 0.16))
    };
    assert!(knock(0.9) > 2.0 * knock(0.25));
}

#[test]
fn the_keys_below_the_range_choose_how_a_note_is_played() {
    let play = |how: Option<u8>| {
        let mut g = dry(|_| {});
        if let Some(k) = how {
            note(&mut g, 0.0, 1.5, k, 0.8);
        }
        note(&mut g, 0.01, 1.4, 52, 0.8);
        run(&mut g, 1.2)
    };
    let open = play(None);
    let ring = |x: &[f32]| db(rms(secs(x, 0.7, 1.1)), rms(secs(x, 0.02, 0.2)));
    for (how, name) in [(art::MUTE, "palm mute"), (art::DEAD, "dead note")] {
        assert!(ring(&play(Some(how))) < ring(&open) - 6.0, "a {name} rings like an open note");
    }
    let knock = {
        let mut g = dry(|_| {});
        note(&mut g, 0.0, 0.1, art::KNOCK, 0.8);
        run(&mut g, 0.3)
    };
    assert!(peak(&knock) > 0.002, "a knock is silent");
}

#[test]
fn a_harder_stroke_is_louder_and_dynamics_can_level_it() {
    let hit = |vel: f32, dynamics: f32| {
        let mut g = dry(|s| s.dynamics = dynamics);
        note(&mut g, 0.0, 1.0, 55, vel);
        rms(&run(&mut g, 0.6))
    };
    let (full, none) = (db(hit(0.95, 100.0), hit(0.3, 100.0)), db(hit(0.95, 0.0), hit(0.3, 0.0)));
    assert!(full > 4.0, "only {full:.1} dB louder");
    assert!(none < full - 3.0, "Dynamics at 0 leaves {none:.1} of {full:.1} dB");
}

#[test]
fn the_other_strings_answer() {
    for (resonance, answers) in [(0.0, false), (100.0, true)] {
        let mut g = dry(|s| {
            s.resonance = resonance;
            s.fingers = 0.0;
        });
        note(&mut g, 0.0, 1.0, 40, 0.84);
        run(&mut g, 0.25);
        assert_eq!(seen(&g, 5).0 > 0, answers, "resonance {resonance}: {:?}", g.seen());
    }
}

/// Two strokes half a second apart, told of the second one in blocks as the engine does.
fn two(fingers: f32, told: bool) -> Vec<f32> {
    let mut g = dry(|s| s.fingers = fingers);
    note(&mut g, 0.0, 0.45, 52, 0.8);
    note(&mut g, 0.6, 0.45, 59, 0.8);
    let mut out = Vec::new();
    for b in 0..(SR as usize / 256) {
        let mut next = Coming::default();
        let to = (0.6 * SR as f64) as i64 - (b * 256) as i64;
        if told && to >= 256 {
            next.add(to as u32, 59);
        }
        g.coming(&next);
        out.extend(run(&mut g, 256.0 / SR as f64));
    }
    out
}

#[test]
fn a_hand_is_heard_on_its_way_to_a_coming_stroke() {
    let diff: Vec<f32> = two(100.0, true).iter().zip(two(100.0, false)).map(|(a, b)| a - b).collect();
    assert_eq!(peak(secs(&diff, 0.0, 0.28)), 0.0, "nothing moves long before");
    assert!(peak(secs(&diff, 0.35, 0.6)) > 1e-5, "the hand is not heard");
    let none: Vec<f32> = two(0.0, true);
    assert!(peak(&none) < 1.0);
}

#[test]
fn strokes_within_30_ms_are_one() {
    let mut c = Coming::default();
    for (d, k) in [(9000, 40), (4000, 64), (3100, 55), (8000, 30)] {
        c.add(d, k);
    }
    assert_eq!(c, Coming { delay: 3100, high: 64, low: 55, notes: 2 });
}

#[test]
fn a_loud_strum_stays_below_full_scale_in_every_preset() {
    for (name, _) in params::PRESETS {
        let mut g = GuitarInst::from_knobs(CH, &params::preset(name).unwrap().values(), SR as f32);
        for t in 0..3 {
            for k in [40, 47, 52, 56, 59, 64] {
                note(&mut g, 0.4 * t as f64, 0.4, k, 1.0);
            }
        }
        let p = peak(&run(&mut g, 1.6));
        assert!(p > 0.03 && p < 1.0, "{name}: peak {p}");
    }
}

#[test]
fn rapid_full_chords_leave_room_for_the_hall() {
    let knobs = params::preset("Chapel").unwrap().values();
    let mut g = GuitarInst::from_knobs(CH, &knobs, SR as f32);
    for i in 0..66 {
        for (s, key) in [40, 47, 52, 55, 59, 64].into_iter().enumerate() {
            g.choose(Some(6 - s as u8));
            note(&mut g, 0.08 + 0.129 * i as f64, 0.145, key + i % 6, (94 + i % 33) as f32 / 127.0);
        }
    }
    let mut l = vec![0.0; 9 * SR as usize];
    let mut r = l.clone();
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        g.render_into(a, b);
    }
    let p = peak(&l).max(peak(&r));
    assert!(p > 0.1 && p < 1.0, "peak {p}");
}

#[test]
fn odd_settings_and_wild_playing_stay_finite() {
    for sr in [22_050.0, 44_100.0, 96_000.0, 192_000.0] {
        for end in [0, 1] {
            let v: [f32; params::N] = std::array::from_fn(|i| if end == 0 { params::KNOBS[i].min } else { params::KNOBS[i].max });
            let mut g = GuitarInst::from_knobs(CH, &v, sr);
            for i in 0..60u8 {
                g.choose(Some(i));
                g.note(i as u32 * 97, 900, 20 + i * 3 / 2, 1.0, DEST, 0.0, 1.0, if i % 2 == 0 { 1200.0 } else { -1200.0 });
                g.slide(i as u32 * 131, 127 - i, i as u32 * 40);
            }
            g.set_bend(24.0);
            g.set_wheel(1.0);
            let x = run(&mut g, 0.6);
            assert!(x.iter().all(|x| x.is_finite() && x.abs() < 8.0), "{sr} Hz, end {end}: peak {}", peak(&x));
        }
    }
}

#[test]
fn stopping_and_panic_end_the_sound() {
    let mut g = dry(|s| s.hold = 100.0);
    for k in [40, 47, 52] {
        note(&mut g, 0.0, 3.0, k, 0.9);
    }
    run(&mut g, 0.5);
    g.stop_all();
    let x = run(&mut g, 0.2);
    assert!(peak(secs(&x, 0.05, 0.2)) < 1e-4);
    note(&mut g, 0.0, 3.0, 52, 0.9);
    run(&mut g, 0.1);
    g.silence();
    assert_eq!(peak(&run(&mut g, 0.1)), 0.0);
}

#[test]
fn a_key_tapped_within_one_block_ends() {
    let mut g = dry(|s| s.hold = 0.0);
    g.key_down(52, 0.8, DEST);
    g.key_up(52);
    let x = run(&mut g, 2.0);
    assert!(peak(secs(&x, 0.0, 0.1)) > 0.003, "the tap is silent");
    assert!(db(rms(secs(&x, 1.7, 2.0)), rms(secs(&x, 0.0, 0.2))) < -30.0);
}

#[test]
fn keys_that_choose_a_way_of_playing_let_go_of_it() {
    let ring = |g: &mut GuitarInst| {
        let x = run(g, 1.2);
        db(rms(secs(&x, 0.7, 1.1)), rms(secs(&x, 0.02, 0.2)))
    };
    let mut open = dry(|_| {});
    note(&mut open, 0.01, 1.4, 52, 0.8);
    let open = ring(&mut open);

    // tapped within one block: over before the next note
    let mut g = dry(|_| {});
    g.key_down(art::MUTE, 0.8, DEST);
    g.key_up(art::MUTE);
    run(&mut g, 0.01);
    note(&mut g, 0.0, 1.4, 52, 0.8);
    assert!((ring(&mut g) - open).abs() < 3.0, "a tapped key stays down");

    // two notes hold it: the shorter one does not end the longer one's
    let mut g = dry(|_| {});
    note(&mut g, 0.0, 3.0, art::MUTE, 0.8);
    note(&mut g, 0.1, 0.1, art::MUTE, 0.8);
    run(&mut g, 0.3);
    note(&mut g, 0.0, 1.4, 52, 0.8);
    assert!(ring(&mut g) < open - 6.0, "the way of playing ended with the shorter note");
}

#[test]
fn a_chord_of_harmonics_is_made_of_harmonics() {
    let mut g = dry(|_| {});
    note(&mut g, 0.0, 1.5, art::HARMONIC, 0.8);
    for k in [67, 71, 76] {
        note(&mut g, 0.01, 1.4, k, 0.8);
    }
    let x = run(&mut g, 1.2);
    for (key, open) in [(67, 55), (71, 59), (76, 64)] {
        let hz = |k: i32| 440.0 * 2f64.powf((k - 69) as f64 / 12.0);
        let x = secs(&x, 0.3, 1.1);
        assert!(db(at(x, hz(key)), at(x, hz(open))) > 6.0, "key {key} sounds its open string");
    }
}

#[test]
fn a_chord_shorter_than_its_strum_ends() {
    let mut g = dry(|s| (s.strum, s.hold) = (120.0, 0.0));
    for k in [40, 47, 52, 56, 59, 64] {
        note(&mut g, 0.0, 0.06, k, 0.8);
    }
    let x = run(&mut g, 2.0);
    assert!(g.seen().iter().all(|s| s[2] & bank::HELD == 0), "a string is still held");
    assert!(db(rms(secs(&x, 1.7, 2.0)), rms(secs(&x, 0.05, 0.2))) < -30.0);
}

#[test]
fn a_panned_note_is_heard_on_its_side() {
    let sides = |pan: f32| {
        let mut g = dry(|_| {});
        g.note(0, SR, 60, 0.8, DEST, pan, 1.0, 0.0);
        let n = SR as usize / 2;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        g.render_into(&mut l, &mut r);
        db(rms(&l), rms(&r))
    };
    assert!(sides(0.0).abs() < 6.0 && sides(-0.8) > 8.0 && sides(0.8) < -8.0);
}

#[test]
fn hands_do_not_move_for_a_muted_track() {
    let song = |muted_part: bool| {
        let mut p = project(GuitarState { fingers: 200.0, ..Default::default() }, tune()[..1].to_vec());
        // past the tracks, on its own insert, where only the scheduler knows of the mute
        p.channels[0].insert = Some(p.inserts[1].id);
        p.patterns.push(Pattern {
            id: 2,
            notes: (0..8).map(|i| Note { v: 0.9, ..Note::new(CH, i as f32 * 2.0, 1.0, Some(64)) }).collect(),
            ..p.patterns[0].clone()
        });
        p.tracks[1].muted = true;
        if muted_part {
            p.clips.push(Clip { id: 2, track: 1, source: 2, ..p.clips[0].clone() });
        }
        render(p)
    };
    assert!(song(true) == song(false), "a muted part is heard");
}

fn project(guitar: GuitarState, notes: Vec<Note>) -> Project {
    let json = serde_json::json!({
        "id": 1, "name": "P", "color": "#c98f5a", "len": 8.0, "minLen": 4.0, "bar": 4.0, "notes": notes,
    });
    let mut p = Project::empty();
    p.bpm = 120.0;
    p.inserts[0].fx.clear();
    p.channels = vec![Channel::new(CH, "Guitar", "#c98f5a", ChannelSrc::Guitar { guitar })];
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

fn tune() -> Vec<Note> {
    [(0.0, 52u8), (4.0, 59), (8.0, 64), (12.0, 59)].map(|(s, k)| Note { v: 0.8, ..Note::new(CH, s, 4.0, Some(k)) }).to_vec()
}

fn render(p: Project) -> Vec<f32> {
    Engine::new(p, Arc::new(NoPlugins)).render(0.0, 6.0, 0.0, SR).unwrap()
}

#[test]
fn a_song_renders_the_same_every_time_and_its_settings_matter() {
    let a = render(project(GuitarState::default(), tune()));
    assert!(peak(&a) > 0.01);
    assert_eq!(a, render(project(GuitarState::default(), tune())));
    for s in [
        GuitarState { space: 0.0, ..Default::default() },
        GuitarState { room: 100.0, ..Default::default() },
        GuitarState { fingers: 0.0, ..Default::default() },
        GuitarState { pluck: 5.0, ..Default::default() },
    ] {
        let diff: Vec<f32> = a.iter().zip(render(project(s.clone(), tune()))).map(|(x, y)| x - y).collect();
        assert!(rms(&diff) > 1e-5, "no difference with {s:?}");
    }
}

#[test]
fn a_string_set_in_the_tablature_is_heard() {
    let on =
        |string: Option<u8>| render(project(GuitarState::default(), vec![Note { v: 0.8, string, ..Note::new(CH, 0.0, 4.0, Some(64)) }]));
    let diff: Vec<f32> = on(None).iter().zip(on(Some(3))).map(|(x, y)| x - y).collect();
    assert!(rms(&diff) > 1e-4);
}

#[test]
fn ops_serde_and_automation_work_end_to_end() {
    let bare: ChannelSrc = serde_json::from_str(r#"{"kind":"guitar"}"#).unwrap();
    let ChannelSrc::Guitar { guitar } = &bare else { panic!("expected a guitar") };
    assert_eq!(*guitar, GuitarState::default());
    let back: ChannelSrc = serde_json::from_str(&serde_json::to_string(&bare).unwrap()).unwrap();
    assert_eq!(back, bare);

    let mut p = Project::empty();
    let ch = |guitar: GuitarState| Channel::new(CH, "Guitar", "#c98f5a", ChannelSrc::Guitar { guitar });
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(GuitarState::default()), index: None }).unwrap().timeline);
    let d = ops::apply(&mut p, &Op::PutChannel { channel: ch(GuitarState { nail: 20.0, ..Default::default() }), index: None }).unwrap();
    assert!(d.params && !d.timeline, "a turned knob keeps the notes that sound");
    for bad in [GuitarState { sustain: 5.0, ..Default::default() }, GuitarState { nail: f32::NAN, ..Default::default() }] {
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: ch(bad), index: None }).is_err());
    }

    let mut muted = project(GuitarState::default(), tune());
    muted.automations.push(Automation {
        id: 700,
        name: "Palm mute".into(),
        color: "#c98f5a".into(),
        target: AutoTarget::Guitar { chan_id: CH, param: "mute".into() },
        points: vec![AutoPoint::at(0.0, 1.0), AutoPoint::at(8.0, 1.0)],
    });
    muted.clips.push(clip(701, ClipKind::Auto, 700));
    let (open, muted) = (render(project(GuitarState::default(), tune())), render(muted));
    assert!(rms(&muted) < rms(&open) * 0.8, "an envelope on Palm mute shortens the notes");
}

#[test]
fn telemetry_shows_the_strings_and_the_hand() {
    let s = rt::Shared::new();
    let none = telemetry::frame(1, &s, &[], None, None, &[], None);
    let mut all = guitar::bank::GuitarBank::default();
    let mut g = dry(|_| {});
    note(&mut g, 0.0, 1.0, 57, 0.9);
    run(&mut g, 0.3);
    assert!(all.add(Box::new(g)).is_none());
    all.publish(&s.guitars);
    let f = telemetry::frame(2, &s, &[], None, None, &[], None);
    assert_eq!(f.len(), none.len() + 4 + 4 * STRINGS);
    let strings: Vec<&[u8]> = f[f.len() - 4 * STRINGS..].chunks(4).collect();
    let own = (0..STRINGS).max_by_key(|i| strings[*i][0]).unwrap();
    // A3: the second fret of the G string
    assert_eq!((own, strings[own][1], strings[own][2] & bank::HELD), (3, 20, bank::HELD));
    assert!(strings[own][0] > 120);
}
