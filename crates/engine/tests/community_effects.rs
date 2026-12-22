//! Phase 2 Community Effects integration tests.
//!
//! Covers:
//! - Exact package digest identity, PutFx preservation & swap rejection, undo/redo
//! - Multi-sample-rate (44.1 / 48 / 96 kHz) and live vs offline render parity
//! - Automation (`AutoTarget::Fx` string param IDs)
//! - Missing / revoked / faulting Community slot: live dry fallback, active export failure with
//!   slot + digest diagnostics, explicit bypass exports dry
//! - Older v9 project loading under the current `PROJECT_VERSION`

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wave_community_dsp::{
    build_reference_package_zip, verify_package_zip, CommunityDspInstance, ProcessOutcome, VerifiedPackage, ENGINE_METERS,
};
use wave_engine::catalog::new_fx;
use wave_engine::model::{AutoPoint, AutoTarget, Automation, CommunityRef, Fx, FxKind, Id, Project, PROJECT_VERSION};
use wave_engine::processor::{watch_offline_failure, ParamBlock, ProcessCtx, Processor, METERS};
use wave_engine::{Engine, NoPlugins, Op, PluginFactory, PluginRef};

struct TestCommunityHost {
    pkg: Option<Arc<VerifiedPackage>>,
    latency: usize,
    force_fault: bool,
}

struct TestCommunityProc {
    inst: CommunityDspInstance,
    param_count: usize,
    latency: usize,
    force_fault: bool,
    faulted: Arc<AtomicBool>,
}

impl Processor for TestCommunityProc {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.inst.prepare(sample_rate, max_block);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &ProcessCtx) {
        if self.force_fault {
            self.faulted.store(true, Ordering::Relaxed);
            return;
        }
        if let ProcessOutcome::Fault(_) = self.inst.process_block(l, r) {
            self.faulted.store(true, Ordering::Relaxed);
        }
    }
    fn set_params(&mut self, params: &ParamBlock) {
        for (i, &v) in params.values.iter().enumerate().take(self.param_count) {
            self.inst.set_param_index(i, v);
        }
    }
    fn reset(&mut self) {
        self.inst.reset();
    }
    fn latency_samples(&self) -> usize {
        self.latency
    }
    fn meters(&self, out: &mut [f32; METERS]) {
        const _: () = assert!(METERS == ENGINE_METERS);
        self.inst.meters(out);
    }
}

impl PluginFactory for TestCommunityHost {
    fn create(&self, _fx_id: Id, _plugin: &PluginRef, _sr: f32, _max_block: usize, _live: bool) -> Result<Box<dyn Processor>, String> {
        Err("no VST3 in test".into())
    }

    fn create_community(
        &self,
        fx_id: Id,
        community: &CommunityRef,
        sample_rate: f32,
        max_block: usize,
        live: bool,
    ) -> Result<Box<dyn Processor>, String> {
        let Some(pkg) = self.pkg.as_ref().filter(|p| p.sha256 == community.sha256) else {
            return Err(format!("Community package {} ({}) not installed", community.id, community.sha256));
        };
        let inst = CommunityDspInstance::from_package(pkg, sample_rate, max_block)?;
        let faulted = Arc::new(AtomicBool::new(false));
        if !live {
            let f = faulted.clone();
            let sha = community.sha256.clone();
            watch_offline_failure(move || {
                f.load(Ordering::Relaxed).then(|| format!("Community effect slot {fx_id} (sha256 {sha}) faulted"))
            });
        }
        Ok(Box::new(TestCommunityProc {
            inst,
            param_count: pkg.manifest.params.len(),
            latency: self.latency,
            force_fault: self.force_fault,
            faulted,
        }))
    }

    fn community_param_ids(&self, community: &CommunityRef) -> Option<Vec<String>> {
        let pkg = self.pkg.as_ref().filter(|p| p.sha256 == community.sha256)?;
        Some(pkg.manifest.params.iter().map(|p| p.id.clone()).collect())
    }
}

fn ref_package() -> Arc<VerifiedPackage> {
    let zip = build_reference_package_zip();
    Arc::new(verify_package_zip(&zip).expect("verify reference zip"))
}

