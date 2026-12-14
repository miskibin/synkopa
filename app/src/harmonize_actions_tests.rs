//! Harmonize through the shared action (`harmonize_actions.rs`), the way every transport
//! reaches it: the Tauri command hands the payload directly, the browser transport sends the
//! UI's `{ args: … }` envelope — both shapes plan the same melody.

use serde_json::{json, Value};

use crate::headless::Files;
use wave_cli::Files as _;

fn seed() -> (Box<dyn wave_cli::Doc>, u64, u64) {
    let doc = Files.create("empty").unwrap();
    // a keys channel and its melody: C4 E4 G4 C5, a beat each
    let ch = 5001u64;
    let pat = 5002u64;
    let notes: Vec<Value> = [60u64, 64, 67, 72]
        .iter()
        .enumerate()
        .map(|(i, p)| json!({ "ch": ch, "step": 4 * i as u64, "len": 4u64, "p": p, "v": 0.9 }))
        .collect();
    doc.call("apply", &json!({ "ops": [
        { "op": "putChannel", "channel": { "id": ch, "name": "Melody", "color": "#4f8ef7", "kind": "keys", "keys": { "instrument": "grand-piano" }, "vol": 0.7937, "pan": 0, "mute": false, "solo": false, "insert": null, "root": 60 } },
        { "op": "putPattern", "pattern": { "id": pat, "name": "Melody", "color": "#4f8ef7", "len": 16.0, "bar": 4.0, "notes": notes } },
    ] }), None).unwrap();
    (doc, pat, ch)
}

fn romans(v: &Value) -> Vec<String> {
    v["alternatives"][0]["chords"].as_array().unwrap().iter().map(|c| c["roman"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_browser_args_envelope_plans_like_the_direct_payload() {
    let (doc, pat, ch) = seed();
    // the browser transport's shape: the whole payload inside an `args` object
    let enveloped = doc
        .call(
            "harmonize_plan",
            &json!({ "args": { "pattern": pat, "channel": ch, "keyChoice": { "kind": "pick", "root": 0, "minor": false } } }),
            None,
        )
        .unwrap();
    // the app's shape: the payload at the top level
    let direct = doc
        .call("harmonize_plan", &json!({ "pattern": pat, "channel": ch, "keyChoice": { "kind": "pick", "root": 0, "minor": false } }), None)
        .unwrap();
    assert_eq!(enveloped, direct, "both transports parse the same plan");
    assert!(!romans(&enveloped).is_empty(), "a plan came back: {enveloped:#}");
    assert!(!enveloped["alternatives"][0]["notes"].as_array().unwrap().is_empty());
    assert_eq!(enveloped["root"], 0);
    assert_eq!(enveloped["minor"], false);
}

#[test]
fn a_melody_without_notes_refuses_truthfully_through_the_envelope() {
    let (doc, _pat, _ch) = seed();
    let empty = 5003u64;
    doc.call(
        "apply",
        &json!({ "ops": [
        { "op": "putPattern", "pattern": { "id": empty, "name": "Empty", "color": "#4f8ef7", "len": 16.0, "bar": 4.0, "notes": [] } },
    ] }),
        None,
    )
    .unwrap();
    let e = doc.call("harmonize_plan", &json!({ "args": { "pattern": empty, "channel": 5001 } }), None).unwrap_err();
    assert!(e.contains("melody notes"), "got {e}");
}
