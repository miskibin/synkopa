//! MusicXML in and out (`musicxml_inspect`, `musicxml_import`, `musicxml_export`) and the
//! Piano Roll's score reads (`staff_view`, `full_score`, `song_score`): the same
//! functions answer the running app and `synkopa --project FILE musicxml …`.
//!
//! Import makes one pattern with a Keys channel per part and places it on the Playlist, or
//! puts one part's notes into a channel of a pattern; grace notes come in as short notes on
//! the beat, before the note they decorate. Export writes one pattern as a
//! score-partwise document — grand staff, spelled accidentals, ties, tuplets — that
//! MuseScore, Dorico and Sibelius open as a piano part. The opt-in `setTempo` adopts the
//! score's key, meters and tempo marks with the notes (one musical decision, one undo step).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wave_engine::model::SigPoint;
use wave_engine::musicxml::{self, MusicXmlFile, XmlNote};
use wave_engine::notation::{self, InNote};
use wave_engine::{Channel, ChannelSrc, Clip, ClipKind, Id, Note, Op, Pattern, Project};

use crate::actions::{arg, as_index, need_str, opt_f64, Host, R};
use crate::import_tidy::{drop_starter, note_preview, part_name, unused_starter_names, Names};
use crate::midi_actions::{each_clip_note, voice, InsertRouter};

/// The verbs this module answers (`crate::musicxml`'s whitelist walks it, like `crate::midi`).
pub const COMMANDS: &[&str] = &["musicxml_inspect", "musicxml_import", "musicxml_export", "staff_view", "full_score", "song_score"];

pub fn control(app: &dyn Host, cmd: &str, a: &Value, if_revision: Option<u64>, label: Option<&str>) -> Option<R<Value>> {
    Some(match cmd {
        "musicxml_inspect" => inspect(app, a),
        "musicxml_import" => import(app, a, if_revision, label),
        "musicxml_export" => export(app, a),
        "staff_view" => staff_view(app, a),
        "full_score" => full_score(app, a),
        "song_score" => song_score(app),
        _ => return None,
    })
}

fn read(path: &str) -> R<MusicXmlFile> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    musicxml::parse(&bytes).map_err(|e| format!("{path}: {e}"))
}

/// Notation units are 1/48 notes (`wave_engine::notation::DIVISIONS` per quarter): 12 per
/// 1/16 step.
fn steps(units: u32) -> f32 {
    (units as f64 / 12.0) as f32
}

fn r3(x: f64) -> f64 {
    (x * 1e3).round() / 1e3
}

/// The part indices `a.parts` names (all with notes when absent).
fn chosen(f: &MusicXmlFile, a: &Value) -> R<Vec<usize>> {
    let list: Vec<usize> = match arg(a, "parts").and_then(Value::as_array) {
        Some(ix) => ix
            .iter()
            .map(|v| {
                let i = as_index(v).ok_or("`parts` holds part indices")? as usize;
                f.parts.get(i).ok_or(format!("the file has no part {i} (it has {})", f.parts.len())).map(|_| i)
            })
            .collect::<R<_>>()?,
        None => (0..f.parts.len()).collect(),
    };
    let list: Vec<usize> = list.into_iter().filter(|&i| !part_notes(f, i).is_empty()).collect();
    if list.is_empty() {
        return Err("no notes to import (choose at least one part with notes)".into());
    }
    Ok(list)
}

/// A part's noteheads with ties re-joined into held notes, rests dropped.
fn part_notes(f: &MusicXmlFile, ix: usize) -> Vec<XmlNote> {
    let raw: Vec<XmlNote> = f.parts[ix].measures.iter().flat_map(|m| m.notes.iter().copied()).collect();
    musicxml::join_ties(&raw).into_iter().filter(|n| !n.rest && n.midi.is_some()).collect()
}

