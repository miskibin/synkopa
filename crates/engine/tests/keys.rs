//! Synkopa Instruments: sampled SFZ instruments as Channel Rack channels (model, ops, rendering).

use std::sync::Arc;

use wave_engine::keys::{bank_from, KeysBank, DEFAULT_INSTRUMENT};
use wave_engine::sources::Audio;
use wave_engine::*;

const SR: u32 = 48000;
/// 128 BPM: a sixteenth is 5625 frames.
const STEP: usize = 5625;

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// `secs` of a steady sine at `hz`, peak `amp` (a stand-in for one recording).
fn tone_for(hz: f64, amp: f32, secs: f64) -> Audio {
    let n = (SR as f64 * secs) as usize;
    let mut d = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = (i as f64 * hz * std::f64::consts::TAU / SR as f64).sin() as f32 * amp;
        d.extend([v, v]);
    }
    Audio::from_stereo(d, SR, 2)
}

fn tone(hz: f64, amp: f32) -> Audio {
    tone_for(hz, amp, 2.0)
}

/// C4 and D#4, each soft (quiet) and loud, levelled inside their velocity bands the way the
/// grand piano is (continuous across the boundary).
const LAYERS: &str = "
<global> ampeg_release=0.35
<group> lovel=1 hivel=63 amp_velcurve_1=0.03 amp_velcurve_32=1 amp_velcurve_63=1.97
<region> sample=c-soft lokey=0 hikey=61 pitch_keycenter=60
<region> sample=ds-soft lokey=62 hikey=127 pitch_keycenter=63
<group> lovel=64 hivel=127 amp_velcurve_64=0.4 amp_velcurve_96=0.6 amp_velcurve_127=0.79
<region> sample=c-loud lokey=0 hikey=61 pitch_keycenter=60
<region> sample=ds-loud lokey=62 hikey=127 pitch_keycenter=63
";

/// A key-release click on every key, 20 dB down.
const CLICK: &str = "<group> trigger=release volume=-20 amp_veltrack=0 <region> sample=click lokey=0 hikey=127";

fn layers() -> Vec<(&'static str, Audio)> {
    vec![("c-soft", tone(261.63, 0.1)), ("c-loud", tone(261.63, 0.5)), ("ds-soft", tone(311.13, 0.1)), ("ds-loud", tone(311.13, 0.5))]
}

fn bank() -> Arc<KeysBank> {
    Arc::new(bank_from(LAYERS, layers()).unwrap())
}

fn bank_with_click() -> Arc<KeysBank> {
    let mut s = layers();
    s.push(("click", tone_for(1000.0, 0.5, 0.05)));
    Arc::new(bank_from(&format!("{LAYERS}\n{CLICK}"), s).unwrap())
}

const CH: Id = 2000;

fn project(notes: Vec<Note>, keys: KeysState) -> Project {
    let mut p = Project::empty();
    p.inserts[0].fx.clear();
    p.channels.push(Channel {
        name: "Synkopa Instruments".into(),
        src: ChannelSrc::Keys { keys },
        root: 60,
        ..Channel::new(CH, "", "#4f8ef7", ChannelSrc::Keys { keys: Default::default() })
    });
    p.patterns = vec![Pattern {
        id: 1,
        name: "P".into(),
        color: "#4f8ef7".into(),
        len: 4.0,
        min_len: 4.0,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: std::collections::BTreeMap::new(),
        channel_rates: std::collections::BTreeMap::new(),
        channel_loop_modes: std::collections::BTreeMap::new(),
    }];
    p.clips = vec![Clip {
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        id: 1,
        track: 0,
        start: 0.0,
        len: 4.0,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: 1,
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
        root: 60,
        group: None,
    }];
    p
}

fn render(p: Project, with_bank: bool) -> Vec<f32> {
    render_with(p, with_bank.then(bank))
}

