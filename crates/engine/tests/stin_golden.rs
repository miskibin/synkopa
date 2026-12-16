//! StinStudio golden-render harness (M0 lane B).
//!
//! Six reference projects are rendered offline and checked for length, finite samples,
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
    live_after(e, block, frames, 4)
}

/// [`live`] after `idle` stopped blocks.
fn live_after(e: &Engine, block: usize, frames: usize, idle: usize) -> Vec<f32> {
    let mut rt = e.create_rt(SR as f32, block);
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    for _ in 0..idle {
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

/// The largest difference between live playback and the export, with live read `pdc` frames
/// late (the playback latency the engine reports, which it must match exactly).
///
/// The export stops feeding audio at `to` while live playback keeps going, so the last
/// `pdc` frames (plus a little) of the export hold effects running out on silence: they are
/// left out. Live runs on the engine that just exported, so time-stretches the export
/// rendered play live too (a fresh engine plays them resampled until its background render
/// lands, which is intended).
fn live_vs_export(e: &Engine, x: &[f32], block: usize) -> f32 {
    let pdc = e.playback_latency();
    let frames = (x.len() / 2).saturating_sub(pdc + 64);
    let y = live(e, block, frames + pdc + 8);
    (0..frames * 2).map(|k| (y[pdc * 2 + k] - x[k]).abs()).fold(0f32, f32::max)
}

type MakeEngine = Box<dyn Fn() -> Arc<Engine>>;

/// night_tram without its two whole-song automation clips (the 4-beat tape intro stays): past
/// the intro nothing moves, so playback runs in whole host blocks and the bass's sidechain
/// pump, waking from silence, has to land where the export puts it at every buffer size.
fn night_tram_steady() -> Project {
    let mut p = demo::demo_project();
    let before = p.clips.len();
    p.clips.retain(|c| c.kind != ClipKind::Auto || c.len <= 4.0);
    assert_eq!(before - p.clips.len(), 2, "night_tram's whole-song automation clips");
    p
}

fn golden_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stin_golden.json")
}

#[test]
fn reference_projects_render_cleanly_and_live_matches_the_export() {
    let projects: Vec<(&str, MakeEngine)> = vec![
        ("sketch", Box::new(|| Engine::new(demo::sketch_project(), Arc::new(NoPlugins)))),
        ("night_tram", Box::new(|| Engine::new(demo::demo_project(), Arc::new(NoPlugins)))),
        ("night_tram_steady", Box::new(|| Engine::new(night_tram_steady(), Arc::new(NoPlugins)))),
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
        assert!(s.peak <= 1.0 + 1e-6, "{name}: peak {}", s.peak);
        assert!(s.dc.abs() < 0.01, "{name}: DC offset {}", s.dc);
        assert!(s.rms_db > -80.0, "{name}: the export is silent ({:.1} dB)", s.rms_db);
        record.insert(name.to_string(), (s.rms_db * 100.0).round() / 100.0);
        if !bless {
            let g = golden.get(*name).copied().unwrap_or_else(|| panic!("{name}: no recorded loudness; run with STIN_BLESS=1"));
            assert!((s.rms_db - g).abs() <= 0.5, "{name}: loudness {:.2} dB, recorded {g:.2} dB", s.rms_db);
        }
        for block in BLOCKS {
            let w = live_vs_export(&e, &x, block);
            report.push(format!("{name} block {block}: max |live - export| {w:.2e}"));
            // a buffer that is not a multiple of 64 splits some blocks shorter than the export's,
            // and a few effects (EQ, Patina) update their smoothing once per block: they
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

/// A count-in before recording: the automation grid counts from the downbeat, so after it the
/// song plays exactly as exported (one bar of 4/4 at 128 BPM is not a whole number of grid steps).
#[test]
fn after_a_count_in_automation_plays_as_exported() {
    // at 128 BPM a 4/4 bar is exactly 90 000 frames, so the downbeat falls on a sample
    // (at 91 BPM it falls between two, and the whole song plays a fraction of a sample late)
    let mut p = demo::demo_project();
    p.bpm = 128.0;
    let e = Engine::new(p, Arc::new(NoPlugins));
    let x = export(&e, BEATS);
    let pdc = e.playback_latency();
    e.set_transport(Some(false), Some(true), Some(true), Some(false));
    let block = 512;
    let bar = 4.0 * 60.0 / e.project().bpm * f64::from(SR);
    let ci = (bar - 1e-4).ceil() as usize;
    assert_ne!(ci % 64, 0, "the count-in should not be a whole number of grid steps");
    let mut rt = e.create_rt(SR as f32, block);
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    rt.process(&mut l, &mut r, None);
    e.play(0.0);
    assert!(e.state().transport.rec, "recording with a count-in");
    let frames = x.len() / 2 - pdc - 64;
    let mut y = Vec::with_capacity((ci + pdc + frames) * 2 + block * 2);
    while y.len() < (ci + pdc + frames) * 2 {
        rt.process(&mut l, &mut r, None);
        for k in 0..block {
            y.push(l[k]);
            y.push(r[k]);
        }
    }
    let _ = e.stop();
    let off = (ci + pdc) * 2;
    let w = (0..frames * 2).map(|k| (y[off + k] - x[k]).abs()).fold(0f32, f32::max);
    // the count-in's clicks ring on a little in the master's effects (2.8e-4 here); with the
    // grid counted from the count-in's start instead, the song differs by 7e-3
    assert!(w < 1e-3, "after the count-in, playback differs from the export by {w}");
}

/// A Sync pump added to the guitar (beside its Patina) keeps that chain running through the
/// song's silences; while stopped it parks, so time spent stopped before play never changes
/// what plays, and the playback still matches the export.
#[test]
fn time_stopped_before_play_does_not_carry_into_playback() {
    let mut p = night_tram_steady();
    let bpm = p.bpm;
    let id = p.alloc_id();
    let guitar = p.inserts.iter_mut().find(|m| m.name == "Guitar").expect("night_tram's Guitar insert");
    let mut pump = new_fx(id, FxKind::Pump, bpm);
    pump.params.insert("trig".into(), 0.0);
    guitar.fx.push(pump);
    let e = Engine::new(p, Arc::new(NoPlugins));
    let x = export(&e, 8.0);
    let pdc = e.playback_latency();
    let len = x.len() / 2 - pdc - 64;
    for block in [512, 1024] {
        let a = live_after(&e, block, len + pdc, 4);
        let b = live_after(&e, block, len + pdc, 400);
        let d = (0..len * 2).map(|k| (a[k] - b[k]).abs()).fold(0f32, f32::max);
        assert!(d < 1e-6, "block {block}: 4 vs 400 stopped blocks before play differ by {d}");
        let w = (0..len * 2).map(|k| (a[pdc * 2 + k] - x[k]).abs()).fold(0f32, f32::max);
        assert!(w < 1e-4, "block {block}: live playback differs from the export by {w}");
    }
}