/// `musicxml_inspect {path, preview?}` → the file's parts, signature and tempo marks.
pub fn inspect(app: &dyn Host, a: &Value) -> R<Value> {
    let path = need_str(a, "path")?;
    let f = read(path)?;
    let preview = arg(a, "preview").and_then(Value::as_bool).unwrap_or(false);
    let end =
        if preview { (0..f.parts.len()).flat_map(|i| part_notes(&f, i)).map(|n| n.start + n.len).max().unwrap_or(0) as f64 } else { 0.0 };
    let parts: Vec<Value> = f
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let played = p.measures.iter().flat_map(|m| &m.notes).filter(|n| !n.rest);
            let mut part = json!({
                "index": i, "name": part_name(&p.name), "measures": p.measures.len(),
                "notes": played.clone().count(),
                "staves": played.map(|n| n.staff).max().unwrap_or(1),
            });
            if preview {
                part["preview"] =
                    json!(note_preview(part_notes(&f, i).iter().filter_map(|n| Some((n.midi?, n.start as f64, n.len as f64))), end));
            }
            part
        })
        .collect();
    let m0 = f.parts.first().and_then(|p| p.measures.first());
    Ok(json!({
        "path": path, "title": f.title, "parts": parts,
        "num": m0.map(|m| m.num).unwrap_or(4), "den": m0.map(|m| m.den).unwrap_or(4),
        "fifths": m0.map(|m| m.fifths).unwrap_or(0), "mode": m0.and_then(|m| m.mode.clone()),
        "tempoPoints": f.tempo.iter().map(|(b, v)| json!({ "beat": r3(*b), "bpm": r3(*v) })).collect::<Vec<_>>(),
        "projectBpm": app.engine().project().bpm,
        "starter": unused_starter_names(&app.engine().project()),
    }))
}

/// The first part's meter changes as `(beat, num, den)` transitions. An explicit opening
/// signature travels too — a 4/4 score adopted into a 7/8 project still opens its section
/// in 4/4 — while a score that never states one stays silent, as MIDI's implicit 4/4 does.
fn sig_transitions(f: &MusicXmlFile, ix: usize) -> Vec<(f64, u8, u8)> {
    let mut out = vec![];
    let mut beat = 0.0;
    let mut cur: Option<(u8, u8)> = None;
    for m in &f.parts[ix].measures {
        let sig = (m.num, m.den);
        let changed = match cur {
            None => m.time_explicit || sig != (4, 4),
            Some(c) => sig != c,
        };
        if changed {
            out.push((beat, sig.0, sig.1));
        }
        cur = Some(sig);
        beat += notation::time_sig_to_bar(m.num, m.den);
    }
    out
}

