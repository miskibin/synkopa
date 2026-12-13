//! Synkopa's own executable as a plugin host (`WAVE_SCAN_WORKER=plugin-host`): the dispatch in
//! `main` and the format hosts behind it, with real plugins, against the same plugins loaded
//! in this process. Isolation must not change a single sample.

use std::process::Command;
use std::sync::Arc;

use wave_engine::{InstEvent, InstMsg, Instrument, ProcessCtx};
use wave_plugin_sandbox::{Host, IsolatedAudio, OpenSpec, Spawn};

fn spawn() -> Spawn {
    Spawn::Command(Arc::new(|| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_wave-app"));
        c.env(wave_plugin_scan::worker::FORMAT_ENV, wave_plugin_sandbox::FORMAT).env(wave_plugin_scan::worker::MODULE_ENV, "-");
        c
    }))
}

fn spec(format: &str, path: &str, cid: &str, instrument: bool, max_block: u32) -> OpenSpec {
    OpenSpec {
        format: format.into(),
        path: path.into(),
        cid: cid.into(),
        name: "Test plugin".into(),
        instrument,
        offline: false,
        state: None,
        sample_rate: 48_000.0,
        max_block,
    }
}

fn ctx(beat: f64) -> ProcessCtx {
    ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat, playing: true }
}

#[test]
fn synkopa_answers_as_a_plugin_host_and_reports_a_plugin_it_cannot_load() {
    let err = Host::open(&spawn(), spec("vst3", "/nowhere/Missing.vst3", "00000000000000000000000000000000", false, 256)).err().unwrap();
    assert!(err.starts_with("Test plugin: "), "the format host's own error comes back: {err}");
    let err = Host::open(&spawn(), spec("au", "", "x", false, 256)).err().unwrap();
    assert!(err.contains("does not host `au`"), "{err}");
}

/// Block sizes a session produces, odd ones included.
const SIZES: [usize; 8] = [512, 1, 64, 333, 128, 512, 7, 256];

#[test]
fn the_demo_synth_plays_the_same_samples_in_its_own_process() {
    let Some(bundle) = std::env::var_os("WAVE_VST3_TEST_INSTRUMENT") else {
        eprintln!("skipped: WAVE_VST3_TEST_INSTRUMENT is not set (no VST3 instrument to host)");
        return;
    };
    let bundle = std::path::PathBuf::from(bundle);
    let root = bundle.parent().unwrap().to_path_buf();
    let list = wave_vst3::testing::scan_instrument_roots(&[root], None);
    let info = list.iter().find(|i| std::path::Path::new(&i.path) == bundle).expect("the bundle lists an instrument");

    let (mut local, _h) = wave_vst3::instantiate_instrument(&info.path, &info.cid, None, 48_000.0, 512, false).unwrap();
    let (host, IsolatedAudio::Instrument(mut remote)) = Host::open(&spawn(), spec("vst3", &info.path, &info.cid, true, 512)).unwrap()
    else {
        panic!("an instrument was asked for")
    };
    let mut beat = 0.0;
    let mut heard = 0f32;
    for round in 0..6 {
        for (k, &n) in SIZES.iter().enumerate() {
            let key = 48 + (round * 7 + k) as u8 % 36;
            let events = [
                InstEvent { offset: 0, msg: InstMsg::NoteOn { key, vel: 0.8, id: k as i32, tuning: 0.0 } },
                InstEvent {
                    offset: (n / 2) as u32,
                    msg: InstMsg::NoteOff { key: 48 + ((round * 7 + k + 35) % 36) as u8, id: k as i32 - 1 },
                },
            ];
            let ev = if n > 1 { &events[..] } else { &events[..1] };
            let (mut l1, mut r1) = (vec![0f32; n], vec![0f32; n]);
            let (mut l2, mut r2) = (vec![1f32; n], vec![1f32; n]);
            local.process(ev, &mut l1, &mut r1, &ctx(beat));
            remote.process(ev, &mut l2, &mut r2, &ctx(beat));
            assert_eq!(l1, l2, "left differs at round {round}, block {k} ({n} frames)");
            assert_eq!(r1, r2, "right differs at round {round}, block {k} ({n} frames)");
            heard = l1.iter().fold(heard, |m, v| m.max(v.abs()));
            beat += n as f64 / 48_000.0 * 2.0;
        }
    }
    assert!(heard > 1e-3, "the comparison compared sound, not silence ({heard})");
    assert_eq!(host.failure(), None);
    assert!(!host.state().unwrap().is_empty(), "its state comes back from the other process");
}

#[cfg(target_os = "linux")]
#[test]
fn an_lv2_effect_sounds_the_same_in_its_own_process() {
    const AMP: &str = "http://plugin.org.uk/swh-plugins/amp";
    let required = std::env::var_os("WAVE_REQUIRE_LV2").is_some_and(|v| v == "1");
    let (mut local, lh) = match wave_lv2::instantiate(AMP, None, 48_000.0, 512) {
        Ok(x) => x,
        Err(e) => {
            assert!(!required, "WAVE_REQUIRE_LV2=1 but {AMP} does not load: {e}");
            eprintln!("skipping: {AMP} not available ({e})");
            return;
        }
    };
    let (host, IsolatedAudio::Effect(mut remote)) = Host::open(&spawn(), spec("lv2", "", AMP, false, 512)).unwrap() else {
        panic!("an effect was asked for")
    };
    // the same gain through each side's own control path
    let gain = lh.params().into_iter().find(|p| p.name.to_lowercase().contains("gain")).expect("a gain control");
    let v = (-6.0 - gain.min) / (gain.max - gain.min);
    lh.set_param(gain.id, v).unwrap();
    host.set_param(gain.id, v).unwrap();
    let params = host.params().unwrap();
    assert!(params.as_array().is_some_and(|a| a.iter().any(|p| p["id"] == gain.id)), "{params}");
    let mut t = 0usize;
    for &n in SIZES.iter().cycle().take(40) {
        let x: Vec<f32> = (0..n).map(|i| ((t + i) as f32 * 0.031).sin() * 0.5).collect();
        let (mut l1, mut r1) = (x.clone(), x.clone());
        let (mut l2, mut r2) = (x.clone(), x.clone());
        wave_engine::Processor::process(&mut *local, &mut l1, &mut r1, &ctx(0.0));
        wave_engine::Processor::process(&mut remote, &mut l2, &mut r2, &ctx(0.0));
        assert_eq!(l1, l2, "at {n} frames");
        assert_eq!(r1, r2, "at {n} frames");
        t += n;
    }
    assert_eq!(lh.get_state().unwrap(), host.state().unwrap(), "the same settings, the same state");
}
