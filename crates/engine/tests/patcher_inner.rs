//! Effects inside a Patcher, addressed by id (#679): an editor's readings, automation, a
//! learned controller, Listen on a module's inlet, and the life of a hosted plugin module
//! (vetted before it loads, passed through when it cannot load, its state saved, kept through
//! undo and copied by a duplicate).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::patch::PatchChange;
use wave_engine::*;

const SR: u32 = 48000;
const BLOCK: usize = 256;
const PATCHER: Id = 9000;

fn m(id: Id) -> PatchEnd {
    PatchEnd::Module { id }
}

fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
    Cable { id, from, to, gain: 1.0, mute: false }
}

fn module(fx: Fx) -> PatchModule {
    PatchModule { fx, label: String::new(), x: 0.0, y: 0.0 }
}

/// From → `fx` → To, as the Patcher [`PATCHER`] with the module id `PATCHER + 1`.
fn one_module(fx: Fx, bpm: f64) -> Fx {
    let mut owner = new_fx(PATCHER, FxKind::Patcher, bpm);
    owner.patch = Some(Patch {
        modules: vec![module(fx)],
        cables: vec![cable(PATCHER + 2, PatchEnd::Input, m(PATCHER + 1)), cable(PATCHER + 3, m(PATCHER + 1), PatchEnd::Output)],
    });
    owner
}

/// The routed project with no effects and `owner` on track 2's insert.
fn project_with(owner: Fx) -> Project {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    p.next_id = PATCHER + 100;
    let ins = p.tracks[1].insert;
    p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.push(owner);
    p
}