/// `musicxml_import {path, parts?, setTempo?, routeFree?, replaceStarter?, beat?, track?}` → a
/// new pattern on the Playlist; `musicxml_import {path, parts: [i], into: {pattern, ch, replace?}}` → that
/// part's notes in a channel.
pub fn import(app: &dyn Host, a: &Value, if_revision: Option<u64>, label: Option<&str>) -> R<Value> {
    let e = app.engine();
    let path = need_str(a, "path")?;
    let f = read(path)?;
    let picks = chosen(&f, a)?;
    if let Some(into) = arg(a, "into") {
        return import_into(app, &f, &picks, into, if_revision, label);
    }
    let set_tempo = arg(a, "setTempo").and_then(Value::as_bool).unwrap_or(false);
    let route_free = arg(a, "routeFree").and_then(Value::as_bool).unwrap_or(false);
    let replace_starter = arg(a, "replaceStarter").and_then(Value::as_bool).unwrap_or(false);
    let beat = opt_f64(a, "beat").unwrap_or(0.0).max(0.0);
    let track_arg = opt_f64(a, "track").map(|t| t.max(0.0) as u32);
    let stem = Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Score".into());
    // the score's key and meters travel with the notes when the import adopts them
    let m0 = &f.parts[picks[0]].measures[0];
    let (key, scale) = notation::key_scale_from_fifths(m0.fifths, m0.mode.as_deref());
    let sigs = sig_transitions(&f, picks[0]);
    let mut made = Value::Null;
    let rev = e
        .apply_with_library_labeled(&[], if_revision, Some(label.unwrap_or("Import MusicXML")), |p: &Project, _src| {
            let mut next = p.next_id;
            let mut id = || {
                next += 1;
                next - 1
            };
            let (mut ops, tidy) = if replace_starter { drop_starter(p) } else { (vec![], Cow::Borrowed(p)) };
            let p: &Project = &tidy;
            let wanted: Vec<&str> = picks.iter().map(|&ix| f.parts[ix].name.as_str()).collect();
            let mut names = Names::new(p, &wanted);
            if set_tempo && (!f.tempo.is_empty() || !sigs.is_empty() || m0.fifths != 0 || m0.mode.is_some()) {
                // the score's key signature: one project key (a signature no Synkopa scale
                // spells keeps its fifths and reads major, like the round trip spells it)
                ops.push(Op::SetKey { key, scale });
                if !sigs.is_empty() {
                    ops.push(Op::SetSigPoints {
                        points: sigs.iter().map(|s| SigPoint { beat: s.0 + beat, num: s.1, den: s.2 }).collect(),
                    });
                }
                if let Some(&(b, bpm)) = f.tempo.first() {
                    // The base tempo moves only when the score's first mark IS the song's
                    // first beat: a score placed later adds its map at the placement beat
                    // and the beats before it keep the project's tempo. The map is
                    // REPLACED, not merged — the opt-in is one musical decision, and one
                    // undo step takes it back (the same contract as the MIDI import).
                    if b <= 1e-9 && beat <= 1e-9 {
                        ops.push(Op::SetBpm { bpm: bpm.clamp(20.0, 300.0) });
                    }
                    ops.push(Op::SetTempoPoints {
                        points: f
                            .tempo
                            .iter()
                            .map(|(b, v)| wave_engine::model::TempoPoint { beat: b + beat, bpm: *v, ramp: false })
                            .collect(),
                    });
                }
            }
            let pattern_id = id();
            let mut notes: Vec<Note> = vec![];
            let mut channels: Vec<Id> = vec![];
            let mut router = route_free.then(|| InsertRouter::new(p));
            for &ix in &picks {
                let cid = id();
                let mut ch = Channel::new(cid, &names.next(), "#e0a44a", ChannelSrc::Keys { keys: wave_engine::KeysState::preset(wave_engine::keys::DEFAULT_INSTRUMENT) });
                if let Some(r) = router.as_mut() {
                    r.route(&mut ops, p, &mut id, &mut ch);
                }
                ops.push(Op::PutChannel { channel: ch, index: None });
                channels.push(cid);
                for n in part_notes(&f, ix) {
                    notes.push(Note {
                        ch: cid,
                        step: steps(n.start),
                        len: steps(n.len).max(0.01),
                        p: n.midi,
                        v: 1.0,
                        trig: Some(false),
                        pan: 0.0,
                        lyric: None,
                        string: None,
                        spell: None,
                        fine: 0.0,
                        slide: false,
                        muted: false,
                    });
                }
            }
            let end = notes.iter().map(|n| f64::from(n.step) + f64::from(n.len)).fold(0.0, f64::max);
            let _ = end;
            // The pattern carries the score's own meter whether or not the tempo opt-in
            // moved the project timeline — a 3/4 MuseScore export imported with the
            // dialog's defaults still lands as 3/4. Without a stated signature the
            // project's map stands (MIDI's implicit 4/4 does the same).
            let map = if !sigs.is_empty() {
                wave_engine::SigMap::compile(
                    &sigs.iter().map(|s| SigPoint { beat: s.0 + beat, num: s.1, den: s.2 }).collect::<Vec<_>>(),
                )
            } else {
                p.sig_map()
            };
            let bar = map.bar_beats_at(beat);
            // the pattern's own fit: last note end rounded up to whole bars, in BEATS (the
            // engine re-derives it on putPattern; the clip and the reply must agree with it)
            let len = Pattern::content_len_in(&notes, bar).max(bar);
            let pattern = Pattern { id: pattern_id, name: stem.clone(), color: "#7c8cf8".into(), len, min_len: bar, bar, notes, swing: 0.0, channel_loops: BTreeMap::new(), channel_rates: BTreeMap::new(), channel_loop_modes: BTreeMap::new() };
            ops.push(Op::PutPattern { pattern: pattern.clone() });
            // the first track with nothing where the pattern goes (else the chosen or first one)
            let free = |t: u32| !p.clips.iter().any(|c| c.track == t && c.start < beat + len && c.start + c.len > beat);
            let ntracks = p.tracks.len() as u32;
            let track = track_arg.filter(|t| *t < ntracks).or_else(|| (0..ntracks).find(|t| free(*t))).unwrap_or(0);
            let clip_id = id();
            if ntracks > 0 {
                ops.push(Op::PutClips {
                    clips: vec![Clip {
                        warp: Vec::new(),
                        polarity: false,
                        swap_stereo: false,
                        id: clip_id,
                        track,
                        start: beat,
                        len,
                        offset: 0.0,
                        kind: ClipKind::Pat,
                        source: pattern_id,
                        muted: false,
                        gain: 0.0,
                        fade_in: 0.0,
                        fade_out: 0.0,
                        pan: 0.0,
                        norm: false,
                        rev: false,
                        tune: None,
                        stretch: 1.0,
                        resample: false,
                        follow_tempo: false,
                        pitch: 0.0,
                        insert: None,
                        root: wave_engine::CLIP_ROOT,
                        group: None,
                    }],
                });
            }
            made = json!({ "patternId": pattern_id, "channelIds": channels, "clipId": if ntracks > 0 { json!(clip_id) } else { Value::Null }, "track": track, "beat": beat, "len": len, "bar": bar, "tempoSet": set_tempo });
            Ok(ops)
        })
        .map_err(|x| x.to_string())?;
    made["revision"] = json!(rev);
    Ok(made)
}

