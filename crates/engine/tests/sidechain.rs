//! Sidechain compression (`Fx::key`): a Compressor that listens to another insert ducks its own
//! insert while that one plays (a kick pumping the bass), live and in a stem, and the routing
//! stays a DAG: keys that would close a loop are refused.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::{Engine, NoPlugins, Op, PluginFactory, ProcessCtx, Processor, Rt, Sidechain};

const SR: u32 = 48000;

fn insert_id(p: &Project, name: &str) -> Id {
    p.inserts.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("no insert {name}")).id
}

/// The sketch song: kick and clap on the Drums insert, a held 808 on the Bass insert.
fn sketch() -> (Project, Id, Id) {
    let p = wave_engine::demo::sketch_project();
    let (drums, bass) = (insert_id(&p, "Drums"), insert_id(&p, "Bass"));
    (p, drums, bass)
}

/// A ducking Compressor on `on`, listening to `key`.
fn duck(id: Id, key: Option<Id>, bpm: f64) -> Fx {
    let mut f = new_fx(id, FxKind::Comp, bpm);
    for (k, v) in [("thr", -40.0), ("ratio", 10.0), ("att", 0.5), ("rel", 60.0), ("gain", 0.0), ("det", 0.0)] {
        f.params.insert(k.into(), v);
    }
    f.key = key;
    f
}

