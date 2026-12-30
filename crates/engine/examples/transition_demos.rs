//! Listening demos for Smart Transitions: every ending in the middle of a real piece of music.
//!
//!   cargo run --release -p wave-engine --example transition_demos -- pieces.json out-dir [piece] [ending]
//!
//! `pieces.json` is `{"pieces":[{"name","bpm","tracks":[{"instrument","gain","notes":[[beat,len,key,velocity]]}]}]}`
//! with section A on beats 0..16 and section B on 16..32. Each ending goes on all of section A and
//! is applied like in the Playlist; the WAV holds beats 4..28, so the boundary is at beat 12 of it.
//! `"kit": "trap"` on a piece swaps the drum sounds. An ending is `kind`, `kind:style` or either with `@beats`, for example `drumFill:ballad@4`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use wave_engine::catalog::new_fx;
use wave_engine::engine::{Engine, Transition, TransitionResult};
use wave_engine::model::{Channel, ChannelSrc, Clip, Note, Pattern, PianoState, Project, Track};
use wave_engine::FxKind;
use wave_engine::NoPlugins;

const ENDINGS: &[&str] = &[
    "none",
    "tapeStop@2",
    "spinback@2",
    "stutter@2",
    "gate@2",
    "echoOut@4",
    "washOut@4",
    "reverseReverb@4",
    "filterSweep@4",
    "riser@4",
    "cymbalSwell@4",
    "dropOut@4",
    "snareRoll@2",
    "drumFill:toms@2",
    "drumFill:toms@4",
    "drumFill:breakbeat@2",
    "drumFill:ballad@2",
    "drumFill:electro@2",
    "drumFill:trap@2",
    "drumFill:latin@2",
];

fn build(piece: &Value) -> (Project, u64) {
    let mut p = Project::sketch();
    p.clips.clear();
    p.patterns.clear();
    p.tracks.clear();
    p.bpm = piece["bpm"].as_f64().expect("bpm");
    let snare = p.factory_channel("snare-rock-balanced.flac").unwrap();
    for (row, t) in piece["tracks"].as_array().unwrap().iter().enumerate() {
        let instrument = t["instrument"].as_str().unwrap();
        let preset = match instrument {
            "velvet-rhodes" => "Velvet Rhodes",
            "strings" | "cello" => "Breathing Silk",
            "electric-bass" => "Warm Bass",
            "sub-bass" => "Velvet Sub",
            "warm-pad" => "Dusk Tape Pad",
            "pluck" => "Woodland Pluck",
            "kalimba" => "Kalimba",
            _ => "",
        };
        let gain = t["gain"].as_f64().unwrap_or(0.7) as f32;
        let track = p.alloc_id();
        p.tracks.push(Track::new(track, instrument, "#55cbb2", 0));
        let mut ch = None;
        if instrument != "drums" {
            let id = p.alloc_id();
            let src = if instrument == "grand-piano" {
                ChannelSrc::Piano { piano: PianoState::default() }
            } else {
                ChannelSrc::Synth { synth: wave_engine::poly::preset_state(preset).unwrap_or_else(|| panic!("no sound for {instrument}")) }
            };
            let mut c = Channel::new(id, instrument, "#55cbb2", src);
            c.vol *= 0.55 + 0.45 * gain;
            p.channels.push(c);
            ch = Some(id);
        }
        for (name, from) in [("A", 0.), ("B", 16.)] {
            let mut notes = vec![];
            for n in t["notes"].as_array().unwrap() {
                let v: Vec<f64> = n.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
                // A note played a hair early still belongs to the downbeat it anticipates.
                if v[0] < from - 0.05 || v[0] >= from + 15.95 {
                    continue;
                }
                let step = ((v[0] - from) * 4.).max(0.) as f32;
                let velocity = v[3] as f32;
                notes.push(match ch {
                    Some(id) => {
                        let mut n = Note::new(id, step, (v[1] * 4.) as f32, Some(v[2] as u8));
                        n.v = velocity;
                        n
                    }
                    None => {
                        let file = match v[2] as u8 {
                            36 if piece["kit"] == "trap" => "kick-trap-punch.flac",
                            38 | 39 if piece["kit"] == "trap" => "snare-trap-clean.flac",
                            42 if piece["kit"] == "trap" => "hat-trap-crisp.flac",
                            36 => "kick-pocket.flac",
                            37 => "crossstick-studio.flac",
                            38 => "snare-rock-balanced.flac",
                            39 => "clap-tr8.flac",
                            42 => "hat-studio-closed.flac",
                            46 => "hat-studio-open.flac",
                            70 => "shaker-small.flac",
                            _ => "crash-rock-16-soft.flac",
                        };
                        let mut n = Note::trigger(p.factory_channel(file).unwrap(), step, None);
                        n.v = velocity * gain * if file.starts_with("hat") || file.starts_with("sh") { 0.3 } else { 0.6 };
                        n
                    }
                });
            }
            if notes.is_empty() {
                continue;
            }
            let pattern = p.alloc_id();
            let clip = p.alloc_id();
            p.patterns.push(
                serde_json::from_value::<Pattern>(
                    json!({"id": pattern, "name": name, "color": "#55cbb2", "bar": 4., "len": 16., "minLen": 16., "notes": notes, "swing": 0.}),
                )
                .unwrap(),
            );
            p.clips.push(
                serde_json::from_value::<Clip>(
                    json!({"id": clip, "track": row, "start": from, "len": 16., "offset": 0., "kind": "pat", "ref": pattern, "muted": false,
                        "gain": 0., "fadeIn": 0., "fadeOut": 0., "stretch": 1.}),
                )
                .unwrap(),
            );
        }
    }
    let id = p.alloc_id();
    let mut hall = new_fx(id, FxKind::Reverb, p.bpm);
    hall.params.insert("mix".into(), 14.);
    if let Some(master) = p.inserts.iter_mut().find(|m| m.id == 0) {
        master.fx.push(hall);
    }
    (p, snare)
}

