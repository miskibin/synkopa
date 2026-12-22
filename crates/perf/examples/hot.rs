//! Where a project's real-time render time goes: the whole song, then without its effects or
//! synths, then each synth channel alone, on one thread and on the default pool.
//!
//!   cargo run --release -p wave-perf --example hot -- perf/.cache/song/song.wave
use std::sync::Arc;
use std::time::Instant;
use wave_engine::model::*;
use wave_engine::*;

const SR: f32 = 48000.0;

/// Mean and p99 load of the callback, % of the period. Every block's time is the best of
/// `RUNS` passes over the same music, so other programs on the machine hardly count.
fn run(p: &Project, workers: Option<usize>, block: usize, from: f64, secs: f64) -> (f64, f64) {
    const RUNS: usize = 5;
    // opened from a file next to the song, so that its recordings play too
    let song = std::env::args().nth(1).expect("project");
    let copy = std::path::Path::new(&song).with_extension("hot.wave");
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&song).unwrap()).unwrap();
    doc["project"] = serde_json::to_value(p).unwrap();
    std::fs::write(&copy, doc.to_string()).unwrap();
    let mut us: Vec<f64> = vec![];
    for _ in 0..RUNS {
        let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
        let missing = e.open(&copy).unwrap();
        assert!(missing.is_empty(), "{missing:?}");
        let mut rt = e.create_rt(SR, block);
        if let Some(w) = workers {
            rt.set_workers(w);
        }
        e.play(from);
        let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
        let skip = (0.5 * SR as f64 / block as f64) as usize;
        let mut pass = vec![];
        for i in 0..((secs + 0.5) * SR as f64 / block as f64) as usize {
            let t = Instant::now();
            rt.process(&mut l, &mut r, None);
            if i > skip {
                pass.push(t.elapsed().as_secs_f64() * 1e6);
            }
        }
        let _ = e.stop();
        if us.is_empty() {
            us = pass;
        } else {
            us.iter_mut().zip(pass).for_each(|(a, b)| *a = a.min(b));
        }
    }
    let _ = std::fs::remove_file(&copy);
    let period = block as f64 / SR as f64 * 1e6;
    let mean = us.iter().sum::<f64>() / us.len() as f64;
    us.sort_by(f64::total_cmp);
    (mean / period * 100.0, us[us.len() * 99 / 100] / period * 100.0)
}

fn main() {
    let path = std::env::args().nth(1).expect("project");
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    e.open(std::path::Path::new(&path)).unwrap();
    let mut p = e.project();
    p.loop_range = None;
    let mid = p.song_end() * 0.5;
    let show = |name: &str, p: &Project, secs: f64| {
        let (a, a99) = run(p, Some(1), 512, mid, secs);
        let (b, b99) = run(p, None, 512, mid, secs);
        println!("{name:36} 1 thread {a:6.2}% (p99 {a99:6.2})   pool {b:6.2}% (p99 {b99:6.2})");
    };
    show("whole song", &p, 8.0);
    for block in [64, 128] {
        let (a, a99) = run(&p, None, block, mid, 8.0);
        println!("{:36} {:>27}   pool {a:6.2}% (p99 {a99:6.2})", format!("whole song, blocks of {block}"), "");
    }
    let mut nofx = p.clone();
    nofx.inserts.iter_mut().for_each(|i| i.fx.clear());
    show("no effects", &nofx, 8.0);
    let mut nosyn = p.clone();
    nosyn.channels.iter_mut().filter(|c| matches!(c.src, ChannelSrc::Synth { .. })).for_each(|c| c.mute = true);
    show("no synths", &nosyn, 8.0);
    let mut dry = nosyn.clone();
    dry.inserts.iter_mut().for_each(|i| i.fx.clear());
    show("recordings only, no effects", &dry, 8.0);
    for (i, c) in dry.channels.iter().enumerate().filter(|(_, c)| !c.mute) {
        let mut q = dry.clone();
        q.channels.iter_mut().enumerate().for_each(|(j, c)| c.mute = i != j);
        q.clips.retain(|c| c.kind != ClipKind::Audio);
        let (a, a99) = run(&q, Some(1), 512, mid, 8.0);
        println!("  only {:29} {a:6.2}% (p99 {a99:6.2})", c.name);
    }
    dry.channels.iter_mut().for_each(|c| c.mute = true);
    show("audio clips alone", &dry, 8.0);
    dry.clips.clear();
    show("empty mixer", &dry, 8.0);
    // each insert's chain, with everything still playing: what the whole chain adds
    let (all, _) = run(&p, Some(1), 512, mid, 8.0);
    for i in 0..p.inserts.len() {
        if p.inserts[i].fx.is_empty() {
            continue;
        }
        let mut q = p.clone();
        q.inserts[i].fx.clear();
        let (a, _) = run(&q, Some(1), 512, mid, 8.0);
        println!("chain of insert {i} {:24} {:.2}%", p.inserts[i].name, all - a);
    }
    let ids: Vec<(Id, String, String)> = p
        .channels
        .iter()
        .filter_map(|c| match &c.src {
            ChannelSrc::Synth { synth } => Some((c.id, c.name.clone(), synth.preset.clone().unwrap_or_default())),
            _ => None,
        })
        .collect();
    for (id, name, preset) in ids {
        let mut q = nofx.clone();
        q.channels.iter_mut().for_each(|c| c.mute = c.id != id);
        let (a, a99) = run(&q, Some(1), 512, mid, 8.0);
        println!("{name:16} {preset:24} {a:6.2}% (p99 {a99:6.2})");
    }
    let mut kinds: Vec<FxKind> = vec![];
    p.inserts.iter().flat_map(|i| &i.fx).for_each(|f| {
        if !kinds.contains(&f.kind) {
            kinds.push(f.kind)
        }
    });
    let (all, _) = run(&nosyn, Some(1), 512, mid, 8.0);
    for k in kinds {
        let mut q = nosyn.clone();
        let n: usize = q.inserts.iter().map(|i| i.fx.iter().filter(|f| f.kind == k).count()).sum();
        q.inserts.iter_mut().for_each(|i| i.fx.retain(|f| f.kind != k));
        let (a, _) = run(&q, Some(1), 512, mid, 8.0);
        println!("no synths, without {k:?} x{n}: saves {:.2}%", all - a);
    }
}
