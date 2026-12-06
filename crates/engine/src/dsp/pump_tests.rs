use super::*;
use crate::model::FxKind;

const SR: f32 = 48000.0;
const SPB: usize = 24000; // samples per beat at 120 bpm

fn params(kv: &[(usize, f32)]) -> ParamBlock {
    let mut pb = ParamBlock::default();
    for (i, d) in crate::catalog::params(FxKind::Pump).iter().enumerate() {
        pb.values[i] = d.def as f32;
    }
    for &(i, v) in kv {
        pb.values[i] = v;
    }
    pb
}

fn make(kv: &[(usize, f32)]) -> Pump {
    let mut p = Pump::default();
    p.prepare(SR, 256);
    p.set_params(&params(kv));
    p
}

/// Runs `n` samples of constant 0.5 at 120 bpm from `beat0`; returns the left output.
fn run(p: &mut Pump, n: usize, playing: bool) -> Vec<f32> {
    let bps = 120.0 / 60.0 / SR as f64;
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let m = 256.min(n - i);
        let mut l = vec![0.5; m];
        let mut r = l.clone();
        p.process(&mut l, &mut r, &ProcessCtx { sample_rate: SR, bpm: 120.0, beat: i as f64 * bps, playing });
        out.extend_from_slice(&l);
        i += m;
    }
    out
}

#[test]
fn params_follow_idx() {
    let ids: Vec<&str> = crate::catalog::params(FxKind::Pump).iter().map(|d| d.id).collect();
    assert_eq!(ids, ["curve", "len", "mix", "slope", "trig", "thr", "hold", "split", "xover", "lo", "hi"]);
    assert_eq!(ids.len(), idx::COUNT);
}

#[test]
fn curves_are_valid() {
    let cs = curves();
    assert_eq!(cs.len(), 16);
    for c in &cs {
        assert!(c.points.windows(2).all(|w| w[0].t <= w[1].t), "{} sorted", c.name);
        assert!(c.points.iter().all(|p| (0.0..=1.0).contains(&p.t) && (0.0..=1.0).contains(&p.v)), "{}", c.name);
        assert!(c.knee > 0.0 && c.knee < 1.0, "{} knee", c.name);
    }
    let groups: Vec<&str> = cs.iter().map(|c| c.group.as_str()).collect();
    assert_eq!(groups.iter().filter(|g| **g == "Sidechain").count(), 8);
}

#[test]
fn ducks_on_every_beat_and_recovers() {
    // Classic at 1/4, full mix: silent on the beat, back to the input before the next one
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 100.0)]);
    let out = run(&mut p, SPB * 4, true);
    for b in 1..4 {
        assert!(out[b * SPB + 200].abs() < 0.02, "beat {b} ducked: {}", out[b * SPB + 200]);
        assert!((out[b * SPB + SPB * 3 / 4] - 0.5).abs() < 0.01, "beat {b} recovered");
    }
}

#[test]
fn mix_sets_the_depth() {
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 50.0)]);
    let out = run(&mut p, SPB * 2, true);
    assert!((out[SPB + 200] - 0.25).abs() < 0.02, "half depth: {}", out[SPB + 200]);
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 0.0)]);
    assert!(run(&mut p, SPB * 2, true).iter().all(|x| (x - 0.5).abs() < 1e-6), "mix 0 = untouched");
}

#[test]
fn length_sets_the_rate() {
    // 1/2: the second beat is mid-cycle (recovered), the third ducks again
    let mut p = make(&[(idx::CURVE, 2.0), (idx::MIX, 100.0), (idx::LEN, 2.0)]);
    let out = run(&mut p, SPB * 4, true);
    assert!((out[SPB + 200] - 0.5).abs() < 0.01);
    assert!(out[SPB * 2 + 200].abs() < 0.02);
}

#[test]
fn slope_moves_the_knee() {
    // at the original knee time a longer slope is still on its way up, a shorter one is done
    let base = curves()[4].clone(); // Linear, knee 0.5
    let slot = WarpSlot { name: base.name, points: base.points };
    let at = 0.4;
    let (short, mid, long) =
        (curve_gain(&slot, base.knee, at, -0.5), curve_gain(&slot, base.knee, at, 0.0), curve_gain(&slot, base.knee, at, 0.5));
    assert!(short > mid && mid > long, "{short} {mid} {long}");
    assert!((short - 1.0).abs() < 1e-6, "short slope done by {at}");
    // the remap is continuous and covers the cycle
    for s in [-1.0, -0.3, 0.0, 0.7, 1.0] {
        let to = knee_at(0.5, s);
        assert!((remap(to, 0.5, to) - 0.5).abs() < 1e-9 && remap(0.0, 0.5, to) == 0.0 && (remap(1.0, 0.5, to) - 1.0).abs() < 1e-9);
    }
}

