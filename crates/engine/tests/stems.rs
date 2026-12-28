//! Stem export: one render per mixer insert, lined up with the mix (`Engine::stem_inserts`, `render_stem`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48_000;
/// A cancel flag nobody sets.
fn go() -> AtomicBool {
    AtomicBool::new(false)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The demo song with a plain master (no effects, fader at 0 dB), so the stems add up to the mix.
fn plain_master() -> Project {
    let mut p = Project::sketch();
    p.inserts[0].fx.clear();
    p
}

fn engine(p: Project) -> Arc<Engine> {
    Engine::new(p, Arc::new(NoPlugins))
}

fn stem(e: &Engine, insert: Id) -> Vec<f32> {
    e.render_stem(insert, 0.0, 8.0, 0.5, SR, &go()).unwrap()
}

#[test]
fn the_stems_add_up_to_the_mix_and_have_the_same_length() {
    let e = engine(plain_master());
    let ids: Vec<Id> = Engine::stem_inserts(&e.project()).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, vec![1, 2, 3], "Drums, Hats and Bass have clips; the other inserts are empty");
    // 16 beats: the hats only come in at beat 8
    let mix = e.render(0.0, 16.0, 0.5, SR).unwrap();
    let mut sum = vec![0f32; mix.len()];
    for id in ids {
        let s = e.render_stem(id, 0.0, 16.0, 0.5, SR, &go()).unwrap();
        assert_eq!(s.len(), mix.len(), "insert {id}: every stem is as long as the mix");
        assert!(rms(&s) > 1e-3, "insert {id} has sound");
        for (a, b) in sum.iter_mut().zip(&s) {
            *a += b;
        }
    }
    let worst = sum.iter().zip(&mix).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-4, "stems and mix differ by {worst}");
}

#[test]
fn each_stem_holds_only_its_own_insert() {
    let e = engine(plain_master());
    let drums = stem(&e, 1);
    let bass = stem(&e, 3);
    // the bass line starts on beat 0 like the kick; the hats (insert 2) only come in at beat 8, so
    // the first 8 beats of the hats stem are silent while the other two are not
    let hats = stem(&e, 2);
    assert!(rms(&hats) < 1e-5, "hats start at beat 8, outside this range");
    assert!(rms(&drums) > 1e-3 && rms(&bass) > 1e-3);
    let both: f32 = drums.iter().zip(&bass).map(|(a, b)| (a - b).abs()).sum();
    assert!(both > 1.0, "drums and bass are different signals");
}

#[test]
fn stems_skip_the_master_chain_and_fader() {
    let loud = engine(Project::sketch()); // master limiter at its default
    let mut quiet = Project::sketch();
    quiet.inserts[0].vol = 0.3; // master fader well below 0 dB
    let quiet = engine(quiet);
    let plain = engine(plain_master());
    let a = stem(&loud, 1);
    let b = stem(&quiet, 1);
    let c = stem(&plain, 1);
    for (name, x) in [("limiter", &a), ("fader", &b)] {
        let worst = x.iter().zip(&c).map(|(p, q)| (p - q).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-6, "the master's {name} leaked into a stem ({worst})");
    }
    // while the mix does hear the master fader
    let mix = quiet.render(0.0, 8.0, 0.0, SR).unwrap();
    let ref_mix = plain.render(0.0, 8.0, 0.0, SR).unwrap();
    assert!(rms(&mix) < rms(&ref_mix) * 0.6);
}

#[test]
fn muted_and_unused_inserts_get_no_stem() {
    let mut p = Project::sketch();
    assert_eq!(Engine::stem_inserts(&p).iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["Drums", "Hats", "Bass"]);
    p.inserts[2].muted = true; // Hats insert
    p.tracks[2].muted = true; // Bass track
    let names: Vec<String> = Engine::stem_inserts(&p).into_iter().map(|x| x.1).collect();
    assert_eq!(names, ["Drums"]);
    for t in p.tracks.iter_mut() {
        t.muted = true;
    }
    assert!(Engine::stem_inserts(&p).is_empty());
    // a muted track is silent in a stem too, if the insert is asked for directly
    let e = engine(p);
    assert!(rms(&stem(&e, 1)) < 1e-5);
}

#[test]
fn solo_does_not_silence_the_other_stems_but_mute_still_does() {
    let mut p = plain_master();
    p.inserts[3].solo = true; // solo on Bass
    p.tracks[0].solo = true; // and on the Drums track
    let e = engine(p);
    assert!(rms(&stem(&e, 1)) > 1e-3, "drums stem plays although another insert is soloed");
    assert!(rms(&stem(&e, 3)) > 1e-3);
    // the normal export still follows solo
    let mix = e.render(0.0, 8.0, 0.0, SR).unwrap();
    let all = engine(plain_master()).render(0.0, 8.0, 0.0, SR).unwrap();
    assert!(rms(&mix) < rms(&all), "the mix honours solo");
}