fn import_into(app: &dyn Host, f: &MusicXmlFile, picks: &[usize], into: &Value, if_revision: Option<u64>, label: Option<&str>) -> R<Value> {
    let e = app.engine();
    let [ix] = picks else { return Err("import into a channel takes exactly one part".into()) };
    let pid = arg(into, "pattern").and_then(as_index).ok_or("`into.pattern` is required")?;
    let ch = arg(into, "ch").and_then(as_index).ok_or("`into.ch` is required")?;
    let replace = arg(into, "replace").and_then(Value::as_bool).unwrap_or(false);
    let notes = part_notes(f, *ix);
    let added = notes.len();
    // Built against the live project under the commit lock, like the batch import: a
    // concurrent edit to the pattern (another apply_ops call, a live CLI) is not clobbered
    // by a stale snapshot. The caller's revision guard still applies when supplied.
    let rev = e
        .apply_with_library_labeled(&[], if_revision, Some(label.unwrap_or("Import MusicXML")), |p: &Project, _src| {
            let mut pat = p.patterns.iter().find(|x| x.id == pid).cloned().ok_or(format!("no pattern {pid}"))?;
            if p.channel(ch).is_none() {
                return Err(format!("no channel {ch}"));
            }
            if replace {
                pat.notes.retain(|n| n.ch != ch);
                // replacing the channel's notes replaces its loop too: notes beyond a loop
                // that stays behind would sit in the pattern without ever playing. The
                // automatic loop MODE goes as well — putPattern's fit re-derives the loop
                // from it, undoing the removal above
                pat.channel_loops.remove(&ch);
                pat.channel_loop_modes.remove(&ch);
            }
            pat.notes.extend(notes.iter().map(|n| Note {
                pan: 0.0,
                fine: 0.0,
                ch,
                step: steps(n.start),
                len: steps(n.len).max(0.01),
                p: n.midi,
                v: 1.0,
                lyric: None,
                string: None,
                spell: None,
                trig: Some(false),
                slide: false,
                muted: false,
            }));
            Ok(vec![Op::PutPattern { pattern: pat }])
        })
        .map_err(|x| x.to_string())?;
    Ok(json!({ "patternId": pid, "channelIds": [ch], "notes": added, "revision": rev }))
}

