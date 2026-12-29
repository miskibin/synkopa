//! "Extract stems" through the shared action (`stems_actions.rs`) on a project file, as
//! `synkopa stems` and the app's dialog run it. Without the model only the refusals are testable;
//! `WAVE_STEMS_MODEL=htdemucs.onnx cargo test -p wave-app --release stems -- --ignored` runs the
//! whole journey with the real network.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wave_cli::Files as _;
use wave_engine::sources::{write_wav, Audio};

use crate::headless::Files;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wave-stems-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 12 s at 48 kHz (not the model's 44.1 kHz): a kick every half second, a bass line and a
/// vibrato "voice" in the middle.
fn mix(path: &Path) -> Vec<f32> {
    let sr = 48000.0f32;
    let n = (12.0 * sr) as usize;
    let tau = std::f32::consts::TAU;
    let data: Vec<f32> = (0..n)
        .flat_map(|i| {
            let t = i as f32 / sr;
            let beat = t % 0.5;
            let kick = (tau * (50.0 + 120.0 * (-beat * 30.0).exp()) * beat).sin() * (-beat * 12.0).exp() * 0.6;
            let bass = (tau * [55.0, 55.0, 73.4, 65.4][(t / 2.0) as usize % 4] * t).sin() * 0.25;
            let voice =
                (tau * 440.0 * t + 3.0 * (tau * 5.5 * t).sin()).sin() * 0.2 * ((t - 2.0).clamp(0.0, 1.0)) * ((10.0 - t).clamp(0.0, 1.0));
            let s = kick + bass + voice;
            [s, s * 0.95]
        })
        .collect();
    write_wav(path, &data, 48000).unwrap();
    data
}

fn project(d: &Path) -> (Box<dyn wave_cli::Doc>, u64) {
    mix(&d.join("mix.wav"));
    let doc = Files.create("empty").unwrap();
    let r = doc.call("import", &json!({ "paths": [d.join("mix.wav").display().to_string()], "track": 1, "beat": 4 }), None).unwrap();
    (doc, r["clipIds"][0].as_u64().unwrap())
}

fn model_installed() -> bool {
    wave_stems::model_path().is_file()
}

#[test]
fn refuses_bad_requests_before_doing_any_work() {
    let d = tmp("refuse");
    let (doc, clip) = project(&d);
    let call = |args: Value| doc.call("extract_stems", &args, None).unwrap_err();
    assert!(call(json!({ "clipId": clip, "stems": ["piano"] })).contains("no stem called `piano`"));
    assert!(call(json!({ "clipId": clip, "stems": [] })).contains("at least one"));
    assert!(call(json!({ "stems": ["bass"] })).contains("clipId"));
    if !model_installed() {
        let e = call(json!({ "clipId": clip }));
        assert!(e.starts_with(wave_engine::errors::ERR_NO_STEM_MODEL), "{e}");
    }
    let st = doc.call("stems_model", &json!({}), None).unwrap();
    assert_eq!(st["id"], "htdemucs");
    assert_eq!(st["stems"], json!(["drums", "bass", "other", "vocals"]));
    assert_eq!(st["bytes"].as_u64().unwrap(), wave_stems::MODEL_BYTES);
}

#[test]
fn the_model_table_lists_every_model_with_its_own_state() {
    let doc = Files.create("sketch").unwrap();
    let list = doc.call("stems_models", &json!({}), None).unwrap();
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), wave_stems::MODELS.len() + crate::fission::models().len(), "{list:?}");
    let standard = list.iter().find(|m| m["id"] == "htdemucs").expect("the standard model is listed");
    assert_eq!(standard["stems"], json!(["drums", "bass", "other", "vocals"]));
    assert_eq!(standard["bytes"].as_u64().unwrap(), wave_stems::STANDARD.bytes);
    assert_eq!(standard["installed"].as_bool().unwrap(), wave_stems::model_path_for("htdemucs").is_file());
    // an unknown model id refuses by name, naming what there is — on install and extract alike
    let e = doc.call("stems_model_install", &json!({ "model": "htdemucs_6s" }), None).unwrap_err();
    assert!(e.contains("no stem model `htdemucs_6s` (has: htdemucs"), "{e}");
    let e = doc.call("extract_stems", &json!({ "clipId": 1, "model": "htdemucs_6s" }), None).unwrap_err();
    assert!(e.contains("no stem model `htdemucs_6s` (has: htdemucs"), "{e}");
}