#[test]
fn a_cancelled_stem_render_stops_with_the_cancel_error() {
    let e = engine(plain_master());
    let cancel = AtomicBool::new(true);
    let err = e.render_stem(1, 0.0, 8.0, 0.0, SR, &cancel).unwrap_err();
    assert!(matches!(err, EngineError::Cancelled));
    assert!(e.render_stem(1, 4.0, 4.0, 0.0, SR, &go()).is_err(), "an empty range is refused");
}

#[test]
fn a_range_and_tail_apply_to_stems_like_to_the_mix() {
    let e = engine(plain_master());
    let s = e.render_stem(1, 0.0, 4.0, 1.0, SR, &go()).unwrap();
    assert_eq!(s.len(), e.render(0.0, 4.0, 1.0, SR).unwrap().len());
}

#[test]
fn with_routing_a_bus_stem_carries_its_sources_and_a_source_stem_its_own_output() {
    // everything into one bus (a new insert), nothing straight to the master
    let mut p = plain_master();
    let bus = 9000;
    let mut b = p.inserts[1].clone();
    (b.id, b.name, b.fx, b.muted, b.solo) = (bus, "Bus".into(), vec![], false, false);
    for m in p.inserts.iter_mut().skip(1) {
        m.sends = vec![model::InsertSend { to: bus, gain: 1.0 }];
        m.master = false;
    }
    p.inserts.push(b);
    let e = engine(p);
    let ids: Vec<Id> = Engine::stem_inserts(&e.project()).iter().map(|s| s.0).collect();
    assert!(ids.contains(&bus), "the bus has a stem though nothing plays on it directly: {ids:?}");
    let mix = e.render(0.0, 8.0, 0.5, SR).unwrap();
    let bus_stem = stem(&e, bus);
    assert!((rms(&bus_stem) / rms(&mix) - 1.0).abs() < 0.01, "the bus carries the whole mix: {} vs {}", rms(&bus_stem), rms(&mix));
    let src = ids.iter().copied().find(|&i| i != bus).unwrap();
    assert!(rms(&stem(&e, src)) > 1e-4, "a source routed only into the bus still has its own stem");
}

#[test]
fn direct_instrument_and_recording_do_not_leak_into_unused_starter_drums() {
    // Use the sketch's bundled samples so the test needs neither a keys download nor a microphone.
    let mut p = plain_master();
    for (i, c) in p.channels.iter_mut().take(4).enumerate() {
        c.insert = Some(i as Id + 1);
        p.inserts[i + 1].name = c.name.clone();
    }
    p.channels[4].name = "Piano".into();
    p.tracks[2].insert = 0;
    p.tracks[5].insert = 0;
    let mut vocal = p.clips[0].clone();
    vocal.kind = ClipKind::Audio;
    vocal.source = p.sources[0].id;
    vocal.track = 5;
    p.clips = vec![p.clips[3].clone(), vocal];
    let e = engine(p);
    let jobs = Engine::stem_inserts(&e.project());
    assert_eq!(jobs.iter().map(|j| j.1.as_str()).collect::<Vec<_>>(), ["Piano", "Vocal"]);
    assert!(rms(&stem(&e, 1)) < 1e-6);
    let piano = stem(&e, jobs[0].0);
    let vocal = stem(&e, jobs[1].0);
    assert!(rms(&piano) > 1e-4 && rms(&vocal) > 1e-4);
    // an export renders every stem from the project as it was, whatever is edited meanwhile
    let snap = e.freeze_for_export().unwrap();
    let mut p = e.project();
    let (mut ins, mut ch, mut lane) = (p.inserts[1].clone(), p.channels[0].clone(), p.tracks[0].clone());
    (ins.id, ch.id, lane.id) = (p.alloc_id(), p.alloc_id(), p.alloc_id());
    e.apply(&[Op::PutInsert { insert: ins }, Op::PutChannel { channel: ch, index: Some(0) }, Op::PutTrack { track: lane }], false, None)
        .unwrap();
    e.apply(&[Op::RemoveChannel { id: snap.project.channels[4].id }], false, None).unwrap();
    // two lanes trade places: the slots keep their ids, the recording moves
    let (mut a, mut b) = (e.project().tracks[5].clone(), e.project().tracks[4].clone());
    std::mem::swap(&mut a.id, &mut b.id);
    e.apply(&[Op::PutTrack { track: a }, Op::PutTrack { track: b }], false, None).unwrap();
    let frozen = |id| e.render_bounce_frozen(&snap, id, None, 0.0, 8.0, RenderTail::Seconds(0.5), SR, &go(), &mut |_| {}).map(|r| r.0);
    assert_eq!(frozen(Some(jobs[0].0)).unwrap(), piano);
    assert_eq!(frozen(Some(jobs[1].0)).unwrap(), vocal);
    let mix = frozen(None).unwrap();
    e.new_project(plain_master()).unwrap();
    assert!(frozen(None).is_err(), "another project was opened: the export stops");
    assert!(mix.iter().zip(piano).zip(vocal).all(|((&m, a), b)| (m - a - b).abs() < 1e-4));
}