#[test]
fn no_clicks_on_gate_edges() {
    // Trim cuts from full to zero within the cycle: the smoothing keeps each step small
    let mut p = make(&[(idx::CURVE, 10.0), (idx::MIX, 100.0)]);
    let out = run(&mut p, SPB * 3, true);
    let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
    assert!(step < 0.5 / 40.0, "largest step {step}");
}

#[test]
fn stopped_passes_through_and_reports_no_phase() {
    let mut p = make(&[(idx::MIX, 100.0)]);
    let out = run(&mut p, 4800, false);
    assert!(out.iter().all(|x| (x - 0.5).abs() < 1e-6));
    let mut m = [0.0; METERS];
    p.meters(&mut m);
    assert_eq!(m[0], -1.0);
}

#[test]
fn output_is_finite_at_extremes() {
    for c in 0..16 {
        for len in 0..4 {
            let mut p = make(&[(idx::CURVE, c as f32), (idx::LEN, len as f32), (idx::SLOPE, 100.0), (idx::MIX, 100.0)]);
            assert!(run(&mut p, SPB, true).iter().all(|x| x.is_finite() && x.abs() <= 0.5 + 1e-6));
        }
    }
}

/// Runs `n` samples of `input` (both channels) with an optional `key`, in blocks of `bs`, playing
/// at 120 bpm; `notes` = absolute note-on frames (MIDI). Returns the left output.
fn run_with(
    p: &mut Pump,
    input: impl Fn(usize) -> f32,
    key: Option<&dyn Fn(usize) -> f32>,
    notes: &[usize],
    n: usize,
    bs: usize,
    playing: bool,
) -> Vec<f32> {
    let bps = 120.0 / 60.0 / SR as f64;
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let m = bs.min(n - i);
        let offs: Vec<u32> = notes.iter().filter(|&&t| t >= i && t < i + m).map(|&t| (t - i) as u32).collect();
        if !offs.is_empty() {
            p.note_ons(&offs);
        }
        let mut l: Vec<f32> = (i..i + m).map(&input).collect();
        let mut r = l.clone();
        let ctx = ProcessCtx { sample_rate: SR, bpm: 120.0, beat: i as f64 * bps, playing };
        match key {
            Some(k) => {
                let kb: Vec<f32> = (i..i + m).map(k).collect();
                p.process_keyed(&mut l, &mut r, &kb, &ctx);
            }
            None => p.process(&mut l, &mut r, &ctx),
        }
        out.extend_from_slice(&l);
        i += m;
    }
    out
}

/// A kick-like burst at each frame of `hits`: a 60 Hz sine decaying over 100 ms.
fn kicks(hits: &'static [usize]) -> impl Fn(usize) -> f32 {
    move |i| {
        hits.iter()
            .filter(|&&h| i >= h && i < h + 9600)
            .map(|&h| {
                let t = (i - h) as f32 / SR;
                (t * 60.0 * std::f32::consts::TAU).sin() * (-t * 30.0).exp() * 0.8
            })
            .sum()
    }
}

#[test]
fn audio_trigger_follows_an_irregular_kick() {
    // kicks off the grid (and a ghost one with nothing else on its insert): each starts a duck
    const HITS: &[usize] = &[1000, 17000, 23000, 52000];
    let mut p = make(&[(idx::TRIG, 1.0), (idx::CURVE, 2.0), (idx::MIX, 100.0)]);
    let k = kicks(HITS);
    let out = run_with(&mut p, |_| 0.5, Some(&k), &[], 70000, 256, true);
    for &h in HITS {
        assert!(out[h + 300].abs() < 0.05, "ducked right after the hit at {h}: {}", out[h + 300]);
    }
    assert!((out[h_mid()] - 0.5).abs() < 0.01, "back to full between hits");
    assert!((out[69000] - 0.5).abs() < 0.01, "back to unity after the last one-shot");
}
fn h_mid() -> usize {
    // 17000 + a beat (24000 frames at 120 bpm): Classic is back up, before the hit at 52000
    41500
}

