//! Automation of latency-affecting parameters (a look-ahead, the saturator's oversampling,
//! the vocoder's engine): the sweep re-plans the delay compensation the way a hosted
//! plugin's latency report does, the mix stays aligned, and nothing re-plans inside one
//! quantized class step.

use std::path::Path;
use std::sync::Arc;

use wave_engine::catalog::{new_fx, params};
use wave_engine::sources::Audio;
use wave_engine::*;

const SR: u32 = 48000;
const BLOCK: usize = 256;

/// Norm (0..1 over the parameter's own range) of a parameter value, as the envelope drives it.
fn norm(kind: FxKind, param: &str, v: f64) -> f32 {
    let d = params(kind).iter().find(|d| d.id == param).unwrap();
    ((v - d.min) / (d.max - d.min)) as f32
}

/// A limiter with a 1 ms look-ahead (the shortest class).
fn limiter(id: Id, look_ms: f64, bpm: f64) -> Fx {
    let mut f = new_fx(id, FxKind::Limit, bpm);
    f.params.insert("look".into(), look_ms);
    f
}

fn add_fx(p: &mut Project, track: usize, fx: Fx) {
    let ins = p.tracks[track].insert;
    p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.push(fx);
}

fn frames(beats: f64, bpm: f64) -> usize {
    (beats * 60.0 / bpm * SR as f64).round() as usize
}

/// Two tracks playing the same burst, track `wet`'s insert carrying `fx`: delay compensation
/// has to line the two copies up in the mix.
fn two_paths(fx: Fx, wet: usize) -> Project {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    add_fx(&mut p, wet, fx);
    p
}

