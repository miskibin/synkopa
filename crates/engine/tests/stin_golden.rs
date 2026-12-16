//! StinStudio golden-render harness (M0 lane B).
//!
//! Five reference projects are rendered offline and checked for length, finite samples,
//! peak, DC and loudness against recorded values (tests/fixtures/stin_golden.json), and the
//! offline export is compared with live playback at six buffer sizes. A delay-compensation
//! case checks that a hit on a track behind look-ahead effects lines up with the same hit on
//! a plain track. Re-record the loudness values with `STIN_BLESS=1` after an intended change.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::*;

const SR: u32 = 48000;
const BEATS: f64 = 16.0;
const BLOCKS: [usize; 6] = [64, 256, 441, 512, 1024, 4096];

fn export(e: &Engine, to: f64) -> Vec<f32> {
    e.render_export(None, 0.0, to, RenderTail::Seconds(0.0), SR, &AtomicBool::new(false)).unwrap()
}

/// Live playback from beat 0: `frames` stereo frames after the transport starts.
fn live(e: &Engine, block: usize, frames: usize) -> Vec<f32> {
    let mut rt = e.create_rt(SR as f32, block);
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    for _ in 0..4 {
        rt.process(&mut l, &mut r, None);
    }
    e.play(0.0);
    let mut out = Vec::with_capacity(frames * 2 + block * 2);
    while out.len() < frames * 2 {
        rt.process(&mut l, &mut r, None);
        for k in 0..block {
            out.push(l[k]);
            out.push(r[k]);
        }
    }
    let _ = e.stop();
    out
}

fn wav(tag: &str, name: &str, x: &[f32]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("stin-golden-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    sources::write_wav(&p, x, SR).unwrap();
    p
}

fn plain() -> Project {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    p
}

/// Audio clips edited the ways a producer does: split, moved, faded, resampled.
fn edited_audio() -> Arc<Engine> {
    let e = Engine::new(plain(), Arc::new(NoPlugins));
    let n = SR as usize * 3;
    let x: Vec<f32> = (0..n * 2).map(|i| ((i / 2) as f32 * 0.031).sin() * 0.4 * if i % 2 == 0 { 1.0 } else { 0.8 }).collect();
    let (_, ids, _) = e.import_audio(&[wav("edit", "tone.wav", &x)], Some((0, 0.0))).unwrap();
    let mut c = e.project().clips.iter().find(|c| c.id == ids[0]).unwrap().clone();
    let id = e.project().next_id;
    let mut right = Clip { id, start: 6.0, len: c.len - 2.0, offset: c.offset + 2.0, ..c.clone() };
    right.fade_out = 0.2;
    right.resample = true;
    right.stretch = 1.25;
    right.len *= 1.25;
    c.len = 2.0;
    c.fade_in = 0.05;
    // a short copy near the end keeps the song past the rendered range: live playback loops
    // back to the start at the song's end, the export does not
    let last = Clip { id: id + 1, start: 15.0, len: 1.0, offset: 1.0, ..c.clone() };
    e.apply(&[Op::PutClips { clips: vec![c, right, last] }], false, None).unwrap();
    e
}

fn burst() -> Vec<f32> {
    let mut x = vec![0f32; SR as usize / 4 * 2];
    for k in 0..200 {
        x[k * 2] = 0.5;
        x[k * 2 + 1] = 0.5;
    }
    x
}

/// The same hit on beat 2 of a plain track (0) and of a track (1) behind look-ahead effects.
fn pdc(which: u32) -> Arc<Engine> {
    let mut p = plain();
    let ins = p.tracks[1].insert;
    let bpm = p.bpm;
    let mut lim = new_fx(p.alloc_id(), FxKind::Limit, bpm);
    lim.params.insert("look".into(), 5.0);
    let mut gate = new_fx(p.alloc_id(), FxKind::Gate, bpm);
    gate.params.insert("look".into(), 3.0);
    gate.params.insert("thr".into(), -80.0);
    p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx = vec![lim, gate];
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.import_audio(&[wav(&format!("pdc{which}"), "hit.wav", &burst())], Some((which, 2.0))).unwrap();
    // a second hit keeps the song past the 16 beats the golden check renders (live playback
    // loops back to the start at the song's end, the export does not)
    e.import_audio(&[wav(&format!("pdc{which}b"), "hit.wav", &burst())], Some((which, 15.5))).unwrap();
    e
}

fn onset(x: &[f32]) -> Option<usize> {
    x.chunks(2).position(|f| f[0].abs() > 0.05)
}

struct Stats {
    frames: usize,
    peak: f32,
    rms_db: f64,
    dc: f64,
    finite: bool,
}

fn stats(x: &[f32]) -> Stats {
    let n = x.len().max(1) as f64;
    let rms = (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / n).sqrt();
    Stats {
        frames: x.len() / 2,
        peak: x.iter().fold(0f32, |m, v| m.max(v.abs())),
        rms_db: 20.0 * rms.max(1e-12).log10(),
        dc: x.iter().map(|v| f64::from(*v)).sum::<f64>() / n,
        finite: x.iter().all(|v| v.is_finite()),
    }
}

/// Smallest worst-case difference between live and export over the live latencies tried.
///
/// The export stops feeding audio at `to` while live playback keeps going, so the last
/// `pdc` frames (plus a little) of the export hold effects running out on silence: they are
/// left out. Live runs on the engine that just exported, so time-stretches the export
/// rendered play live too (a fresh engine plays them resampled until its background render
/// lands, which is intended).
fn live_vs_export(e: &Engine, x: &[f32], block: usize) -> (f32, usize) {
    let pdc = e.playback_latency();
    let frames = (x.len() / 2).saturating_sub(pdc + 64);
    let y = live(e, block, frames + pdc + block + 8);
    let mut best = (f32::MAX, 0usize);
    for off in 0..=pdc + block {
        let n = frames.min(y.len() / 2 - off);
        let mut w = 0f32;
        for k in 0..n * 2 {
            w = w.max((y[off * 2 + k] - x[k]).abs());
            if w >= best.0 {
                break;
            }
        }
        if w < best.0 {
            best = (w, off);
        }
    }
    best
}

type MakeEngine = Box<dyn Fn() -> Arc<Engine>>;

fn golden_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stin_golden.json")
}

