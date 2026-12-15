//! A VST3 effect with a sidechain (aux) input bus, through the real loader and host: the bus
//! is activated, it hears the key in stereo, cut into the same chunks as a block longer than
//! the plugin was prepared for, and silence without a key.
//!
//! `crates/vst3-fixture`'s "Fixture Sidechain" adds its aux bus to the main input times the
//! gain, only while the host has activated that bus. A separate test binary from
//! `fixture_shapes.rs`: that one plants a crash at process exit in its own process.
#![cfg(any(windows, target_os = "linux"))]

use std::path::{Path, PathBuf};
use std::process::Command;

use wave_engine::{ProcessCtx, Processor, Sidechain};
use wave_vst3::testing::{instantiate_effect, scan_roots};

#[cfg(windows)]
const LAYOUT: (&str, &str, &str) = ("x86_64-win", "wave_vst3_fixture.dll", "vst3");
#[cfg(target_os = "linux")]
const LAYOUT: (&str, &str, &str) = ("x86_64-linux", "libwave_vst3_fixture.so", "so");

fn build_fixture() -> PathBuf {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| workspace.join("target"), PathBuf::from).join("vst3-fixture");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--quiet", "-p", "wave-vst3-fixture"])
        .current_dir(&workspace)
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the fixture plugin builds");
    target.join("debug").join(LAYOUT.1)
}

#[test]
fn a_plugin_with_an_aux_input_hears_the_key_in_stereo() {
    let library = build_fixture();
    let root = std::env::temp_dir().join(format!("wave-vst3-sidechain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let arch = root.join("Sidechain.vst3").join("Contents").join(LAYOUT.0);
    std::fs::create_dir_all(&arch).unwrap();
    std::fs::copy(&library, arch.join(format!("Sidechain.{}", LAYOUT.2))).unwrap();
    let (effects, _, blocked) = scan_roots(std::slice::from_ref(&root), None);
    assert!(blocked.is_empty(), "{blocked:?}");
    let find = |name: &str| effects.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("{name} listed: {effects:?}")).clone();
    let ctx = ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true };

    // without an aux bus there is no sidechain input
    let plain = find("Fixture DPF Gain");
    let (effect, _handle) = instantiate_effect(&plain.path, &plain.cid, None, 48_000.0, 64).expect("it loads");
    assert!(!effect.has_sidechain_input());
    drop(effect);

    let side = find("Fixture Sidechain");
    let (mut effect, handle) = instantiate_effect(&side.path, &side.cid, None, 48_000.0, 64).expect("it loads");
    assert!(effect.has_sidechain_input(), "its aux input bus is the sidechain input");

    // a block longer than the plugin's maximum: the key is cut into the same chunks
    let n = 150;
    let key_l: Vec<f32> = (0..n).map(|i| i as f32 * 0.001).collect();
    let key_r: Vec<f32> = (0..n).map(|i| -(i as f32) * 0.002).collect();
    let mono: Vec<f32> = key_l.iter().zip(&key_r).map(|(a, b)| 0.5 * (a + b)).collect();
    let (mut l, mut r) = (vec![0.1f32; n], vec![0.2f32; n]);
    effect.process_sidechain(&mut l, &mut r, Sidechain { mono: &mono, l: &key_l, r: &key_r }, &ctx);
    for i in 0..n {
        assert!((l[i] - (0.1 + key_l[i])).abs() < 1e-6, "left {i}: {} (the bus was activated and wired)", l[i]);
        assert!((r[i] - (0.2 + key_r[i])).abs() < 1e-6, "right {i}: {}", r[i]);
    }

    // no key: the sidechain input reads silence, not the last block's key
    let (mut l, mut r) = (vec![0.1f32; 64], vec![0.2f32; 64]);
    effect.process(&mut l, &mut r, &ctx);
    assert!(l.iter().all(|x| (x - 0.1).abs() < 1e-6) && r.iter().all(|x| (x - 0.2).abs() < 1e-6), "{l:?}");

    // re-activated for a larger block (a new device): still wired
    effect.prepare(48_000.0, 256);
    assert!(effect.has_sidechain_input());
    let (mut l, mut r) = (vec![0.0f32; 200], vec![0.0f32; 200]);
    let ones = vec![0.5f32; 200];
    effect.process_sidechain(&mut l, &mut r, Sidechain { mono: &ones, l: &ones, r: &ones }, &ctx);
    assert!(l.iter().chain(&r).all(|x| (x - 0.5).abs() < 1e-6));

    drop(effect);
    drop(handle);
    let _ = std::fs::remove_dir_all(root);
}