/// `musicxml_export {out, pattern}`: one pattern as a score-partwise document, a part per channel
/// in Channel Rack order, each on the staff its notes fit or on two. Drum channels (the library's
/// unpitched samples, as the MIDI export tells them) are left out and named in the reply: their
/// notes are hits, not pitches, and need percussion notation.
pub fn export(app: &dyn Host, a: &Value) -> R<Value> {
    let p = app.engine().project();
    let out = PathBuf::from(need_str(a, "out")?);
    let pid = arg(a, "pattern").and_then(as_index).ok_or("`pattern` is required: MusicXML exports one pattern")?;
    let pat = p.patterns.iter().find(|x| x.id == pid).ok_or(format!("no pattern {pid}"))?;
    let Ensemble { parts: played, drums, measures } = ensemble(&p, pat, None);
    if played.is_empty() {
        return Err(match drums.is_empty() {
            true => format!("the pattern {} has no notes to export", pat.name),
            false => format!("the pattern {} has only drums ({}), which MusicXML export leaves out", pat.name, drums.join(", ")),
        });
    }
    let parts: Vec<musicxml::OutPart> = played
        .iter()
        .map(|x| {
            let staff = match x.layout {
                "treble" => Some(1),
                "bass" => Some(2),
                _ => None,
            };
            musicxml::OutPart { name: &x.channel.name, score: &x.score, staff, program: x.program }
        })
        .collect();
    let title = app
        .engine()
        .state()
        .path
        .as_deref()
        .and_then(|s| Path::new(s).file_stem().map(|x| x.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Synkopa".into());
    let bytes = musicxml::write_parts(&parts, Some(&title), Some(p.bpm));
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(json!({
        "out": out.display().to_string(),
        "what": pat.name,
        "parts": parts.len(),
        "drums": drums,
        "measures": measures,
        "notes": played.iter().flat_map(|x| &x.score.events).filter(|e| !e.rest).count(),
        "shortened": played.iter().map(|x| x.score.shortened).sum::<usize>(),
        "quantized": played.iter().map(|x| x.score.quantized).sum::<usize>(),
        "bpm": p.bpm,
    }))
}

/// One instrument of a full score.
struct EnsemblePart<'a> {
    channel: &'a Channel,
    program: Option<u8>,
    /// The staves its notes fit: "treble", "bass" or "grand".
    layout: &'static str,
    score: notation::Score,
    /// By the score's note index: the stored note it comes from.
    from: Vec<usize>,
}

/// A pattern's instruments written together: one key, one meter and the same measures for all.
struct Ensemble<'a> {
    /// In Channel Rack order.
    parts: Vec<EnsemblePart<'a>>,
    /// Channels with notes that are hits, not pitches: they would need percussion notation.
    drums: Vec<&'a str>,
    measures: usize,
}

/// Notes to write, each with where it comes from.
type Notes<F> = (Vec<InNote>, Vec<F>);
/// A channel to write, the program it plays, and its notes.
type Played<'a, F> = (&'a Channel, Option<u8>, Notes<F>);

/// The channels with notes in Channel Rack order (`keep` also without any), and the names of
/// those that are drums: hits, not pitches.
fn instruments<F>(p: &Project, mut by_channel: HashMap<Id, Notes<F>>, keep: Option<Id>) -> (Vec<Played<'_, F>>, Vec<&str>) {
    let (mut drums, mut played) = (vec![], vec![]);
    for c in &p.channels {
        let notes = by_channel.remove(&c.id);
        if notes.is_none() && keep != Some(c.id) {
            continue;
        }
        let voice = voice(p, c);
        match (voice.drum_key, notes) {
            (None, notes) => played.push((c, voice.program, notes.unwrap_or_default())),
            (Some(_), Some(_)) => drums.push(c.name.as_str()),
            _ => {}
        }
    }
    (played, drums)
}