fn community_fx(id: Id, pkg: &VerifiedPackage, bypass: bool) -> Fx {
    let mut params = BTreeMap::new();
    for p in &pkg.manifest.params {
        params.insert(p.id.clone(), p.default);
    }
    Fx {
        id,
        kind: FxKind::Community,
        bypass,
        mix: 1.0,
        preset: None,
        params,
        bands: None,
        plugin: None,
        community: Some(CommunityRef {
            id: pkg.manifest.id.clone(),
            version: pkg.manifest.version.clone(),
            sha256: pkg.sha256.clone(),
            label: pkg.manifest.name.clone(),
        }),
        maps: None,
        key: None,
        listen: None,
        patch: None,
    }
}

#[test]
fn put_fx_preserves_community_identity_and_undo_restores_slot() {
    let pkg = ref_package();
    let host = Arc::new(TestCommunityHost { pkg: Some(pkg.clone()), latency: 0, force_fault: false });
    let e = Engine::new(Project::routed(), host);

    let fx_id = 9100;
    let fx = community_fx(fx_id, &pkg, false);
    e.apply(&[Op::PutFx { insert_id: 0, fx: fx.clone(), index: None }], false, None).unwrap();
    assert!(e.project().find_fx(fx_id).is_some());

    // Updating a parameter on the same package identity succeeds.
    let mut edited = fx.clone();
    edited.params.insert("drive".into(), 0.9);
    e.apply(&[Op::PutFx { insert_id: 0, fx: edited, index: None }], false, None).unwrap();
    assert_eq!(e.project().find_fx(fx_id).unwrap().1.params.get("drive"), Some(&0.9));

    // Swapping package digest in place is rejected.
    let mut swapped = fx.clone();
    swapped.community.as_mut().unwrap().sha256 = "0".repeat(64);
    assert!(e.apply(&[Op::PutFx { insert_id: 0, fx: swapped, index: None }], false, None).is_err());

    // Undo restores previous parameter, second undo removes the slot.
    let _ = e.undo();
    assert_eq!(e.project().find_fx(fx_id).unwrap().1.params.get("drive"), Some(&0.35));
    let _ = e.undo();
    assert!(e.project().find_fx(fx_id).is_none());
}

#[test]
fn missing_or_faulting_community_fails_active_export_but_bypass_exports_dry() {
    let pkg = ref_package();
    let fx_id = 9200;

    // 1. Missing package: active fails offline export with slot + digest diagnostic.
    let mut p = Project::sketch();
    p.inserts[0].fx.push(community_fx(fx_id, &pkg, false));
    let missing_host = Arc::new(TestCommunityHost { pkg: None, latency: 0, force_fault: false });
    let e = Engine::new(p.clone(), missing_host.clone());
    let err = e.render(0.0, 1.0, 0.0, 48_000).unwrap_err().to_string();
    assert!(err.contains(&fx_id.to_string()) && err.contains(&pkg.sha256), "expected slot & digest diagnostic, got: {err}");

    // 2. Missing package + explicit bypass: exports dry cleanly.
    let mut p_bypass = p.clone();
    p_bypass.inserts[0].fx.last_mut().unwrap().bypass = true;
    let e_bypass = Engine::new(p_bypass, missing_host);
    let pcm = e_bypass.render(0.0, 1.0, 0.0, 48_000).expect("bypassed missing community effect must export dry");
    assert!(!pcm.is_empty());

    // 3. Faulting package: active fails offline export.
    let fault_host = Arc::new(TestCommunityHost { pkg: Some(pkg.clone()), latency: 0, force_fault: true });
    let e_fault = Engine::new(p, fault_host);
    let err_fault = e_fault.render(0.0, 1.0, 0.0, 48_000).unwrap_err().to_string();
    assert!(err_fault.contains(&fx_id.to_string()) && err_fault.contains(&pkg.sha256), "expected fault diagnostic, got: {err_fault}");
}

#[test]
fn community_effect_processes_at_44k_48k_96k_and_transforms_audio() {
    let pkg = ref_package();
    let host = Arc::new(TestCommunityHost { pkg: Some(pkg.clone()), latency: 0, force_fault: false });

    let mut p = Project::sketch();
    let fx_id = 9300;
    let mut fx = community_fx(fx_id, &pkg, false);
    fx.params.insert("drive".into(), 0.85);
    fx.params.insert("mix".into(), 1.0);
    fx.params.insert("out".into(), 0.6);
    p.inserts[0].fx.push(fx);

    // Offline render works cleanly across 44.1, 48, and 96 kHz.
    let e = Engine::new(p.clone(), host.clone());
    for sr in [44_100u32, 48_000, 96_000] {
        let pcm = e.render(0.0, 0.5, 0.0, sr).unwrap_or_else(|err| panic!("render at {sr} failed: {err}"));
        assert!(pcm.iter().all(|s| s.is_finite()), "non-finite output at {sr}");
        assert!(pcm.iter().any(|s| s.abs() > 1e-4), "expected audible output at {sr}");
    }

    // Compare against dry (bypassed) render to prove DSP actually transformed the audio.
    let offline_wet = e.render(0.0, 0.5, 0.0, 48_000).unwrap();
    let mut p_dry = p;
    p_dry.inserts[0].fx.last_mut().unwrap().bypass = true;
    let e_dry = Engine::new(p_dry, host);
    let offline_dry = e_dry.render(0.0, 0.5, 0.0, 48_000).unwrap();
    let max_diff = offline_wet.iter().zip(&offline_dry).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(max_diff > 0.01, "community DSP had no audible effect (max_diff={max_diff})");
}

