//! End-to-end integration tests for `wave-clap` against a real compiled `.clap`
//! shared library (C ABI), covering discovery, effect processing, parameter
//! automation, latency reporting, state round-trip, and instrument note rendering.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod real_clap {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::OnceLock;

    use wave_engine::{InstEvent, InstMsg, ProcessCtx};

    const PLUGIN_C: &str = include_str!("test_plugin.c");

    fn test_plugin_path() -> &'static Path {
        static PATH: OnceLock<PathBuf> = OnceLock::new();
        PATH.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("wave-clap-test-plugin-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("test_plugin.c");
            let out = dir.join("test_plugin.clap");
            std::fs::write(&src, PLUGIN_C).unwrap();
            let link_mode = if cfg!(target_os = "macos") { "-dynamiclib" } else { "-shared" };
            let status = Command::new("cc")
                .args([link_mode, "-fPIC", "-O2", "-o"])
                .arg(&out)
                .arg(&src)
                .arg("-lm")
                .status()
                .expect("cc must be available to compile test CLAP plugin");
            assert!(status.success(), "cc failed compiling test CLAP plugin");
            out
        })
    }

    #[test]
    fn scans_real_clap_module_into_effects_and_instruments() {
        let plugin = test_plugin_path();
        let dir = plugin.parent().unwrap().to_path_buf();
        let (effects, instruments) = wave_clap::scan_both(true, &[dir]);
        assert!(effects.iter().any(|p| p.cid == "org.synkopa.test.gain" && p.name == "Test Gain"), "effects: {effects:?}");
        assert!(instruments.iter().any(|p| p.cid == "org.synkopa.test.synth" && p.name == "Test Synth"), "instruments: {instruments:?}");
    }

    #[test]
    fn hosts_effect_with_params_latency_and_state_roundtrip() {
        let path = test_plugin_path().to_str().unwrap();
        let (mut fx, handle) = wave_clap::instantiate(path, "org.synkopa.test.gain", None, 48_000.0, 256).unwrap();

        assert_eq!(handle.latency(), 64);
        assert_eq!(fx.latency_samples(), 64);

        let params = handle.params();
        assert_eq!(params.len(), 1);
        assert_eq!(params[0].id, 1);
        assert_eq!(params[0].name, "Gain");
        assert!((params[0].value - 0.5).abs() < 1e-6); // 1.0 in 0..2 => 0.5 normalized
        assert_eq!(params[0].display, "1.00x");

        // Set gain to 0.25 normalized => 0.5x linear gain.
        handle.set_param(1, 0.25).unwrap();
        let ctx = ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true };
        let mut l = vec![0.8_f32; 128];
        let mut r = vec![-0.4_f32; 128];
        fx.process(&mut l, &mut r, &ctx);
        assert!((l[64] - 0.4).abs() < 1e-5, "got {}", l[64]);
        assert!((r[64] - (-0.2)).abs() < 1e-5, "got {}", r[64]);

        // Save state and restore into a brand new instance.
        let state = handle.get_state().unwrap();
        assert_eq!(state.len(), 8);
        let (mut fx2, handle2) = wave_clap::instantiate(path, "org.synkopa.test.gain", Some(&state), 48_000.0, 256).unwrap();
        assert!((handle2.params()[0].value - 0.25).abs() < 1e-6);

        let mut l2 = vec![1.0_f32; 64];
        let mut r2 = vec![1.0_f32; 64];
        fx2.process(&mut l2, &mut r2, &ctx);
        assert!((l2[10] - 0.5).abs() < 1e-5);

        // Audio-thread automation via set_plugin_param (normalized 1.0 => 2.0x gain).
        fx2.set_plugin_param(1, 1.0);
        let mut l3 = vec![0.3_f32; 64];
        let mut r3 = vec![0.3_f32; 64];
        fx2.process(&mut l3, &mut r3, &ctx);
        assert!((l3[10] - 0.6).abs() < 1e-5);
    }

    #[test]
    fn hosts_instrument_with_note_on_and_note_off() {
        let path = test_plugin_path().to_str().unwrap();
        let (mut inst, handle) = wave_clap::instantiate_instrument(path, "org.synkopa.test.synth", None, 48_000.0, 256).unwrap();
        assert_eq!(handle.params()[0].name, "Level");

        let ctx = ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true };
        let mut l = vec![0.0_f32; 256];
        let mut r = vec![0.0_f32; 256];

        // Silent before NoteOn.
        inst.process(&[], &mut l, &mut r, &ctx);
        assert!(l.iter().all(|&x| x == 0.0));

        // Trigger A4 (key 69) -> produces audible sine wave.
        let on = [InstEvent { offset: 0, msg: InstMsg::NoteOn { key: 69, vel: 0.8, id: 42, tuning: 0.0 } }];
        inst.process(&on, &mut l, &mut r, &ctx);
        let peak = l.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.4, "expected audible sine wave, peak={peak}");

        // Release note -> returns to silence.
        let off = [InstEvent { offset: 0, msg: InstMsg::NoteOff { key: 69, id: 42 } }];
        inst.process(&off, &mut l, &mut r, &ctx);
        assert!(l.iter().all(|&x| x == 0.0));
    }
}