#[test]
fn reference_projects_render_cleanly_and_live_matches_the_export() {
    let projects: Vec<(&str, MakeEngine)> = vec![
        ("sketch", Box::new(|| Engine::new(demo::sketch_project(), Arc::new(NoPlugins)))),
        ("night_tram", Box::new(|| Engine::new(demo::demo_project(), Arc::new(NoPlugins)))),
        ("obsidian", Box::new(|| Engine::new(demo::obsidian_project(), Arc::new(NoPlugins)))),
        ("edited_audio", Box::new(edited_audio)),
        ("pdc", Box::new(|| pdc(1))),
    ];
    let bless = std::env::var("STIN_BLESS").is_ok();
    let golden: BTreeMap<String, f64> = std::fs::read(golden_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut record = BTreeMap::new();
    let mut report = vec![];
    for (name, make) in &projects {
        let e = make();
        let x = export(&e, BEATS);
        let s = stats(&x);
        let want = (BEATS * 60.0 / e.project().bpm * f64::from(SR)).round() as usize;
        assert!(s.finite, "{name}: the export has NaN or infinite samples");
        assert!((s.frames as i64 - want as i64).abs() <= 1, "{name}: {} frames, want {want}", s.frames);
        assert!(s.peak <= 1.0 + 1e-6 || *name == "obsidian" || *name == "night_tram", "{name}: peak {}", s.peak);
        assert!(s.dc.abs() < 0.01, "{name}: DC offset {}", s.dc);
        assert!(s.rms_db > -80.0, "{name}: the export is silent ({:.1} dB)", s.rms_db);
        record.insert(name.to_string(), (s.rms_db * 100.0).round() / 100.0);
        if !bless {
            let g = golden.get(*name).copied().unwrap_or_else(|| panic!("{name}: no recorded loudness; run with STIN_BLESS=1"));
            assert!((s.rms_db - g).abs() <= 0.5, "{name}: loudness {:.2} dB, recorded {g:.2} dB", s.rms_db);
        }
        for block in BLOCKS {
            let (w, off) = live_vs_export(&e, &x, block);
            report.push(format!("{name} block {block}: max |live - export| {w:.2e} at latency {off}"));
            // a buffer that is not a multiple of 64 splits some blocks shorter than the export's,
            // and a few effects (EQ, Patina, Pump) update their smoothing once per block: they
            // land within -60 dB there, and bit-close at every other size
            let tol = if block % 64 == 0 { 1e-4 } else { 1e-3 };
            assert!(w < tol, "{name}, block {block}: live playback differs from the export by {w}");
        }
    }
    eprintln!("{}", report.join("\n"));
    if bless {
        std::fs::create_dir_all(golden_path().parent().unwrap()).unwrap();
        std::fs::write(golden_path(), serde_json::to_string_pretty(&record).unwrap() + "\n").unwrap();
    }
}

#[test]
fn delay_compensation_lines_up_a_hit_behind_look_ahead_effects() {
    let plain_hit = onset(&export(&pdc(0), 4.0)).expect("the plain hit sounds");
    let late_hit = onset(&export(&pdc(1), 4.0)).expect("the hit behind the effects sounds");
    let want = (2.0 * 60.0 / pdc(0).project().bpm * f64::from(SR)).ceil() as usize;
    assert!(
        pdc(1).playback_latency() > 0 || wave_engine::engine::playback_latency(&pdc(1).project(), SR as f32) > 0,
        "the chain adds latency"
    );
    assert_eq!(plain_hit, want, "the plain hit lands on beat 2");
    assert_eq!(late_hit, plain_hit, "the hit behind look-ahead effects is compensated");
}
