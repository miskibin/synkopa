//! The engine's integration tests as one program. Each file used to be a test binary of its own, and
//! building and linking ~90 of them took longer than running them.
//!
//! A new file in this folder needs a `mod` line here; `every_test_file_runs` fails without it. Two
//! kinds of file belong elsewhere: tests that depend on wall-clock time go in `timing.rs`, and a file
//! that replaces the global allocator needs a `[[test]]` of its own in Cargo.toml.
//!
//! Run one file: `cargo test -p wave-engine --test all patterns::`

mod analysis_cache;
mod auto_tail;
mod automation_targets;
mod bypass_declick;
mod chan_functions;
mod choir;
mod chord_coach;
mod clip_declick;
mod clip_sampler;
mod community_effects;
mod consolidate_track;
mod dirty_writers;
mod engine;
mod extract_stems;
mod fine_pitch;
mod flac_export;
mod flagrepro;
mod flute;
mod gate_filter_fx;
mod gesture_events;
mod global_links;
mod graph_swap;
mod groups;
mod guitar;
mod hosted_plugins;
mod hybrid;
mod hybrid2;
mod instant_start;
mod keys;
mod keys_catalog_fixture;
mod latency;
mod latency_automation;
mod library_apply;
mod live_chords;
mod loop_fit;
mod make_unique;
mod make_unique_sample;
mod markers;
mod master_volume;
mod midi_cc_curves;
mod midi_controls;
mod midi_learn;
mod midi_learn_clips;
mod mix_assistant;
mod modulation_fx;
mod mp3_export;
mod musicbox;
mod notebook;
mod par;
mod patcher;
mod patcher_dsp;
mod patcher_inner;
mod patina_fx;
mod patterns;
mod piano;
mod plugin_instruments;
mod preview;
mod project_key_audio;
mod pump_trigger;
mod recording;
mod relink;
mod resonator;
mod reverb_spaces;
mod review_fixes;
mod rider_bake;
mod rms_meters;
mod routing;
mod sampler;
mod sampler_dsp;
mod scales;
mod set_project;
mod sidechain;
mod signatures;
mod silence_skip;
mod slide_notes;
mod song_cap;
mod song_harmony;
mod sources_gc;
mod stems;
mod stereo_multiband_analyzer;
mod stop_sound;
mod stretch;
mod strip_eq;
mod synth;
mod transform_notes;
mod ui_fx_catalog_fixture;
#[path = "ui_ops_fixture/main.rs"]
mod ui_ops_fixture;
mod underruns;
mod undo_history;
mod warp;
mod warp_and_delay;

#[test]
fn every_test_file_runs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let roots = [include_str!("all.rs"), include_str!("timing.rs")];
    for entry in std::fs::read_dir(dir.join("tests")).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let Some(name) = file.strip_suffix(".rs") else { continue };
        let listed = roots.iter().any(|root| root.lines().any(|line| line == format!("mod {name};")));
        let target = manifest.contains(&format!("path = \"tests/{file}\""));
        assert!(listed || target, "tests/{file} never runs: add `mod {name};` to tests/all.rs");
    }
}