fn render_with(p: Project, bank: Option<Arc<KeysBank>>) -> Vec<f32> {
    let e = Engine::new(p, Arc::new(NoPlugins));
    if let Some(b) = bank {
        e.set_keys_bank(DEFAULT_INSTRUMENT, Some(b));
    }
    e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

fn note(step: f32, len: f32, key: u8, v: f32) -> Note {
    Note { v, ..Note::new(CH, step, len, Some(key)) }
}

/// Dominant frequency of `x` by zero crossings.
fn freq(x: &[f32]) -> f64 {
    let n = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    n as f64 * SR as f64 / x.len() as f64
}

#[test]
fn silent_until_the_instrument_is_loaded() {
    let p = project(vec![note(0.0, 4.0, 60, 0.9)], KeysState::default());
    assert_eq!(rms(&render(p.clone(), false)), 0.0);
    assert!(rms(&render(p.clone(), true)) > 0.005);
    // a bank loaded for another instrument does not play this channel
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank("wurlitzer", Some(bank()));
    assert_eq!(rms(&e.render(0.0, 4.0, 0.0, SR).unwrap()), 0.0);
    assert_eq!(e.keys_instruments(), [DEFAULT_INSTRUMENT]);
}

#[test]
fn plays_the_nearest_recording_at_the_note_pitch() {
    // D4 (62) is mapped to D#4 (63): that recording, one semitone down
    let x = render(project(vec![note(0.0, 8.0, 62, 0.9)], KeysState::default()), true);
    let f = freq(&x[2000..40000]);
    assert!((f - 293.66).abs() < 3.0, "D4 expected, got {f:.1} Hz");
    let x = render(project(vec![note(0.0, 8.0, 60, 0.9)], KeysState::default()), true);
    let f = freq(&x[2000..40000]);
    assert!((f - 261.63).abs() < 3.0, "C4 expected, got {f:.1} Hz");
}

#[test]
fn velocity_picks_the_layer_and_dynamics_scales_inside_it() {
    let level = |v: f32, dynamics: f32| {
        rms(&render(project(vec![note(0.0, 8.0, 60, v)], KeysState { dynamics, ..Default::default() }), true)[2000..40000])
    };
    // the loud recording is five times the soft one
    assert!(level(0.9, 0.0) / level(0.2, 0.0) > 4.5);
    // with dynamics off every note of a layer is as loud as the recording
    assert!((level(0.6, 0.0) / level(0.9, 0.0) - 1.0).abs() < 0.01);
    // with dynamics on a harder hit inside the layer is louder
    assert!(level(0.95, 100.0) > level(0.6, 100.0) * 1.3);
    // across the layer boundary the level is continuous: the timbre changes, the level does not jump
    let (below, above) = (level(63.0 / 127.0, 100.0), level(64.0 / 127.0, 100.0));
    assert!((above / below - 1.0).abs() < 0.08, "{below} -> {above}");
}

#[test]
fn a_note_rings_for_its_length_then_fades_over_the_release() {
    // a one-step note, then silence
    let short = render(project(vec![note(0.0, 1.0, 60, 0.9)], KeysState { release: Some(40.0), ..Default::default() }), true);
    let long = render(project(vec![note(0.0, 1.0, 60, 0.9)], KeysState { release: Some(2000.0), ..Default::default() }), true);
    assert!(rms(&short[1000..5000]) > 0.05, "the note sounds while held");
    // 100 ms after the key is let go: gone with a 40 ms release, still ringing with 2 s
    let after = STEP + 4800..STEP + 9600;
    assert!(rms(&short[after.clone()]) < 1e-3);
    assert!(rms(&long[after.clone()]) > 0.025);
    // without an override, the instrument's own 350 ms: still there at 100 ms, gone by 1 s
    let own = render(project(vec![note(0.0, 1.0, 60, 0.9)], KeysState::default()), true);
    assert!(rms(&own[after]) > 1e-3);
    assert!(rms(&own[STEP + 48000..STEP + 52800]) < 1e-3);
    // and a release never ends in a step (no click): the largest jump stays small
    let jump = short.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
    assert!(jump < 0.05, "click of {jump}");
}

#[test]
fn settings_are_validated_saved_and_undone() {
    let mut p = project(vec![], KeysState::default());
    let ch = p.channels.iter().find(|c| c.id == CH).unwrap().clone();
    let keys = |release, dynamics, instrument: &str| KeysState {
        instrument: instrument.into(),
        release,
        dynamics,
        articulation: None,
        ..Default::default()
    };
    for k in [keys(Some(5.0), 100.0, DEFAULT_INSTRUMENT), keys(Some(300.0), 140.0, DEFAULT_INSTRUMENT), keys(None, 100.0, "kazoo")] {
        let bad = Channel { src: ChannelSrc::Keys { keys: k.clone() }, ..ch.clone() };
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: bad, index: None }).is_err(), "{k:?}");
    }

    let e = Engine::new(p, Arc::new(NoPlugins));
    let good = Channel { src: ChannelSrc::Keys { keys: keys(Some(900.0), 40.0, "wurlitzer") }, ..ch };
    e.apply(&[Op::PutChannel { channel: good.clone(), index: None }], false, None).unwrap();
    assert_eq!(e.project().channel(CH).unwrap().src, good.src);
    assert_eq!(e.keys_instruments(), ["wurlitzer"]);

    // JSON: {"kind":"keys","keys":{"instrument":"wurlitzer","release":900,"dynamics":40}}, and a
    // bare {"kind":"keys"} loads with the defaults
    let v = serde_json::to_value(e.project().channel(CH).unwrap()).unwrap();
    assert_eq!(v["kind"], "keys");
    assert_eq!(v["keys"]["release"], 900.0);
    assert_eq!(v["keys"]["instrument"], "wurlitzer");
    let mut bare = v.clone();
    bare.as_object_mut().unwrap().remove("keys");
    let c: Channel = serde_json::from_value(bare).unwrap();
    assert_eq!(c.src, ChannelSrc::Keys { keys: KeysState::default() });
    // a project saved before there was an instrument choice plays the grand piano, with its release
    let old: KeysState = serde_json::from_str(r#"{"release":350,"dynamics":100}"#).unwrap();
    assert_eq!(old, keys(Some(350.0), 100.0, DEFAULT_INSTRUMENT));
    // a new channel follows the instrument's own release and does not write one
    assert!(serde_json::to_value(KeysState::default()).unwrap().get("release").is_none());

    e.undo();
    assert_eq!(e.project().channel(CH).unwrap().src, ChannelSrc::Keys { keys: KeysState::default() });
}

#[test]
fn a_chord_is_the_plain_sum_of_its_notes() {
    // a limiter on the piano used to squash chords (pumping, the tone changing as keys were
    // added): every note must sound in the chord exactly as it sounds alone
    let keys: Vec<u8> = (58..66).collect();
    let chord = render(project(keys.iter().map(|&k| note(0.0, 8.0, k, 1.0)).collect(), KeysState::default()), true);
    let mut sum = vec![0f32; chord.len()];
    for &k in &keys {
        for (s, x) in sum.iter_mut().zip(render(project(vec![note(0.0, 8.0, k, 1.0)], KeysState::default()), true)) {
            *s += x;
        }
    }
    let err = chord.iter().zip(&sum).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(err < 1e-4, "chord differs from the sum of its notes by {err}");
}

#[test]
fn a_loud_note_leaves_headroom_for_chords() {
    let x = render(project(vec![note(0.0, 8.0, 60, 1.0)], KeysState::default()), true);
    let pk = x.iter().fold(0f32, |a, b| a.max(b.abs()));
    // the recording peaks at 0.5 (−6 dBFS, −8 dBFS after its velocity curve); the channel
    // plays it 12 dB lower
    let db = 20.0 * pk.log10();
    assert!(db < -19.0 && db > -21.0, "loud note peak {db:.1} dBFS");
}

#[test]
fn a_sequenced_note_plays_its_key_release_noise_when_it_ends() {
    let x = render_with(
        project(vec![note(0.0, 4.0, 60, 0.9)], KeysState { release: Some(40.0), ..Default::default() }),
        Some(bank_with_click()),
    );
    let end = 4 * STEP;
    let before = rms(&x[end - 2400..end - 400]);
    let after = rms(&x[end + 1200..end + 2200]);
    assert!(before > 0.01, "the note sounds");
    // 25 ms after the key: the tone is fading fast (40 ms release) but the click sounds, at its own pitch
    assert!(after > 0.003, "release noise {after} (note {before})");
    let f = freq(&x[end + 1600..end + 2350]);
    assert!((f - 1000.0).abs() < 100.0, "the click plays at its own pitch, got {f:.0} Hz");
    // the instrument without release regions plays nothing after the release
    let plain = render(project(vec![note(0.0, 4.0, 60, 0.9)], KeysState { release: Some(40.0), ..Default::default() }), true);
    assert!(rms(&plain[end + 4800..end + 6000]) < 1e-4);
}

#[test]
fn round_robins_alternate_on_repeated_notes() {
    let b = Arc::new(
        bank_from(
            "<group> seq_length=2 key=60 <region> sample=a seq_position=1 <region> sample=b seq_position=2",
            vec![("a", tone(261.63, 0.5)), ("b", tone(523.25, 0.5))],
        )
        .unwrap(),
    );
    let x = render_with(project((0..3).map(|i| note(i as f32 * 4.0, 4.0, 60, 0.9)).collect(), KeysState::default()), Some(b));
    let f = |i: usize| freq(&x[i * 4 * STEP + 1000..i * 4 * STEP + 20000]);
    let (a, b, c) = (f(0), f(1), f(2));
    assert!((a - 261.63).abs() < 5.0 && (b - 523.25).abs() < 8.0 && (c - 261.63).abs() < 5.0, "{a} {b} {c}");
}

