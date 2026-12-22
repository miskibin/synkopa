//! What a visitor of the browser demo can do with the song beyond plain edits: the shared
//! [`actions`] (mixing helpers, bounces, MIDI and MusicXML, stems), the library's sample
//! analysis, and the small files they keep (FX chain presets, templates). Part of
//! [`super`]: a path is only ever the shared library or the visitor's own folder.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};

use super::*;
use crate::{chords_actions, cleanup_actions, fx_chains, midi_actions, mix_assist, models, sample_index, score_actions};
use crate::{stems_actions, structure_actions};
use wave_engine::errors::ERR_CANCELLED;

/// The most a visitor's folder may hold (uploads, bounces, unpacked projects) before another
/// bounce is refused.
const MAX_SESSION_DISK: u64 = 1 << 30;
/// The most one stem export or project ZIP may be.
const MAX_DOWNLOAD: u64 = 512 << 20;
/// FX chain presets and templates a browser keeps: one file, and all of them.
const MAX_USER_FILE: usize = 4 << 20;
const MAX_USER_FILES: usize = 16 << 20;

/// Runs `cmd` if it is one of this module's.
pub(super) fn control(ss: &Session, cmd: &str, a: &Value) -> Option<R<Reply>> {
    let host = &ss.host;
    let e = host.engine();
    let shared = |cmd: &str, a: &Value| actions::control(host, cmd, a, None, None).map(Reply::Json);
    Some(match cmd {
        // --- the library's loop / one-shot / tempo / key analysis
        "library_analyze" => analyze(ss, a),
        "library_similar" => similar(ss, a),
        // --- Synkopa Instruments
        "keys_status" => to_json(host.keys_status()),
        "keys_retry" => {
            host.retry_keys(s(a, "id").unwrap_or(""));
            ss.load_keys();
            to_json(host.keys_status())
        }
        "sound_audition" => actions::sound_audition(host, a.get("args").cloned().unwrap_or(Value::Null)).map(Reply::Json),
        "sound_keys_off" => {
            e.sound_keys_off();
            Ok(Reply::Json(Value::Null))
        }
        // --- commands that carry their own name and arguments
        "midi" | "musicxml" | "mix_assist" | "fx_chain" => nested(ss, cmd, a),
        "web_export_file" => export_file(ss, a),
        // --- measuring and mixing
        "music_analyze" | "melody_reference" => shared(cmd, a),
        "sidechain" => {
            let rev = arg(a, "ifRevision").and_then(Value::as_u64);
            actions::control(host, cmd, a, rev, s(a, "label")).map(Reply::Json)
        }
        "chords_insert" => chords_actions::insert_chords(e, a).and_then(to_json),
        "pitch_analyze" => u(a, "clipId").and_then(|c| actions::pitch_analysis(host, c)).and_then(|p| to_json(&*p)),
        "pitch_target" => (|| {
            let reference = arg(a, "reference").map(|v| serde_json::from_value(v.clone())).transpose().map_err(es)?;
            to_json(&*actions::pitch_target(host, u(a, "clipId")?, reference)?)
        })(),
        "auto_vocal_plan" => shared(cmd, a),
        "auto_vocal" => bounce(ss, || {
            let clip = u(a, "clipId")?;
            let style = arg(a, "style").map(|v| serde_json::from_value(v.clone())).transpose().map_err(es)?.unwrap_or_default();
            let beat = arg(a, "beatClipId").and_then(Value::as_u64);
            let progress = |stage: &str| ss.event("auto-vocal", json!({ "clipId": clip, "stage": stage }));
            actions::auto_vocal(host, clip, beat, style, b(a, "noBake").unwrap_or(false), None, s(a, "label"), &progress)
        }),
        "bake_rider" => bounce(ss, || actions::control(host, cmd, a, None, None)),
        "master_listen" => (|| {
            let _h = heavy(ss)?;
            let fx = u(a, "fxId")?;
            let mut last = -1.0f32;
            let mut progress = |p: f32| {
                if p - last >= 0.02 || p >= 1.0 {
                    last = p;
                    ss.event("master-listen", json!({ "fxId": fx, "progress": p }));
                }
            };
            let target = arg(a, "target").and_then(Value::as_u64).map(|t| t as usize);
            actions::master_listen(host, fx, target, None, s(a, "label"), &mut progress).map(Reply::Json)
        })(),
        "master_listen_cancel" => {
            host.listen_cancel().store(true, Ordering::Relaxed);
            Ok(Reply::Json(Value::Null))
        }
        // --- bounces that stay in the song
        "clip_sample" => bounce(ss, || actions::clip_sample(host, u(a, "clipId")?)),
        "export_in_place" => bounce(ss, || {
            let ids: Vec<u64> = serde_json::from_value(a.get("clipIds").cloned().unwrap_or(json!([]))).map_err(es)?;
            let range: Option<(f64, f64)> = arg(a, "range").map(|v| serde_json::from_value(v.clone())).transpose().map_err(es)?;
            actions::export_in_place(host, &ids, range, &ss.cancel, &mut |_| {})
        }),
        "consolidate_track" => bounce(ss, || {
            let mut last = -1i32;
            let mut progress = |p: wave_engine::RenderProgress| {
                let frac = match p {
                    wave_engine::RenderProgress::Rendering { done, total, .. } => (done as f64 / total.max(1) as f64).min(1.0),
                    _ => 0.0,
                };
                let pc = (frac * 100.0) as i32;
                if pc != last {
                    last = pc;
                    ss.event("consolidate-progress", json!({ "frac": frac }));
                }
            };
            let track = u(a, "track")? as u32;
            actions::consolidate_track(host, track, b(a, "fromSongStart").unwrap_or(false), &ss.cancel, &mut progress)
        }),
        "unfreeze_track" => u(a, "track").and_then(|t| actions::unfreeze_track(host, t as u32)).map(Reply::Json),
        // --- files the visitor picked
        "relink_sources" => relink(ss, a),
        // a big picture unpacks to hundreds of MB, and every visitor shares this process
        "cover_thumb" => (|| {
            let _h = heavy(ss)?;
            let p = ss.readable(s(a, "path").unwrap_or(""))?;
            to_json(actions::cover_thumb(Path::new(&p))?)
        })(),
        "web_export_stems" => export_stems(ss, a),
        "web_project_zip" => project_zip(ss, a),
        // --- FX chain presets (above) and templates: kept by the browser between visits
        "template_list" => ss.templates().list().map_err(es).and_then(to_json),
        "template_save" => (|| {
            if e.state().project.sources.iter().any(|s| !s.path.starts_with(wave_engine::factory::SCHEME)) {
                return Err("a template with your own audio cannot be kept in the browser demo: save the project instead".into());
            }
            ss.templates().save(e, s(a, "name").unwrap_or("")).map(|()| Reply::Json(Value::Null))
        })(),
        "template_open" => (|| {
            let _h = heavy(ss)?;
            let rev = arg(a, "ifRevision").and_then(Value::as_u64).unwrap_or_else(|| e.revision());
            ss.templates().open(e, s(a, "name").unwrap_or(""), rev)?;
            to_json(e.state())
        })(),
        "web_user_files" => to_json(user_files(ss)),
        "web_user_files_put" => put_user_files(ss, a).map(|n| Reply::Json(json!(n))),
        // --- the models: none is installed here, and their downloads are refused
        "chords_model_status" => model(chords_actions::status()),
        "structure_model" => model(structure_actions::status()),
        "stems_model_status" => model(stems_actions::status()),
        "cleanup_model_status" => model(cleanup_actions::model_status()),
        "f0_model_status" => model(models::status(e, None)),
        "note_model_status" => model(models::note_status(e)),
        _ => return None,
    })
}

