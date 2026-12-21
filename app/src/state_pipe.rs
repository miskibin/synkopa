//! The `state` event as a patch on the one sent before it.
//!
//! Every edit used to send the whole project to each webview (~600 KB for a large song).
//! WebView2 delivers an event by running it as a script, and a script that size took ~17 ms
//! to arrive, on every edit and every undo. The project rarely changes much between two
//! events, so the pipe sends only the top-level fields that changed, and of a list whose
//! items all carry a unique `id` (clips, patterns, channels…) only the items that changed
//! plus the new order of ids. The UI rebuilds the whole state from the last one it has
//! (`ui/src/api/statePipe.ts`), so everything past the transport sees the same `StateDto`
//! as before.
//!
//! The diff is taken on the serialized JSON, so it follows serde's field names and every
//! field a `Project` gains without a list to keep up to date. Messages are numbered: a
//! patch names the message it applies to (`base`), and a webview that does not hold that
//! one (it opened late, or missed one) asks [`StatePipe::last`] for the last message whole.
//! Every webview sees the same chain: catching up never restarts it.

use std::collections::{BTreeMap, HashMap, HashSet};

use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Default)]
pub struct StatePipe {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    seq: u64,
    /// The last message's project, one serialized value per top-level field.
    fields: BTreeMap<String, String>,
    /// The last message's other `StateDto` fields, as a JSON object.
    meta: String,
}

#[derive(Deserialize)]
struct IdOnly {
    id: u64,
}

/// The fields of a serialized `StateDto`: the project's own, and the rest as one object.
fn split_state(json: &str) -> Result<(BTreeMap<String, String>, String), serde_json::Error> {
    let top: BTreeMap<String, &RawValue> = serde_json::from_str(json)?;
    let mut project = BTreeMap::new();
    let mut meta = String::with_capacity(1024);
    meta.push('{');
    for (k, v) in top {
        if k == "project" {
            let fields: BTreeMap<String, &RawValue> = serde_json::from_str(v.get())?;
            project = fields.into_iter().map(|(k, v)| (k, v.get().to_owned())).collect();
        } else {
            if meta.len() > 1 {
                meta.push(',');
            }
            meta.push_str(&serde_json::to_string(&k)?);
            meta.push(':');
            meta.push_str(v.get());
        }
    }
    meta.push('}');
    Ok((project, meta))
}

/// A list's items by id, in order: `None` unless every item is an object with an `id` and
/// no two share one.
fn keyed(text: &str) -> Option<Vec<(u64, &str)>> {
    if !text.starts_with('[') {
        return None;
    }
    let items: Vec<&RawValue> = serde_json::from_str(text).ok()?;
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let id = serde_json::from_str::<IdOnly>(it.get()).ok()?.id;
        if !seen.insert(id) {
            return None;
        }
        out.push((id, it.get()));
    }
    Some(out)
}

/// One changed field: the new order of ids and the items that are new or differ, or else
/// the whole value.
fn field_patch(old: Option<&str>, new: &str, out: &mut String) {
    if let (Some(old), Some(next)) = (old.and_then(keyed), keyed(new)) {
        let before: HashMap<u64, &str> = old.into_iter().collect();
        out.push_str("{\"ids\":[");
        for (i, (id, _)) in next.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&id.to_string());
        }
        out.push_str("],\"put\":[");
        let mut first = true;
        for (id, text) in &next {
            if before.get(id) != Some(text) {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(text);
            }
        }
        out.push_str("]}");
    } else {
        out.push_str("{\"v\":");
        out.push_str(new);
        out.push('}');
    }
}