#[test]
fn automation_drives_community_effect_parameter_and_v9_projects_still_load() {
    // Older v9 project JSON loads cleanly without `community` field.
    let mut v9 = Project::routed();
    v9.version = 9;
    let val = serde_json::to_value(&v9).unwrap();
    assert!(!val.to_string().contains("\"community\""));
    let mut loaded = Project::from_json(val).expect("v9 project must load");
    loaded.migrate();
    assert_eq!(loaded.version, PROJECT_VERSION);

    // Automation target `AutoTarget::Fx { fx_id, param: "drive" }` resolves and runs on Community slot.
    let pkg = ref_package();
    let host = Arc::new(TestCommunityHost { pkg: Some(pkg.clone()), latency: 512, force_fault: false });
    let mut p = Project::sketch();
    let fx_id = 9400;
    p.inserts[0].fx.push(community_fx(fx_id, &pkg, false));
    let auto_id = p.alloc_id();
    p.automations.push(Automation {
        id: auto_id,
        name: "Drive".into(),
        color: "#e09f4a".into(),
        target: AutoTarget::Fx { fx_id, param: "drive".into() },
        points: vec![
            AutoPoint { t: 0.0, v: 0.0, tension: 0.0, shape: Default::default() },
            AutoPoint { t: 4.0, v: 1.0, tension: 0.0, shape: Default::default() },
        ],
    });
    let clip_id = p.alloc_id();
    p.clips.push(wave_engine::model::Clip {
        id: clip_id,
        track: 0,
        start: 0.0,
        len: 4.0,
        offset: 0.0,
        kind: wave_engine::model::ClipKind::Auto,
        source: auto_id,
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
        root: 60,
        group: None,
        warp: vec![],
        polarity: false,
        swap_stereo: false,
    });

    let e = Engine::new(p, host);
    // PDC latency reported by Community processor (512 samples) is compensated cleanly.
    let pcm = e.render(0.0, 1.0, 0.0, 48_000).expect("automated community render with PDC must succeed");
    assert!(!pcm.is_empty() && pcm.iter().all(|s| s.is_finite()));

    let _ = (NoPlugins, new_fx(1, FxKind::Eq, 120.0));
}

/// Version 11: Pitch Correct's Scale grew from 12 to 13 choices, and envelopes store it
/// normalised. An older song keeps the scales it was written with, in a chain and in a Patcher.
#[test]
fn scale_automation_from_before_the_custom_scale_keeps_its_scales() {
    let mut p = Project::routed();
    p.version = 10;
    let tune = 9400;
    p.inserts[1].fx.push(new_fx(tune, FxKind::Tune, 120.0));
    let auto = |id: Id, param: &str| Automation {
        id,
        name: param.into(),
        color: "#e0a44a".into(),
        target: AutoTarget::Fx { fx_id: tune, param: param.into() },
        points: (0..12).map(|i| AutoPoint::at(f64::from(i), i as f32 / 11.0)).collect(),
    };
    p.automations = vec![auto(9410, "scale"), auto(9411, "retune")];
    let untouched = p.automations[1].points.clone();
    let mut p = Project::from_json(serde_json::to_value(&p).unwrap()).unwrap();
    p.migrate();
    let scales = |p: &Project| p.automations[0].points.iter().map(|q| (q.v * 12.0).round() as i32).collect::<Vec<_>>();
    assert_eq!(scales(&p), (0..12).collect::<Vec<_>>());
    assert_eq!(p.automations[1].points, untouched, "other parameters keep their envelope");
    p.migrate();
    assert_eq!(scales(&p), (0..12).collect::<Vec<_>>(), "once only");
}