/// A short loud burst as a clip on `track` at `beat`.
fn burst(e: &Engine, track: u32, beat: f64, tag: &str) {
    let dir = std::env::temp_dir().join(format!("wave-lata-wav-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join(format!("burst{track}.wav"));
    let mut x = vec![0.9f32; 200];
    x.extend(std::iter::repeat_n(0.0, 2000));
    wave_engine::sources::write_wav(&wav, &x, SR).unwrap();
    e.import_audio(&[wav], Some((track, beat))).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sustained stereo sine clip on `track` for continuity tests across mid-stream rebuilds.
fn tone_clip(e: &Engine, track: u32, beat: f64, secs: f32, tag: &str) {
    let dir = std::env::temp_dir().join(format!("wave-lata-tone-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join(format!("tone{track}.wav"));
    let n = (SR as f32 * secs) as usize;
    let x: Vec<f32> = (0..n).map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / SR as f32).sin() * 0.5).collect();
    wave_engine::sources::write_wav(&wav, &x, SR).unwrap();
    e.import_audio(&[wav], Some((track, beat))).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

fn onsets(x: &[f32], th: f32) -> Vec<usize> {
    onsets_from(x, th, 0)
}

/// Same, scanning from `from` (a saturator's DC blocker dips inside a rectangular burst).
fn onsets_from(x: &[f32], th: f32, from: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut armed = true;
    for (i, v) in x.iter().enumerate().skip(from) {
        if armed && v.abs() > th {
            out.push(i);
            armed = false;
        } else if !armed && v.abs() < th * 0.3 {
            armed = true;
        }
    }
    out
}

/// Step automation of `param`: `from` until `at_beats`, then `to`.
fn step(id: Id, fx_id: Id, kind: FxKind, param: &str, from: f64, to: f64, at_beats: f64) -> (Automation, Clip) {
    let a = Automation {
        id,
        name: "look".into(),
        color: "#e0a44a".into(),
        target: AutoTarget::Fx { fx_id, param: param.into() },
        points: vec![
            AutoPoint::at(0.0, norm(kind, param, from)),
            AutoPoint::at(at_beats - 0.01, norm(kind, param, from)),
            AutoPoint::at(at_beats, norm(kind, param, to)),
            AutoPoint::at(16.0, norm(kind, param, to)),
        ],
    };
    let c = Clip {
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        id: id + 1,
        track: 7,
        start: 0.0,
        len: 16.0,
        offset: 0.0,
        kind: ClipKind::Auto,
        source: id,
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
    };
    (a, c)
}

/// The playback latency the mix is planned for at project values (the manual baseline).
fn pdc(p: &Project) -> usize {
    wave_engine::engine::playback_latency(p, SR as f32)
}

#[test]
fn an_automated_look_ahead_stays_aligned_like_a_manual_change() {
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    burst(&e, 0, 1.0, "sweep");
    burst(&e, 1, 1.0, "sweep");
    burst(&e, 0, 4.0, "sweep");
    burst(&e, 1, 4.0, "sweep");
    let out = e.render(0.0, 6.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();

    // the manual baseline: what the knob gives at each value (static renders, both bursts)
    let mut p1 = two_paths(limiter(7000, 1.0, bpm), 0);
    p1.automations.clear();
    p1.clips.retain(|c| c.kind != ClipKind::Auto);
    let e1 = Engine::new(p1.clone(), Arc::new(NoPlugins));
    burst(&e1, 0, 1.0, "man");
    burst(&e1, 1, 1.0, "man");
    burst(&e1, 0, 4.0, "man");
    burst(&e1, 1, 4.0, "man");
    let man1 = e1.render(0.0, 6.0, 0.0, SR).unwrap();
    let mut p5 = p1.clone();
    *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
    let pdc5 = pdc(&p5);
    let e5 = Engine::new(p5, Arc::new(NoPlugins));
    burst(&e5, 0, 1.0, "man5");
    burst(&e5, 1, 1.0, "man5");
    burst(&e5, 0, 4.0, "man5");
    burst(&e5, 1, 4.0, "man5");
    let man5 = e5.render(0.0, 6.0, 0.0, SR).unwrap();

    let pdc1 = pdc(&p1);
    assert!(pdc5 > pdc1, "the classes must differ: {} vs {pdc1}", pdc5);

    // the file stays on the grid: each re-plan's refill gap is silence and the render drops
    // it, so every onset lands where the grid puts it — no growth carried into the file
    let first = onsets(&left, 0.3);
    assert_eq!(first.len(), 2, "two bursts expected, got {first:?}");
    assert!(first[0].abs_diff(frames(1.0, bpm)) <= 1, "early onset at {}, want {}", first[0], frames(1.0, bpm));
    assert!(
        first[1].abs_diff(frames(4.0, bpm)) <= 1,
        "late onset at {}, want {} (a re-plan's gap reached the file)",
        first[1],
        frames(4.0, bpm)
    );

    // and every era lands exactly where the manual change of the same value puts it: the
    // static 1 ms render is trimmed by pdc1 like the sweep's front, the static 5 ms render
    // by pdc5 — and the sweep's late era carries none of the growth
    let man1o = onsets(&man1.chunks(2).map(|f| f[0]).collect::<Vec<_>>(), 0.3);
    let man5o = onsets(&man5.chunks(2).map(|f| f[0]).collect::<Vec<_>>(), 0.3);
    assert_eq!(man1o.len(), 2, "two bursts in the manual 1 ms render");
    assert_eq!(man5o.len(), 2, "two bursts in the manual 5 ms render");
    assert_eq!(first[0], man1o[0], "the automated 1 ms era differs from the manual 1 ms render");
    assert_eq!(first[1], man5o[1], "the automated 5 ms era differs from the manual 5 ms render");

    // both copies line up: the summed peak reaches what two aligned bursts give
    let at1 = frames(1.0, bpm);
    let peak: f32 = left[at1..at1 + 150].iter().fold(0.0, |a, b| a.max(b.abs()));
    assert!(peak > 1.2, "the two paths do not line up in the 1 ms era (peak {peak})");
    let at2 = frames(4.0, bpm);
    let peak: f32 = left[at2..at2 + 150].iter().fold(0.0, |a, b| a.max(b.abs()));
    assert!(peak > 1.2, "the two paths do not line up in the 5 ms era (peak {peak})");
}

#[test]
fn a_wiggle_inside_one_class_step_never_moves_the_mix() {
    let bpm = 120.0;
    // 1.0 → 1.3 ms stays inside the 1 ms class: no re-plan, the mix never shifts
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 1.3, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    for b in [1.0, 3.0, 5.0] {
        burst(&e, 0, b, "wig");
        burst(&e, 1, b, "wig");
    }
    let out = e.render(0.0, 6.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    let got = onsets(&left, 0.3);
    assert_eq!(got.len(), 3, "three bursts expected, got {got:?}");
    for (k, b) in [1.0, 3.0, 5.0].into_iter().enumerate() {
        assert!(got[k].abs_diff(frames(b, bpm)) <= 1, "burst {k} at {}, want {} (a within-step wiggle re-planned)", got[k], frames(b, bpm));
    }
}

#[test]
fn a_bypassed_limiter_sweeps_without_a_replan_and_unbypassing_plans_once() {
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 5.0, bpm), 0);
    let ins = p.tracks[0].insert;
    p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.last_mut().unwrap().bypass = true;
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let e = Arc::new(Engine::new(p.clone(), Arc::new(NoPlugins)));
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut replans = 0;
    for _ in 0..(8 * SR as usize / BLOCK) {
        rt.process(&mut l, &mut r, None);
        if e.refresh_plugin_latency() {
            replans += 1;
        }
    }
    let _ = e.stop();
    assert_eq!(replans, 0, "a bypassed effect delays nothing: its sweep must not re-plan");
    assert_eq!(e.playback_latency(), 0);

    // un-bypassing is a project change: the compensation plans once, for the project's values
    let mut f = e.project().find_fx(7000).unwrap().1.clone();
    f.bypass = false;
    e.apply(&[Op::PutFx { insert_id: ins, fx: f, index: None }], false, None).unwrap();
    let mut pu = p.clone();
    pu.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.last_mut().unwrap().bypass = false;
    assert_eq!(e.playback_latency(), pdc(&pu));
}

#[test]
fn the_engine_follows_a_live_sweep_once_per_class_step() {
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let e = Arc::new(Engine::new(p.clone(), Arc::new(NoPlugins)));
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut replans = 0;
    let blocks = 6 * SR as usize / BLOCK;
    for _ in 0..blocks {
        rt.process(&mut l, &mut r, None);
        if e.refresh_plugin_latency() {
            replans += 1;
        }
    }
    let _ = e.stop();
    // four classes (1..5 ms): each reports once, the engine coalesces per poll — bounded,
    // never one per block
    assert!((1..=4).contains(&replans), "{replans} re-plans for a 4-step sweep");
    let mut p5 = p.clone();
    *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
    assert_eq!(e.playback_latency(), pdc(&p5), "the compensation followed the sweep to the 5 ms class");

    // and the override lives only while something drives the parameter: take the automation
    // away (its record and its clip) — the mix plans the project's values again at once
    e.apply(&[Op::RemoveAutomation { id: 9300 }, Op::RemoveClips { ids: vec![9301] }], false, None).unwrap();
    assert_eq!(e.playback_latency(), pdc(&p), "the report outlived its automation");
}

#[test]
fn an_automated_oversampling_flip_moves_the_compensation_too() {
    let bpm = 120.0;
    let mut p = two_paths(new_fx(7000, FxKind::Sat, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Sat, "hq", 0.0, 1.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    burst(&e, 0, 1.0, "hq");
    burst(&e, 1, 1.0, "hq");
    burst(&e, 0, 4.0, "hq");
    burst(&e, 1, 4.0, "hq");
    let out = e.render(0.0, 6.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();

    let mut p1 = p.clone();
    p1.automations.clear();
    p1.clips.retain(|c| c.kind != ClipKind::Auto);
    let pdc0 = pdc(&p1);
    *p1.inserts.iter_mut().find(|m| m.id == p1.tracks[0].insert).unwrap().fx.last_mut().unwrap().params.get_mut("hq").unwrap() = 1.0;
    let pdc1 = pdc(&p1);
    assert!(pdc1 > pdc0, "4× oversampling adds latency: {} vs {pdc0}", pdc1);

    // one onset per era: the saturator's DC blocker dips inside a rectangular burst, so a
    // whole-signal onset scan would re-arm mid-burst
    let early = onsets(&left, 0.3);
    assert!(!early.is_empty(), "nothing came out");
    assert!(early[0].abs_diff(frames(1.0, bpm)) <= 1, "early onset at {}, want {}", early[0], frames(1.0, bpm));
    let late = onsets_from(&left, 0.3, frames(3.0, bpm));
    assert!(!late.is_empty(), "no burst after the hq flip");
    // the flip's growth gap is silence the render drops: the burst stays on the grid
    assert!(
        late[0].abs_diff(frames(4.0, bpm)) <= 1,
        "late onset at {}, want {} (the hq flip's gap reached the file)",
        late[0],
        frames(4.0, bpm)
    );
}

#[test]
fn a_swept_look_ahead_does_not_shift_a_running_take() {
    // a take's alignment assumes the latency at its start: the sweep (and its re-plan) is
    // held back while the take records, and the take lands where the singer sang. The hit
    // follows the rendered playback: a backing burst is the singer's cue, the hit fires one
    // block after the cue is AUDIBLE in the output (a fixed, deterministic reaction), and
    // the latency is checked while the take runs, not only after it.
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    for t in p.tracks.iter_mut() {
        t.arm = false;
    }
    p.tracks[0].arm = true;
    let bpm = p.bpm;
    add_fx(&mut p, 1, limiter(7000, 1.0, bpm));
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let dir = std::env::temp_dir().join(format!("wave-lata-take-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::new(p, Arc::new(NoPlugins));
    // the backing the singer sings to (one beat into the take, through the watched limiter)
    burst(&e, 1, 3.0, "take");
    e.save(&dir.join("song.wave")).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.set_transport(None, Some(false), Some(true), None);
    e.play(2.0);
    let pdc0 = pdc(&e.project());
    let total = frames(4.0, bpm);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut at = 0usize;
    let mut fed = 0usize;
    let mut hit: Option<usize> = None;
    let mut cue_seen = false;
    while fed < total {
        let n = BLOCK.min(total - fed);
        let inp: Vec<f32> = (0..n).map(|i| if hit == Some(at + i) { 0.9 } else { 0.0 }).collect();
        rt.process(&mut l[..n], &mut r[..n], Some((&inp[..], &inp[..])));
        // the singer sings when they hear the backing: find its audible onset in the
        // rendered output (it carries whatever latency the mix has right then), react one
        // block later — the sweep crossed at beat 2.5, before this cue at beat 3.0
        if !cue_seen {
            for (i, v) in l[..n].iter().enumerate() {
                if v.abs() > 0.3 {
                    cue_seen = true;
                    hit = Some(at + i + BLOCK);
                    break;
                }
            }
        }
        // the sweep crossed classes under the take — and stays there: the take's alignment
        // assumes its start latency, so the DSP value itself holds (no report, no deferred
        // rebuild waiting to land on the next mixer change). Checked during the take.
        let _ = e.refresh_plugin_latency();
        assert_eq!(e.playback_latency(), pdc0, "a take holds its start class: the sweep must not re-plan under it");
        at += n;
        fed += n;
    }
    assert!(cue_seen, "the backing cue never became audible");
    let _ = e.stop();
    drop(rt);
    assert_eq!(e.playback_latency(), pdc0, "the class held through the whole take");
    let p = e.project();
    let clip = p.clips.iter().find(|c| c.kind == ClipKind::Audio && c.track == 0).expect("a take");
    let s = p.sources.iter().find(|s| s.id == clip.source).expect("take source");
    let audio = Audio::load(Path::new(&s.path)).unwrap();
    let body: Vec<f32> = audio.content().chunks(2).map(|f| f[0]).collect();
    let got = body.iter().position(|x| x.abs() > 0.5).expect("the hit was recorded");
    // the singer heard the cue one playback latency late and reacted one block later: the
    // take's skip (the latency at its start) places the hit a block past the sung beat
    assert_eq!(
        got,
        frames(1.0, bpm) + BLOCK,
        "the take's hit sits {} frames off where the singer sang it",
        got as i64 - (frames(1.0, bpm) + BLOCK) as i64
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn removing_the_automation_re_plans_the_mix_before_the_next_take() {
    // the prune that drops a reported class must count as a mixer change: a take that
    // starts after the removal aligns to the (now catalog) compensation — a graph left at
    // the automated class would record every hit late by exactly the difference
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    for t in p.tracks.iter_mut() {
        t.arm = false;
    }
    p.tracks[0].arm = true;
    let dir = std::env::temp_dir().join(format!("wave-lata-prune-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Arc::new(Engine::new(p.clone(), Arc::new(NoPlugins)));
    e.save(&dir.join("song.wave")).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    for _ in 0..(5 * SR as usize / BLOCK) {
        rt.process(&mut l, &mut r, None);
        let _ = e.refresh_plugin_latency();
    }
    let _ = e.stop();
    let mut p5 = p.clone();
    *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
    assert_eq!(e.playback_latency(), pdc(&p5), "the sweep settled at the 5 ms class");
    e.apply(&[Op::RemoveAutomation { id: 9300 }, Op::RemoveClips { ids: vec![9301] }], false, None).unwrap();
    for _ in 0..8 {
        rt.process(&mut l, &mut r, None); // the rebuild lands with the next blocks
    }
    assert_eq!(e.playback_latency(), pdc(&p), "the class outlived its automation");
    // a take that starts now: the hit lands where the singer sang it
    e.set_transport(None, Some(false), Some(true), None);
    e.play(2.0);
    let hit = frames(1.0, bpm) + pdc(&e.project());
    let total = frames(4.0, bpm);
    let mut at = 0usize;
    let mut fed = 0usize;
    while fed < total {
        let n = BLOCK.min(total - fed);
        let inp: Vec<f32> = (0..n).map(|i| if at + i == hit { 0.9 } else { 0.0 }).collect();
        rt.process(&mut l[..n], &mut r[..n], Some((&inp[..], &inp[..])));
        at += n;
        fed += n;
    }
    let _ = e.stop();
    drop(rt);
    let pr = e.project();
    let clip = pr.clips.iter().find(|c| c.kind == ClipKind::Audio).expect("a take");
    let s = pr.sources.iter().find(|s| s.id == clip.source).expect("take source");
    let audio = Audio::load(Path::new(&s.path)).unwrap();
    let body: Vec<f32> = audio.content().chunks(2).map(|f| f[0]).collect();
    let got = body.iter().position(|x| x.abs() > 0.5).expect("the hit was recorded");
    assert_eq!(got, frames(1.0, bpm), "the take after the prune sits {} frames off", got as i64 - frames(1.0, bpm) as i64);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_render_plans_the_class_the_automation_settles_at() {
    // the project holds a 5 ms look-ahead, the automation pins it at 1 ms from the start:
    // the file trims (and lands) exactly like the static 1 ms render — trimming the static
    // 5 ms compensation off a 1 ms-delayed mix drops song audio and lands the rest early
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 5.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 1.0, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    burst(&e, 0, 1.0, "settle");
    burst(&e, 1, 1.0, "settle");
    burst(&e, 0, 4.0, "settle");
    burst(&e, 1, 4.0, "settle");
    let out = e.render(0.0, 6.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();

    // sanity: the static project really plans another class than the settled one
    let mut p1 = p.clone();
    p1.automations.clear();
    p1.clips.retain(|c| c.kind != ClipKind::Auto);
    *p1.inserts.iter_mut().find(|m| m.id == p1.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 1.0, bpm);
    assert_ne!(pdc(&p), pdc(&p1), "the static and settled classes must differ for this test to bite");

    // the settled render must equal the static 1 ms render of the same song, sample for
    // sample: the same DSP value from the first block, the same compensation and trim
    let e1 = Engine::new(p1, Arc::new(NoPlugins));
    burst(&e1, 0, 1.0, "settman");
    burst(&e1, 1, 1.0, "settman");
    burst(&e1, 0, 4.0, "settman");
    burst(&e1, 1, 4.0, "settman");
    let man1 = e1.render(0.0, 6.0, 0.0, SR).unwrap();
    let man1l: Vec<f32> = man1.chunks(2).map(|f| f[0]).collect();
    assert_eq!(left, man1l, "the settled render differs from the static 1 ms render ({} vs {} frames)", left.len(), man1l.len());

    let got = onsets(&left, 0.3);
    assert_eq!(got.len(), 2, "two bursts expected, got {got:?}");
    assert!(
        got[0].abs_diff(frames(1.0, bpm)) <= 1,
        "early onset at {}, want {} (the front trim planned the static class)",
        got[0],
        frames(1.0, bpm)
    );
    assert!(
        got[1].abs_diff(frames(4.0, bpm)) <= 1,
        "late onset at {}, want {} (a settled re-plan shifted the file)",
        got[1],
        frames(4.0, bpm)
    );
    // both copies line up at the settled class
    let at = frames(1.0, bpm);
    let peak: f32 = left[at..at + 150].iter().fold(0.0, |a, b| a.max(b.abs()));
    assert!(peak > 1.2, "the two paths do not line up at the settled class (peak {peak})");
}

#[test]
fn a_wrapped_bounce_stays_one_period_through_a_class_sweep() {
    // a wrapped bounce keeps exactly one period: its endpoint must not chase the sweep —
    // each up-crossing would add more frames than one loop advances, and a repeating
    // LIVE↔LONG sweep would grow the render past every bound. The period's tail past a
    // grown delay is cut instead.
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 1.0);
    // shorten the clip to the one-pass range so the sweep replays every loop
    let mut c = c;
    c.len = 4.0;
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    burst(&e, 0, 1.0, "wrap");
    burst(&e, 1, 1.0, "wrap");
    let period = frames(4.0, bpm);
    let out = e.render_bounce(None, None, 0.0, 4.0, RenderTail::Wrap, SR, &std::sync::atomic::AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(out.len(), period * 2, "a wrapped bounce keeps exactly one period (stereo), got {} frames", out.len() / 2);
}

#[test]
fn a_mix_zero_sweep_keeps_the_dry_path_aligned() {
    // at Mix 0 the slot's dry line IS the insert's whole content path: a class change
    // re-sizes it mid-stream and the carry must keep what it still holds (growth pads a
    // gap of the extra delay, shrink skips the removed delay) — the era positions and the
    // two-path peaks pin the dry side of both swaps, growth and shrink alike
    let bpm = 120.0;
    let mut f = limiter(7000, 1.0, bpm);
    f.mix = 0.0;
    let mut p = two_paths(f, 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 2.5);
    // back down again: 1 → 5 ms at 2.5, 5 → 1 ms at 4.5
    let mut a = a;
    a.points = vec![
        AutoPoint::at(0.0, norm(FxKind::Limit, "look", 1.0)),
        AutoPoint::at(2.49, norm(FxKind::Limit, "look", 1.0)),
        AutoPoint::at(2.5, norm(FxKind::Limit, "look", 5.0)),
        AutoPoint::at(4.49, norm(FxKind::Limit, "look", 5.0)),
        AutoPoint::at(4.5, norm(FxKind::Limit, "look", 1.0)),
        AutoPoint::at(16.0, norm(FxKind::Limit, "look", 1.0)),
    ];
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    for (t, b) in [(0u32, 1.0), (1, 1.0), (0, 4.0), (1, 4.0), (0, 5.5), (1, 5.5)] {
        burst(&e, t, b, "mix0");
    }
    let out = e.render(0.0, 7.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();

    let d = {
        let mut p5 = p.clone();
        p5.automations.clear();
        p5.clips.retain(|c| c.kind != ClipKind::Auto);
        *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
        let d5 = pdc(&p5);
        *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 1.0, bpm);
        d5 - pdc(&p5)
    };
    assert!(d > 0, "the classes must differ for this test to bite");

    // every era lands on the grid: the growth's refill gap is silence the render drops, the
    // shrink's hole is silence the render fills — and the dry path carries through both
    assert_eq!(out.len(), frames(7.0, bpm) * 2, "a round-trip sweep returns to the base render length");
    let got = onsets(&left, 0.3);
    assert_eq!(got.len(), 3, "three bursts expected, got {got:?}");
    assert!(got[0].abs_diff(frames(1.0, bpm)) <= 1, "first onset at {}, want {}", got[0], frames(1.0, bpm));
    assert!(
        got[1].abs_diff(frames(4.0, bpm)) <= 1,
        "growth-era onset at {}, want {} (the growth's gap reached the file)",
        got[1],
        frames(4.0, bpm)
    );
    assert!(
        got[2].abs_diff(frames(5.5, bpm)) <= 1,
        "shrink-era onset at {}, want {} (the shrink's hole or the dry line did not carry)",
        got[2],
        frames(5.5, bpm)
    );
    // and the dry path still lines up with the plain track at every era (no hole, no loss)
    for (b, at) in [(1.0, got[0]), (4.0, got[1]), (5.5, got[2])] {
        let peak: f32 = left[at..at + 150].iter().fold(0.0, |a, b| a.max(b.abs()));
        assert!(peak > 1.2, "the two paths do not line up at beat {b} (peak {peak})");
    }
}

#[test]
fn a_rebuild_while_automated_does_not_duck_saturator_or_wipe_rider_and_vocoder() {
    // When `Cmd::Graph` carries a processor whose latency parameter is held away from the
    // static project value by automation, it must NOT bounce `set_params` through the static
    // value before `apply_automation` restores it: Saturator would duck to silence (-60 dB),
    // Rider would call `go_dormant()` (wiping ~1.6 s of buffered audio), and Vocoder would
    // wipe its LPC output/state.
    let bpm = 120.0;

    // 1. Saturator: static hq = 0, automated to hq = 1 from beat 0
    {
        let mut p = two_paths(new_fx(7000, FxKind::Sat, bpm), 0);
        let (a, c) = step(9300, 7000, FxKind::Sat, "hq", 1.0, 1.0, 2.0);
        p.automations.push(a);
        p.clips.push(c);
        let e = Engine::new(p, Arc::new(NoPlugins));
        tone_clip(&e, 0, 0.0, 4.0, "sat-cont");
        let mut rt = e.create_rt(SR as f32, BLOCK);
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        // settle and let the initial hq = 1 report land and rebuild
        for _ in 0..80 {
            rt.process(&mut l, &mut r, None);
            let _ = e.refresh_plugin_latency();
        }
        // trigger an unrelated mixer rebuild while hq = 1 is automated
        let ins1 = e.project().tracks[1].insert;
        e.apply(&[Op::PutFx { insert_id: ins1, fx: new_fx(7100, FxKind::Eq, bpm), index: None }], false, None).unwrap();
        let mut min_block_peak = f32::INFINITY;
        for _ in 0..40 {
            rt.process(&mut l, &mut r, None);
            let pk = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            min_block_peak = min_block_peak.min(pk);
        }
        let _ = e.stop();
        assert!(min_block_peak > 0.15, "Saturator ducked on mixer rebuild while hq was automated (min block peak {min_block_peak})");
    }

    // 2. Rider: a manual look change to Long runs the ~1.6 s line (the leveler's controls
    // cannot be automated — their class steps are seconds — so this is the manual path a
    // rebuild must survive without go_dormant() wiping the buffered audio)
    {
        let p = two_paths(new_fx(7000, FxKind::Rider, bpm), 0);
        let e = Engine::new(p, Arc::new(NoPlugins));
        tone_clip(&e, 0, 0.0, 6.0, "rider-cont");
        let mut rt = e.create_rt(SR as f32, BLOCK);
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        for _ in 0..40 {
            rt.process(&mut l, &mut r, None);
            let _ = e.refresh_plugin_latency();
        }
        // the manual change: look 2 (Live) → 1 (Long) — a project edit, rebuilt live
        let ins0 = e.project().tracks[0].insert;
        let mut f = e.project().find_fx(7000).unwrap().1.clone();
        f.params.insert("look".to_string(), 1.0);
        e.apply(&[Op::PutFx { insert_id: ins0, fx: f, index: None }], false, None).unwrap();
        // run ~2.2 s so the 1.6 s Long look-ahead line is full and outputting audio
        for _ in 0..(22 * SR as usize / 10 / BLOCK) {
            rt.process(&mut l, &mut r, None);
            let _ = e.refresh_plugin_latency();
        }
        let before_pk = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(before_pk > 0.1, "Rider should be outputting before rebuild (peak {before_pk})");
        // trigger an unrelated mixer rebuild: Rider must NOT go_dormant() and drop to silence
        let ins1 = e.project().tracks[1].insert;
        e.apply(&[Op::PutFx { insert_id: ins1, fx: new_fx(7100, FxKind::Eq, bpm), index: None }], false, None).unwrap();
        let mut min_block_peak = f32::INFINITY;
        for _ in 0..40 {
            rt.process(&mut l, &mut r, None);
            let pk = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            min_block_peak = min_block_peak.min(pk);
        }
        let _ = e.stop();
        assert!(min_block_peak > 0.1, "Rider wiped its delay line on mixer rebuild (min block peak {min_block_peak})");
    }

    // 3. Vocoder: static engine = 0 (Filterbank), automated to engine = 1 (LPC)
    {
        let mut p = two_paths(new_fx(7000, FxKind::Vocoder, bpm), 0);
        let (a, c) = step(9300, 7000, FxKind::Vocoder, "engine", 1.0, 1.0, 2.0);
        p.automations.push(a);
        p.clips.push(c);
        let e = Engine::new(p, Arc::new(NoPlugins));
        tone_clip(&e, 0, 0.0, 4.0, "voc-cont");
        let mut rt = e.create_rt(SR as f32, BLOCK);
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        for _ in 0..80 {
            rt.process(&mut l, &mut r, None);
            let _ = e.refresh_plugin_latency();
        }
        let before_pk = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(before_pk > 0.02, "Vocoder LPC should be audible before rebuild (peak {before_pk})");
        let ins1 = e.project().tracks[1].insert;
        e.apply(&[Op::PutFx { insert_id: ins1, fx: new_fx(7100, FxKind::Eq, bpm), index: None }], false, None).unwrap();
        let mut min_block_peak = f32::INFINITY;
        for _ in 0..20 {
            rt.process(&mut l, &mut r, None);
            let pk = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            min_block_peak = min_block_peak.min(pk);
        }
        let _ = e.stop();
        assert!(min_block_peak > 0.01, "Vocoder LPC output wiped on mixer rebuild (min block peak {min_block_peak})");
    }
}

#[test]
fn a_cc_move_and_manual_look_edit_during_a_take_do_not_shift_dsp_latency() {
    // Neither a learned MIDI CC move nor a manual PutFx edit may shift DSP latency mid-take
    // while the take holds its start PDC: the backing cue keeps its start alignment, and
    // once the take ends the deferred change lands.
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    for t in p.tracks.iter_mut() {
        t.arm = false;
    }
    p.tracks[0].arm = true;
    let bpm = p.bpm;
    add_fx(&mut p, 1, limiter(7000, 1.0, bpm));
    let ins1 = p.tracks[1].insert;
    p.cc_maps.push(MidiMap {
        id: 8000,
        cc: 7,
        channel: None,
        control: CcControl::default(),
        target: AutoTarget::Fx { fx_id: 7000, param: "look".into() },
        min: 0.0,
        max: 1.0,
        enabled: true,
        curve: CcCurve::default(),
        time_ms: 0,
    });
    let dir = std::env::temp_dir().join(format!("wave-lata-cctake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::new(p, Arc::new(NoPlugins));
    burst(&e, 1, 3.0, "cctake");
    e.save(&dir.join("song.wave")).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    let pdc1 = pdc(&e.project());
    let mut p5 = e.project();
    *p5.inserts.iter_mut().find(|m| m.id == ins1).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
    let pdc5 = pdc(&p5);
    assert!(pdc5 > pdc1);

    e.set_transport(None, Some(false), Some(true), None);
    e.play(2.0);
    // CC 7 jumps to max (5 ms) right at the start of the take
    e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: 7, value: 127 });
    let total = frames(3.0, bpm);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut at = 0usize;
    let mut fed = 0usize;
    let mut hit: Option<usize> = None;
    let mut cue_seen = false;
    let mut manual_sent = false;
    while fed < total {
        let n = BLOCK.min(total - fed);
        let inp: Vec<f32> = (0..n).map(|i| if hit == Some(at + i) { 0.9 } else { 0.0 }).collect();
        rt.process(&mut l[..n], &mut r[..n], Some((&inp[..], &inp[..])));
        // flushing CC mid-take must not commit the held 5 ms value into the project
        e.flush_midi_cc();
        if !manual_sent && at > frames(0.3, bpm) {
            assert_eq!(e.project().find_fx(7000).unwrap().1.params["look"], 1.0, "held CC must not publish mid-take");
            // also send a manual PutFx look=5 ms mid-take: sync defers the graph AND Cmd::Params
            // must hold the DSP look at 1 ms until the take ends
            e.apply(&[Op::PutFx { insert_id: ins1, fx: limiter(7000, 5.0, bpm), index: None }], false, None).unwrap();
            manual_sent = true;
        }
        // production polls this every 30 ticks: it may absorb the audio thread's reports, but
        // the running take's compensation must not move — the readout stays at the take-start PDC
        e.refresh_plugin_latency();
        assert_eq!(e.state().playback_latency, pdc1 as u64, "no latency re-plan may surface during a take");
        if !cue_seen {
            for (i, v) in l[..n].iter().enumerate() {
                if v.abs() > 0.3 {
                    cue_seen = true;
                    hit = Some(at + i + BLOCK);
                    break;
                }
            }
        }
        at += n;
        fed += n;
    }
    assert!(cue_seen, "the backing cue never became audible");
    let _ = e.stop();
    // once the take ends, the deferred manual edit lands at 5 ms
    assert_eq!(e.playback_latency(), pdc5, "the deferred look-ahead change must land after the take");
    drop(rt);
    let pr = e.project();
    let clip = pr.clips.iter().find(|c| c.kind == ClipKind::Audio && c.track == 0).expect("a take");
    let s = pr.sources.iter().find(|s| s.id == clip.source).expect("take source");
    let audio = Audio::load(Path::new(&s.path)).unwrap();
    let body: Vec<f32> = audio.content().chunks(2).map(|f| f[0]).collect();
    let got = body.iter().position(|x| x.abs() > 0.5).expect("the hit was recorded");
    assert_eq!(
        got,
        frames(1.0, bpm) + BLOCK,
        "CC / manual edit shifted the take by {} frames",
        got as i64 - (frames(1.0, bpm) + BLOCK) as i64
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_manual_put_fx_clears_a_stale_automated_class_while_stopped() {
    // Sweeping live populates `builtin_lat`; after stopping, a manual PutFx edit to `look`
    // must take effect immediately rather than staying pinned to the older automated class.
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let ins0 = p.tracks[0].insert;
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 1.0);
    p.automations.push(a);
    p.clips.push(c);
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    for _ in 0..(3 * SR as usize / BLOCK) {
        rt.process(&mut l, &mut r, None);
        let _ = e.refresh_plugin_latency();
    }
    let _ = e.stop();

    let mut p3 = p.clone();
    *p3.inserts.iter_mut().find(|m| m.id == ins0).unwrap().fx.last_mut().unwrap() = limiter(7000, 3.0, bpm);
    let pdc3 = pdc(&p3);
    assert_ne!(e.playback_latency(), pdc3, "swept class should be 5 ms before the manual edit");

    e.apply(&[Op::PutFx { insert_id: ins0, fx: limiter(7000, 3.0, bpm), index: None }], false, None).unwrap();
    assert_eq!(e.playback_latency(), pdc3, "manual PutFx must clear the stale automated latency class");
}

#[test]
fn repeated_class_oscillations_keep_non_wrap_render_bounded() {
    // Repeated 1 ↔ 5 ms crossings in a non-wrap export must telescope to `base_total + max(0,
    // final_pdc - base_pdc)` rather than adding `pdc5 - pdc1` on every up-crossing.
    let bpm = 120.0;
    let p1 = two_paths(limiter(7000, 1.0, bpm), 0);
    let bpm = p1.bpm;
    let mut p5 = p1.clone();
    *p5.inserts.iter_mut().find(|m| m.id == p5.tracks[0].insert).unwrap().fx.last_mut().unwrap() = limiter(7000, 5.0, bpm);
    let delta = pdc(&p5) - pdc(&p1);
    assert!(delta > 0);

    let make_osc = |end_ms: f64| {
        let mut p = p1.clone();
        let (mut a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 1.0);
        let mut pts = vec![AutoPoint::at(0.0, norm(FxKind::Limit, "look", 1.0))];
        for k in 0..6 {
            let t = 0.5 + k as f64;
            pts.push(AutoPoint::at(t - 0.01, norm(FxKind::Limit, "look", 1.0)));
            pts.push(AutoPoint::at(t, norm(FxKind::Limit, "look", 5.0)));
            pts.push(AutoPoint::at(t + 0.49, norm(FxKind::Limit, "look", 5.0)));
            pts.push(AutoPoint::at(t + 0.5, norm(FxKind::Limit, "look", 1.0)));
        }
        pts.push(AutoPoint::at(6.99, norm(FxKind::Limit, "look", 1.0)));
        pts.push(AutoPoint::at(7.0, norm(FxKind::Limit, "look", end_ms)));
        pts.push(AutoPoint::at(16.0, norm(FxKind::Limit, "look", end_ms)));
        a.points = pts;
        p.automations.push(a);
        p.clips.push(c);
        p
    };

    let base_frames = frames(8.0, bpm);
    let out_low = Engine::new(make_osc(1.0), Arc::new(NoPlugins)).render(0.0, 8.0, 0.0, SR).unwrap();
    assert_eq!(out_low.len(), base_frames * 2, "ending at base class keeps base render length");

    let out_high = Engine::new(make_osc(5.0), Arc::new(NoPlugins)).render(0.0, 8.0, 0.0, SR).unwrap();
    // every crossing's refill gap is skipped and every shrink's hole filled: the export
    // stays exactly one song long, on the grid, whichever class it ends at
    assert_eq!(out_high.len(), base_frames * 2, "the export length never carries a re-plan's gap");
}

/// The Vocal Leveler's Look-ahead choice and Speed re-plan by hundreds of milliseconds a
/// step (seconds of delay-line refill — silence across the mix), so the engine refuses to
/// automate them; a bounded look-ahead goes through.
#[test]
fn the_leveler_s_unbounded_controls_reject_automation_and_cc() {
    let bpm = 120.0;
    let mut p = two_paths(new_fx(7000, FxKind::Rider, bpm), 0);
    add_fx(&mut p, 1, limiter(7100, 3.0, bpm));
    let e = Engine::new(p, Arc::new(NoPlugins));

    for param in ["look", "speed"] {
        let (a, _c) = step(9300, 7000, FxKind::Rider, param, 1.0, 1.0, 2.0);
        assert!(e.apply(&[Op::PutAutomation { automation: a }], false, None).is_err(), "the leveler's {param} must not be automatable");
    }
    let (a, _c) = step(9301, 7100, FxKind::Limit, "look", 5.0, 5.0, 2.0);
    e.apply(&[Op::PutAutomation { automation: a }], false, None).unwrap();
    assert_eq!(e.project().automations.len(), 1, "the bounded limiter look-ahead automates");

    // the same lock on MIDI CC bindings
    let map = MidiMap {
        id: 8000,
        cc: 7,
        channel: None,
        control: CcControl::default(),
        target: AutoTarget::Fx { fx_id: 7000, param: "look".into() },
        min: 0.0,
        max: 1.0,
        enabled: true,
        curve: CcCurve::default(),
        time_ms: 0,
    };
    assert!(e.apply(&[Op::SetCcMaps { maps: vec![map] }], false, None).is_err(), "the leveler's look cannot be CC-bound");
}

/// Uninterrupted playback under a bounded sweep, at the housekeeping cadence (~every 30
/// blocks, not every block like the older sweep tests): each crossing's refill is at most
/// its own step — brief, never the seconds of silence a leveler-mode switch used to cost.
#[test]
fn a_bounded_sweep_plays_on_at_the_housekeeping_cadence() {
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 1.0, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "look", 1.0, 5.0, 0.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Engine::new(p, Arc::new(NoPlugins));
    tone_clip(&e, 0, 0.0, 6.0, "cont");
    tone_clip(&e, 1, 0.0, 6.0, "cont");
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut silent_run = 0usize;
    let mut worst = 0usize;
    let mut fed = 0usize;
    let mut end_peak = 0.0f32;
    let total = frames(6.0, bpm);
    while fed < total {
        rt.process(&mut l, &mut r, None);
        // the housekeeping cadence: the engine polls plugin latency every 30 ticks
        if fed.is_multiple_of(30 * BLOCK) {
            let _ = e.refresh_plugin_latency();
        }
        for v in l.iter().chain(&r) {
            if v.abs() < 0.05 {
                silent_run += 1;
                worst = worst.max(silent_run);
            } else {
                silent_run = 0;
            }
        }
        // the mix is still loud in the settled 5 ms era (the last half second)
        if fed > total - frames(0.5, bpm) {
            end_peak = end_peak.max(l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs())));
        }
        fed += BLOCK;
    }
    let _ = e.stop();
    // four crossings, each a 1 ms refill (48 frames) — with the poll coalescing them, still
    // only a few ms of dip; a regression to pause-for-the-whole-sweep would be 4× that
    assert!(worst < 480, "a bounded sweep must play on: {worst} consecutive silent frames at the housekeeping cadence");
    assert!(end_peak > 0.2, "the swept mix went quiet by the 5 ms era: peak {end_peak}");
}

/// A saved look-ahead may be a fraction of a millisecond. Automating another parameter of that
/// effect leaves it alone: no re-plan while it plays, and the export stays aligned.
#[test]
fn automating_another_parameter_leaves_a_fractional_look_ahead_alone() {
    let bpm = 120.0;
    let mut p = two_paths(limiter(7000, 3.5, bpm), 0);
    let (a, c) = step(9300, 7000, FxKind::Limit, "ceil", 0.0, -0.1, 2.5);
    p.automations.push(a);
    p.clips.push(c);
    let bpm = p.bpm;
    let e = Arc::new(Engine::new(p.clone(), Arc::new(NoPlugins)));
    burst(&e, 0, 1.0, "frac");
    burst(&e, 1, 1.0, "frac");
    let out = e.render(0.0, 2.0, 0.0, SR).unwrap();
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    let got = onsets(&left, 0.3);
    assert_eq!(got.len(), 1, "one burst expected, got {got:?}");
    assert!(got[0].abs_diff(frames(1.0, bpm)) <= 1, "planned for another look-ahead than it plays: {}", got[0]);
    let at = frames(1.0, bpm);
    // half a millisecond apart, the copies would leave a step of one copy alone before both
    assert!(left[at + 4].abs() > 1.2, "the two paths do not line up: {}", left[at + 4]);

    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    for _ in 0..3 * SR as usize / BLOCK {
        rt.process(&mut l, &mut r, None);
        assert!(!e.refresh_plugin_latency(), "the mix was planned again although no latency moved");
    }
    let _ = e.stop();
    assert_eq!(e.playback_latency(), pdc(&p));
}

/// The same effect while a take records: only its latency waits, its other automation plays.
#[test]
fn automation_beside_a_fractional_look_ahead_plays_during_a_take() {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    for t in p.tracks.iter_mut() {
        t.arm = false;
    }
    p.tracks[0].arm = true;
    let bpm = p.bpm;
    add_fx(&mut p, 1, limiter(7000, 3.5, bpm));
    let (a, c) = step(9300, 7000, FxKind::Limit, "ceil", 0.0, -12.0, 2.0);
    p.automations.push(a);
    p.clips.push(c);
    let dir = std::env::temp_dir().join(format!("wave-lata-fractake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::new(p, Arc::new(NoPlugins));
    tone_clip(&e, 1, 0.0, 4.0, "fractake");
    e.save(&dir.join("song.wave")).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.set_transport(None, Some(false), Some(true), None);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let silent = vec![0f32; BLOCK];
    let mut left = Vec::new();
    while left.len() < frames(3.5, bpm) {
        rt.process(&mut l, &mut r, Some((&silent, &silent)));
        left.extend_from_slice(&l);
    }
    let _ = e.stop();
    drop(rt);
    let peak = |from: f64, to: f64| left[frames(from, bpm)..frames(to, bpm)].iter().fold(0f32, |m, v| m.max(v.abs()));
    let (before, after) = (peak(1.0, 1.8), peak(2.8, 3.4));
    assert!(after < before * 0.7, "the ceiling stayed frozen for the take: {before} then {after}");
    let _ = std::fs::remove_dir_all(&dir);
}