impl Session {
    fn templates(&self) -> crate::templates::Templates {
        crate::templates::Templates::new(self.dir.path().join("Templates"))
    }

    /// Asks the loader thread for the instruments the song plays.
    pub(super) fn load_keys(&self) {
        let _ = self.keys.try_send(());
    }
}

/// A model's status without where the server would keep it.
fn model<T: serde::Serialize>(status: T) -> R<Reply> {
    let mut v = serde_json::to_value(status).map_err(es)?;
    if let Some(p) = v.get_mut("path") {
        *p = json!("");
    }
    Ok(Reply::Json(v))
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// A render whose file joins the song: one at a time, within the visitor's disk space, and a
/// cancelled one answers `{cancelled: true}`.
fn bounce(ss: &Session, run: impl FnOnce() -> R<Value>) -> R<Reply> {
    let _h = heavy(ss)?;
    if dir_size(ss.dir.path()) > MAX_SESSION_DISK {
        return Err("the browser demo has no more room for rendered audio: download Synkopa for bigger projects".into());
    }
    ss.cancel.store(false, Ordering::Relaxed);
    match run() {
        Err(e) if e == ERR_CANCELLED => Ok(Reply::Json(json!({ "cancelled": true }))),
        r => r.map(Reply::Json),
    }
}

/// `{cmd, args}`: one of a family's own commands. A file it reads must be the visitor's;
/// the ones that write a file go through [`export_file`].
fn nested(ss: &Session, family: &str, a: &Value) -> R<Reply> {
    let cmd = s(a, "cmd").unwrap_or("");
    let mut args = a.get("args").cloned().unwrap_or(json!({}));
    let known = match family {
        "midi" => midi_actions::COMMANDS,
        "musicxml" => score_actions::COMMANDS,
        "mix_assist" => mix_assist::COMMANDS,
        _ => fx_chains::COMMANDS,
    };
    if !known.contains(&cmd) || matches!(cmd, "midi_export" | "musicxml_export") {
        return Err(format!("not a {family} command: {cmd}"));
    }
    if matches!(cmd, "midi_inspect" | "midi_import" | "musicxml_inspect" | "musicxml_import") {
        args["path"] = json!(ss.readable(s(&args, "path").unwrap_or(""))?);
    }
    let mut r = actions::control(&ss.host, cmd, &args, None, None)?;
    if let Some(dir) = r.get_mut("dir") {
        *dir = json!("");
    }
    Ok(Reply::Json(r))
}

/// `{cmd: "midi_export" | "musicxml_export", args}` → `[len u32 LE][report JSON][file]`.
fn export_file(ss: &Session, a: &Value) -> R<Reply> {
    let cmd = s(a, "cmd").unwrap_or("");
    if !matches!(cmd, "midi_export" | "musicxml_export") {
        return Err(format!("not an export: {cmd}"));
    }
    let dir = tempfile::tempdir_in(ss.dir.path()).map_err(es)?;
    let out = dir.path().join("export");
    let mut args = a.get("args").cloned().unwrap_or(json!({}));
    args["out"] = json!(out.display().to_string());
    let mut report = actions::control(&ss.host, cmd, &args, None, None)?;
    report["out"] = Value::Null;
    file_reply(&report, &out, dir)
}

/// `[len u32 LE][report JSON][file]`; `dir` (which holds the file) goes once it is sent.
pub(super) fn file_reply(report: &Value, file: &Path, dir: tempfile::TempDir) -> R<Reply> {
    let report = serde_json::to_vec(report).map_err(es)?;
    let mut head = (report.len() as u32).to_le_bytes().to_vec();
    head.extend_from_slice(&report);
    Ok(Reply::File { head, file: std::fs::File::open(file).map_err(es)?, dir })
}

fn relink(ss: &Session, a: &Value) -> R<Reply> {
    let _h = heavy(ss)?;
    let mut args = a.get("args").cloned().unwrap_or(json!({}));
    // only picked files: a folder of the visitor's computer is not here to search
    let items = args.get_mut("items").and_then(Value::as_array_mut).ok_or("missing `items`")?;
    for it in items.iter_mut() {
        it["path"] = json!(ss.readable(s(it, "path").unwrap_or(""))?);
    }
    actions::relink(&ss.host, &json!({ "items": items })).map(Reply::Json)
}

fn export_stems(ss: &Session, a: &Value) -> R<Reply> {
    let _h = heavy(ss)?;
    let (fmt, bounce) = super::bounce_args(ss, a)?;
    let e = ss.host.engine();
    let master = b(a, "includeMaster").unwrap_or(false);
    let project = match bounce.pattern {
        Some(id) => wave_engine::pattern_project(e.project(), id),
        None => e.project(),
    };
    // said before the render, not after minutes of it
    let files = wave_engine::Engine::stem_inserts(&project).len() as u64 + u64::from(master);
    let secs = (bounce.to - bounce.from) * 60.0 / project.bpm.max(1.0) + bounce.tail;
    let per_sec = match s(a, "format") {
        Some("mp3") => arg(a, "mp3Kbps").and_then(Value::as_u64).unwrap_or(320) * 125,
        Some("flac") => u64::from(bounce.rate) * 4,
        _ => u64::from(bounce.rate) * 2 * arg(a, "wavBits").and_then(Value::as_u64).unwrap_or(24) / 8,
    };
    if files as f64 * secs.max(0.0) * per_sec as f64 > MAX_DOWNLOAD as f64 {
        return Err("these stems are too big for the browser demo: export them as MP3, or download Synkopa".into());
    }
    let dir = tempfile::tempdir_in(ss.dir.path()).map_err(es)?;
    let folder = dir.path().join("stems");
    ss.cancel.store(false, Ordering::Relaxed);
    ss.host.wait_keys()?;
    let progress = |p: &actions::ExportStatus| ss.event("export-progress", json!(p));
    let mut report = match actions::render_stems_to_dir(e, &folder, bounce, &ss.cancel, master, fmt, &progress) {
        Err(e) if e == "cancelled" => return Ok(Reply::Json(json!({ "cancelled": true }))),
        r => r?,
    };
    let out = dir.path().join("stems.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&out).map_err(es)?);
    // audio does not get smaller: stored as it is
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for f in report["files"].as_array().into_iter().flatten() {
        let name = f["file"].as_str().ok_or("a stem has no name")?;
        zip.start_file(name, opts).map_err(es)?;
        std::io::copy(&mut std::fs::File::open(folder.join(name)).map_err(es)?, &mut zip).map_err(es)?;
    }
    zip.finish().map_err(es)?.flush().map_err(es)?;
    report["dir"] = Value::Null;
    file_reply(&report, &out, dir)
}

fn project_zip(ss: &Session, a: &Value) -> R<Reply> {
    let _h = heavy(ss)?;
    let dir = tempfile::tempdir_in(ss.dir.path()).map_err(es)?;
    let out = dir.path().join("Song.zip");
    actions::export_project_zip(ss.host.engine(), &out, arg(a, "ifRevision").and_then(Value::as_u64))?;
    file_reply(&json!({}), &out, dir)
}

// ---------------------------------------------------------------- the library's analysis

/// One analysis for the whole server: what the first visitor waited for, the next has at once.
fn samples() -> &'static sample_index::Index {
    static INDEX: OnceLock<sample_index::Index> = OnceLock::new();
    INDEX.get_or_init(sample_index::Index::new)
}

/// Every open session: the shared analysis reports to all of them.
static VISITORS: Mutex<Vec<Weak<Session>>> = Mutex::new(Vec::new());

pub(super) fn arrived(ss: &Arc<Session>) {
    let mut v = VISITORS.lock().unwrap_or_else(|p| p.into_inner());
    v.retain(|w| w.strong_count() > 0);
    v.push(Arc::downgrade(ss));
}

/// A visitor hears about library files and their own, never of another's.
fn theirs(ss: &Session, library: &Path, path: &str) -> bool {
    let p = Path::new(path);
    p.starts_with(library) || p.starts_with(ss.dir.path())
}

fn analyze(ss: &Session, a: &Value) -> R<Reply> {
    let paths: Vec<String> = serde_json::from_value(a.get("paths").cloned().unwrap_or(json!([]))).map_err(es)?;
    let (ok, no): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| ss.readable(p).is_ok());
    let mut ready = samples().request(
        &ok,
        Arc::new(|batch| {
            let library = crate::library::library_dir();
            let all: Vec<_> = VISITORS.lock().unwrap_or_else(|p| p.into_inner()).iter().filter_map(Weak::upgrade).collect();
            for ss in all {
                let items: Vec<_> = batch.items.iter().filter(|i| theirs(&ss, &library, &i.path)).collect();
                if !items.is_empty() {
                    ss.event("library-analysis", json!({ "items": items, "pending": batch.pending }));
                }
            }
        }),
    );
    ready.extend(no.into_iter().map(|path| sample_index::Analyzed { path, info: None, error: Some("not a library file".into()) }));
    to_json(ready)
}