fn put(e: &Engine, on: Id, fx: Fx) {
    e.apply(&[Op::PutFx { insert_id: on, fx, index: None }], false, None).unwrap();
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

/// How much the bass loses right after each kick (the first 40 ms of a beat, where the sketch's
/// kick hits) and between them (the last fifth of a beat), keyed against not keyed.
fn ducking(dry: &[f32], keyed: &[f32], bpm: f64) -> (f32, f32) {
    let hit = 0.04 / (60.0 / bpm);
    let on = window_db(keyed, bpm, 8.0, 0.0, hit) - window_db(dry, bpm, 8.0, 0.0, hit);
    let off = window_db(keyed, bpm, 8.0, 0.8, 1.0) - window_db(dry, bpm, 8.0, 0.8, 1.0);
    (on, off)
}

#[test]
fn a_keyed_compressor_ducks_its_insert_only_while_the_key_plays_in_a_stem() {
    let (p, drums, bass) = sketch();
    let bpm = p.bpm;
    let e = Engine::new(p, Arc::new(NoPlugins));
    let cancel = AtomicBool::new(false);
    // the same compressor, without a key, hears the bass itself; with one, the drums
    put(&e, bass, duck(7001, None, bpm));
    let own = e.render_stem(bass, 0.0, 8.0, 0.0, SR, &cancel).unwrap();
    e.apply(&[Op::RemoveFx { fx_id: 7001 }], false, None).unwrap();
    let dry = e.render_stem(bass, 0.0, 8.0, 0.0, SR, &cancel).unwrap();
    put(&e, bass, duck(7001, Some(drums), bpm));
    let keyed = e.render_stem(bass, 0.0, 8.0, 0.0, SR, &cancel).unwrap();

    let (on, off) = ducking(&dry, &keyed, bpm);
    assert!(on < -12.0, "the bass ducks on every kick: {on:.1} dB");
    assert!(off > -3.0 && off - on > 10.0, "and comes back between kicks: {off:.1} dB (on the hit {on:.1} dB)");
    // the stem keeps the drums out: what it plays is only the bass, ducked
    assert!(window_db(&keyed, bpm, 8.0, 0.0, 1.0) < window_db(&dry, bpm, 8.0, 0.0, 1.0));
    // not keyed, the same settings flatten the bass evenly: the key makes the difference
    let (own_on, own_off) = ducking(&dry, &own, bpm);
    assert!((own_on - own_off).abs() < (on - off).abs(), "own signal {own_on:.1}/{own_off:.1} vs keyed {on:.1}/{off:.1}");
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

/// A "ghost" key, as in FL Studio: the drums go nowhere (not to the master, no sends), yet the
/// compressor still hears them. Live, single- and multi-threaded.
#[test]
fn a_key_that_is_heard_nowhere_still_ducks_live() {
    for workers in [1, 4] {
        let (mut p, drums, bass) = sketch();
        let bpm = p.bpm;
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
        put(&e, bass, duck(7001, None, bpm));
        e.apply(&[Op::RemoveFx { fx_id: 7001 }], false, None).unwrap();
        let dry = take(&mut rt);
        put(&e, bass, duck(7002, Some(drums), bpm));
        let keyed = take(&mut rt);
        let (on, off) = ducking(&dry, &keyed, bpm);
        assert!(on < -12.0, "the ghost kick ducks the bass ({workers} workers): {on:.1} dB");
        assert!(off > -3.0, "between kicks the bass is back ({workers} workers): {off:.1} dB");
    }
}

#[test]
fn a_sidechain_must_come_from_another_existing_non_master_insert_without_a_loop() {
    let (p, drums, bass) = sketch();
    let bpm = p.bpm;
    let e = Engine::new(p, Arc::new(NoPlugins));
    let refused = |on: Id, f: Fx| e.apply(&[Op::PutFx { insert_id: on, fx: f, index: None }], false, None).is_err();
    assert!(refused(bass, duck(7001, Some(0), bpm)), "not the master");
    assert!(refused(bass, duck(7001, Some(bass), bpm)), "not its own insert");
    assert!(refused(bass, duck(7001, Some(424242), bpm)), "not a missing insert");
    assert!(refused(0, duck(7001, Some(drums), bpm)), "master is not a sidechain destination");
    let mut delay = new_fx(7001, FxKind::Delay, bpm);
    delay.key = Some(drums);
    assert!(refused(bass, delay), "only effects that take a key");

    put(&e, bass, duck(7001, Some(drums), bpm));
    // the drums listening back to the bass would close a loop
    assert!(refused(drums, duck(7002, Some(bass), bpm)), "a key loop");
    // so would a send from the bass into the drums: the drums would wait for themselves
    let mut b = e.project().insert(bass).unwrap().clone();
    b.sends.push(InsertSend { to: drums, gain: 1.0 });
    assert!(e.apply(&[Op::PutInsert { insert: b }], false, None).is_err(), "a send that loops through a key");
    // the other way round is a normal route: the drums feed the bass's insert and key it
    let mut d = e.project().insert(drums).unwrap().clone();
    d.sends.push(InsertSend { to: bass, gain: 0.5 });
    e.apply(&[Op::PutInsert { insert: d }], false, None).unwrap();
}

#[test]
fn removing_the_key_insert_returns_the_compressor_to_its_own_signal_and_undo_brings_it_back() {
    let (p, drums, bass) = sketch();
    let bpm = p.bpm;
    let e = Engine::new(p, Arc::new(NoPlugins));
    put(&e, bass, duck(7001, Some(drums), bpm));
    e.apply(&[Op::RemoveInsert { id: drums }], true, None).unwrap();
    assert_eq!(e.project().find_fx(7001).unwrap().1.key, None);
    assert!(e.undo());
    assert_eq!(e.project().find_fx(7001).unwrap().1.key, Some(drums));
}

#[test]
fn a_key_round_trips_through_the_project_file_and_old_files_have_none() {
    let (mut p, drums, bass) = sketch();
    let f = duck(7001, Some(drums), p.bpm);
    p.inserts.iter_mut().find(|m| m.id == bass).unwrap().fx.push(f);
    let json = serde_json::to_string(&p).unwrap();
    assert!(json.contains(&format!("\"key\":{drums}")));
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back.find_fx(7001).unwrap().1.key, Some(drums));
    // an effect without one writes nothing
    let plain = serde_json::to_string(&new_fx(1, FxKind::Comp, 120.0)).unwrap();
    assert!(!plain.contains("\"key\""));
}

/// Export in place of the bass renders it as it sounds in the mix: still ducked by the kick,
/// although only the bass clips are picked and the drums are not in the result.
#[test]
fn export_in_place_keeps_the_sidechain_its_selection_listens_to() {
    let render = |keyed: bool| {
        let (p, drums, bass) = sketch();
        let bpm = p.bpm;
        let track = p.tracks.iter().position(|t| t.insert == bass).expect("a Bass track") as u32;
        let picked: Vec<Id> = p.clips.iter().filter(|c| c.track == track && c.kind != ClipKind::Auto).map(|c| c.id).collect();
        assert!(!picked.is_empty());
        let dir = std::env::temp_dir().join(format!("wave-sc-inplace-{}-{keyed}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let e = Engine::new(p, Arc::new(NoPlugins));
        e.save(&dir.join("song.wave")).unwrap();
        if keyed {
            put(&e, bass, duck(7001, Some(drums), bpm));
        }
        let r = e.export_in_place(&picked, None, SR, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let p = e.project();
        let src = p.sources.iter().find(|s| s.id == r.source_id).unwrap();
        (
            wave_engine::sources::Audio::load(&dir.join(&src.path))
                .or_else(|_| wave_engine::sources::Audio::load(std::path::Path::new(&src.path)))
                .unwrap()
                .data,
            bpm,
        )
    };
    let ((dry, bpm), (keyed, _)) = (render(false), render(true));
    let (on, off) = ducking(&dry, &keyed, bpm);
    assert!(on < -12.0, "the exported bass is ducked on every kick: {on:.1} dB");
    assert!(off > -3.0, "and comes back between kicks: {off:.1} dB");
}

// ------------------------------------------------------------------ hosted plugins

/// A hosted plugin with a sidechain input that plays only what that input hears (its left on
/// the left, its right on the right): silence without a key. `cid` "plain" has no sidechain
/// input, like most plugins.
struct SideTap;

impl Processor for SideTap {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
        l.fill(0.0);
        r.fill(0.0);
    }
    fn process_sidechain(&mut self, l: &mut [f32], r: &mut [f32], key: Sidechain<'_>, _: &ProcessCtx) {
        l.copy_from_slice(key.l);
        r.copy_from_slice(key.r);
    }
    fn has_sidechain_input(&self) -> bool {
        true
    }
}

struct Plain;
impl Processor for Plain {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: &ProcessCtx) {}
}

struct TapPlugins;
impl PluginFactory for TapPlugins {
    fn create(&self, _: Id, p: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Processor>, String> {
        Ok(if p.cid == "plain" { Box::new(Plain) } else { Box::new(SideTap) })
    }
}

fn plugin(id: Id, format: &str, cid: &str, key: Option<Id>) -> Fx {
    let mut f = new_fx(id, FxKind::Plugin, 120.0);
    f.plugin = Some(PluginRef {
        format: format.into(),
        path: String::new(),
        cid: cid.into(),
        name: "Pro-C 2".into(),
        vendor: "Test".into(),
        state: None,
    });
    f.key = key;
    f
}

/// Left and right energy (dB) of the interleaved stereo `x`.
fn sides_db(x: &[f32]) -> (f32, f32) {
    let (mut l, mut r) = (0f64, 0f64);
    for c in x.chunks(2) {
        l += (c[0] as f64).powi(2);
        r += (c[1] as f64).powi(2);
    }
    let db = |e: f64| 10.0 * (e / (x.len() / 2).max(1) as f64).max(1e-20).log10() as f32;
    (db(l), db(r))
}

/// The drums panned hard left: a plugin's sidechain input hears them on its left only, so
/// the key reaches it in stereo, not as the mono sum built-in detectors listen to.
fn panned_sketch() -> (Project, Id, Id) {
    let (mut p, drums, bass) = sketch();
    p.inserts.iter_mut().find(|m| m.id == drums).unwrap().pan = -1.0;
    (p, drums, bass)
}

#[test]
fn a_plugin_with_a_sidechain_input_hears_the_key_insert_in_stereo_in_a_stem() {
    let (p, drums, bass) = panned_sketch();
    let e = Engine::new(p, Arc::new(TapPlugins));
    let cancel = AtomicBool::new(false);
    put(&e, bass, plugin(7001, "vst3", "tap", None));
    let unkeyed = e.render_stem(bass, 0.0, 4.0, 0.0, SR, &cancel).unwrap();
    assert!(unkeyed.iter().all(|x| *x == 0.0), "no key: the sidechain input hears silence");
    put(&e, bass, plugin(7001, "vst3", "tap", Some(drums)));
    let keyed = e.render_stem(bass, 0.0, 4.0, 0.0, SR, &cancel).unwrap();
    let (l, r) = sides_db(&keyed);
    assert!(l > -40.0, "the drums reach the plugin: {l:.1} dB");
    assert!(l - r > 30.0, "hard left stays left: {l:.1} / {r:.1} dB");
}

#[test]
fn a_plugin_sidechain_plays_live_single_and_multi_threaded_and_the_ui_learns_which_plugins_have_one() {
    for workers in [1, 4] {
        let (p, drums, bass) = panned_sketch();
        let bpm = p.bpm;
        let e = Engine::new(p, Arc::new(TapPlugins));
        e.set_render_workers(workers);
        let mut rt = e.create_rt(SR as f32, 256);
        put(&e, bass, plugin(7001, "clap", "tap", Some(drums)));
        put(&e, drums, plugin(7002, "vst3", "plain", None));
        assert_eq!(e.state().fx_sidechain, vec![7001], "only the instance with a sidechain input is reported");
        // only the plugin's output reaches the master from the bass; mute the drums' own
        // path so what is heard is the key through the plugin
        let mut d = e.project().insert(drums).unwrap().clone();
        d.master = false;
        e.apply(&[Op::PutInsert { insert: d }], false, None).unwrap();
        run(&mut rt, 10);
        e.play(0.0);
        let blocks = (4.0 * 60.0 / bpm * SR as f64 / 256.0) as usize;
        let out = run(&mut rt, blocks);
        let (l, r) = sides_db(&out);
        assert!(l > -40.0, "{workers} workers: the plugin plays its key: {l:.1} dB");
        assert!(l - r > 20.0, "{workers} workers: in stereo: {l:.1} / {r:.1} dB");
        // the slot removed: no longer reported
        e.apply(&[Op::RemoveFx { fx_id: 7001 }], false, None).unwrap();
        assert!(e.state().fx_sidechain.is_empty());
    }
}

#[test]
fn only_vst3_and_clap_plugins_take_a_sidechain_and_the_routing_stays_a_dag() {
    let (p, drums, bass) = sketch();
    let e = Engine::new(p, Arc::new(TapPlugins));
    let refused = |on: Id, f: Fx| e.apply(&[Op::PutFx { insert_id: on, fx: f, index: None }], false, None).err().map(|e| e.to_string());
    let lv2 = refused(bass, plugin(7001, "lv2", "urn:x", Some(drums))).expect("an LV2 plugin is refused a key");
    assert!(lv2.contains("LV2"), "{lv2}");
    assert_eq!(refused(bass, plugin(7001, "vst3", "tap", Some(drums))), None);
    assert_eq!(refused(bass, plugin(7002, "clap", "tap", Some(drums))), None);
    assert!(refused(drums, plugin(7003, "vst3", "tap", Some(bass))).is_some(), "a key loop through a plugin");
    // a plugin's key round-trips through the project file
    let json = serde_json::to_string(&e.project()).unwrap();
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back.find_fx(7001).unwrap().1.key, Some(drums));
}
