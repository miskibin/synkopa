//! Pump's Audio and MIDI triggers through the real routing: keyed to the Drums insert, the bass
//! ducks after the drum hits (Audio: their sound; MIDI: the notes of the channels routed to
//! Drums), in a stem render and live, single- and multi-threaded, with the drums heard nowhere
//! (FL's ghost kick).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::{Engine, NoPlugins, Op, Rt};

const SR: u32 = 48000;

fn insert_id(p: &Project, name: &str) -> Id {
    p.inserts.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("no insert {name}")).id
}

/// Pump on the bass: Classic, 1/4, full depth, `trig` 1 = Audio, 2 = MIDI, keyed to `key`.
fn pump(id: Id, trig: f64, key: Option<Id>, bpm: f64) -> Fx {
    let mut f = new_fx(id, FxKind::Pump, bpm);
    for (k, v) in [("curve", 2.0), ("len", 1.0), ("mix", 100.0), ("trig", trig), ("thr", -30.0)] {
        f.params.insert(k.into(), v);
    }
    f.key = key;
    f
}

/// Mean energy (dB) of the interleaved stereo `x` over the frames whose beat (at `bpm`) has a
/// fractional part in `[a, b)`, over the first `beats` beats.
fn window_db(x: &[f32], bpm: f64, beats: f64, a: f64, b: f64) -> f32 {
    let spb = 60.0 / bpm * SR as f64;
    let (mut e, mut n) = (0f64, 0usize);
    for (i, c) in x.chunks(2).enumerate() {
        let beat = i as f64 / spb;
        if beat >= beats {
            break;
        }
        let f = beat.fract();
        if f >= a && f < b {
            let m = 0.5 * (c[0] + c[1]) as f64;
            e += m * m;
            n += 1;
        }
    }
    10.0 * (e / n.max(1) as f64).max(1e-20).log10() as f32
}

/// The bass's loss just after the beat (where the sketch's drums hit) and at the end of it.
fn ducking(dry: &[f32], wet: &[f32], bpm: f64) -> (f32, f32) {
    let hit = (0.02, 0.08);
    let on = window_db(wet, bpm, 8.0, hit.0, hit.1) - window_db(dry, bpm, 8.0, hit.0, hit.1);
    let off = window_db(wet, bpm, 8.0, 0.85, 1.0) - window_db(dry, bpm, 8.0, 0.85, 1.0);
    (on, off)
}

#[test]
fn audio_and_midi_triggers_duck_the_bass_after_the_drums_in_a_stem() {
    let p = wave_engine::demo::sketch_project();
    let (drums, bass, bpm) = (insert_id(&p, "Drums"), insert_id(&p, "Bass"), p.bpm);
    let e = Engine::new(p, Arc::new(NoPlugins));
    let cancel = AtomicBool::new(false);
    let dry = e.render_stem(bass, 0.0, 8.0, 0.0, SR, &cancel).unwrap();
    for trig in [1.0, 2.0] {
        e.apply(&[Op::PutFx { insert_id: bass, fx: pump(7100, trig, Some(drums), bpm), index: None }], false, None).unwrap();
        let wet = e.render_stem(bass, 0.0, 8.0, 0.0, SR, &cancel).unwrap();
        let (on, off) = ducking(&dry, &wet, bpm);
        assert!(on < -10.0, "trigger {trig}: ducks after the hits: {on:.1} dB");
        assert!(off > -3.0, "trigger {trig}: back before the next beat: {off:.1} dB");
        e.apply(&[Op::RemoveFx { fx_id: 7100 }], false, None).unwrap();
    }
}

fn run(rt: &mut Rt, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
    let mut out = Vec::with_capacity(blocks * 512);
    for _ in 0..blocks {
        rt.process(&mut l, &mut r, None);
        for i in 0..256 {
            out.push(l[i]);
            out.push(r[i]);
        }
    }
    out
}

#[test]
fn a_ghost_kick_triggers_live_by_audio_and_by_midi() {
    for workers in [1, 4] {
        for trig in [1.0, 2.0] {
            let mut p = wave_engine::demo::sketch_project();
            let (drums, bass, bpm) = (insert_id(&p, "Drums"), insert_id(&p, "Bass"), p.bpm);
            for m in p.inserts.iter_mut() {
                if m.id == drums {
                    m.master = false;
                }
                if m.id == 0 {
                    m.fx.clear();
                }
            }
            let e = Engine::new(p, Arc::new(NoPlugins));
            e.set_render_workers(workers);
            let mut rt = e.create_rt(SR as f32, 256);
            let blocks = (8.0 * 60.0 / bpm * SR as f64 / 256.0) as usize;
            let take = |rt: &mut Rt| {
                run(rt, 10);
                let _ = e.stop();
                run(rt, 10);
                e.play(0.0);
                run(rt, blocks)
            };
            let dry = take(&mut rt);
            e.apply(&[Op::PutFx { insert_id: bass, fx: pump(7200, trig, Some(drums), bpm), index: None }], false, None).unwrap();
            let wet = take(&mut rt);
            let (on, off) = ducking(&dry, &wet, bpm);
            assert!(on < -10.0, "{workers} workers, trigger {trig}: the ghost kick ducks the bass: {on:.1} dB");
            assert!(off > -3.0, "{workers} workers, trigger {trig}: back between hits: {off:.1} dB");
        }
    }
}