fn similar(ss: &Session, a: &Value) -> R<Reply> {
    let library = crate::library::library_dir();
    let path = s(a, "path").filter(|p| theirs(ss, &library, p)).ok_or("not a library file")?;
    let among: Vec<String> = serde_json::from_value(a.get("among").cloned().unwrap_or(json!([]))).map_err(es)?;
    let among: Vec<String> = among.into_iter().filter(|p| theirs(ss, &library, p)).collect();
    let n = arg(a, "n").and_then(Value::as_u64).unwrap_or(30) as usize;
    to_json(samples().similar(path, &among, n).into_iter().map(|(p, d)| json!({ "path": p, "dist": d })).collect::<Vec<_>>())
}

// ---------------------------------------------------------------- files the browser keeps

/// The kinds of small files a visitor keeps: the field in the browser's copy, the folder, the extension.
const USER_FILES: [(&str, &str, &str); 2] = [("fxChains", "FX Chains", "wavechain"), ("templates", "Templates", "synkopa")];

/// `{fxChains: {name: text}, templates: {name: text}}`: what the browser stores.
fn user_files(ss: &Session) -> BTreeMap<&'static str, BTreeMap<String, String>> {
    USER_FILES
        .iter()
        .map(|(kind, folder, ext)| {
            let rd = std::fs::read_dir(ss.dir.path().join(folder)).into_iter().flatten().flatten();
            let files = rd.map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == *ext)).filter_map(|p| {
                let name = p.file_stem()?.to_str()?.to_owned();
                Some((name, std::fs::read_to_string(&p).ok()?))
            });
            (*kind, files.collect())
        })
        .collect()
}