fn render(piece: &Value, ending: &str, dir: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (project, snare) = build(piece);
    let ids: Vec<u64> = project.clips.iter().filter(|c| c.start < 16.).map(|c| c.id).collect();
    let e = Engine::new(project, Arc::new(NoPlugins));
    if ending != "none" {
        let (name, beats) = ending.split_once('@').unwrap_or((ending, "2"));
        let (kind, style) = name.split_once(':').unwrap_or((name, "toms"));
        let t: Transition = serde_json::from_value(json!({
            "kind": kind, "style": style, "beats": beats.parse::<f64>()?, "amount": 0.85, "mode": "apply", "revision": e.revision(),
            "rollChannel": (kind == "snareRoll").then_some(snare),
        }))?;
        let TransitionResult::Applied(_) = e.smart_transition(&ids, &t, &AtomicBool::new(false))? else { unreachable!() };
    }
    let audio = e.render(4., 28., 0.5, 48_000)?;
    let peak = audio.iter().fold(0f32, |a, b| a.max(b.abs()));
    let name = format!("{dir}/{}-{}.wav", piece["name"].as_str().unwrap().replace(' ', ""), ending.replace([':', '@'], "-"));
    let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(&name, spec)?;
    // One gain for every ending of a piece, so that their levels compare.
    for v in &audio {
        w.write_sample((v.clamp(-1., 1.) * 32767.) as i16)?;
    }
    w.finalize()?;
    println!("{name} peak {peak:.2}");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, dir, filter @ ..] = &args[..] else { return Err("pieces.json out-dir [piece] [ending]".into()) };
    std::fs::create_dir_all(dir)?;
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    let mut jobs = vec![];
    for piece in doc["pieces"].as_array().ok_or("no pieces")? {
        if filter.first().is_some_and(|f| !piece["name"].as_str().unwrap_or("").contains(f.as_str())) {
            continue;
        }
        jobs.extend(ENDINGS.iter().filter(|e| filter.get(1).is_none_or(|f| e.contains(f.as_str()))).map(|e| (piece, *e)));
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some((piece, ending)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = render(piece, ending, dir) {
                        println!("{} {ending}: {e}", piece["name"]);
                    }
                }
            });
        }
    });
    Ok(())
}
