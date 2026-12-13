//! `synkopa-web`: the browser demo's engine server. Each WebSocket connection gets an engine
//! of its own (the same [`Headless`] the CLI's file mode uses, so every edit goes through the
//! same engine and actions as the desktop app), played by a clock thread instead of a sound
//! card. The browser receives:
//!
//! - text `{"id":n,"ok":value}` / `{"id":n,"err":"message"}`: the reply to command `n`;
//! - text `{"event":name,"payload":value}`: an engine event (`state`, `export-progress`);
//! - binary `[1, frame…]`: a telemetry frame, the same bytes the desktop UI's channel gets;
//! - binary `[2, i16 stereo interleaved…]`: 48 kHz audio (silent blocks are not sent);
//! - binary `[3, id u32 LE, bytes…]`: the reply to a command whose answer is bytes
//!   (waveforms, a saved project, an exported file).
//!
//! Requests are text `{"id":n,"cmd":"apply_ops","args":{…}}` with the desktop commands' names
//! and camelCase arguments. Only the commands a visitor can use without a file system, audio
//! device or plugins are served; the rest are refused with a message the UI shows.

use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};
use tungstenite::{Message, WebSocket};
use wave_engine::{Op, Project};

use crate::actions::{self, Host};
use crate::headless::Headless;

type R<T> = Result<T, String>;

/// Output rate and the block the clock thread renders at a time (5 ms).
const SR: u32 = 48_000;
const BLOCK: usize = 240;
/// A visitor that sends nothing for this long is disconnected (their engine is dropped).
const IDLE: Duration = Duration::from_secs(30 * 60);
/// Largest project or audio file a visitor may upload.
const MAX_UPLOAD: usize = 32 << 20;

enum Out {
    Text(String),
    Bin(Vec<u8>),
}

pub struct Config {
    pub addr: String,
    pub max_sessions: usize,
}

impl Config {
    pub fn from_env() -> Self {
        let addr = std::env::var("SYNKOPA_WEB_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".into());
        let max_sessions = std::env::var("SYNKOPA_WEB_MAX_SESSIONS").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
        Self { addr, max_sessions }
    }
}

/// Serves until the process is killed.
pub fn serve(cfg: Config) -> std::io::Result<()> {
    crate::ensure_c_numeric_locale();
    let listener = TcpListener::bind(&cfg.addr)?;
    eprintln!("synkopa-web: listening on ws://{} (at most {} sessions)", cfg.addr, cfg.max_sessions);
    let live = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let live = live.clone();
        let max = cfg.max_sessions;
        std::thread::spawn(move || {
            if let Err(e) = session(stream, &live, max) {
                eprintln!("synkopa-web: session ended: {e}");
            }
        });
    }
    Ok(())
}

struct Slot<'a>(&'a AtomicUsize);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn session(stream: TcpStream, live: &AtomicUsize, max: usize) -> R<()> {
    stream.set_nodelay(true).ok();
    // anything that is not a WebSocket (a health check, a crawler) is dropped quietly
    let Ok(mut ws) = tungstenite::accept(stream) else { return Ok(()) };
    if live.fetch_add(1, Ordering::SeqCst) >= max {
        live.fetch_sub(1, Ordering::SeqCst);
        let _ = ws.send(Message::Text(json!({ "event": "busy", "payload": max }).to_string().into()));
        let _ = ws.close(None);
        return Ok(());
    }
    let _slot = Slot(live);
    let host = Arc::new(Headless::new(Project::demo()));
    let engine = host.engine().clone();
    // one core per visitor: the server shares two between all of them
    engine.set_render_workers(1);
    let (tx, rx) = mpsc::channel::<Out>();
    {
        let tx = tx.clone();
        engine.on_change(move |dto| {
            let _ = tx.send(Out::Text(json!({ "event": "state", "payload": dto }).to_string()));
        });
    }
    let stop = Arc::new(AtomicBool::new(false));
    let clock = {
        let rt = engine.create_rt(SR as f32, BLOCK);
        let (tx, stop) = (tx.clone(), stop.clone());
        std::thread::Builder::new().name("synkopa-web-clock".into()).spawn(move || play(rt, &tx, &stop)).map_err(|e| e.to_string())?
    };
    let r = pump(&mut ws, &host, &tx, &rx);
    stop.store(true, Ordering::Relaxed);
    let _ = clock.join();
    engine.set_frame_sink(None);
    r
}

