//! The Patcher's graph through the engine (#679): one undo step per edit, ids never handed out
//! twice across undo and redo, save and reopen, a broken graph from a file kept and reported,
//! and whole-project replacement held to the same rules as edits.

use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::patch::PatchChange;
use wave_engine::{Engine, NoPlugins, Op};

const PATCHER: Id = 5000;

fn m(id: Id) -> PatchEnd {
    PatchEnd::Module { id }
}

fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
    Cable { id, from, to, gain: 1.0, mute: false }
}

fn module(id: Id, kind: FxKind, x: f32) -> PatchModule {
    PatchModule { fx: new_fx(id, kind, 120.0), label: String::new(), x, y: 0.0 }
}

/// An engine with a Patcher on insert 1 split into a clean low path (EQ) and a distorted high
/// path (Saturator).
fn split() -> Arc<Engine> {
    let mut p = Project::routed();
    p.next_id = PATCHER;
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.apply(&[Op::PutFx { insert_id: 1, fx: new_fx(PATCHER, FxKind::Patcher, 120.0), index: None }], false, None).unwrap();
    let changes = vec![
        PatchChange::Disconnect { id: 5001 },
        PatchChange::Add { module: module(5002, FxKind::Eq, 100.0) },
        PatchChange::Add { module: module(5003, FxKind::Sat, 100.0) },
        PatchChange::Connect { cable: cable(5004, PatchEnd::Input, m(5002)) },
        PatchChange::Connect { cable: cable(5005, m(5002), PatchEnd::Output) },
        PatchChange::Connect { cable: cable(5006, PatchEnd::Input, m(5003)) },
        PatchChange::Connect { cable: cable(5007, m(5003), PatchEnd::Output) },
    ];
    e.apply_labeled(&[Op::EditPatch { patcher_id: PATCHER, changes }], false, None, Some("Patcher: split")).unwrap();
    e
}

fn graph(p: &Project) -> Patch {
    p.fx_slot(PATCHER).unwrap().fx.patch.clone().unwrap()
}

#[test]
fn an_edit_is_one_undo_step_and_its_ids_are_never_handed_out_again() {
    let e = split();
    let after = e.project();
    assert_eq!(graph(&after).modules.len(), 2);
    assert_eq!(after.next_id, 5008);
    assert!(e.undo());
    let back = e.project();
    assert_eq!(graph(&back), Patch::passthrough(5001), "one step back is the new Patcher");
    assert_eq!(back.next_id, 5008, "undo keeps the ids the edit took");
    assert!(e.redo());
    assert_eq!(e.project().fx_slot(PATCHER).unwrap().fx, after.fx_slot(PATCHER).unwrap().fx);
    assert_eq!(e.project().next_id, 5008);
    assert!(e.undo() && e.undo());
    let start = e.project();
    assert!(start.locate_fx(PATCHER).is_none() && start.locate_fx(5003).is_none());
    assert_eq!(start.next_id, 5008, "back before the Patcher, its ids still are not handed out again");
}