/// Every channel with notes in the pattern, and `keep` also without any (unless it is a drum).
fn ensemble<'a>(p: &'a Project, pat: &Pattern, keep: Option<Id>) -> Ensemble<'a> {
    // the pattern is unrolled once, whatever the number of channels
    let mut by_channel: HashMap<Id, Notes<usize>> = Default::default();
    for (ch, note, i) in written(p, pat) {
        let own = by_channel.entry(ch).or_default();
        own.0.push(note);
        own.1.push(i);
    }
    let (played, drums) = instruments(p, by_channel, keep);
    // the key and the meter are read from all the notes together; the pattern's fitted length
    // (beats) travels too, so trailing silent measures survive
    let all: Vec<InNote> = played.iter().flat_map(|(_, _, n)| n.0.iter().copied()).collect();
    let mut common = sheet(p, pat, &all, notation::STAFF_SPLIT_MIDI);
    common.meter = Some(notation::written_meter(&all, &common));
    let write = |notes: &[InNote], layout: &str, total_steps: f64| {
        notation::notate_on(notes, &notation::Sheet { split: split_of(layout), total_steps, ..common })
    };
    let mut parts: Vec<(EnsemblePart, Vec<InNote>)> = played
        .into_iter()
        .map(|(channel, program, (notes, from))| {
            let layout = notation::fitting_layout(&notes);
            let score = write(&notes, layout, common.total_steps);
            (EnsemblePart { channel, program, layout, score, from }, notes)
        })
        .collect();
    // a note that rings past the end gives its part a measure more: then all have it
    let measures = parts.iter().map(|(x, _)| x.score.measures.len()).max().unwrap_or(1);
    for (x, notes) in parts.iter_mut().filter(|(x, _)| x.score.measures.len() < measures) {
        x.score = write(notes, x.layout, measures as f64 * common.bar_beats * 4.0);
    }
    Ensemble { parts: parts.into_iter().map(|(x, _)| x).collect(), drums, measures }
}

/// The key the hands part at for a layout: a single staff takes every note.
fn split_of(layout: &str) -> u8 {
    match layout {
        "treble" => 0,
        "bass" => 128,
        _ => notation::STAFF_SPLIT_MIDI,
    }
}

/// The notes a score writes: the pattern's played ones (loops expanded, mutes left out), as a
/// MIDI export has them — a slide note has no sound of its own, a step note sounds at the
/// channel's root — each with its channel and the index of the stored note it comes from.
fn written(p: &Project, pat: &Pattern) -> impl Iterator<Item = (Id, InNote, usize)> {
    let roots: HashMap<Id, u8> = p.channels.iter().map(|c| (c.id, c.root)).collect();
    wave_engine::model::played_notes_ix(pat).into_iter().filter(|(_, n)| !n.slide).map(move |(i, n)| {
        (n.ch, InNote { midi: n.p.or_else(|| roots.get(&n.ch).copied()).unwrap_or(60), step: n.step, len: n.len, spell: n.spell }, i)
    })
}

/// The sheet a pattern is written on: the project's meter for its bar length and its key; a
/// project without a key gets the signature the notes themselves suggest.
fn sheet(p: &Project, pat: &Pattern, notes: &[InNote], split: u8) -> notation::Sheet {
    // 3/4 and 6/8 are the same length: the signature on the timeline says which, if one does
    let meters: std::collections::BTreeSet<(u8, u8)> =
        p.sig_points.iter().map(|s| (s.num, s.den)).filter(|m| (notation::time_sig_to_bar(m.0, m.1) - pat.bar).abs() < 1e-6).collect();
    let pitches: Vec<(u8, f32)> = notes.iter().map(|n| (n.midi, n.len)).collect();
    let (key, scale) = wave_engine::project_key::written_key(p, &pitches).map_or((None, 0), |(k, s)| (Some(k), s));
    notation::Sheet {
        bar_beats: pat.bar,
        meter: if meters.len() == 1 { meters.first().copied() } else { None },
        total_steps: pat.len * 4.0,
        key,
        scale,
        split,
    }
}