#[test]
fn an_envelope_with_a_decay_lets_the_note_die_away() {
    let b = Arc::new(
        bank_from("<region> sample=a key=60 ampeg_attack=0.05 ampeg_decay=0.3 ampeg_sustain=0", vec![("a", tone(261.63, 0.5))]).unwrap(),
    );
    let x = render_with(project(vec![note(0.0, 16.0, 60, 1.0)], KeysState::default()), Some(b));
    // rising through the attack, loud after it, gone well before the note ends
    assert!(rms(&x[0..480]) < rms(&x[2400..4800]));
    assert!(rms(&x[2400..4800]) > 0.02);
    assert!(rms(&x[48000..60000]) < 1e-4);
}

#[test]
fn a_looped_region_sustains_past_its_recording() {
    let b = Arc::new(
        bank_from("<region> sample=a key=60 loop_mode=loop_continuous loop_start=0 loop_end=4799", vec![("a", tone_for(1000.0, 0.5, 0.1))])
            .unwrap(),
    );
    let x = render_with(project(vec![note(0.0, 16.0, 60, 1.0)], KeysState::default()), Some(b));
    // the recording is 0.1 s; the loop keeps it going for the whole note
    assert!(rms(&x[48000..60000]) > 0.02);
}

#[test]
fn a_slide_note_glides_a_keys_note() {
    // C4 held for 16 steps; a slide note to D#4 at step 4 lasting 4 steps
    let mut notes = vec![note(0.0, 16.0, 60, 0.9)];
    notes.push(Note { slide: true, ..note(4.0, 4.0, 63, 0.9) });
    let x = render(project(notes, KeysState::default()), true);
    let before = freq(&x[1000..4 * STEP]);
    let after = freq(&x[9 * STEP..15 * STEP]);
    assert!((before - 261.63).abs() < 4.0, "starts on C4, got {before:.1}");
    assert!((after - 311.13).abs() < 5.0, "glides to D#4, got {after:.1}");
}

#[test]
fn the_articulation_picks_its_regions_and_a_keyswitch_note_switches_live() {
    let mapping = "<global> sw_lokey=24 sw_hikey=25 sw_default=24
        <master> sw_last=24 sw_label=Arco <region> sample=arco lokey=48 hikey=72 pitch_keycenter=60
        <master> sw_last=25 sw_label=Pizzicato <region> sample=pizz lokey=48 hikey=72 pitch_keycenter=60";
    let b = || Arc::new(bank_from(mapping, vec![("arco", tone(261.63, 0.5)), ("pizz", tone(523.25, 0.5))]).unwrap());
    let f = |keys: KeysState, notes: Vec<Note>| {
        let x = render_with(project(notes, keys), Some(b()));
        (freq(&x[1000..3 * STEP]), x)
    };
    // the instrument's default, then the channel's choice
    assert!((f(KeysState::default(), vec![note(0.0, 4.0, 60, 0.9)]).0 - 261.63).abs() < 4.0);
    let pizz = KeysState { articulation: Some(25), ..Default::default() };
    assert!((f(pizz, vec![note(0.0, 4.0, 60, 0.9)]).0 - 523.25).abs() < 8.0);
    // a keyswitch note before the note switches it and makes no sound of its own
    let (_, x) = f(KeysState::default(), vec![note(0.0, 1.0, 25, 0.9), note(4.0, 4.0, 60, 0.9)]);
    assert!(rms(&x[0..3 * STEP]) < 1e-6, "the keyswitch is silent");
    let hz = freq(&x[4 * STEP + 1000..7 * STEP]);
    assert!((hz - 523.25).abs() < 8.0, "switched to pizzicato, got {hz:.1}");
}

#[test]
fn an_articulation_the_instrument_lacks_is_refused() {
    let mut p = project(vec![], KeysState::default());
    let ch = p.channels.iter().find(|c| c.id == CH).unwrap().clone();
    let keys = KeysState { articulation: Some(26), ..Default::default() };
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: Channel { src: ChannelSrc::Keys { keys }, ..ch.clone() }, index: None }).is_err());
    let keys = KeysState { instrument: "strings".into(), articulation: Some(26), ..Default::default() };
    assert!(ops::apply(&mut p, &Op::PutChannel { channel: Channel { src: ChannelSrc::Keys { keys }, ..ch }, index: None }).is_ok());
    let names: Vec<&str> = wave_engine::keys::articulations("strings").iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Sustain", "Tremolo", "Pizzicato", "Spiccato"]);
}

#[test]
fn auto_articulation_plays_short_notes_spiccato_and_long_ones_arco() {
    // the strings' auto rule: under 0.13 s the short articulation (key 27), else the long (24)
    let mapping = "<global> sw_lokey=24 sw_hikey=27 sw_default=24
        <master> sw_last=24 <region> sample=arco lokey=48 hikey=72 pitch_keycenter=60
        <master> sw_last=27 <region> sample=spic lokey=48 hikey=72 pitch_keycenter=60";
    let b = Arc::new(bank_from(mapping, vec![("arco", tone(261.63, 0.5)), ("spic", tone(523.25, 0.5))]).unwrap());
    let render_strings = |keys: KeysState, notes: Vec<Note>| {
        let e = Engine::new(project(notes, keys), Arc::new(NoPlugins));
        e.set_keys_bank("strings", Some(b.clone()));
        e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect::<Vec<f32>>()
    };
    let strings = KeysState { instrument: "strings".into(), ..Default::default() };
    // a sixteenth at 128 BPM is 0.117 s: short; four sixteenths are 0.47 s: long
    let short = render_strings(strings.clone(), vec![note(0.0, 1.0, 60, 0.9)]);
    let long = render_strings(strings.clone(), vec![note(0.0, 4.0, 60, 0.9)]);
    assert!((freq(&short[200..STEP - 200]) - 523.25).abs() < 15.0, "short note: spiccato");
    assert!((freq(&long[200..3 * STEP]) - 261.63).abs() < 5.0, "long note: arco");
    // a chosen articulation wins over the auto one
    let arco = KeysState { articulation: Some(24), ..strings };
    let x = render_strings(arco, vec![note(0.0, 1.0, 60, 0.9)]);
    assert!((freq(&x[200..STEP - 200]) - 261.63).abs() < 15.0);
}

/// The engine playing `bank` live from a MIDI keyboard on the Keys channel.
fn live(bank: Arc<KeysBank>) -> (Arc<Engine>, Rt) {
    let e = Engine::new(project(vec![], KeysState::default()), Arc::new(NoPlugins));
    e.set_keys_bank(DEFAULT_INSTRUMENT, Some(bank));
    let rt = e.create_rt(SR as f32, 256);
    e.midi_configure(Some(CH), true);
    (e, rt)
}