#[test]
fn audio_trigger_holds_off_and_rearms_only_after_falling() {
    // two hits 20 ms apart: one trigger with the default 60 ms hold-off; a quiet tick under the
    // threshold never triggers
    const HITS: &[usize] = &[1000, 1960];
    let mut p = make(&[(idx::TRIG, 1.0), (idx::MIX, 100.0)]);
    let k = kicks(HITS);
    let _ = run_with(&mut p, |_| 0.5, Some(&k), &[], 6000, 256, true);
    let mut m = [0.0; METERS];
    p.meters(&mut m);
    assert_eq!(m[4], 1.0, "one trigger");
    let mut p = make(&[(idx::TRIG, 1.0), (idx::MIX, 100.0), (idx::THR, -6.0)]);
    let quiet = |i: usize| kicks(&[1000])(i) * 0.1;
    let out = run_with(&mut p, |_| 0.5, Some(&quiet), &[], 6000, 256, true);
    assert!(out.iter().all(|x| (x - 0.5).abs() < 1e-4), "below threshold: untouched");
}

#[test]
fn audio_trigger_without_a_key_listens_to_its_own_input() {
    // Kick trim on the kick itself: the hit plays, its tail is cut
    let k = kicks(&[1000]);
    let mut p = make(&[(idx::TRIG, 1.0), (idx::CURVE, 10.0), (idx::MIX, 100.0), (idx::LEN, 0.0)]);
    let out = run_with(&mut p, &k, None, &[], 20000, 256, true);
    let dry: f32 = (1100..1600).map(|i| k(i).abs()).sum();
    let wet: f32 = out[1100..1600].iter().map(|x| x.abs()).sum();
    assert!((wet / dry) > 0.9, "the hit itself passes");
    let tail: f32 = out[6000..9000].iter().map(|x| x.abs()).sum();
    assert!(tail < 1e-3 * 3000.0, "its tail is gone: {tail}");
}

#[test]
fn midi_note_ons_trigger_at_their_frame_in_any_block_size() {
    // several notes in one block, and the same at another block size: identical output
    let notes = [100usize, 180, 5000, 30001];
    let mut p = make(&[(idx::TRIG, 2.0), (idx::MIX, 100.0), (idx::CURVE, 6.0)]); // Tight: held at 0
    let a = run_with(&mut p, |_| 0.5, None, &notes, 40000, 256, true);
    let mut p = make(&[(idx::TRIG, 2.0), (idx::MIX, 100.0), (idx::CURVE, 6.0)]);
    let b = run_with(&mut p, |_| 0.5, None, &notes, 40000, 37, true);
    assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-6), "block size changes nothing");
    assert!((a[99] - 0.5).abs() < 1e-4, "untouched before the first note");
    assert!(a[100 + 200] < 0.05, "ducked 200 frames after it");
    assert!(a[30001 + 200] < 0.05 && (a[30000] - 0.5).abs() < 0.01, "the last one too, and not before it");
}

#[test]
fn midi_and_audio_keep_working_with_the_transport_stopped() {
    let mut p = make(&[(idx::TRIG, 2.0), (idx::MIX, 100.0)]);
    let out = run_with(&mut p, |_| 0.5, None, &[500], 3000, 256, false);
    assert!(out[700] < 0.1, "a live note ducks while stopped");
}

/// RMS of the last `len` samples of a sine through the Pump at frequency `f`, gain held ducked.
fn tone_level(kv: &[(usize, f32)], f: f32) -> f32 {
    let mut p = make(kv);
    // MIDI notes every 1200 frames keep the Tight curve at its floor
    let notes: Vec<usize> = (0..40).map(|k| k * 1200).collect();
    let out = run_with(&mut p, |i| (i as f32 * f * std::f32::consts::TAU / SR).sin(), None, &notes, 48000, 256, true);
    (out[24000..].iter().map(|x| x * x).sum::<f32>() / 24000.0).sqrt()
}

#[test]
fn split_ducks_the_low_band_and_keeps_the_highs() {
    let base = [(idx::TRIG, 2.0), (idx::MIX, 100.0), (idx::CURVE, 6.0), (idx::SPLIT, 1.0), (idx::XOVER, 150.0)];
    let full = (0.5f32).sqrt();
    let low = tone_level(&[&base[..], &[(idx::LO, 100.0), (idx::HI, 0.0)]].concat(), 50.0);
    let high = tone_level(&[&base[..], &[(idx::LO, 100.0), (idx::HI, 0.0)]].concat(), 2000.0);
    assert!(low < full * 0.1, "50 Hz ducked: {low}");
    assert!((high / full - 1.0).abs() < 0.02, "2 kHz untouched: {high}");
    // High alone: the other way round
    let low = tone_level(&[&base[..], &[(idx::LO, 0.0), (idx::HI, 100.0)]].concat(), 50.0);
    let high = tone_level(&[&base[..], &[(idx::LO, 0.0), (idx::HI, 100.0)]].concat(), 2000.0);
    assert!((low / full - 1.0).abs() < 0.03 && high < full * 0.1, "{low} {high}");
    // both bands at 0 %: the bands sum flat (an all-pass), the level is the input's
    let flat = tone_level(&[&base[..], &[(idx::LO, 0.0), (idx::HI, 0.0)]].concat(), 150.0);
    assert!((flat / full - 1.0).abs() < 0.01, "flat at the crossover: {flat}");
}