/// `staff_view {pattern, ch, layout?}`: the selected channel's played notes as a notation
/// layout (the Piano Roll's Score view). A pure read — no op, no undo step — so the view
/// can recompute on every edit. `layout`: "grand" (two staves, the hands parted where the
/// music parts them), "treble" or "bass" (every note on that one staff), or "auto" (the
/// default: one staff when the notes fit it, else both). The reply names the layout used, and
/// `notes[noteIx]` is the index in the pattern's stored notes that a written note comes from.
pub fn staff_view(app: &dyn Host, a: &Value) -> R<Value> {
    let p = app.engine().project();
    let pid = arg(a, "pattern").and_then(as_index).ok_or("`pattern` is required")?;
    let ch = arg(a, "ch").and_then(as_index).ok_or("`ch` is required")?;
    let layout = arg(a, "layout").and_then(Value::as_str).unwrap_or("auto");
    if !["auto", "grand", "treble", "bass"].contains(&layout) {
        return Err(format!("unknown layout {layout:?} (auto, grand, treble or bass)"));
    }
    let pat = p.patterns.iter().find(|x| x.id == pid).ok_or(format!("no pattern {pid}"))?;
    if p.channel(ch).is_none() {
        return Err(format!("no channel {ch}"));
    }
    let (notes, from): (Vec<InNote>, Vec<usize>) = written(&p, pat).filter(|(c, ..)| *c == ch).map(|(_, note, i)| (note, i)).unzip();
    let layout = if layout == "auto" { notation::fitting_layout(&notes) } else { layout };
    let score = notation::notate_on(&notes, &sheet(&p, pat, &notes, split_of(layout)));
    Ok(json!({ "pattern": pid, "ch": ch, "layout": layout, "score": score, "notes": from }))
}

/// `full_score {pattern, ch?}`: every instrument of the pattern for the Piano Roll's Full score
/// view, a pure read like `staff_view`. `parts` holds, in Channel Rack order, what `staff_view`
/// gives for one channel; they share key, meter and measures. `ch` is a part even without
/// notes, so there is a staff to write its first one on. `drums` names the channels left out.
pub fn full_score(app: &dyn Host, a: &Value) -> R<Value> {
    let p = app.engine().project();
    let pid = arg(a, "pattern").and_then(as_index).ok_or("`pattern` is required")?;
    let pat = p.patterns.iter().find(|x| x.id == pid).ok_or(format!("no pattern {pid}"))?;
    let all = ensemble(&p, pat, arg(a, "ch").and_then(as_index));
    let parts: Vec<Value> =
        all.parts.iter().map(|x| json!({ "ch": x.channel.id, "layout": x.layout, "score": x.score, "notes": x.from })).collect();
    // moved in, not written out a second time: a large score is megabytes
    let mut out = json!({ "pattern": pid, "drums": all.drums });
    out["parts"] = Value::Array(parts);
    Ok(out)
}