/// Renders `secs` live and returns the output's peak.
fn run(rt: &mut Rt, secs: f64) -> f32 {
    let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
    let mut peak = 0f32;
    for _ in 0..(secs * SR as f64 / 256.0) as usize {
        rt.process(&mut l, &mut r, None);
        peak = l.iter().fold(peak, |a, x| a.max(x.abs()));
    }
    peak
}

fn key(e: &Engine, down: bool) {
    e.midi_event(if down { midi::MidiMsg::NoteOn { ch: 0, key: 60, vel: 100 } } else { midi::MidiMsg::NoteOff { ch: 0, key: 60 } });
}

#[test]
fn a_one_shot_region_rings_on_after_a_live_key_comes_up() {
    // a harp string: the finger leaving the key does not choke it
    let (e, mut rt) =
        live(Arc::new(bank_from("<region> sample=s loop_mode=one_shot pitch_keycenter=60", vec![("s", tone(261.63, 0.5))]).unwrap()));
    key(&e, true);
    run(&mut rt, 0.2);
    key(&e, false);
    run(&mut rt, 0.1);
    assert!(run(&mut rt, 0.2) > 0.01, "the one-shot keeps ringing after the note-off");
}

#[test]
fn a_live_key_lets_go_of_every_region_it_started() {
    // two layered regions on one key: the key coming up must end both
    let mapping = "<global> ampeg_release=0.01 <region> sample=a pitch_keycenter=60 <region> sample=b pitch_keycenter=60";
    let (e, mut rt) = live(Arc::new(bank_from(mapping, vec![("a", tone(261.63, 0.3)), ("b", tone(261.63, 0.3))]).unwrap()));
    key(&e, true);
    assert!(run(&mut rt, 0.2) > 0.01);
    key(&e, false);
    run(&mut rt, 0.1);
    assert!(run(&mut rt, 0.2) < 1e-4, "a layer kept sounding after the key came up");
}

#[test]
fn a_key_struck_again_drops_the_release_noise_of_the_note_it_damps() {
    // C4 for 4 steps, struck again at step 2: the first note never had its key come up, so no
    // damper noise sounds at step 4 under the second note
    let keys = KeysState { release: Some(40.0), ..Default::default() };
    let restruck = render_with(project(vec![note(0.0, 4.0, 60, 0.9), note(2.0, 8.0, 60, 0.9)], keys.clone()), Some(bank_with_click()));
    let short = render_with(project(vec![note(0.0, 2.0, 60, 0.9), note(2.0, 8.0, 60, 0.9)], keys), Some(bank_with_click()));
    let w = 4 * STEP + 200..4 * STEP + 2400;
    let diff: Vec<f32> = restruck[w.clone()].iter().zip(&short[w]).map(|(a, b)| a - b).collect();
    assert!(rms(&diff) < 1e-4, "a release noise sounded under the held note: {}", rms(&diff));
}

// ---------------------------------------------------------------- attack, tone, width, tune, noise

fn render_lr(p: Project, bank: Arc<KeysBank>) -> (Vec<f32>, Vec<f32>) {
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank(DEFAULT_INSTRUMENT, Some(bank));
    let out = e.render(0.0, 4.0, 0.0, SR).unwrap();
    out.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip()
}

fn one_tone(hz: f64) -> Arc<KeysBank> {
    Arc::new(bank_from("<region> sample=a lokey=0 hikey=127 pitch_keycenter=60 amp_veltrack=0", vec![("a", tone(hz, 0.5))]).unwrap())
}

#[test]
fn tune_moves_the_pitch_by_cents() {
    let at = |tune| {
        let (l, _) = render_lr(project(vec![note(0.0, 8.0, 60, 0.9)], KeysState { tune, ..Default::default() }), one_tone(440.0));
        freq(&l[2000..40000])
    };
    assert!((at(0.0) - 440.0).abs() < 3.0);
    assert!((at(100.0) - 466.16).abs() < 3.0, "{}", at(100.0));
    assert!((at(-50.0) - 427.47).abs() < 3.0, "{}", at(-50.0));
}

#[test]
fn attack_fades_the_note_in() {
    let start = |attack| {
        let (l, _) = render_lr(project(vec![note(0.0, 8.0, 60, 0.9)], KeysState { attack, ..Default::default() }), one_tone(440.0));
        (rms(&l[..2400]), rms(&l[30000..40000]))
    };
    let (sharp, held) = start(0.0);
    let (slow, held_slow) = start(300.0);
    // the first 50 ms of a 300 ms fade are far quieter; once in, the level is the same
    assert!(slow < sharp * 0.2, "{slow} vs {sharp}");
    assert!((held_slow / held - 1.0).abs() < 0.05, "{held_slow} vs {held}");
}

#[test]
fn tone_tilts_the_highs_not_the_lows() {
    let level = |hz, tone| {
        let (l, _) = render_lr(project(vec![note(0.0, 8.0, 60, 0.9)], KeysState { tone, ..Default::default() }), one_tone(hz));
        rms(&l[6000..40000])
    };
    let db = |a: f64, b: f64| 20.0 * (a / b).log10();
    let (hi_dark, hi_flat, hi_bright) = (level(8000.0, -100.0), level(8000.0, 0.0), level(8000.0, 100.0));
    assert!(db(hi_dark, hi_flat) < -6.0, "{}", db(hi_dark, hi_flat));
    assert!(db(hi_bright, hi_flat) > 6.0, "{}", db(hi_bright, hi_flat));
    let lo = db(level(100.0, -100.0), level(100.0, 0.0));
    assert!(lo.abs() < 1.0, "the lows stay: {lo}");
}

#[test]
fn width_narrows_a_stereo_recording_to_mono() {
    // left: a tone, right: silence
    let n = SR as usize * 2;
    let mut d = Vec::with_capacity(n * 2);
    for i in 0..n {
        d.extend([(i as f64 * 440.0 * std::f64::consts::TAU / SR as f64).sin() as f32 * 0.5, 0.0]);
    }
    let bank =
        Arc::new(bank_from("<region> sample=a lokey=0 hikey=127 pitch_keycenter=60", vec![("a", Audio::from_stereo(d, SR, 2))]).unwrap());
    let side = |width| {
        let (l, r) = render_lr(project(vec![note(0.0, 8.0, 60, 0.9)], KeysState { width, ..Default::default() }), bank.clone());
        let s: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
        let m: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
        (rms(&s[2000..40000]), rms(&m[2000..40000]))
    };
    let (s100, m100) = side(100.0);
    let (s0, m0) = side(0.0);
    let (s150, _) = side(150.0);
    assert!(s0 < s100 * 1e-3, "mono: no side left");
    assert!((m0 / m100 - 1.0).abs() < 0.02, "the mid is untouched");
    assert!((s150 / s100 - 1.5).abs() < 0.05);
}