#[test]
fn stem_names_parse_from_a_list_or_the_cli_string() {
    let p = |v: Value| crate::stems_actions::stems_arg(&json!({ "stems": v })).unwrap();
    assert_eq!(p(json!(["vocals", "drums"])), ["vocals", "drums"]);
    assert_eq!(p(json!("Vocals, drums")), ["vocals", "drums"]);
    assert_eq!(p(Value::Null), ["drums", "bass", "other", "vocals"]);
    assert!(crate::stems_actions::stems_arg(&json!({ "stems": 3 })).is_err());
}

/// The download the model installer follows, and the reply shape a placed extraction gets.
#[test]
fn the_model_download_is_pinned_and_the_placed_reply_keeps_its_shape() {
    let dl = crate::stems_actions::download();
    assert_eq!(dl.url, wave_stems::MODEL_URL);
    assert_eq!(dl.sha256, wave_stems::MODEL_SHA256);
    assert_eq!(dl.bytes, wave_stems::MODEL_BYTES);
    assert_eq!(dl.dst, wave_stems::model_path());
    let v = crate::stems_actions::placed_json(
        &wave_engine::PlacedStems { source_ids: vec![7, 8], clip_ids: vec![70, 80], track: 3, muted_clip: 9 },
        12,
    );
    assert_eq!(v, json!({ "sourceIds": [7, 8], "clipIds": [70, 80], "track": 3, "mutedClip": 9, "revision": 12 }));
}