/// The sound card: renders a block every 5 ms of wall-clock time and sends the audible ones.
fn play(mut rt: wave_engine::Rt, tx: &Sender<Out>, stop: &AtomicBool) {
    let period = Duration::from_secs_f64(BLOCK as f64 / SR as f64);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        rt.process(&mut l, &mut r, None);
        if l.iter().chain(r.iter()).any(|x| x.abs() > 1e-6) {
            let mut b = Vec::with_capacity(1 + BLOCK * 4);
            b.push(2u8);
            for (a, c) in l.iter().zip(r.iter()) {
                b.extend_from_slice(&((a.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
                b.extend_from_slice(&((c.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
            if tx.send(Out::Bin(b)).is_err() {
                return;
            }
        }
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_millis(200) {
            // fell far behind (the machine was busy): skip ahead instead of rushing
            next = now;
        }
    }
}

fn pump(ws: &mut WebSocket<TcpStream>, host: &Arc<Headless>, tx: &Sender<Out>, rx: &Receiver<Out>) -> R<()> {
    ws.get_mut().set_read_timeout(Some(Duration::from_millis(2))).map_err(|e| e.to_string())?;
    let mut last = Instant::now();
    loop {
        while let Ok(m) = rx.try_recv() {
            let m = match m {
                Out::Text(s) => Message::Text(s.into()),
                Out::Bin(b) => Message::Binary(b.into()),
            };
            ws.write(m).map_err(|e| e.to_string())?;
        }
        ws.flush().or_else(would_block).map_err(|e| e.to_string())?;
        match ws.read() {
            Ok(Message::Text(t)) => {
                last = Instant::now();
                request(host, tx, &t);
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return Ok(()),
            Err(e) => return Err(e.to_string()),
        }
        if last.elapsed() > IDLE {
            let _ = ws.close(None);
            return Ok(());
        }
    }
}

fn would_block(e: tungstenite::Error) -> Result<(), tungstenite::Error> {
    match e {
        tungstenite::Error::Io(ref io) if io.kind() == ErrorKind::WouldBlock => Ok(()),
        e => Err(e),
    }
}

enum Reply {
    Json(Value),
    Bytes(Vec<u8>),
}

/// Runs one request on a worker thread (a render or an import must not stall the audio
/// sending), replying through `tx`.
fn request(host: &Arc<Headless>, tx: &Sender<Out>, text: &str) {
    let Ok(req) = serde_json::from_str::<Value>(text) else { return };
    let id = req["id"].as_u64().unwrap_or(0);
    let cmd = req["cmd"].as_str().unwrap_or("").to_owned();
    let args = req.get("args").cloned().unwrap_or(Value::Null);
    if cmd == "telemetry_subscribe" {
        let t = tx.clone();
        host.engine().set_frame_sink(Some(Box::new(move |bytes: Vec<u8>| {
            let mut b = Vec::with_capacity(bytes.len() + 1);
            b.push(1u8);
            b.extend_from_slice(&bytes);
            let _ = t.send(Out::Bin(b));
        })));
        let _ = tx.send(Out::Text(json!({ "id": id, "ok": null }).to_string()));
        return;
    }
    let (host, tx) = (host.clone(), tx.clone());
    // typing and auditions answer in order and at once: no thread hop
    let inline = matches!(cmd.as_str(), "typing_note" | "note_audition" | "transport_play" | "transport_stop" | "preview_stop");
    let run = move || {
        let out = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(&host, &tx, &cmd, &args))) {
            Ok(Ok(Reply::Json(v))) => Out::Text(json!({ "id": id, "ok": v }).to_string()),
            Ok(Ok(Reply::Bytes(b))) => {
                let mut m = Vec::with_capacity(b.len() + 5);
                m.push(3u8);
                m.extend_from_slice(&(id as u32).to_le_bytes());
                m.extend_from_slice(&b);
                Out::Bin(m)
            }
            Ok(Err(e)) => Out::Text(json!({ "id": id, "err": e }).to_string()),
            Err(_) => Out::Text(json!({ "id": id, "err": format!("{cmd} failed") }).to_string()),
        };
        let _ = tx.send(out);
    };
    if inline {
        run();
    } else {
        std::thread::spawn(run);
    }
}

fn arg<'a>(a: &'a Value, k: &str) -> Option<&'a Value> {
    a.get(k).filter(|v| !v.is_null())
}
fn u(a: &Value, k: &str) -> R<u64> {
    arg(a, k).and_then(Value::as_u64).ok_or_else(|| format!("missing `{k}`"))
}
fn f(a: &Value, k: &str) -> Option<f64> {
    arg(a, k).and_then(Value::as_f64)
}
fn b(a: &Value, k: &str) -> Option<bool> {
    arg(a, k).and_then(Value::as_bool)
}
fn s<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    arg(a, k).and_then(Value::as_str)
}
fn es<E: ToString>(e: E) -> String {
    e.to_string()
}
fn to_json<T: serde::Serialize>(v: T) -> R<Reply> {
    serde_json::to_value(v).map(Reply::Json).map_err(es)
}
fn f32_bytes(x: impl IntoIterator<Item = f32>) -> Reply {
    Reply::Bytes(x.into_iter().flat_map(f32::to_le_bytes).collect())
}

/// Commands that read or change the visitor's computer rather than the song: answered
/// as "nothing here" so the UI shows its empty states instead of errors.
fn empty_answer(cmd: &str) -> Option<Value> {
    Some(match cmd {
        "recent_projects"
        | "draft_list"
        | "template_list"
        | "recovery_list"
        | "take_project_open_requests"
        | "plugin_crash_suspects"
        | "global_midi_maps"
        | "midi_list_devices"
        | "midi_list_outputs"
        | "fx_chain"
        | "audio_hosts" => json!([]),
        "opening_crash" => Value::Null,
        "set_selected_channel"
        | "midi_set_clock_ports"
        | "update_mark_seen"
        | "recent_forget"
        | "recovery_write"
        | "midi_learn_listen"
        | "plugin_typing_keys"
        | "export_cancel"
        | "draft_keep" => Value::Null,
        _ => return None,
    })
}

fn dispatch(host: &Arc<Headless>, tx: &Sender<Out>, cmd: &str, a: &Value) -> R<Reply> {
    let e = host.engine();
    if let Some(v) = empty_answer(cmd) {
        if cmd == "set_selected_channel" {
            e.set_selected_channel(arg(a, "id").and_then(Value::as_u64));
        }
        return Ok(Reply::Json(v));
    }
    Ok(Reply::Json(match cmd {
        "get_state" => serde_json::to_value(e.state()).map_err(es)?,
        "apply_ops" => {
            let ops: Vec<Op> = serde_json::from_value(a.get("ops").cloned().unwrap_or(json!([]))).map_err(es)?;
            let rev = e
                .apply_labeled(&ops, b(a, "transient").unwrap_or(false), arg(a, "ifRevision").and_then(Value::as_u64), s(a, "label"))
                .map_err(es)?;
            json!({ "revision": rev })
        }
        "begin_gesture" => {
            e.begin_gesture(s(a, "label").map(str::to_owned));
            Value::Null
        }
        "end_gesture" => {
            e.end_gesture();
            Value::Null
        }
        "undo" => {
            e.undo();
            serde_json::to_value(e.state()).map_err(es)?
        }
        "redo" => {
            e.redo();
            serde_json::to_value(e.state()).map_err(es)?
        }
        "fx_catalog" => return to_json(wave_engine::catalog::catalog()),
        "transport_play" => {
            e.play(f(a, "fromBeat").unwrap_or(0.0));
            Value::Null
        }
        "transport_stop" => {
            e.stop().map_err(es)?;
            Value::Null
        }
        "transport_silence" => {
            e.silence();
            Value::Null
        }
        "transport_set" => {
            if let Some(beat) = f(a, "startBeat") {
                e.set_start(beat);
            }
            if let Some(q) = f(a, "recQuantize") {
                e.set_rec_quantize(q);
            }
            // there is no microphone here: recording takes notes only
            if b(a, "rec") == Some(true) || b(a, "monitor") == Some(true) || b(a, "recAudio") == Some(true) {
                e.set_rec_filter(Some(false), Some(true), b(a, "recAutomation"), b(a, "recAutoLatch"));
            }
            return to_json(e.set_transport(b(a, "metro"), b(a, "countIn"), b(a, "rec"), Some(false)));
        }
        "automation_override" => return to_json(e.automation_override(u(a, "id")?, b(a, "on").unwrap_or(false))),
        "watch_fx" => {
            let ids: Vec<u64> = serde_json::from_value(a.get("ids").cloned().unwrap_or(json!([]))).map_err(es)?;
            e.watch_fx(&ids);
            Value::Null
        }
        "source_peaks" => {
            let p = e.source_peaks(u(a, "id")?, b(a, "norm").unwrap_or(false), b(a, "rev").unwrap_or(false)).ok_or("no such source")?;
            return Ok(f32_bytes(p.iter().copied()));
        }
        "source_wave_tile" => {
            let level = u(a, "level")? as u32;
            let tile = u(a, "tile")? as usize;
            let p = e
                .source_wave_tile(u(a, "id")?, b(a, "norm").unwrap_or(false), b(a, "rev").unwrap_or(false), level, tile)
                .ok_or("no such source")?;
            return Ok(f32_bytes(p.iter().copied()));
        }
        "source_onsets" => {
            let o = e.source_onsets(u(a, "id")?).ok_or("no such source")?;
            return Ok(f32_bytes(o.iter().flat_map(|x| [x.pos, x.strength])));
        }
        "clip_peaks" => {
            let p = e.clip_peaks(u(a, "clipId")?).ok_or("no such clip")?;
            return Ok(f32_bytes(p.iter().copied()));
        }
        "note_audition" => {
            e.note_audition(
                u(a, "ch")?,
                arg(a, "key").and_then(Value::as_u64).map(|k| k as u8),
                f(a, "vel").unwrap_or(0.8) as f32,
                arg(a, "pattern").and_then(Value::as_u64),
            )
            .map_err(es)?;
            Value::Null
        }
        "typing_note" => {
            e.typing_note(u(a, "ch")?, u(a, "key")? as u8, f(a, "vel").unwrap_or(0.8) as f32, b(a, "on").unwrap_or(false));
            Value::Null
        }
        "pattern_play" => {
            let range = arg(a, "range").and_then(|r| Some((r.get(0)?.as_f64()?, r.get(1)?.as_f64()?)));
            e.pattern_play(arg(a, "pattern").and_then(Value::as_u64), f(a, "from").unwrap_or(0.0), range).map_err(es)?;
            Value::Null
        }
        "pattern_loop" => {
            let range = arg(a, "range").and_then(|r| Some((r.get(0)?.as_f64()?, r.get(1)?.as_f64()?)));
            e.pattern_loop(range).map_err(es)?;
            Value::Null
        }
        "preview_stop" => {
            actions::preview_stop(&**host, arg(a, "token").and_then(Value::as_u64));
            Value::Null
        }
        "preview_synth_preset" => {
            e.preview_synth_preset(u(a, "ch")?, s(a, "name").unwrap_or(""));
            Value::Null
        }
        "preview_clip" => {
            e.preview_clip(u(a, "clipId")?, f(a, "from")).map_err(es)?;
            Value::Null
        }
        "preview_clip_key" => {
            e.preview_clip_key(u(a, "clipId")?, u(a, "key")? as u8, f(a, "vel").unwrap_or(0.8) as f32).map_err(es)?;
            Value::Null
        }
        "preview_source" => return to_json(e.preview_source_span(u(a, "id")?, f(a, "from").zip(f(a, "to"))).map_err(es)?),
        "comp_audition" => {
            e.audition(u(a, "compId")?, arg(a, "takeId").and_then(Value::as_u64)).map_err(es)?;
            Value::Null
        }
        "trim_clip" => json!({ "sourceId": e.trim_clip(u(a, "clipId")?).map_err(es)? }),
        "make_unique" => {
            let ids: Vec<u64> = serde_json::from_value(a.get("clipIds").cloned().unwrap_or(json!([]))).map_err(es)?;
            actions::make_unique(&**host, &ids)?
        }
        "flatten_comp" => actions::flatten_comp(&**host, u(a, "clipId")?)?,
        "project_key" => return to_json(e.project_key()),
        "melody_channels" => actions::melody_channels(e, u(a, "clipId")?)?,
        "program_volume" => json!(wave_engine::VOL_UNITY),
        "set_program_volume" => {
            let vol = f(a, "vol").map(|v| v.clamp(0.0, 1.0) as f32).unwrap_or(wave_engine::VOL_UNITY);
            e.set_program_volume(vol);
            json!(vol)
        }
        "metronome_sound" => {
            let sound = arg(a, "sound").map(|v| serde_json::from_value(v.clone())).transpose().map_err(es)?;
            if let Some(sound) = sound {
                e.set_metronome_sound(sound);
            }
            serde_json::to_value(sound.unwrap_or_default()).map_err(es)?
        }
        "project_new" => {
            e.new_project(if b(a, "demo").unwrap_or(false) { Project::demo() } else { Project::empty() }).map_err(es)?;
            serde_json::to_value(e.state()).map_err(es)?
        }
        "app_info" => json!({ "version": env!("CARGO_PKG_VERSION"), "web": true }),
        "midi_status" | "midi_set_target" => json!({ "connected": null, "selected": null, "error": null, "lastNote": null, "notes": 0 }),
        "midi_get_transport" => return to_json(wave_midi_in::transport::Config::default()),
        // the sample library: the server's shared copy of the downloadable kits, read only
        "library_list" => json!({ "kits": crate::library::kits(), "folders": [] }),
        "library_install" => {
            let id = s(a, "id").ok_or("missing `id`")?.to_owned();
            crate::library::install(&id, |done, total| {
                let _ = tx.send(Out::Text(
                    json!({ "event": "library-progress", "payload": { "id": id, "done": done, "total": total } }).to_string(),
                ));
            })?;
            Value::Null
        }
        "library_files" => {
            return to_json(crate::library::kit_files(s(a, "kit").ok_or("only the Synkopa library is available in the browser demo")?)?)
        }
        "preview_file" => return to_json(e.preview_file(&in_library(s(a, "path").unwrap_or(""))?).map_err(es)?),
        "import_audio" => {
            let paths = a.get("paths").and_then(Value::as_array).ok_or("missing `paths`")?;
            for p in paths {
                in_library(p.as_str().unwrap_or(""))?;
            }
            actions::import(
                &**host,
                &json!({ "paths": paths, "track": arg(a, "track"), "beat": arg(a, "beat"), "step": b(a, "step").unwrap_or(true), "fit": b(a, "fit").unwrap_or(false) }),
            )?
        }
        // the "device" is the browser: what it plays is streamed from here
        "audio_get_config" => json!({
            "host": "browser", "output": "This browser", "input": null, "sampleRate": SR, "bufferSize": BLOCK,
            "inputChannel": null, "recOffsetMs": 0, "running": true, "actualRate": SR, "actualBuffer": BLOCK,
            "latencyMs": 100, "inputChannels": 0, "error": null, "asioCompiled": false, "unavailableOutput": null,
            "inputUnderruns": 0, "inputOverruns": 0, "inputDriftPpm": 0, "restarts": 0, "inputError": null,
            "note": "Sound streams from the Synkopa engine on the server. The browser demo has no microphone input."
        }),
        // --- the browser's own file handling (`web_*`): bytes in, bytes out
        "web_project_save" => {
            let dir = tempfile::tempdir().map_err(es)?;
            let path = dir.path().join("song.synkopa");
            e.save(&path).map_err(es)?;
            return Ok(Reply::Bytes(std::fs::read(&path).map_err(es)?));
        }
        "web_project_open" => {
            let bytes = upload(a)?;
            let dir = tempfile::tempdir().map_err(es)?;
            let name = s(a, "name").map(sanitize).unwrap_or_else(|| "song.synkopa".into());
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).map_err(es)?;
            let warnings = e.open(&path).map_err(es)?;
            // the engine keeps the sources it decoded: the temp file may go
            json!({ "state": e.state(), "warnings": warnings })
        }
        "web_import_audio" => {
            let bytes = upload(a)?;
            let dir = std::env::temp_dir().join("synkopa-web-imports");
            std::fs::create_dir_all(&dir).map_err(es)?;
            let path = dir.join(format!("{}-{}", std::process::id(), sanitize(s(a, "name").unwrap_or("sound.wav"))));
            std::fs::write(&path, bytes).map_err(es)?;
            let r = actions::import(
                &**host,
                &json!({ "paths": [path.to_string_lossy()], "track": arg(a, "track"), "beat": arg(a, "beat"), "step": b(a, "step").unwrap_or(true), "fit": b(a, "fit").unwrap_or(false) }),
            );
            let _ = std::fs::remove_file(&path);
            r?
        }
        "web_export_audio" => return export_audio(host, tx, a),
        c => {
            eprintln!("synkopa-web: refused `{c}`");
            return Err(format!("{c} is not available in the browser demo: download Synkopa for it"));
        }
    }))
}

fn upload(a: &Value) -> R<Vec<u8>> {
    let data = s(a, "data").ok_or("missing file")?;
    if data.len() > MAX_UPLOAD * 4 / 3 + 4 {
        return Err(format!("files over {} MB cannot be opened in the browser demo", MAX_UPLOAD >> 20));
    }
    base64::engine::general_purpose::STANDARD.decode(data).map_err(es)
}

/// A path a visitor may read: a file of the shared sample library, nothing else on the server.
fn in_library(path: &str) -> R<std::path::PathBuf> {
    let root = crate::library::library_dir().canonicalize().map_err(|_| "the sample library is not installed".to_string())?;
    let p = std::path::Path::new(path).canonicalize().map_err(|_| format!("{path}: no such file in the library"))?;
    if p.starts_with(&root) {
        Ok(p)
    } else {
        Err("only files of the Synkopa library can be opened in the browser demo".into())
    }
}

fn sanitize(name: &str) -> String {
    let n: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ')).take(80).collect();
    if n.trim_matches('.').is_empty() {
        "file".into()
    } else {
        n
    }
}

fn export_audio(host: &Arc<Headless>, tx: &Sender<Out>, a: &Value) -> R<Reply> {
    let fmt = actions::ExportFormat::parse(
        s(a, "format"),
        arg(a, "mp3Kbps").and_then(Value::as_u64).map(|k| k as u32),
        arg(a, "wavBits").and_then(Value::as_u64).map(|k| k as u32),
        b(a, "dither").unwrap_or(false),
    )?;
    let wrap = b(a, "wrapTail").unwrap_or(false);
    fmt.check_wrap(wrap)?;
    let rate = arg(a, "sampleRate").and_then(Value::as_u64).unwrap_or(48_000) as u32;
    if !(rate == 44_100 || rate == 48_000) {
        return Err("sample rate must be 44100 or 48000".into());
    }
    let auto_tail = b(a, "autoTail").unwrap_or(false);
    let tail = f(a, "tail").unwrap_or(2.0);
    if !(tail == 0.0 || tail == 2.0 || tail == 8.0) {
        return Err("tail must be 0, 2 or 8 seconds".into());
    }
    let pattern = arg(a, "pattern").and_then(Value::as_u64);
    let st = host.engine().state();
    let (from, to) = crate::export_span(&st.project, b(a, "useLoop").unwrap_or(false), wrap, pattern)?;
    let bounce = actions::Bounce { from, to, tail, rate, wrap, auto_tail, pattern };
    let dir = tempfile::tempdir().map_err(es)?;
    let out = dir.path().join(format!("song.{}", fmt.extension()));
    let progress = |p: &actions::ExportStatus| {
        let _ = tx.send(Out::Text(json!({ "event": "export-progress", "payload": p }).to_string()));
    };
    let cancel = AtomicBool::new(false);
    let report = actions::render_to_file(&**host, &out, bounce, &cancel, fmt, &progress)?;
    let bytes = std::fs::read(&out).map_err(es)?;
    // the report rides in front of the file: [len u32 LE][report JSON][file]
    let report = serde_json::to_vec(&report).map_err(es)?;
    let mut m = Vec::with_capacity(4 + report.len() + bytes.len());
    m.extend_from_slice(&(report.len() as u32).to_le_bytes());
    m.extend_from_slice(&report);
    m.extend_from_slice(&bytes);
    Ok(Reply::Bytes(m))
}

#[cfg(test)]
mod tests {
    use super::{in_library, sanitize};

    #[test]
    fn uploaded_names_cannot_leave_the_temp_folder() {
        assert_eq!(sanitize("../../etc/passwd"), "....etcpasswd");
        assert_eq!(sanitize(".."), "file");
        assert_eq!(sanitize("My Song (v2).synkopa"), "My Song v2.synkopa");
    }

    #[test]
    fn only_library_files_are_readable() {
        let outside = std::env::current_exe().unwrap();
        assert!(in_library(&outside.to_string_lossy()).is_err(), "a server file outside the library is refused");
        assert!(in_library("/definitely/not/here.wav").is_err());
        let lib = crate::library::library_dir();
        if let Ok(root) = lib.canonicalize() {
            let escape = root.join("..").join("..");
            assert!(in_library(&escape.to_string_lossy()).is_err(), "`..` out of the library is refused");
        }
    }
}