#[test]
fn noise_sets_the_level_of_the_key_release_noises() {
    let tail = |noise| {
        let x = render_with(
            project(vec![note(0.0, 1.0, 60, 0.9)], KeysState { release: Some(40.0), noise, ..Default::default() }),
            Some(bank_with_click()),
        );
        // from the key's release on: the note fading fast, and the click (50 ms)
        x[STEP..STEP + 3000].to_vec()
    };
    let (full, half, none) = (tail(100.0), tail(50.0), tail(0.0));
    let diff = |a: &[f32], b: &[f32]| rms(&a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>());
    // what the noise adds, measured against the note alone
    let (click, half_click) = (diff(&full, &none), diff(&half, &none));
    assert!(click > 1e-3);
    assert!((half_click / click - 0.5).abs() < 0.05, "{half_click} vs {click}");
    // at 0 nothing is left of the click: the tail is the plain instrument's
    let plain = render(project(vec![note(0.0, 1.0, 60, 0.9)], KeysState { release: Some(40.0), ..Default::default() }), true);
    assert!(diff(&none, &plain[STEP..STEP + 3000]) < 1e-6);
}

#[test]
fn keys_knobs_out_of_range_are_rejected() {
    let mut p = project(vec![], KeysState::default());
    let ch = p.channels.iter().find(|c| c.id == CH).unwrap().clone();
    for bad in [
        KeysState { attack: 5000.0, ..Default::default() },
        KeysState { tone: 101.0, ..Default::default() },
        KeysState { width: -1.0, ..Default::default() },
        KeysState { tune: f32::NAN, ..Default::default() },
        KeysState { noise: 120.0, ..Default::default() },
        KeysState { space: -1.0, ..Default::default() },
        KeysState { body: 101.0, ..Default::default() },
        KeysState { ensemble: f32::NAN, ..Default::default() },
    ] {
        let c = Channel { src: ChannelSrc::Keys { keys: bad }, ..ch.clone() };
        assert!(ops::apply(&mut p, &Op::PutChannel { channel: c, index: None }).is_err());
    }
}

// ---------------------------------------------------------------- fretted instruments

/// Level of `hz` in `x` (Goertzel over a Hann window, so a neighbouring tone does not leak in), as an amplitude.
fn tone_level(x: &[f32], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / SR as f64;
    let n = x.len() as f64;
    let (mut s1, mut s2) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let hann = 1.0 - (std::f64::consts::TAU * i as f64 / n).cos();
        let s = v as f64 * hann + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt() * 2.0 / x.len() as f64
}

/// One sine region per key, at that key's pitch, as a guitar's instrument plays it.
fn sines() -> Arc<KeysBank> {
    let keys = [(60u8, "k60"), (64, "k64"), (67, "k67")];
    let text: String = keys
        .iter()
        .map(|(k, n)| {
            format!(
                "<region> sample={n} key={k} amp_veltrack=0
"
            )
        })
        .collect();
    let hz = |k: u8| 440.0 * 2f64.powf((k as f64 - 69.0) / 12.0);
    Arc::new(bank_from(&text, keys.iter().map(|&(k, n)| (n, tone(hz(k), 0.3))).collect()).unwrap())
}

