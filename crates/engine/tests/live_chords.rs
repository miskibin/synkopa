//! A chord played live starts together (issue #912): three keys that reach the engine between two
//! audio blocks sound from the same block on every built-in instrument, from the computer keyboard
//! and from a MIDI keyboard, and every key that goes up falls silent.

use std::sync::Arc;

use wave_engine::keys::{bank_from, KeysBank, DEFAULT_INSTRUMENT};
use wave_engine::midi::MidiMsg;
use wave_engine::sources::Audio;
use wave_engine::*;

const SR: u32 = 48_000;
const BLOCK: usize = 256;
const CH: Id = 4000;
const CHORD: [u8; 3] = [60, 67, 76];

/// A harmonic tone on C4, pitched across the keyboard: a stand-in for the recordings of Synkopa Instruments.
fn bank() -> Arc<KeysBank> {
    let n = SR as usize * 2;
    let mut d = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = (i as f64 * 261.6256 * std::f64::consts::TAU / SR as f64).sin() as f32 * 0.3;
        d.extend([v, v]);
    }
    Arc::new(
        bank_from(
            "<region> sample=c lokey=0 hikey=127 pitch_keycenter=60 loop_mode=loop_continuous loop_start=1000 loop_end=88999",
            vec![("c", Audio::from_stereo(d, SR, 2))],
        )
        .unwrap(),
    )
}

/// The five instruments of the report and Synkopa Instruments, the one that was fine.
fn instruments() -> Vec<(&'static str, ChannelSrc)> {
    vec![
        ("Synkopa Instruments", ChannelSrc::Keys { keys: Default::default() }),
        ("Synkopa Piano", ChannelSrc::Piano { piano: Default::default() }),
        ("Resonator", ChannelSrc::Resonator { resonator: Default::default() }),
        ("Synthesizer", ChannelSrc::Synth { synth: Default::default() }),
        ("Hybrid", ChannelSrc::Hybrid { hybrid: Default::default() }),
        ("Music Box", ChannelSrc::MusicBox { music_box: Default::default() }),
    ]
}

fn start(src: ChannelSrc) -> (Arc<Engine>, Rt) {
    let mut p = Project::empty();
    p.inserts[0].fx.clear();
    p.channels.push(Channel { root: 60, ..Channel::new(CH, "Chords", "#4f8ef7", src) });
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank(DEFAULT_INSTRUMENT, Some(bank()));
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.midi_configure(Some(CH), true);
    run(&mut rt, BLOCK * 8);
    (e, rt)
}

fn run(rt: &mut Rt, frames: usize) -> Vec<f32> {
    let (mut l, mut r, mut out) = (vec![0f32; BLOCK], vec![0f32; BLOCK], vec![]);
    while out.len() < frames {
        rt.process(&mut l, &mut r, None);
        out.extend_from_slice(&l);
    }
    out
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

/// When `key` is first heard in `x`, milliseconds: a tenth of its loudest 40 ms.
fn onset_ms(x: &[f32], key: u8) -> (f64, f64) {
    let hz = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
    let (win, hop) = (SR as usize / 25, SR as usize / 1000);
    let lv: Vec<f64> = (0..(x.len() - win) / hop).map(|i| at(&x[i * hop..i * hop + win], hz)).collect();
    let top = lv.iter().cloned().fold(0.0, f64::max);
    assert!(top > 1e-6, "key {key} is silent");
    (lv.iter().position(|v| *v > top * 0.1).unwrap() as f64, top)
}

#[derive(Clone, Copy, Debug)]
enum From {
    Typing,
    Midi,
}

fn key(e: &Engine, from: From, key: u8, on: bool) {
    match from {
        From::Typing => e.typing_note(CH, key, 0.8, on),
        From::Midi if on => e.midi_event(MidiMsg::NoteOn { ch: 0, key, vel: 100 }),
        From::Midi => e.midi_event(MidiMsg::NoteOff { ch: 0, key }),
    }
}

/// How much later each key of the chord is heard than it is when it is played alone, milliseconds.
fn lateness(src: &ChannelSrc, from: From) -> [f64; 3] {
    let heard = |keys: &[u8]| {
        let (e, mut rt) = start(src.clone());
        keys.iter().for_each(|k| key(&e, from, *k, true));
        let mut capture = vec![0.0; SR as usize / 25];
        capture.extend(run(&mut rt, SR as usize / 4));
        capture
    };
    let chord = heard(&CHORD);
    CHORD.map(|k| {
        let (actual, level) = onset_ms(&chord, k);
        let (solo, reference) = onset_ms(&heard(&[k]), k);
        assert!(level > 0.15 * reference, "key {k} missing: {level} vs {reference}");
        actual - solo
    })
}

#[test]
fn the_keys_of_a_chord_sound_together_on_every_instrument() {
    for (name, src) in instruments() {
        for from in [From::Typing, From::Midi] {
            let late = lateness(&src, from);
            println!("{name} {from:?}: {late:?} ms");
            // the analysis window hears a neighbour's attack a few ms early or late; a staggered key is tens of ms off
            assert!(late.iter().all(|l| l.abs() <= 8.0), "{name} from {from:?}: the keys start {late:?} ms off");
        }
    }
}

#[test]
fn rapid_chord_changes_leave_no_key_sounding() {
    for (name, src) in instruments() {
        for from in [From::Typing, From::Midi] {
            let (e, mut rt) = start(src.clone());
            let mut peak = 0f32;
            for i in 0..24u8 {
                let chord = CHORD.map(|k| k + i % 5);
                chord.iter().for_each(|k| key(&e, from, *k, true));
                peak = run(&mut rt, BLOCK * 4).iter().fold(peak, |a, x| a.max(x.abs()));
                chord.iter().for_each(|k| key(&e, from, *k, false));
            }
            assert!(peak > 1e-3, "{name} from {from:?}: the chords are heard");
            run(&mut rt, SR as usize * 12); // releases, tails and rooms
            let rest = run(&mut rt, SR as usize / 4).iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(rest < peak * 1e-3, "{name} from {from:?}: a key is stuck ({rest} after {peak})");
        }
    }
}

#[test]
fn the_held_keys_control_outlives_the_release_check() {
    let (e, mut rt) = start(ChannelSrc::Keys { keys: Default::default() });
    key(&e, From::Typing, 76, true);
    run(&mut rt, SR as usize * 13);
    assert!(run(&mut rt, BLOCK).iter().any(|v| v.abs() > 1e-3));
}

#[test]
fn music_box_release_is_audible_before_natural_decay() {
    for from in [From::Typing, From::Midi] {
        let level = |release: bool| {
            let music_box = MusicBoxState { release: 40.0, ..Default::default() };
            let (e, mut rt) = start(ChannelSrc::MusicBox { music_box });
            key(&e, from, 60, true);
            run(&mut rt, BLOCK * 20);
            if release {
                key(&e, from, 60, false);
            }
            run(&mut rt, BLOCK * 20);
            run(&mut rt, BLOCK * 8).into_iter().map(f32::abs).fold(0.0, f32::max)
        };
        let held = level(false);
        assert!(held > 1e-3, "{from:?}: held Music Box control decayed");
        assert!(level(true) < held * 0.1, "{from:?}: release did not damp the tine");
    }
}