/// Puts the browser's copy back into this visit's folders; a name or a file that is not
/// acceptable is left out. Returns how many files came back.
fn put_user_files(ss: &Session, a: &Value) -> R<usize> {
    let mut files: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_value(a.get("files").cloned().unwrap_or(json!({}))).map_err(es)?;
    // with what this visit holds already: calling again with other names adds no room
    let mut total: usize = USER_FILES.iter().map(|(_, folder, _)| dir_size(&ss.dir.path().join(folder)) as usize).sum();
    let mut n = 0;
    for (kind, folder, ext) in USER_FILES {
        let dir = ss.dir.path().join(folder);
        std::fs::create_dir_all(&dir).map_err(es)?;
        for (name, text) in files.remove(kind).unwrap_or_default() {
            total += text.len();
            let Ok(name) = fx_chains::check_name(&name) else { continue };
            if text.len() > MAX_USER_FILE || total > MAX_USER_FILES || (kind == "templates" && !library_only(&text)) {
                continue;
            }
            std::fs::write(dir.join(format!("{name}.{ext}")), text).map_err(es)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Whether a project file names no audio but the library's.
fn library_only(text: &str) -> bool {
    let Ok(doc) = serde_json::from_str::<Value>(text) else { return false };
    let pj = doc.get("project").unwrap_or(&doc);
    let sources = pj.get("sources").and_then(Value::as_array);
    sources.into_iter().flatten().all(|s| s["path"].as_str().is_some_and(|p| p.starts_with(wave_engine::factory::SCHEME)))
}

#[cfg(test)]
#[path = "web_actions_tests.rs"]
mod tests;