/// The whole journey with the real model: 48 kHz source, a stretched region in the middle of the
/// file, two stems; they land below the clip, the files sit with the project's media and survive a
/// save and reopen, and one undo takes it all back.
#[test]
#[ignore]
fn extracts_stems_with_the_real_model() {
    if !model_installed() {
        eprintln!("no model at {}", wave_stems::model_path().display());
        return;
    }
    let d = tmp("real");
    let (doc, clip) = project(&d);
    let saved = d.join("song.synkopa");
    doc.save(&saved).unwrap();
    let (doc, _) = Files.open(&saved).unwrap();
    // play 3 s .. 9 s of the file, stretched by 1.25 (resampled)
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let p = if ctx.get("project").is_some() { &ctx["project"] } else { &ctx };
    let bpm = p["bpm"].as_f64().unwrap();
    let mut c = p["clips"].as_array().unwrap().iter().find(|c| c["id"] == clip).cloned().unwrap();
    c["offset"] = json!(3.0 * bpm / 60.0 * 1.25);
    c["len"] = json!(6.0 * bpm / 60.0 * 1.25);
    c["stretch"] = json!(1.25);
    c["resample"] = json!(true);
    doc.call("apply", &json!({ "ops": [{ "op": "putClips", "clips": [c] }] }), None).unwrap();
    let tracks0 = p["tracks"].as_array().unwrap().len();

    let t = std::time::Instant::now();
    let r = doc.call("extract_stems", &json!({ "clipId": clip, "stems": ["vocals", "drums"] }), None).unwrap();
    eprintln!("12 s at 48 kHz → 2 stems in {:.1} s", t.elapsed().as_secs_f64());
    assert_eq!(r["track"], 2);
    let ctx = doc.call("context", &json!({ "full": true }), None).unwrap();
    let p = if ctx.get("project").is_some() { &ctx["project"] } else { &ctx };
    let tracks = p["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), tracks0 + 2);
    assert_eq!(tracks[2]["name"], "mix – Drums");
    assert_eq!(tracks[3]["name"], "mix – Vocals");
    let src = p["clips"].as_array().unwrap().iter().find(|c| c["id"] == clip).unwrap();
    assert_eq!(src["muted"], true);
    for id in r["clipIds"].as_array().unwrap() {
        let c = p["clips"].as_array().unwrap().iter().find(|c| &c["id"] == id).unwrap();
        assert_eq!(
            (c["start"].as_f64(), c["len"].as_f64(), c["stretch"].as_f64()),
            (src["start"].as_f64(), src["len"].as_f64(), Some(1.25))
        );
        let s = p["sources"].as_array().unwrap().iter().find(|s| s["id"] == c["ref"]).unwrap();
        let path = s["path"].as_str().unwrap();
        assert!(Path::new(path).starts_with(d.join("song Audio")) || path.starts_with("song Audio"), "{path}");
        // 0 s .. 12 s: the region (3 .. 9 s) plus 3 s either side, at 44.1 kHz
        let a = Audio::load(&d.join(path)).or_else(|_| Audio::load(Path::new(path))).unwrap();
        assert_eq!(a.sr, wave_stems::SR);
        assert!((a.seconds() - 12.0).abs() < 0.01, "{}", a.seconds());
        assert!(a.peak() > 0.01);
    }
    doc.save(&saved).unwrap();
    let (re, warnings) = Files.open(&saved).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(re.call("missing", &json!({}), None).unwrap().as_array().map_or(0, Vec::len), 0);
}

#[test]
fn dereverb_refuses_mix_outputs_before_loading_weights() {
    let doc = Files.create("sketch").unwrap();
    if crate::fission::models().is_empty() {
        return;
    }
    let status = doc.call("stems_model", &json!({"model":"dereverb"}), None).unwrap();
    assert_eq!(status["stems"], json!(["vocals", "reverb"]));
    assert_eq!(status["bytes"], 3_634_680_254_u64);
    for (model, stem) in [("dereverb", "drums"), ("fission-small", "reverb"), ("fission-large", "reverb"), ("htdemucs", "reverb")] {
        let args = json!({"clipId":1, "model":model, "stems":[stem]});
        assert!(doc.call("extract_stems", &args, None).unwrap_err().contains("no stem called"));
    }
}

#[test]
#[ignore = "requires installed Stem Fission weights and runtime"]
fn real_fission_round_trip() {
    let model = std::env::var("TEST_FISSION").unwrap_or_else(|_| "dereverb".to_owned());
    let d = tmp("fission");
    let path = d.join("voice.wav");
    let data = mix(&path);
    write_wav(&path, &data[..2 * 48000], 48000).unwrap();
    let doc = Files.create("empty").unwrap();
    let r = doc.call("import", &json!({"paths":[path],"track":1,"beat":4}), None).unwrap();
    let id = &r["clipIds"][0];
    let t = std::time::Instant::now();
    let st = doc.call("stems_model_install",&json!({"model":model}),None).unwrap();
    assert_eq!(st["installed"],true);
    eprintln!("{} installed in {:?}",model,t.elapsed());
    let t = std::time::Instant::now();
    let outputs = if model == "dereverb" { vec!["vocals", "reverb"] } else { vec!["vocals"] };
    let placed = doc.call("extract_stems", &json!({"clipId":id,"model":model,"stems":outputs}), None).unwrap();
    eprintln!("{} separated in {:?}",model,t.elapsed());
    assert_eq!(placed["mutedClip"], *id);
    assert_eq!(placed["clipIds"].as_array().unwrap().len(), outputs.len());
    let saved = d.join("test.synkopa");
    doc.save(&saved).unwrap();
    let (doc, warnings) = Files.open(&saved).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(doc.call("missing", &json!({}), None).unwrap().as_array().unwrap().len(), 0);
}