fn render_on(instrument: &str, notes: Vec<Note>, release: f32) -> Vec<f32> {
    let p = project(notes, KeysState { instrument: instrument.into(), release: Some(release), ..Default::default() });
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank(instrument, Some(sines()));
    e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

#[test]
fn a_guitar_string_stops_the_note_it_was_ringing() {
    // E4 let go after a sixteenth rings on for 2 s; G4 a sixteenth later takes the same string (the high E)
    let notes = vec![note(0.0, 1.0, 64, 0.9), note(2.0, 2.0, 67, 0.9)];
    let window = |x: &[f32]| x[2 * STEP + 2400..3 * STEP + 2400].to_vec();
    let piano = window(&render_on("vibraphone", notes.clone(), 2000.0));
    let guitar = window(&render_on("hollow-body-guitar", notes, 2000.0));
    let (e4, g4) = (329.63, 392.0);
    // the vibraphone (no strings) lets both ring; on the guitar the string's old note is gone
    assert!(tone_level(&piano, e4) > 0.02, "{}", tone_level(&piano, e4));
    assert!(tone_level(&guitar, e4) < tone_level(&piano, e4) * 0.01, "{} vs {}", tone_level(&guitar, e4), tone_level(&piano, e4));
    assert!((tone_level(&guitar, g4) / tone_level(&piano, g4) - 1.0).abs() < 0.05, "the new note plays as before");
}

#[test]
fn the_notes_of_a_guitar_chord_take_their_own_strings() {
    // C4, E4, G4 struck together: three strings, all sounding (nothing stops another)
    let chord = vec![note(0.0, 4.0, 60, 0.9), note(0.0, 4.0, 64, 0.9), note(0.0, 4.0, 67, 0.9)];
    let x = render_on("hollow-body-guitar", chord, 300.0);
    let w = &x[4000..20000];
    for hz in [261.63, 329.63, 392.0] {
        assert!(tone_level(w, hz) > 0.02, "{hz} Hz: {}", tone_level(w, hz));
    }
}

/// A bowed line for the cello's legato and swell (sustain on C0, staccato on C#0): its sustain
/// recording starts with a loud 0.12 s bow attack and then holds a quiet tone, so whether a note
/// was struck or slurred into is plain in its level.
fn bowed() -> Arc<KeysBank> {
    let mapping = "<global> sw_lokey=24 sw_hikey=26 sw_default=24
        <master> sw_last=24 sw_label=Sustain <region> sample=bow lokey=36 hikey=88 pitch_keycenter=60
        <master> sw_last=25 sw_label=Staccato <region> sample=stac lokey=36 hikey=88 pitch_keycenter=60";
    let mut bow = tone_for(261.63, 0.1, 2.0);
    let attack = (0.12 * SR as f64) as usize;
    let mut d = bow.content().to_vec();
    for v in &mut d[..attack * 2] {
        *v *= 9.0;
    }
    bow = Audio::from_stereo(d, SR, 2);
    Arc::new(bank_from(mapping, vec![("bow", bow), ("stac", tone_for(261.63, 0.5, 0.5))]).unwrap())
}

fn render_cello(notes: Vec<Note>, bank: Arc<KeysBank>) -> Vec<f32> {
    let keys = KeysState { instrument: "cello".into(), ..Default::default() };
    let e = Engine::new(project(notes, keys), Arc::new(NoPlugins));
    e.set_keys_bank("cello", Some(bank));
    e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

#[test]
fn overlapping_notes_slur_without_a_new_bow_attack() {
    // just after D4 starts, past its fade-in
    let at = |x: &[f32]| rms(&x[4 * STEP + 3500..4 * STEP + 5500]);
    // C4 overlaps D4: slurred
    let slur = render_cello(vec![note(0.0, 5.0, 60, 0.9), note(4.0, 8.0, 62, 0.9)], bowed());
    // a gap before D4: a new stroke
    let stroke = render_cello(vec![note(0.0, 3.0, 60, 0.9), note(4.0, 8.0, 62, 0.9)], bowed());
    assert!(at(&stroke) > 3.0 * at(&slur), "struck {} vs slurred {}", at(&stroke), at(&slur));
    // the slurred-from note is gone: one voice, at D4
    let later = &slur[7 * STEP..10 * STEP];
    let one = rms(&render_cello(vec![note(4.0, 8.0, 62, 0.9)], bowed())[7 * STEP..10 * STEP]);
    assert!((rms(later) / one - 1.0).abs() < 0.15, "{} vs one voice {one}", rms(later));
    assert!((freq(later) - 293.66).abs() < 5.0, "on D4, got {:.1}", freq(later));
}

#[test]
fn a_chord_and_a_short_articulation_are_struck_not_slurred() {
    // two notes starting together each bow their own attack
    let chord = render_cello(vec![note(0.0, 8.0, 60, 0.9), note(0.0, 8.0, 64, 0.9)], bowed());
    let single = render_cello(vec![note(0.0, 8.0, 60, 0.9)], bowed());
    assert!(rms(&chord[200..4000]) > 1.2 * rms(&single[200..4000]));
    // staccato chosen: an overlapping note is struck anew
    let keys = KeysState { instrument: "cello".into(), articulation: Some(25), ..Default::default() };
    let e = Engine::new(project(vec![note(0.0, 5.0, 60, 0.9), note(4.0, 4.0, 62, 0.9)], keys), Arc::new(NoPlugins));
    e.set_keys_bank("cello", Some(bowed()));
    let x: Vec<f32> = e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    // the first note still sounds under the second (no slur cut it)
    assert!((freq(&x[4 * STEP + 1000..4 * STEP + 3000]) - 293.66).abs() > 5.0);
}

#[test]
fn a_held_bowed_note_blooms_after_its_start() {
    let plain = || {
        Arc::new(
            bank_from(
                "<global> sw_default=24 <master> sw_last=24 <region> sample=a lokey=36 hikey=88 pitch_keycenter=60",
                vec![("a", tone(261.63, 0.3))],
            )
            .unwrap(),
        )
    };
    let x = render_cello(vec![note(0.0, 16.0, 60, 0.9)], plain());
    let (start, middle) = (rms(&x[1000..3000]), rms(&x[7 * STEP..9 * STEP]));
    assert!(middle / start > 1.15, "start {start} middle {middle}");
    // an instrument without the bowed line plays the note flat
    let flat = render_with(project(vec![note(0.0, 16.0, 60, 0.9)], KeysState::default()), Some(plain()));
    let (start, middle) = (rms(&flat[1000..3000]), rms(&flat[7 * STEP..9 * STEP]));
    assert!((middle / start - 1.0).abs() < 0.05);
}

#[test]
fn a_pitch_lfo_adds_vibrato() {
    let spread = |mapping: &str| {
        let b = Arc::new(bank_from(mapping, vec![("a", tone(261.63, 0.5))]).unwrap());
        let x = render_with(project(vec![note(0.0, 16.0, 60, 0.9)], KeysState::default()), Some(b));
        // the pitch of each 1/16 s: periods between its first and last rising zero crossing,
        // the crossings placed between samples
        let pitch = |w: &[f32]| {
            let c: Vec<f64> = w
                .windows(2)
                .enumerate()
                .filter(|(_, p)| p[0] <= 0.0 && p[1] > 0.0)
                .map(|(i, p)| i as f64 + (-p[0] / (p[1] - p[0])) as f64)
                .collect();
            (c.len() - 1) as f64 * SR as f64 / (c[c.len() - 1] - c[0])
        };
        let f: Vec<f64> = (0..20).map(|i| pitch(&x[6000 + i * 3000..9000 + i * 3000])).collect();
        f.iter().cloned().fold(f64::MIN, f64::max) - f.iter().cloned().fold(f64::MAX, f64::min)
    };
    // 50 cents is ±7.6 Hz at C4
    assert!(spread("<region> sample=a key=60 pitchlfo_depth=50 pitchlfo_freq=4") > 6.0);
    assert!(spread("<region> sample=a key=60") < 3.0);
}

/// Renders `secs` live and returns the left channel.
fn take(rt: &mut Rt, secs: f64) -> Vec<f32> {
    let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
    let mut out = vec![];
    for _ in 0..(secs * SR as f64 / 256.0).ceil() as usize {
        rt.process(&mut l, &mut r, None);
        out.extend_from_slice(&l);
    }
    out
}

#[test]
fn live_notes_slur_too() {
    // MIDI notes land on block boundaries: the held note still hands over to the new one
    let play = |overlap: bool| {
        let e = Engine::new(project(vec![], KeysState { instrument: "cello".into(), ..Default::default() }), Arc::new(NoPlugins));
        e.set_keys_bank("cello", Some(bowed()));
        let mut rt = e.create_rt(SR as f32, 256);
        e.midi_configure(Some(CH), true);
        e.midi_event(midi::MidiMsg::NoteOn { ch: 0, key: 60, vel: 100 });
        take(&mut rt, 0.5);
        if !overlap {
            e.midi_event(midi::MidiMsg::NoteOff { ch: 0, key: 60 });
            take(&mut rt, 0.6);
        }
        e.midi_event(midi::MidiMsg::NoteOn { ch: 0, key: 62, vel: 100 });
        let x = take(&mut rt, 0.6);
        (rms(&x[3500..5500]), rms(&x[24000..28000]))
    };
    let (slur, slur_later) = play(true);
    let (stroke, stroke_later) = play(false);
    assert!(stroke > 3.0 * slur, "struck {stroke} vs slurred {slur}");
    // the old note is gone once the slur is over: one voice, as loud as a struck note's body
    assert!((slur_later / stroke_later - 1.0).abs() < 0.15, "{slur_later} vs {stroke_later}");
}

#[test]
fn the_attack_knob_slows_a_slurred_note_too() {
    let keys = KeysState { instrument: "cello".into(), attack: 1000.0, ..Default::default() };
    let e = Engine::new(project(vec![note(0.0, 5.0, 60, 0.9), note(4.0, 12.0, 62, 0.9)], keys), Arc::new(NoPlugins));
    e.set_keys_bank("cello", Some(bowed()));
    let x: Vec<f32> = e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let (early, late) = (rms(&x[4 * STEP + 2000..4 * STEP + 4000]), rms(&x[13 * STEP..15 * STEP]));
    assert!(late > 2.0 * early, "a 1 s attack: {early} soon after the slur, {late} later");
}

#[test]
fn legacy_keys_are_dry_and_catalog_effects_round_trip() {
    let dry: KeysState = serde_json::from_str(r#"{"instrument":"cello","dynamics":100}"#).unwrap();
    assert_eq!((dry.space, dry.body, dry.ensemble), (0.0, 0.0, 0.0));
    assert_eq!(KeysState::preset("cello").space, 25.0);
    for info in wave_engine::keys::CATALOG {
        let k = KeysState::preset(info.id);
        assert!(k.space > 0.0 && k.body > 0.0);
        let saved = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<KeysState>(&saved).unwrap(), k);
    }
}

#[test]
fn effects_keep_note_gain_and_ensemble_folds_down_to_dry() {
    let play = |body, ensemble, space| {
        let k = KeysState { body, ensemble, space, release: Some(40.0), ..Default::default() };
        render_lr(project(vec![note(0.0, 2.0, 60, 0.7)], k), one_tone(180.0))
    };
    let (dry, _) = play(0.0, 0.0, 0.0);
    let (l, r) = play(0.0, 60.0, 0.0);
    assert!(l.iter().zip(&r).any(|(l, r)| (l - r).abs() > 0.001));
    for ((l, r), x) in l.iter().zip(&r).zip(&dry) {
        assert!(((l + r) * 0.5 - x).abs() < 1e-6);
    }
    let (warm, _) = play(70.0, 0.0, 0.0);
    assert!(rms(&warm) > rms(&dry) * 1.1 && rms(&warm) < rms(&dry) * 1.6);
    let (wet, _) = play(0.0, 0.0, 30.0);
    assert!(rms(&dry[16000..]) < 1e-7);
    assert!(rms(&wet[16000..]) > 1e-5);
}

#[test]
fn channel_pan_moves_the_keys_return_after_the_note_ends() {
    let k = KeysState { space: 44.0, ensemble: 60.0, release: Some(40.0), ..Default::default() };
    let mut p = project(vec![note(0.0, 2.0, 60, 0.7)], k);
    p.automations.push(Automation {
        id: 700,
        name: "Pan".into(),
        color: "#123456".into(),
        target: AutoTarget::ChanPan { id: CH },
        points: vec![AutoPoint::at(0.0, 0.0), AutoPoint::at(0.75, 0.0), AutoPoint::at(1.0, 1.0)],
    });
    p.clips.push(Clip { id: 701, track: 1, source: 700, kind: ClipKind::Auto, ..p.clips[0].clone() });
    let (l, r) = render_lr(p, one_tone(180.0));
    assert!(rms(&l[2000..15000]) > 1e-3);
    assert!(rms(&r[2000..15000]) < 1e-7, "the hard-left channel leaks right");
    assert!(rms(&l[25000..32000]) < 1e-7, "the tail stayed on the left");
    assert!(rms(&r[25000..32000]) > 1e-6, "the tail should now be on the right");
}

#[test]
fn keys_effect_automation_reaches_the_audio_path() {
    let p = project(vec![note(0.0, 12.0, 60, 0.7)], KeysState::default());
    let (dry, _) = render_lr(p.clone(), one_tone(170.0));
    for param in ["space", "body", "ensemble"] {
        let mut p = p.clone();
        p.automations.push(Automation {
            id: 700,
            name: param.into(),
            color: "#123456".into(),
            target: AutoTarget::Keys { chan_id: CH, param: param.into() },
            points: vec![AutoPoint::at(0.0, 0.0), AutoPoint::at(1.0, 0.0), AutoPoint::at(2.0, 0.7)],
        });
        p.clips.push(Clip { id: 701, track: 1, source: 700, kind: ClipKind::Auto, ..p.clips[0].clone() });
        let (wet, _) = render_lr(p, one_tone(170.0));
        assert_eq!(&dry[..10000], &wet[..10000]);
        assert!(wet[48000..60000].iter().zip(&dry[48000..60000]).any(|(w, d)| (w - d).abs() > 1e-4), "{param}");
    }
}

/// Pitch of a sustained tone every 256 frames (cents around C4), from its zero crossings.
fn pitch_track(x: &[f32]) -> Vec<f64> {
    let z: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, p)| p[0] <= 0.0 && p[1] > 0.0)
        .map(|(i, p)| i as f64 + (-p[0] / (p[1] - p[0])) as f64)
        .collect();
    // crossings are unevenly placed: read the period at a steady grid
    let mut k = 0;
    (0..x.len() / 256 - 2)
        .map(|i| {
            let at = (i * 256) as f64;
            while k + 2 < z.len() && z[k + 1] < at {
                k += 1;
            }
            1200.0 * (SR as f64 / (z[k + 1] - z[k]) / 261.63).log2()
        })
        .collect()
}