/// A steady loud tone on track 2, the audio half running and playing.
fn start(e: &Engine, tag: &str) -> Rt {
    let dir = std::env::temp_dir().join(format!("wave-patcher-inner-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("tone.wav");
    let x: Vec<f32> = (0..SR as usize * 2 * 20).map(|i| 0.5 * ((i / 2) as f32 * 0.03).sin()).collect();
    wave_engine::sources::write_wav(&wav, &x, SR).unwrap();
    e.import_audio(std::slice::from_ref(&wav), Some((1, 0.0))).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    run(&mut rt, SR as usize / 4);
    rt
}

fn playing(owner: Fx, factory: Arc<dyn PluginFactory>, tag: &str) -> (Arc<Engine>, Rt) {
    let e = Engine::new(project_with(owner), factory);
    let rt = start(&e, tag);
    (e, rt)
}

fn run(rt: &mut Rt, n: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n / BLOCK {
        rt.process(&mut l, &mut r, None);
        out.extend_from_slice(&l);
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

fn squashing_comp(id: Id) -> Fx {
    let mut c = new_fx(id, FxKind::Comp, 120.0);
    c.params.insert("thr".into(), -40.0);
    c.params.insert("ratio".into(), 10.0);
    c
}

#[test]
fn a_module_an_editor_shows_gets_its_own_readings() {
    let (e, mut rt) = playing(one_module(squashing_comp(PATCHER + 1), 120.0), Arc::new(NoPlugins), "watch");
    run(&mut rt, SR as usize / 4);
    assert_eq!(e.shared().gr(0), 0.0, "nothing is watched yet");
    e.watch_fx(&[PATCHER + 1]);
    run(&mut rt, SR as usize / 2);
    let gr = e.shared().gr(0);
    assert!(gr.abs() > 6.0, "the compressor inside the Patcher reports its gain reduction: {gr}");
    // and the editor's window gets the module's kind for its analysis
    let s = e.state();
    assert!(s.fx_errors.is_empty(), "{:?}", s.fx_errors);
}

fn quiet_stereo(id: Id) -> Fx {
    new_fx(id, FxKind::Stereo, 120.0)
}

/// An automation lane clip on track 1, from the start for 1000 beats.
fn lane_clip(id: Id, source: Id) -> Clip {
    let mut c = Project::sketch().clips.into_iter().find(|c| c.kind == ClipKind::Pat).unwrap();
    (c.id, c.track, c.start, c.len, c.offset, c.kind, c.source, c.muted, c.insert) =
        (id, 0, 0.0, 1000.0, 0.0, ClipKind::Auto, source, false, None);
    c
}

/// The module `PATCHER + 1`, or the same effect in the slot (the reference), turned down by
/// an automation lane on its gain.
fn automated(fx: Fx, tag: &str) -> (f32, f32) {
    let (e, mut rt) = playing(fx, Arc::new(NoPlugins), tag);
    let before = peak(&run(&mut rt, SR as usize / 4));
    // the gain held at the bottom of its range (-60 dB)
    let lane = Automation {
        id: PATCHER + 50,
        name: String::new(),
        color: String::new(),
        target: AutoTarget::Fx { fx_id: PATCHER + 1, param: "gain".into() },
        points: vec![AutoPoint::at(0.0, 0.0), AutoPoint::at(1000.0, 0.0)],
    };
    e.apply(&[Op::PutAutomation { automation: lane }, Op::PutClips { clips: vec![lane_clip(PATCHER + 51, PATCHER + 50)] }], false, None)
        .unwrap();
    run(&mut rt, SR as usize / 4);
    (before, peak(&run(&mut rt, SR as usize / 4)))
}

#[test]
fn automation_reaches_a_module_inside_a_patcher() {
    let (before, after) = automated(quiet_stereo(PATCHER + 1), "auto-slot");
    assert!(before > 0.3 && after < before * 0.01, "reference: the slot's lane turns it down: {after} against {before}");
    let (before, after) = automated(one_module(quiet_stereo(PATCHER + 1), 120.0), "auto");
    assert!(before > 0.3, "the tone plays: {before}");
    assert!(after < before * 0.01, "the automated gain inside the Patcher turned it down: {after} against {before}");
}

/// The module `PATCHER + 1`, or the same effect in the slot, with a controller learned on its
/// gain and moved to the top.
fn controlled(fx: Fx, tag: &str) -> (f32, f32) {
    let (e, mut rt) = playing(fx, Arc::new(NoPlugins), tag);
    let before = peak(&run(&mut rt, SR as usize / 4));
    let map = MidiMap {
        channel: None,
        control: Default::default(),
        id: PATCHER + 60,
        cc: 20,
        target: AutoTarget::Fx { fx_id: PATCHER + 1, param: "gain".into() },
        min: 0.0,
        max: 1.0,
        enabled: true,
        curve: CcCurve::Linear,
        time_ms: 0,
    };
    e.apply(&[Op::SetCcMaps { maps: vec![map] }], false, None).unwrap();
    e.midi_configure(None, true);
    // as the UI does on learning: the parameter's value now (0 dB of -60..24) is the anchor
    e.cc_learn_arm(20, None, 60.0 / 84.0, None);
    // the gain sits at 0 dB (0.71 of -60..24): the controller arms, then takes over past it
    for v in [40u8, 45, 127] {
        e.midi_event(midi::MidiMsg::Controller { ch: 0, cc: 20, value: v });
        run(&mut rt, SR as usize / 8);
    }
    (before, peak(&run(&mut rt, SR as usize / 4)))
}

#[test]
fn a_learned_controller_moves_a_module_inside_a_patcher() {
    let (before, after) = controlled(quiet_stereo(PATCHER + 1), "cc-slot");
    assert!(after > before * 4.0, "reference: the controller raises the slot's gain: {after} against {before}");
    let (before, after) = controlled(one_module(quiet_stereo(PATCHER + 1), 120.0), "cc");
    assert!(after > before * 4.0, "the controller raised the module's gain to +24 dB: {after} against {before}");
}

#[test]
fn listen_on_a_module_hears_its_lined_up_inlet() {
    // From → Stereo → B and From → B: B hears the insert's signal twice, lined up
    let bpm = 120.0;
    let mut owner = new_fx(PATCHER, FxKind::Patcher, bpm);
    owner.patch = Some(Patch {
        modules: vec![module(quiet_stereo(PATCHER + 1)), module(new_fx(PATCHER + 2, FxKind::Eq, bpm))],
        cables: vec![
            cable(PATCHER + 3, PatchEnd::Input, m(PATCHER + 1)),
            cable(PATCHER + 4, m(PATCHER + 1), m(PATCHER + 2)),
            cable(PATCHER + 5, PatchEnd::Input, m(PATCHER + 2)),
            cable(PATCHER + 6, m(PATCHER + 2), PatchEnd::Output),
        ],
    });
    owner.mix = 0.3; // the owner's Mix is the slot's business, not the module's inlet
    let (e, _rt) = playing(owner, Arc::new(NoPlugins), "listen");
    let stop = AtomicBool::new(false);
    let slot_in = e.render_fx_input(PATCHER, &stop, &mut |_| {}).unwrap();
    let inlet = e.render_fx_input(PATCHER + 2, &stop, &mut |_| {}).unwrap();
    assert_eq!(slot_in.len(), inlet.len());
    let p = peak(&slot_in);
    assert!(p > 0.3, "the insert's input has the tone: {p}");
    let worst = slot_in.iter().zip(&inlet).fold(0f32, |w, (a, b)| w.max((2.0 * a - b).abs()));
    assert!(worst < 1e-4 * p, "the module hears both branches summed: off by {worst}");
    assert!(e.render_fx_input(PATCHER + 99, &stop, &mut |_| {}).is_err(), "no such effect");
}

/// A hosted-plugin host for tests: records what it vets, refuses to load while `allow` is off
/// (a plugin that is missing here), and reports `state-N` as each instance's state.
struct Host {
    allow: AtomicBool,
    vetted: Mutex<Vec<String>>,
    reads: AtomicUsize,
}

struct Unity;
impl Processor for Unity {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= 0.5;
        }
    }
}

impl PluginFactory for Host {
    fn create(&self, _id: Id, p: &PluginRef, _sr: f32, _max_block: usize, _live: bool) -> Result<Box<dyn Processor>, String> {
        if self.allow.load(Relaxed) {
            Ok(Box::new(Unity))
        } else {
            Err(format!("{} is not installed on this computer", p.name))
        }
    }
    fn vet(&self, plugins: &[(Id, &PluginRef, bool)]) {
        self.vetted.lock().unwrap().extend(plugins.iter().map(|(_, p, _)| p.cid.clone()));
    }
    fn state(&self, fx_id: Id) -> Option<String> {
        if !self.allow.load(Relaxed) {
            return None;
        }
        let n = self.reads.fetch_add(1, Relaxed);
        Some(format!("state-{fx_id}-{n}"))
    }
}

fn plugin(id: Id) -> Fx {
    let mut f = new_fx(id, FxKind::Plugin, 120.0);
    f.plugin = Some(PluginRef {
        format: "lv2".into(),
        path: "/usr/lib/lv2/half.lv2".into(),
        cid: format!("urn:test:half:{id}"),
        name: "Half".into(),
        vendor: "Test".into(),
        state: Some("saved".into()),
    });
    f
}

#[test]
fn a_hosted_plugin_module_is_vetted_passed_through_when_missing_and_its_state_kept() {
    let host = Arc::new(Host { allow: false.into(), vetted: Mutex::new(vec![]), reads: 0.into() });
    // a project opened from a file has its modules vetted before they load
    let file = std::env::temp_dir().join(format!("wave-patcher-inner-vet-{}.wave", std::process::id()));
    Engine::new(project_with(one_module(plugin(PATCHER + 1), 120.0)), host.clone()).save(&file).unwrap();
    let e = Engine::new(Project::empty(), host.clone());
    e.open(&file).unwrap();
    assert!(host.vetted.lock().unwrap().contains(&format!("urn:test:half:{}", PATCHER + 1)), "vetted when the project was opened");
    let mut rt = start(&e, "hosted");
    // missing here: an error on the module, the sound passes through it, its saved data stays
    assert!(e.state().fx_errors.get(&(PATCHER + 1)).is_some_and(|m| m.contains("not installed")), "{:?}", e.state().fx_errors);
    let missing = peak(&run(&mut rt, SR as usize / 4));
    assert!(missing > 0.4, "a missing module passes the sound through: {missing}");
    let saved = e.project_with_plugin_states();
    let st = |p: &Project, id: Id| p.locate_fx(id).and_then(|at| at.fx.plugin.as_ref()).and_then(|pl| pl.state.clone());
    assert_eq!(st(&saved, PATCHER + 1).as_deref(), Some("saved"), "the saved state is kept while it cannot load");

    // it loads now: it plays, and a new one added in an edit is vetted before it loads
    host.allow.store(true, Relaxed);
    e.retry_plugins();
    assert!(e.state().fx_errors.is_empty(), "{:?}", e.state().fx_errors);
    run(&mut rt, SR as usize / 8);
    let half = peak(&run(&mut rt, SR as usize / 4));
    assert!((half - missing * 0.5).abs() < missing * 0.05, "the loaded module plays: {half} against {missing}");
    let edit = |changes| e.apply(&[Op::EditPatch { patcher_id: PATCHER, changes }], false, None).unwrap();
    edit(vec![PatchChange::Add { module: module(plugin(PATCHER + 10)) }]);
    assert!(host.vetted.lock().unwrap().contains(&format!("urn:test:half:{}", PATCHER + 10)), "a module added by an edit is vetted");

    // a save reads each running module's state
    let saved = e.project_with_plugin_states();
    assert!(st(&saved, PATCHER + 1).is_some_and(|s| s.starts_with(&format!("state-{}-", PATCHER + 1))), "{:?}", st(&saved, PATCHER + 1));

    // unplugged, it is heard nowhere and has no instance: its live state is kept first, so
    // wiring it in again brings back the sound it had, not the one last saved
    assert_eq!(st(&e.project(), PATCHER + 1).as_deref(), Some("saved"));
    edit(vec![PatchChange::Disconnect { id: PATCHER + 3 }]);
    let kept = st(&e.project(), PATCHER + 1).unwrap();
    assert!(kept.starts_with(&format!("state-{}-", PATCHER + 1)), "the live state is kept at the unplug: {kept}");
    edit(vec![PatchChange::Connect { cable: cable(PATCHER + 3, m(PATCHER + 1), PatchEnd::Output) }]);
    assert_eq!(st(&e.project(), PATCHER + 1), Some(kept), "wired in again from the state it had");

    // a duplicate starts from the live state, and undoing a removal brings the live state back
    edit(vec![PatchChange::Duplicate { id: PATCHER + 1, new_id: PATCHER + 20, x: None, y: None }]);
    let copy = st(&e.project(), PATCHER + 20).unwrap();
    assert!(copy.starts_with(&format!("state-{}-", PATCHER + 1)), "the copy carries the live state: {copy}");
    edit(vec![PatchChange::Remove { id: PATCHER + 1 }]);
    let at_removal = st(&e.project_with_plugin_states(), PATCHER + 20);
    assert!(at_removal.is_some());
    assert!(e.undo());
    let back = st(&e.project(), PATCHER + 1).unwrap();
    assert!(back.starts_with(&format!("state-{}-", PATCHER + 1)) && back != copy, "undo restores the state read at the removal: {back}");
}

/// A Patcher lines its branches up when it is built: a module's look-ahead cannot follow an
/// envelope or a controller, so neither is taken, and one already in a file drives nothing.
#[test]
fn a_module_s_look_ahead_stays_manual() {
    let auto = |param: &str| Automation {
        id: 9500,
        name: param.into(),
        color: "#e0a44a".into(),
        target: AutoTarget::Fx { fx_id: PATCHER + 1, param: param.into() },
        points: vec![AutoPoint::at(0.0, 0.0), AutoPoint::at(16.0, 0.0)],
    };
    let e = Engine::new(project_with(one_module(new_fx(PATCHER + 1, FxKind::Limit, 120.0), 120.0)), Arc::new(NoPlugins));
    assert!(e.apply(&[Op::PutAutomation { automation: auto("look") }], false, None).is_err());
    e.apply(&[Op::PutAutomation { automation: auto("ceil") }], false, None).unwrap();
}

/// A layer plays under the shared fader of its patch from the first sample on: turning the
/// root down sounds exactly like turning the layer itself down.
#[test]
fn a_layer_starts_at_the_shared_fader_s_level() {
    let render = |root_vol: f64, layer_vol: f64| {
        let mut p = Project::sketch();
        for m in p.inserts.iter_mut() {
            m.fx.clear();
        }
        let owner = new_fx(p.alloc_id(), FxKind::Patcher, p.bpm);
        let (root, layer) = (p.channels[0].id, p.channels[1].id);
        let bus = p.inserts[1].id;
        for (i, vol) in [(0, root_vol), (1, layer_vol)] {
            let c = &mut p.channels[i];
            c.vol = vol as _;
            c.pan = 0.0;
            c.insert = Some(bus);
            c.func.patch_owner = Some(owner.id);
            // the root's own voice is out of the played range: only the layer sounds
            let (key_lo, key_hi) = if i == 0 { (127, 127) } else { (0, 126) };
            c.func.layer = Some(NoteCable { input: root, bus, key_lo, key_hi, vel_lo: 1, vel_hi: 127, transpose: 0 });
        }
        p.inserts[1].fx.push(owner);
        for pt in p.patterns.iter_mut() {
            pt.notes.clear();
        }
        let pat = p.patterns[0].id;
        let note = serde_json::json!({ "ch": root, "step": 0.0, "len": 4.0, "p": 60 });
        p.patterns[0].notes.push(serde_json::from_value(note).unwrap());
        let clip = serde_json::json!({ "id": 9700, "kind": "pat", "ref": pat, "track": 0, "start": 0.0, "len": 4.0, "offset": 0.0, "muted": false, "gain": 0.0 });
        p.clips = vec![serde_json::from_value(clip).unwrap()];
        let e = Engine::new(p, Arc::new(NoPlugins));
        assert!(e.project().channel(layer).is_some());
        e.render(0.0, 1.0, 0.0, SR).unwrap()
    };
    let (shared, own) = (render(0.2, 0.8), render(0.8, 0.2));
    assert!(peak(&own) > 1e-3, "the layer sounds");
    let worst = shared.iter().zip(&own).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 1e-5, "the layer starts at another level than the shared fader's: off by {worst}");
}
