use super::*;
use wave_engine::Project;

fn visitor(p: Project) -> (Arc<Session>, Receiver<Out>) {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let ss = Session {
        host: Headless::without_plugins(p, dir.path()),
        dir,
        keys: mpsc::sync_channel(1).0,
        tx,
        lagging: AtomicBool::new(false),
        cancel: AtomicBool::new(false),
        heavy: AtomicBool::new(false),
        jobs: AtomicUsize::new(0),
        uploaded: AtomicU64::new(0),
        midi: Default::default(),
        next_file: AtomicUsize::new(0),
    };
    (Arc::new(ss), rx)
}

fn ask(ss: &Session, cmd: &str, a: Value) -> R<Value> {
    match dispatch(ss, cmd, &a)? {
        Reply::Json(v) => Ok(v),
        _ => panic!("{cmd} answers a file"),
    }
}

/// A bug report from the demo names the release it was made in, one the changelog knows.
#[test]
fn the_demo_says_which_release_it_is() {
    let (ss, _rx) = visitor(Project::empty());
    let v = ask(&ss, "app_info", json!({})).unwrap()["version"].as_str().unwrap().to_owned();
    assert_eq!(v, crate::version());
    assert!(include_str!("../../CHANGELOG.md").contains(&format!("\n## {v} ")), "{v}");
}

/// Every piece the browser would get, put together.
fn download(ss: &Session, cmd: &str, a: Value) -> R<Vec<u8>> {
    let Reply::File { head, file, dir } = dispatch(ss, cmd, &a)? else { panic!("{cmd} answers no file") };
    let mut l = Long { id: 7, head: std::io::Cursor::new(head), file: Some((file, dir)) };
    let mut out = vec![];
    loop {
        let (m, last) = l.next().unwrap();
        assert_eq!((m[0], &m[1..5]), (if last { 3 } else { 4 }, &7u32.to_le_bytes()[..]));
        assert!(m.len() <= PIECE + 5);
        out.extend_from_slice(&m[5..]);
        if last {
            return Ok(out);
        }
    }
}

/// `[len][report][file]` taken apart.
fn report(bytes: &[u8]) -> (Value, &[u8]) {
    let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    (serde_json::from_slice(&bytes[4..4 + n]).unwrap(), &bytes[4 + n..])
}

fn upload(ss: &Session, name: &str, bytes: &[u8]) -> String {
    ss.store(name, bytes).unwrap().display().to_string()
}

#[test]
fn a_long_reply_arrives_whole_in_pieces() {
    for size in [0, 1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE] {
        let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let mut l = Long { id: 1, head: std::io::Cursor::new(data.clone()), file: None };
        let mut got = vec![];
        loop {
            let (m, last) = l.next().unwrap();
            got.extend_from_slice(&m[5..]);
            if last {
                break;
            }
        }
        assert_eq!(got, data, "{size} bytes");
    }
}

#[test]
fn midi_goes_out_and_comes_back_in() {
    let (ss, _rx) = visitor(Project::sketch());
    let e = ss.host.engine();
    let ch = e.project().channels[0].id;
    ask(&ss, "apply_ops", json!({ "ops": [] })).unwrap();
    actions::control(&ss.host, "pattern", &json!({ "id": 1, "ch": ch, "steps": "x.x. x.x. x.x. x.x." }), None, None).unwrap();
    let out = download(&ss, "web_export_file", json!({ "cmd": "midi_export", "args": { "pattern": 1 } })).unwrap();
    let (r, file) = report(&out);
    assert!(r["notes"].as_u64().unwrap() >= 8 && r["out"].is_null(), "{r}");
    assert_eq!(&file[..4], b"MThd");
    let path = upload(&ss, "My beat.mid", file);
    let info = ask(&ss, "midi", json!({ "cmd": "midi_inspect", "args": { "path": path } })).unwrap();
    assert!(!info["parts"].as_array().unwrap().is_empty());
    let before = e.project().patterns.len();
    ask(&ss, "midi", json!({ "cmd": "midi_import", "args": { "path": path, "beat": 0.0 } })).unwrap();
    assert_eq!(e.project().patterns.len(), before + 1);
}