/// The bars of the song up to the one `end` (beats) falls in, grouped by meter. A change inside a
/// bar cuts it short; a point that repeats the meter changes nothing.
fn song_sections(p: &Project, end: f64) -> Vec<notation::Section> {
    let map = p.sig_map();
    let meters = p.midi_sig_events();
    let unit = |beat: f64| (beat * f64::from(notation::DIVISIONS)).round() as u32;
    let mut out: Vec<notation::Section> = vec![];
    let mut bar = 0.0;
    loop {
        let (from, to) = (map.beat_at_bar(bar), map.beat_at_bar(bar + 1.0));
        if bar > 0.0 && from >= end - 1e-6 {
            return out;
        }
        let &(_, num, den) = meters.iter().rev().find(|m| m.0 <= from + 1e-6).unwrap_or(&meters[0]);
        let meter = notation::bar_to_time_sig(map.bar_beats_at(from));
        // the point says how its bar is counted (3/4 or 6/8), unless it is out of range
        let meter = if (notation::time_sig_to_bar(num, den) - map.bar_beats_at(from)).abs() < 1e-6 { (num, den) } else { meter };
        let whole = notation::Section::new(meter, 1);
        let units = unit(to) - unit(from);
        match out.last_mut() {
            Some(last) if units == whole.units && *last == (notation::Section { bars: last.bars, ..whole }) => last.bars += 1,
            _ => out.push(if units == whole.units { whole } else { notation::Section::cut(units) }),
        }
        bar += 1.0;
    }
}

/// `song_score {}`: what the Playlist plays, every instrument over the whole song, for the Piano
/// Roll's Song score. Muted clips and clips on muted tracks are left out. A solo and a channel's mute are for listening:
/// they take nothing out. `parts[].clips[noteIx]` is the clip a written note comes from,
/// `parts[].notes[noteIx]` its index in that clip's pattern. A pure read, like `staff_view`.
pub fn song_score(app: &dyn Host) -> R<Value> {
    let p = app.engine().project();
    let roots: HashMap<Id, u8> = p.channels.iter().map(|c| (c.id, c.root)).collect();
    let patterns: HashMap<Id, &Pattern> = p.patterns.iter().map(|x| (x.id, x)).collect();
    let mut by_channel: HashMap<Id, Notes<(Id, usize)>> = Default::default();
    let mut end = 0f64;
    for c in p.clips.iter().filter(|c| c.kind == ClipKind::Pat && !c.muted) {
        let (Some(pat), Some(false)) = (patterns.get(&c.source), p.tracks.get(c.track as usize).map(|t| t.muted)) else { continue };
        end = end.max(c.start + c.len);
        each_clip_note(c, pat, |(ix, n), at, len| {
            let own = by_channel.entry(n.ch).or_default();
            let midi = n.p.or_else(|| roots.get(&n.ch).copied()).unwrap_or(60);
            own.0.push(InNote { midi, step: (at * 4.0) as f32, len: (len * 4.0) as f32, spell: n.spell });
            own.1.push((c.id, ix));
        });
    }
    // two clips that play the same note at once: one head says it
    for (notes, from) in by_channel.values_mut() {
        let mut all: Vec<(InNote, (Id, usize))> = notes.drain(..).zip(from.drain(..)).collect();
        all.sort_by(|a, b| a.0.step.total_cmp(&b.0.step).then(a.0.midi.cmp(&b.0.midi)).then(b.0.len.total_cmp(&a.0.len)));
        all.dedup_by(|b, a| a.0.midi == b.0.midi && (a.0.step - b.0.step).abs() < 1e-3);
        (*notes, *from) = all.into_iter().unzip();
    }
    let (played, drums) = instruments(&p, by_channel, None);
    let pitches: Vec<(u8, f32)> = played.iter().flat_map(|(_, _, n)| n.0.iter().map(|n| (n.midi, n.len))).collect();
    let (key, scale) = wave_engine::project_key::written_key(&p, &pitches).map_or((None, 0), |(k, s)| (Some(k), s));
    let sections = song_sections(&p, end);
    let parts: Vec<Value> = played
        .iter()
        .map(|(c, _, (notes, from))| {
            let layout = notation::fitting_layout(notes);
            let (clips, stored): (Vec<Id>, Vec<usize>) = from.iter().copied().unzip();
            json!({ "ch": c.id, "layout": layout, "score": notation::notate_sections(notes, &sections, key, scale, split_of(layout)), "clips": clips, "notes": stored })
        })
        .collect();
    let mut out = json!({ "drums": drums });
    out["parts"] = Value::Array(parts);
    Ok(out)
}

#[cfg(test)]
#[path = "score_actions_tests.rs"]
mod tests;