/// Strength (cents) of a vibrato at `hz` in a pitch track.
fn vibrato_at(track: &[f64], hz: f64) -> f64 {
    let step = 256.0 / SR as f64;
    let (mut c, mut s) = (0.0, 0.0);
    for (i, v) in track.iter().enumerate() {
        let a = std::f64::consts::TAU * hz * i as f64 * step;
        c += v * a.cos();
        s += v * a.sin();
    }
    2.0 * (c * c + s * s).sqrt() / track.len() as f64
}

/// A held C4 with the cello's vibrato, 1 s to 3 s.
fn vibrato_track(k: KeysState) -> Vec<f64> {
    let b = bank_from(
        "<region> sample=a key=60 pitchlfo_depth=12 pitchlfo_freq=5.6 pitchlfo_delay=0.3 pitchlfo_fade=0.6",
        vec![("a", tone_for(261.63, 0.5, 6.0))],
    )
    .unwrap();
    let mut p = project(vec![note(0.0, 64.0, 60, 0.9)], k);
    p.bpm = 120.0;
    (p.patterns[0].len, p.clips[0].len) = (16.0, 16.0);
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank(wave_engine::keys::DEFAULT_INSTRUMENT, Some(Arc::new(b)));
    let x: Vec<f32> = e.render(0.0, 16.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    pitch_track(&x[SR as usize..3 * SR as usize])
}

#[test]
fn the_vibrato_knobs_set_depth_speed_and_onset() {
    // each note takes its own speed within ±8 %: the strongest one near `hz`
    let near = |k: KeysState, hz: f64| {
        let t = vibrato_track(k);
        (-10..=10).map(|i| vibrato_at(&t, hz * (1.0 + i as f64 / 100.0))).fold(0.0, f64::max)
    };
    let depth = |cents| near(KeysState { vibrato: cents, ..Default::default() }, 5.6);
    assert!(depth(0.0) < 0.5, "{}", depth(0.0));
    assert!((9.0..=15.0).contains(&depth(12.0)), "{}", depth(12.0));
    assert!((15.0..=25.0).contains(&depth(20.0)), "{}", depth(20.0));
    let slow = KeysState { vibrato_rate: 4.5, ..Default::default() };
    assert!(near(slow.clone(), 4.5) > 8.0 && near(slow, 7.0) < 4.0);
    // a delay of 1.5 s leaves the start straight
    let late = vibrato_track(KeysState { vibrato_delay: 1500.0, ..Default::default() });
    assert!(late[..80].iter().all(|c| c.abs() < 1.5));
    assert!(late[250..].iter().any(|c| c.abs() > 8.0));
}

#[test]
fn the_cello_has_the_vibrato_the_knobs_start_from() {
    use wave_engine::keys::{instrument, vibrato, VIBRATO, VIBRATO_DELAY, VIBRATO_RATE};
    assert!(vibrato("cello") && !vibrato("grand-piano"));
    let sfz = wave_engine::sfz::parse(instrument("cello").unwrap().sfz, std::path::Path::new(".")).unwrap();
    for r in sfz.regions.iter().filter(|r| r.pitch_lfo.depth != 0.0) {
        assert_eq!((r.pitch_lfo.depth, r.pitch_lfo.freq), (VIBRATO.2, VIBRATO_RATE.2));
        assert!((r.pitch_lfo.delay * 1000.0 - VIBRATO_DELAY.2).abs() < 0.01);
    }
    let old: KeysState = serde_json::from_str(r#"{"instrument":"cello","dynamics":100}"#).unwrap();
    assert_eq!((old.vibrato, old.vibrato_rate), (VIBRATO.2, VIBRATO_RATE.2));
    // a project saved while the knobs went further opens inside the range, and stays editable
    let wide: KeysState = serde_json::from_str(r#"{"instrument":"cello","vibrato":40,"vibratoRate":3,"vibratoSync":true}"#).unwrap();
    let mut p = project(vec![], wide);
    p.migrate();
    let keys = p.channels.iter().find_map(|c| if let ChannelSrc::Keys { keys } = &c.src { Some(keys) } else { None }).unwrap();
    assert_eq!((keys.vibrato, keys.vibrato_rate), (VIBRATO.1, VIBRATO_RATE.0));
}

#[test]
fn a_regions_low_pass_opens_with_the_velocity() {
    let level = |hz: f64, vel: f32, dynamics: f32| {
        let map = "<region> sample=s lokey=0 hikey=127 pitch_keycenter=60 amp_veltrack=0 cutoff=500 fil_veltrack=4200";
        let keys = KeysState { dynamics, ..Default::default() };
        let x =
            render_with(project(vec![note(0.0, 4.0, 60, vel)], keys), Some(Arc::new(bank_from(map, vec![("s", tone(hz, 0.5))]).unwrap())));
        rms(&x[2000..3 * STEP])
    };
    let (soft, hard) = (level(3000.0, 0.2, 100.0), level(3000.0, 1.0, 100.0));
    assert!(hard > 6.0 * soft, "the highs open: {soft} soft, {hard} hard");
    let (soft, hard) = (level(80.0, 0.2, 100.0), level(80.0, 1.0, 100.0));
    assert!((soft / hard - 1.0).abs() < 0.03, "the lows stay: {soft} soft, {hard} hard");
    let (soft, hard) = (level(3000.0, 0.2, 0.0), level(3000.0, 1.0, 0.0));
    assert!(hard > 6.0 * soft, "Dynamics is the level's: the tone still follows the velocity: {soft}, {hard}");
}

#[test]
fn a_finger_stops_a_bass_string_highs_first() {
    let part = |hz: f64, release: Option<f32>, notes: Vec<Note>| {
        let map = "<region> sample=s lokey=0 hikey=127 pitch_keycenter=40 pitch_keytrack=0 amp_veltrack=0 ampeg_release=0.12";
        let keys = KeysState { instrument: "electric-bass".into(), release, ..Default::default() };
        let e = Engine::new(project(notes, keys), Arc::new(NoPlugins));
        e.set_keys_bank("electric-bass", Some(Arc::new(bank_from(map, vec![("s", tone_for(hz, 0.5, 4.0))]).unwrap())));
        e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect::<Vec<f32>>()
    };
    let auto = None;
    let one = || vec![note(0.0, 4.0, 40, 0.9)];
    let at = |x: &[f32], ms: usize| rms(&x[4 * STEP + ms * 48..4 * STEP + (ms + 25) * 48]);
    let (low, high) = (part(80.0, auto, one()), part(3000.0, auto, one()));
    let (l0, h0) = (at(&low, 0), at(&high, 0));
    assert!((at(&low, 15) / l0 - 1.0).abs() < 0.1 && (at(&high, 15) / h0 - 1.0).abs() < 0.1, "both ring until the finger is down");
    let (l, h) = (at(&low, 100) / l0, at(&high, 100) / h0);
    assert!(h < 0.12 && l > 0.25, "the highs go first: {h} high, {l} low");
    assert!(at(&low, 600) < 1e-4 * l0.max(1.0), "then silence");
    // no step where the damping starts, or where the next note takes the string
    let x = part(80.0, auto, vec![note(0.0, 4.0, 40, 0.9), note(4.0, 4.0, 41, 0.9)]);
    let step = |x: &[f32]| x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0f32, f32::max);
    let peak = x[STEP..3 * STEP].iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(step(&x[STEP..7 * STEP]) < 0.03 * peak, "{} at peak {peak}", step(&x[STEP..7 * STEP]));
    // the Release knob replaces the finger
    let long = part(3000.0, Some(2000.0), one());
    assert!(at(&long, 100) > 0.5 * at(&long, 0), "a 2 s release rings on");
}

#[test]
fn a_mono_channel_cuts_the_highs_of_a_damped_note_too() {
    let map = "<global> amp_veltrack=0 pitch_keytrack=0 <region> sample=hi key=40 <region> sample=lo key=45";
    let keys = KeysState { instrument: "electric-bass".into(), ..Default::default() };
    // on two strings, so only Mono stops the first
    let mut p = project(vec![note(0.0, 8.0, 40, 0.9), note(4.0, 4.0, 45, 0.9)], keys);
    p.channels.iter_mut().find(|c| c.id == CH).unwrap().func.mono = true;
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank("electric-bass", Some(Arc::new(bank_from(map, vec![("hi", tone(3000.0, 0.5)), ("lo", tone(80.0, 0.5))]).unwrap())));
    let x: Vec<f32> = e.render(0.0, 4.0, 0.0, SR).unwrap().as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let highs: Vec<f32> = x.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect();
    let (before, after) = (rms(&highs[3 * STEP..4 * STEP - 500]), rms(&highs[4 * STEP + 480..4 * STEP + 1200]));
    assert!(after < 0.02 * before, "{before} before the cut, {after} 10 ms after it");
    let click = |a: usize, b: usize| highs[a..b].iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(click(4 * STEP - 100, 4 * STEP + 1200) < 1.2 * click(3 * STEP, 4 * STEP - 500), "no click at the cut");
}