#[test]
fn commands_with_a_path_stay_in_the_visitors_folder() {
    let (ss, _rx) = visitor(Project::sketch());
    let other = tempfile::tempdir().unwrap();
    let foreign = other.path().join("a.mid");
    std::fs::write(&foreign, b"MThd").unwrap();
    let foreign = foreign.display().to_string();
    for (family, cmd) in
        [("midi", "midi_inspect"), ("midi", "midi_import"), ("musicxml", "musicxml_inspect"), ("musicxml", "musicxml_import")]
    {
        let err = ask(&ss, family, json!({ "cmd": cmd, "args": { "path": foreign } })).unwrap_err();
        assert!(err.contains("only your own files"), "{cmd}: {err}");
    }
    // the export writes where the server says, not where the browser asks
    let target = other.path().join("out.mid").display().to_string();
    assert!(ask(&ss, "midi", json!({ "cmd": "midi_export", "args": { "out": target } })).is_err());
    let _ = download(&ss, "web_export_file", json!({ "cmd": "midi_export", "args": { "out": target } }));
    assert!(!Path::new(&target).exists());
    // a family's name does not open the other commands
    assert!(ask(&ss, "midi", json!({ "cmd": "save", "args": { "path": target } })).is_err());
    assert!(dispatch(&ss, "web_export_file", &json!({ "cmd": "render", "args": {} })).is_err());
    assert!(ask(&ss, "cover_thumb", json!({ "path": foreign })).is_err());
    assert!(ask(&ss, "relink_sources", json!({ "args": { "items": [{ "sourceId": 1, "path": foreign }] } })).is_err());
    assert!(ask(&ss, "relink_sources", json!({ "args": { "folder": "/" } })).is_err());
    assert!(dispatch(&ss, "web_export_audio", &json!({ "format": "mp3", "coverArt": foreign })).is_err());
}

#[test]
fn presets_and_templates_are_the_visitors_own_and_come_back_next_visit() {
    let (ss, _rx) = visitor(Project::demo());
    let p = ss.host.engine().project();
    let insert = p.inserts.iter().find(|i| !i.fx.is_empty()).expect("the demo has effects").id;
    let chain = |cmd: &str, args: Value| json!({ "cmd": cmd, "args": args });
    ask(&ss, "fx_chain", chain("fx_chain_save", json!({ "insert": insert, "name": "Vocal" }))).unwrap();
    ask(&ss, "template_save", json!({ "name": "My start" })).unwrap();
    let kept = ask(&ss, "web_user_files", json!({})).unwrap();

    let (other, _rx) = visitor(Project::empty());
    let list = ask(&other, "fx_chain", chain("fx_chains", json!({}))).unwrap();
    assert_eq!(list, json!({ "dir": "", "presets": [] }), "another visitor does not see them");
    assert_eq!(ask(&other, "web_user_files_put", json!({ "files": kept })).unwrap(), 2);
    let list = ask(&other, "fx_chain", chain("fx_chains", json!({}))).unwrap();
    assert_eq!(list["presets"][0]["name"], "Vocal");
    ask(&other, "fx_chain", chain("fx_chain_load", json!({ "insert": 0, "name": "Vocal", "mode": "append" }))).unwrap();
    assert_eq!(ask(&other, "template_list", json!({})).unwrap()[0]["name"], "My start");
    let st = ask(&other, "template_open", json!({ "name": "My start" })).unwrap();
    assert_eq!(st["project"]["patterns"].as_array().unwrap().len(), p.patterns.len());
}

#[test]
fn a_browsers_copy_cannot_name_other_files_or_audio() {
    let (ss, _rx) = visitor(Project::empty());
    let evil = json!({ "project": { "sources": [{ "name": "s", "path": "/etc/hostname" }] } }).to_string();
    let files =
        json!({ "fxChains": { "../../up": "{}", "a/b": "{}" }, "templates": { "evil": evil, "junk": "not json" }, "other": { "x": "y" } });
    assert_eq!(ask(&ss, "web_user_files_put", json!({ "files": files })).unwrap(), 0);
}

