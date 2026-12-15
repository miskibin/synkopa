//! The control channel: everything that is not one audio block, as one line of JSON per
//! message on the host's stdin (requests) and on a private copy of its stdout (replies).
//!
//! Each line starts with [`PREFIX`], so anything else a plugin or a test harness prints is
//! skipped rather than misread (the host also points its own stdout at stderr before it loads
//! a plugin). A request carries an `id`; its reply carries the same `id` and either `ok`
//! (a JSON value) or `err` (a sentence).

use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "WAVE-HOST ";
/// Bumped when a message changes shape; checked in the `open` reply.
pub const PROTOCOL: u32 = 2;

/// The plugin to host and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSpec {
    /// `vst3`, `clap`, `lv2`
    pub format: String,
    /// The module (VST3 bundle, CLAP file, LV2 bundle), already resolved by the parent.
    pub path: String,
    /// VST3 class id, CLAP plugin id, LV2 URI.
    pub cid: String,
    /// For messages ("Vitalium crashed").
    pub name: String,
    pub instrument: bool,
    /// An offline render's instance (VST3 offline processing mode, no deadline).
    pub offline: bool,
    /// The saved state, base64 (as a project stores it).
    pub state: Option<String>,
    pub sample_rate: f32,
    pub max_block: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Map the block, load the plugin, start the audio thread. Answered with [`Opened`].
    Open {
        spec: OpenSpec,
        /// Names of the shared block and the doorbells (`req`: host waits, `done`: parent waits).
        block: String,
        bell_req: String,
        bell_done: String,
    },
    /// The plugin's state, base64.
    State,
    /// Its parameter list, in the format host's own JSON shape.
    Params,
    SetParam {
        /// The plugin's parameter id (`param`, not `id`: the envelope's `id` is the request's).
        param: u32,
        value: f64,
    },
    /// The latency the plugin reports now, in samples.
    Latency,
    /// Whether the state may have changed since the last ask (clears the flag).
    StateChanged,
    /// The plugin's own window and what goes with it (open, close, place, the header's
    /// strip): `call` is the application's own JSON, handed to [`crate::Control::ui`].
    Ui { call: serde_json::Value },
    /// Free the plugin and exit.
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub id: u64,
    #[serde(flatten)]
    pub req: Request,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reply {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
}

/// A line the host sends unasked (the user clicked something in the plugin's window): the
/// application's own JSON. It has no `id`, so it never reads as a [`Reply`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub event: serde_json::Value,
}

/// The answer to [`Request::Open`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub protocol: u32,
    pub latency: usize,
    /// The effect has a sidechain input (`Processor::has_sidechain_input`).
    #[serde(default)]
    pub sidechain: bool,
}

/// One line for the wire.
pub fn line<T: Serialize>(msg: &T) -> String {
    let mut s = String::from(PREFIX);
    // a request or reply always serialises (plain data, string keys)
    s.push_str(&serde_json::to_string(msg).unwrap_or_else(|_| "{}".into()));
    s.push('\n');
    s
}

/// The message on a line, or `None` for a line that is not ours. The marker may follow
/// something another writer left without a newline (a test harness's "test x ... ", a plugin's
/// half line written before the host took its stdout over).
pub fn parse<T: for<'de> Deserialize<'de>>(line: &str) -> Option<T> {
    let line = line.trim_end_matches(['\n', '\r']);
    let body = &line[line.find(PREFIX)? + PREFIX.len()..];
    serde_json::from_str(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_and_foreign_lines_are_skipped() {
        let e = Envelope { id: 7, req: Request::SetParam { param: 3, value: 0.5 } };
        let l = line(&e);
        assert!(l.starts_with(PREFIX) && l.ends_with('\n'));
        let back: Envelope = parse(&l).unwrap();
        assert_eq!((back.id, back.req), (7, Request::SetParam { param: 3, value: 0.5 }));
        assert!(parse::<Envelope>("running 1 test").is_none());
        assert!(parse::<Envelope>("WAVE-HOST not json").is_none());
        let after_junk: Envelope = parse(&format!("test host_entry ... {l}")).unwrap();
        assert_eq!(after_junk.id, 7);
        let r: Reply = parse(&line(&Reply { id: 7, ok: None, err: Some("no".into()) })).unwrap();
        assert_eq!(r.err.as_deref(), Some("no"));
        // an event is not a reply, and a reply is not an event
        let ev = line(&Event { event: serde_json::json!({ "kind": "settings" }) });
        assert!(parse::<Reply>(&ev).is_none());
        assert_eq!(parse::<Event>(&ev).unwrap().event["kind"], "settings");
        assert!(parse::<Event>(&line(&Reply { id: 1, ok: None, err: None })).is_none());
    }
}