impl StatePipe {
    /// The message for a serialized `StateDto`, sent through `send` while the pipe is held, so
    /// messages leave in the order they were numbered. The first message (and one after a
    /// state that would not split) carries the whole project.
    pub fn send(&self, state_json: &str, send: impl FnOnce(String)) {
        let mut p = self.inner.lock();
        let Ok((fields, meta)) = split_state(state_json) else {
            // never expected (the engine's own serialization): the UI then resyncs in full
            p.fields.clear();
            p.meta.clear();
            p.seq += 1;
            send(format!("{{\"seq\":{},\"base\":null,\"state\":{state_json}}}", p.seq));
            return;
        };
        let base = p.seq;
        p.seq += 1;
        let mut out = String::with_capacity(4096);
        out.push_str(&format!("{{\"seq\":{},", p.seq));
        if p.meta.is_empty() {
            out.push_str("\"base\":null,\"meta\":");
            out.push_str(&meta);
            out.push_str(",\"project\":");
            push_project(&mut out, &fields);
        } else {
            out.push_str(&format!("\"base\":{base},\"meta\":"));
            out.push_str(&meta);
            out.push_str(",\"fields\":{");
            let mut first = true;
            for (k, v) in &fields {
                let old = p.fields.get(k).map(String::as_str);
                if old == Some(v.as_str()) {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                field_patch(old, v, &mut out);
            }
            out.push_str("},\"drop\":[");
            let mut first = true;
            for k in p.fields.keys().filter(|k| !fields.contains_key(*k)) {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
            }
            out.push(']');
        }
        out.push('}');
        p.fields = fields;
        p.meta = meta;
        send(out);
    }

    /// The last message sent, whole (a webview catching up); `None` before the first.
    pub fn last(&self) -> Option<String> {
        let p = self.inner.lock();
        if p.meta.is_empty() {
            return None;
        }
        let mut out = format!("{{\"seq\":{},\"base\":null,\"meta\":", p.seq);
        out.push_str(&p.meta);
        out.push_str(",\"project\":");
        push_project(&mut out, &p.fields);
        out.push('}');
        Some(out)
    }
}

fn push_project(out: &mut String, fields: &BTreeMap<String, String>) {
    out.push('{');
    for (i, (k, v)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&serde_json::to_string(k).unwrap_or_default());
        out.push(':');
        out.push_str(v);
    }
    out.push('}');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// What the UI does with a message (`ui/src/api/statePipe.ts`), on `Value`s.
    fn apply(base: &mut Option<(u64, Value)>, msg: &str) -> Value {
        let m: Value = serde_json::from_str(msg).unwrap();
        let seq = m["seq"].as_u64().unwrap();
        if m.get("state").is_some() {
            *base = Some((seq, m["state"].clone()));
            return m["state"].clone();
        }
        if m["base"].is_null() {
            let mut s = m["meta"].clone();
            s["project"] = m["project"].clone();
            *base = Some((seq, s.clone()));
            return s;
        }
        let (bseq, prev) = base.as_ref().unwrap();
        assert_eq!(m["base"].as_u64().unwrap(), *bseq, "a patch on another message");
        let mut project = prev["project"].as_object().unwrap().clone();
        for (k, f) in m["fields"].as_object().unwrap() {
            if let Some(v) = f.get("v") {
                project.insert(k.clone(), v.clone());
            } else {
                let old: HashMap<u64, Value> =
                    project[k].as_array().unwrap().iter().map(|x| (x["id"].as_u64().unwrap(), x.clone())).collect();
                let put: HashMap<u64, Value> =
                    f["put"].as_array().unwrap().iter().map(|x| (x["id"].as_u64().unwrap(), x.clone())).collect();
                let items: Vec<Value> = f["ids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| {
                        let id = id.as_u64().unwrap();
                        put.get(&id).or_else(|| old.get(&id)).unwrap().clone()
                    })
                    .collect();
                project.insert(k.clone(), Value::Array(items));
            }
        }
        for k in m["drop"].as_array().unwrap() {
            project.remove(k.as_str().unwrap());
        }
        let mut s = m["meta"].clone();
        s["project"] = Value::Object(project);
        *base = Some((seq, s.clone()));
        s
    }

    fn state(project: Value, revision: u64) -> String {
        json!({ "revision": revision, "canUndo": true, "project": project }).to_string()
    }

    fn send(pipe: &StatePipe, s: &str) -> String {
        let mut got = String::new();
        pipe.send(s, |m| got = m);
        got
    }

    #[test]
    fn the_first_message_is_whole_and_later_ones_carry_only_what_changed() {
        let pipe = StatePipe::default();
        let mut ui = None;
        let p0 = json!({ "bpm": 120.0, "clips": [{ "id": 1, "start": 0.0 }, { "id": 2, "start": 4.0 }], "tempoPoints": [] });
        let m0 = send(&pipe, &state(p0.clone(), 1));
        assert!(m0.contains("\"base\":null"));
        assert_eq!(apply(&mut ui, &m0)["project"], p0);

        // one clip moves: only it is sent, with the order of ids
        let p1 = json!({ "bpm": 120.0, "clips": [{ "id": 1, "start": 0.0 }, { "id": 2, "start": 8.0 }], "tempoPoints": [] });
        let m1 = send(&pipe, &state(p1.clone(), 2));
        assert!(!m1.contains("\"start\":0.0"), "{m1}");
        assert!(!m1.contains("bpm"), "{m1}");
        let s1 = apply(&mut ui, &m1);
        assert_eq!(s1["project"], p1);
        assert_eq!(s1["revision"], 2);

        // removed, reordered, added; a whole-value field; a field that goes away
        let p2 = json!({ "bpm": 98.0, "clips": [{ "id": 3, "start": 1.0 }, { "id": 1, "start": 0.0 }] });
        let s2 = apply(&mut ui, &send(&pipe, &state(p2.clone(), 3)));
        assert_eq!(s2["project"], p2);

        // a list that is not keyed by unique ids is sent whole
        let p3 = json!({ "bpm": 98.0, "clips": [{ "id": 3 }, { "id": 3 }], "loopRange": [1, 2] });
        assert_eq!(apply(&mut ui, &send(&pipe, &state(p3.clone(), 4)))["project"], p3);
        let p4 = json!({ "bpm": 98.0, "clips": [{ "id": 3 }, { "id": 4 }], "loopRange": [1, 3] });
        assert_eq!(apply(&mut ui, &send(&pipe, &state(p4.clone(), 5)))["project"], p4);
    }

    #[test]
    fn a_webview_that_opens_late_catches_up_on_the_last_message_without_restarting_the_chain() {
        let pipe = StatePipe::default();
        assert!(pipe.last().is_none());
        let mut early = None;
        let p0 = json!({ "clips": [{ "id": 1, "start": 0.0 }] });
        apply(&mut early, &send(&pipe, &state(p0, 1)));
        let p1 = json!({ "clips": [{ "id": 1, "start": 2.0 }] });
        apply(&mut early, &send(&pipe, &state(p1.clone(), 2)));
        // the late one takes the last message whole: the same state the early one holds
        let mut late = None;
        let caught = apply(&mut late, &pipe.last().unwrap());
        assert_eq!(caught["project"], p1);
        assert_eq!(caught["revision"], 2);
        // and both apply the next patch
        let p2 = json!({ "clips": [{ "id": 1, "start": 3.0 }, { "id": 2, "start": 0.0 }] });
        let m2 = send(&pipe, &state(p2.clone(), 3));
        assert_eq!(apply(&mut early, &m2)["project"], p2);
        assert_eq!(apply(&mut late, &m2)["project"], p2);
    }

    #[test]
    fn strings_with_quotes_and_unicode_survive_the_round_trip() {
        let pipe = StatePipe::default();
        let mut ui = None;
        let p0 = json!({ "tracks": [{ "id": 1, "name": "a \"b\" \\ ą" }] });
        apply(&mut ui, &send(&pipe, &state(p0, 1)));
        let p1 = json!({ "tracks": [{ "id": 1, "name": "zażółć\n\"x\"" }], "notebook": "ü" });
        assert_eq!(apply(&mut ui, &send(&pipe, &state(p1.clone(), 2)))["project"], p1);
    }

    /// The messages for a scripted run of states, beside the states themselves: the UI's
    /// decoder replays them (`ui/src/api/statePipe.test.ts`), so the two sides cannot drift.
    /// `UPDATE_FIXTURES=1 cargo test -p wave-app state_pipe` rewrites it.
    #[test]
    fn the_ui_fixture_is_current() {
        let states = [
            json!({ "bpm": 120.0, "clips": [{ "id": 1, "start": 0.0 }, { "id": 2, "start": 4.0 }], "patterns": [{ "id": 7, "notes": [] }], "tempoPoints": [] }),
            json!({ "bpm": 120.0, "clips": [{ "id": 1, "start": 0.0 }, { "id": 2, "start": 8.0 }], "patterns": [{ "id": 7, "notes": [] }], "tempoPoints": [] }),
            json!({ "bpm": 99.5, "clips": [{ "id": 3, "start": 1.0 }, { "id": 1, "start": 0.0 }], "patterns": [{ "id": 7, "notes": [{ "p": 60 }] }], "tempoPoints": [{ "t": 0.0, "bpm": 99.5 }] }),
            json!({ "bpm": 99.5, "clips": [], "patterns": [{ "id": 7, "notes": [{ "p": 60 }] }, { "id": 8, "name": "\"quoted\" ż" }], "loopRange": [0.0, 4.0] }),
            json!({ "bpm": 99.5, "clips": [{ "id": 5 }, { "id": 5 }], "patterns": [{ "id": 8, "name": "\"quoted\" ż" }] }),
        ];
        let pipe = StatePipe::default();
        let mut steps = vec![];
        for (i, p) in states.iter().enumerate() {
            let s = state(p.clone(), i as u64 + 1);
            let msg = send(&pipe, &s);
            let whole: Value = serde_json::from_str(&s).unwrap();
            steps.push(json!({ "message": msg, "state": whole }));
        }
        let text = serde_json::to_string_pretty(&json!({ "steps": steps, "last": pipe.last().unwrap() })).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/api/__fixtures__/statePipe.json");
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(have, text, "ui/src/api/__fixtures__/statePipe.json is stale: run with UPDATE_FIXTURES=1");
    }
}