#[test]
fn a_bounce_stays_in_the_visitors_folder_and_saves_with_the_song() {
    let (ss, _rx) = visitor(Project::sketch());
    let e = ss.host.engine();
    let ch = e.project().channels[0].id;
    actions::control(&ss.host, "pattern", &json!({ "id": 1, "ch": ch, "steps": "x... x... x... x..." }), None, None).unwrap();
    if e.project().clips.is_empty() {
        let clip = json!([{ "op": "addClip", "clip": { "kind": "pat", "source": 1, "track": 0, "start": 0.0, "len": 4.0 } }]);
        ask(&ss, "apply_ops", json!({ "ops": clip })).unwrap();
    }
    let track = e.project().clips[0].track;
    let r = ask(&ss, "consolidate_track", json!({ "track": track, "fromSongStart": true })).unwrap();
    assert!(r["clipId"].is_u64(), "{r}");
    let path = e.project().sources.iter().find(|s| json!(s.id) == r["sourceId"]).unwrap().path.clone();
    assert!(Path::new(&path).starts_with(ss.dir.path()), "{path}");
    let out = download(&ss, "web_project_save", json!({ "name": "My beat" })).unwrap();
    assert_eq!((out[0], &out[1..3]), (1, &b"PK"[..]), "a project ZIP: the bounce goes with it");
    let st = e.state();
    assert!(!st.dirty && st.path.unwrap().ends_with("My beat.synkopa"));
    // the ZIP opens elsewhere with nothing missing
    let (other, _rx) = visitor(Project::empty());
    let data = base64::engine::general_purpose::STANDARD.encode(&out[1..]);
    ask(&other, "web_project_open", json!({ "name": "My beat.zip", "data": data })).unwrap();
    let st = other.host.engine().state();
    assert!(st.missing.is_empty(), "{:?}", st.missing);
    ask(&ss, "unfreeze_track", json!({ "track": track })).unwrap();
}

#[test]
fn stems_come_as_one_zip() {
    let (ss, _rx) = visitor(Project::sketch());
    let e = ss.host.engine();
    let ch = e.project().channels[0].id;
    actions::control(&ss.host, "pattern", &json!({ "id": 1, "ch": ch, "steps": "x... x... x... x..." }), None, None).unwrap();
    let out = download(
        &ss,
        "web_export_stems",
        json!({ "pattern": 1, "useLoop": false, "tail": 0.0, "sampleRate": 48000, "format": "wav", "wavBits": 16, "includeMaster": true }),
    )
    .unwrap();
    let (r, file) = report(&out);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    assert_eq!(zip.len(), r["files"].as_array().unwrap().len());
    assert!(zip.by_name("Master.wav").is_ok(), "{r}");
    assert!(!ss.heavy.load(Ordering::SeqCst));
}

#[test]
fn an_instrument_that_failed_is_tried_again_after_its_download() {
    let (ss, _rx) = visitor(Project::empty());
    let info = wave_engine::keys::CATALOG.iter().find(|i| !i.bundled && !crate::library::library_dir().join(i.kit).exists());
    let Some(info) = info else { return };
    let mut p = Project::sketch();
    p.channels[0].src = serde_json::from_value(json!({ "kind": "keys", "keys": { "instrument": info.id } })).unwrap();
    ss.host.engine().new_project(p).unwrap();
    if !ss.host.engine().keys_instruments().iter().any(|k| k == info.id) {
        panic!("the test project does not play {}", info.id);
    }
    let state = || {
        let st = ask(&ss, "keys_status", json!({})).unwrap();
        st["instruments"].as_array().unwrap().iter().find(|i| i["id"] == info.id).unwrap()["state"].clone()
    };
    assert_eq!(state(), "idle");
    assert!(ss.host.load_keys(&|| {}).is_err());
    assert_eq!(state(), "missing");
    ss.host.retry_keys(info.kit);
    assert_eq!(state(), "idle", "the next load tries it again");
}

#[test]
fn another_visitors_files_are_not_reported() {
    let (a, _rx) = visitor(Project::empty());
    let (b, _rx2) = visitor(Project::empty());
    let library = crate::library::library_dir();
    let own = upload(&a, "secret song.wav", b"x");
    assert!(theirs(&a, &library, &own) && !theirs(&b, &library, &own));
    let r = ask(&b, "library_analyze", json!({ "paths": [own] })).unwrap();
    assert_eq!(r[0]["error"], "not a library file");
}

#[test]
fn a_model_status_names_no_server_path() {
    let (ss, _rx) = visitor(Project::empty());
    for cmd in
        ["chords_model_status", "structure_model", "stems_model_status", "cleanup_model_status", "f0_model_status", "note_model_status"]
    {
        assert_eq!(ask(&ss, cmd, json!({})).unwrap()["path"], "", "{cmd}");
    }
    for cmd in ["stems_model_install", "voice_bank_install", "plugin_editor", "store_install"] {
        let err = ask(&ss, cmd, json!({})).unwrap_err();
        assert!(err.contains("is not available in the browser demo"), "{err}");
    }
}