#[test]
fn a_patch_survives_save_and_reopen() {
    let e = split();
    let mut sat = e.project().locate_fx(5003).unwrap().fx.clone();
    sat.params.insert("drive".into(), 9.0);
    e.apply(&[Op::PutFx { insert_id: 1, fx: sat, index: None }], false, None).unwrap();
    e.apply(
        &[Op::EditPatch {
            patcher_id: PATCHER,
            changes: vec![PatchChange::Level { id: 5006, gain: 0.7 }, PatchChange::Rename { id: 5003, label: "Grit".into() }],
        }],
        false,
        None,
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("split.wave");
    e.save(&path).unwrap();
    let other = Engine::new(Project::empty(), Arc::new(NoPlugins));
    other.open(&path).unwrap();
    let (a, b) = (e.project(), other.project());
    assert_eq!(graph(&b), graph(&a));
    assert_eq!(b.locate_fx(5003).unwrap().fx.params.get("drive"), Some(&9.0));
    assert!(b.next_id >= 5008);
    assert!(!other.state().fx_errors.contains_key(&PATCHER));
}

#[test]
fn a_broken_graph_from_a_file_is_kept_reported_and_repairable() {
    let e = split();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loop.wave");
    e.save(&path).unwrap();
    // a loop written into the file by hand
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let fx = v["project"]["inserts"][1]["fx"][0]["patch"]["cables"].as_array_mut().unwrap();
    fx.push(serde_json::json!({"id": 5008, "from": {"kind": "module", "id": 5002}, "to": {"kind": "module", "id": 5003}}));
    fx.push(serde_json::json!({"id": 5009, "from": {"kind": "module", "id": 5003}, "to": {"kind": "module", "id": 5002}}));
    std::fs::write(&path, serde_json::to_string(&v).unwrap()).unwrap();

    let other = Engine::new(Project::empty(), Arc::new(NoPlugins));
    other.open(&path).unwrap();
    let p = other.project();
    assert_eq!(graph(&p).cables.len(), 6, "nothing in it is dropped");
    assert!(p.next_id >= 5010, "its ids stay taken");
    let why = other.state().fx_errors.get(&PATCHER).cloned().unwrap_or_default();
    assert!(why.contains("cable 5009 would close a loop"), "{why}");
    // the repair: one batch that leaves a valid graph
    other.apply(&[Op::EditPatch { patcher_id: PATCHER, changes: vec![PatchChange::Disconnect { id: 5009 }] }], false, None).unwrap();
    assert!(!other.state().fx_errors.contains_key(&PATCHER));
}

#[test]
fn replacing_the_whole_project_follows_the_same_rules() {
    let e = split();
    let mut p = e.project();
    let rev = e.revision();
    p.inserts[1].fx[0].patch.as_mut().unwrap().modules.push(module(5100, FxKind::Patcher, 0.0));
    let err = e.set_project(p.clone(), None, None).unwrap_err().to_string();
    assert!(err.contains("a Patcher cannot hold another Patcher"), "{err}");
    assert_eq!(e.revision(), rev);
    p.inserts[1].fx[0].patch.as_mut().unwrap().modules.pop();
    p.inserts[1].fx[0].patch.as_mut().unwrap().modules[0].fx.key = Some(2);
    let err = e.set_project(p.clone(), None, None).unwrap_err().to_string();
    assert!(err.contains("takes no sidechain"), "{err}");
    // a valid one, written with an older counter: the counter does not go back
    p.inserts[1].fx[0].patch.as_mut().unwrap().modules[0].fx.key = None;
    p.inserts[1].fx[0].patch.as_mut().unwrap().cables[0].gain = 0.5;
    p.next_id = 10;
    e.set_project(p, None, None).unwrap();
    assert!(e.project().next_id >= 5008);
}

#[test]
fn a_patcher_passes_the_sound_through_until_its_graph_is_processed() {
    let plain = Engine::new(wave_engine::demo::sketch_project(), Arc::new(NoPlugins));
    let p = wave_engine::demo::sketch_project();
    let id = p.next_id;
    let ins = p.inserts.iter().find(|m| m.name == "Bass").unwrap().id;
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    e.apply(&[Op::PutFx { insert_id: ins, fx: new_fx(id, FxKind::Patcher, p.bpm), index: None }], false, None).unwrap();
    let (a, b) = (plain.render(0.0, 4.0, 0.5, 48000).unwrap(), e.render(0.0, 4.0, 0.5, 48000).unwrap());
    assert_eq!(a, b);
}

#[test]
fn a_graph_from_a_file_with_an_id_another_effect_has_is_reported_and_passes_the_sound_through() {
    // the sketch with a Compressor on another insert, and a Patcher on the Bass whose only
    // module, a Saturator, is written into the file under the Compressor's id
    let p = wave_engine::demo::sketch_project();
    let id = p.next_id;
    let bass = p.inserts.iter().find(|m| m.name == "Bass").unwrap().id;
    let other = p.inserts.iter().find(|m| m.id != 0 && m.id != bass).unwrap().id;
    let comp = Op::PutFx { insert_id: other, fx: new_fx(id, FxKind::Comp, p.bpm), index: None };
    let plain = Engine::new(p.clone(), Arc::new(NoPlugins));
    plain.apply(std::slice::from_ref(&comp), false, None).unwrap();
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    e.apply(&[comp, Op::PutFx { insert_id: bass, fx: new_fx(id + 1, FxKind::Patcher, p.bpm), index: None }], false, None).unwrap();
    let mut sat = new_fx(id + 3, FxKind::Sat, p.bpm);
    sat.params.insert("drive".into(), 100.0);
    let changes = vec![
        PatchChange::Disconnect { id: id + 2 },
        PatchChange::Add { module: PatchModule { fx: sat, label: String::new(), x: 0.0, y: 0.0 } },
        PatchChange::Connect { cable: cable(id + 4, PatchEnd::Input, m(id + 3)) },
        PatchChange::Connect { cable: cable(id + 5, m(id + 3), PatchEnd::Output) },
    ];
    e.apply(&[Op::EditPatch { patcher_id: id + 1, changes }], false, None).unwrap();
    assert_ne!(e.render(0.0, 4.0, 0.5, 48000).unwrap(), plain.render(0.0, 4.0, 0.5, 48000).unwrap(), "the Saturator is heard");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clash.wave");
    e.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let ins = v["project"]["inserts"].as_array_mut().unwrap().iter_mut().find(|m| m["id"] == bass).unwrap();
    let g = &mut ins["fx"].as_array_mut().unwrap().iter_mut().find(|f| f["id"] == id + 1).unwrap()["patch"];
    g["modules"][0]["fx"]["id"] = id.into();
    for c in g["cables"].as_array_mut().unwrap() {
        for end in ["from", "to"] {
            if c[end]["id"] == id + 3 {
                c[end]["id"] = id.into();
            }
        }
    }
    std::fs::write(&path, serde_json::to_string(&v).unwrap()).unwrap();

    let opened = Engine::new(Project::empty(), Arc::new(NoPlugins));
    opened.open(&path).unwrap();
    let why = opened.state().fx_errors.get(&(id + 1)).cloned().unwrap_or_default();
    assert!(why.contains(&format!("id {id}")), "the fault is reported: {why}");
    assert_eq!(
        opened.render(0.0, 4.0, 0.5, 48000).unwrap(),
        plain.render(0.0, 4.0, 0.5, 48000).unwrap(),
        "the reported graph does not run: the Patcher passes the sound through"
    );
}