#[test]
fn mix_zero_is_transparent_in_every_mode() {
    for trig in [0.0, 1.0, 2.0] {
        let mut p = make(&[(idx::TRIG, trig), (idx::MIX, 0.0)]);
        let k = kicks(&[1000]);
        let sine = |i: usize| (i as f32 * 0.05).sin() * 0.5;
        let out = run_with(&mut p, sine, Some(&k), &[2000], 30000, 256, true);
        assert!(out.iter().enumerate().all(|(i, x)| (x - sine(i)).abs() < 1e-6), "trigger {trig}");
    }
}

#[test]
fn switching_the_split_neither_clicks_nor_notches_at_the_crossover() {
    // a sine at the crossover through Split on and off at Mix 0: the level never dips (the band
    // path is phase-aligned when it crossfades), no step bigger than the sine's own
    for f in [150.0f32, 60.0, 400.0] {
        let sine = |i: usize| (i as f32 * f * std::f32::consts::TAU / SR).sin() * 0.5;
        let mut p = make(&[(idx::MIX, 0.0)]);
        let mut out = run_with(&mut p, sine, None, &[], 9600, 256, true);
        p.set_params(&params(&[(idx::MIX, 0.0), (idx::SPLIT, 1.0)]));
        out.extend(run_with(&mut p, sine, None, &[], 9600, 256, true));
        p.set_params(&params(&[(idx::MIX, 0.0)]));
        out.extend(run_with(&mut p, sine, None, &[], 9600, 256, true));
        let win = (SR / f * 2.0) as usize; // two periods
        let rms = |w: &[f32]| (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt();
        let floor = out[win..].chunks(win).map(rms).fold(f32::MAX, f32::min);
        // (the crossover gliding through the tone moves its phase: at most a dB or so, never a notch)
        assert!(floor > 0.5 / 2f32.sqrt() * 0.85, "{f} Hz: the level dips to {floor}");
        let natural = 0.5 * f * std::f32::consts::TAU / SR;
        let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
        assert!(step < natural * 1.6, "{f} Hz: largest step {step} vs {natural}");
        // and exactly the input again once Split is off and settled
        let n = out.len();
        assert!((n - 2000..n).all(|j| (out[j] - sine(j - 19200)).abs() < 1e-6), "{f} Hz: back to the plain input");
    }
}

#[test]
fn a_crossing_inside_the_hold_off_is_spent_not_saved() {
    // two hits 73 ms apart (past the 60 ms hold-off): two triggers
    let loud = |i: usize| if (1000..1600).contains(&i) || (4500..5000).contains(&i) { 0.8 } else { 0.0 };
    let mut p = make(&[(idx::TRIG, 1.0), (idx::MIX, 100.0)]);
    let _ = run_with(&mut p, |_| 0.5, Some(&loud), &[], 9000, 64, true);
    let mut m = [0.0; METERS];
    p.meters(&mut m);
    assert_eq!(m[4], 2.0, "two onsets, two triggers");
    let mut p = make(&[(idx::TRIG, 1.0), (idx::MIX, 100.0)]);
    let held = |i: usize| if (1000..1300).contains(&i) || i >= 1960 { 0.8 } else { 0.0 };
    let _ = run_with(&mut p, |_| 0.5, Some(&held), &[], 9000, 64, true);
    p.meters(&mut m);
    assert_eq!(m[4], 1.0, "the crossing at 1960 (inside the hold-off) is not fired later");
}

#[test]
fn a_note_list_from_a_block_it_did_not_run_is_dropped() {
    let mut p = make(&[(idx::TRIG, 2.0), (idx::MIX, 100.0), (idx::CURVE, 6.0)]);
    p.note_ons(&[100]);
    // that block never ran (bypassed, parked); the next block's list is empty
    p.note_ons(&[]);
    let out = run_with(&mut p, |_| 0.5, None, &[], 2000, 256, true);
    assert!(out.iter().all(|x| (x - 0.5).abs() < 1e-4), "no stale trigger");
}

#[test]
fn following_a_kick_keeps_it_running_through_silence() {
    assert!(make(&[(idx::TRIG, 1.0)]).tail_samples().is_none());
    assert!(make(&[(idx::TRIG, 2.0)]).tail_samples().is_none());
    assert!(make(&[(idx::TRIG, 0.0)]).tail_samples().is_some());
}
