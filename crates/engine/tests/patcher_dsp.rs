//! The Patcher's graph processed by the mixer (#679, graph processing): a one-module patch
//! renders exactly like the same effect in the slot, a split is the sum of its branches lined
//! up at both rates, and silence skipping cannot be heard on a patch with long tails.

use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::{Engine, NoPlugins};

const PATCHER: Id = 9000;

fn m(id: Id) -> PatchEnd {
    PatchEnd::Module { id }
}

fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
    Cable { id, from, to, gain: 1.0, mute: false }
}

/// The sketch with only its Bass insert heard (soloed), and nothing on the master: the mix is
/// that insert's output alone, so renders can be added.
fn solo_bass() -> (Project, usize) {
    let mut p = Project::sketch();
    p.inserts[0].fx.clear();
    let k = p.inserts.iter().position(|m| m.name == "Bass").unwrap();
    p.inserts[k].solo = true;
    p.inserts[k].fx.clear();
    p.next_id = p.next_id.max(PATCHER + 100);
    (p, k)
}

fn patcher(modules: Vec<Fx>, cables: Vec<Cable>, bpm: f64) -> Fx {
    let mut f = new_fx(PATCHER, FxKind::Patcher, bpm);
    f.patch =
        Some(Patch { modules: modules.into_iter().map(|fx| PatchModule { fx, label: String::new(), x: 0.0, y: 0.0 }).collect(), cables });
    f
}

fn render(p: Project, sr: u32) -> Vec<f32> {
    Engine::new(p, Arc::new(NoPlugins)).render(0.0, 8.0, 1.0, sr).unwrap()
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs()))
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

#[test]
fn a_one_module_patch_renders_exactly_like_the_effect_in_the_slot() {
    let (base, k) = solo_bass();
    let bpm = base.bpm;
    for kind in [FxKind::Limit, FxKind::Delay, FxKind::Reverb, FxKind::Comp, FxKind::Eq, FxKind::Sat] {
        let mut fx = new_fx(PATCHER + 1, kind, bpm);
        if matches!(kind, FxKind::Delay | FxKind::Reverb) {
            fx.mix = 0.5;
        }
        let mut slot = base.clone();
        slot.inserts[k].fx.push(fx.clone());
        let mut patched = base.clone();
        patched.inserts[k].fx.push(patcher(
            vec![fx],
            vec![cable(PATCHER + 2, PatchEnd::Input, m(PATCHER + 1)), cable(PATCHER + 3, m(PATCHER + 1), PatchEnd::Output)],
            bpm,
        ));
        let (a, b) = (render(slot, 48000), render(patched, 48000));
        assert!(peak(&a) > 0.01, "{kind:?}: the insert must make sound");
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()), "{kind:?}: the patch changed the sound by {}", max_diff(&a, &b));
    }
}

/// From → Limiter (look-ahead) → To and From → To: the direct branch waits for the limiter.
fn split(base: &Project, k: usize) -> Project {
    let mut p = base.clone();
    let lim = new_fx(PATCHER + 1, FxKind::Limit, p.bpm);
    p.inserts[k].fx.push(patcher(
        vec![lim],
        vec![
            cable(PATCHER + 2, PatchEnd::Input, m(PATCHER + 1)),
            cable(PATCHER + 3, m(PATCHER + 1), PatchEnd::Output),
            cable(PATCHER + 4, PatchEnd::Input, PatchEnd::Output),
        ],
        base.bpm,
    ));
    p
}

#[test]
fn a_split_is_the_sum_of_its_branches_lined_up_in_export_at_both_rates() {
    let (base, k) = solo_bass();
    for sr in [44100, 48000] {
        let mut lim_only = base.clone();
        lim_only.inserts[k].fx.push(new_fx(PATCHER + 1, FxKind::Limit, base.bpm));
        let (a, dry, both) = (render(lim_only, sr), render(base.clone(), sr), render(split(&base, k), sr));
        assert!(peak(&dry) > 0.01);
        let sum: Vec<f32> = a.iter().zip(&dry).map(|(x, y)| x + y).collect();
        let d = max_diff(&both, &sum);
        assert!(d < 1e-5, "{sr} Hz: the branches are not lined up (off by {d})");
        // misaligned by even one sample, the sum would differ by far more
        let shifted: Vec<f32> = std::iter::repeat_n(0.0, 2).chain(dry.iter().copied()).take(dry.len()).collect();
        let off: Vec<f32> = a.iter().zip(&shifted).map(|(x, y)| x + y).collect();
        assert!(max_diff(&both, &off) > 100.0 * d.max(1e-7), "{sr} Hz: the check must see a one-sample slip");
    }
}

#[test]
fn a_cable_level_and_mute_change_the_branch_they_carry() {
    let (base, k) = solo_bass();
    let mut half = split(&base, k);
    let g = half.inserts[k].fx[0].patch.as_mut().unwrap();
    g.cables[2].gain = 0.5;
    let mut muted = split(&base, k);
    muted.inserts[k].fx[0].patch.as_mut().unwrap().cables[2].mute = true;
    let mut lim_only = base.clone();
    lim_only.inserts[k].fx.push(new_fx(PATCHER + 1, FxKind::Limit, base.bpm));
    let (a, dry) = (render(lim_only, 48000), render(base.clone(), 48000));
    let want: Vec<f32> = a.iter().zip(&dry).map(|(x, y)| x + 0.5 * y).collect();
    assert!(max_diff(&render(half, 48000), &want) < 1e-5);
    assert!(max_diff(&render(muted, 48000), &a) < 1e-5, "a muted cable carries nothing");
}

#[test]
fn skipping_silence_cannot_be_heard_on_a_patch_with_long_tails() {
    let (mut p, k) = solo_bass();
    let bpm = p.bpm;
    let mut verb = new_fx(PATCHER + 1, FxKind::Reverb, bpm);
    verb.mix = 0.5;
    let mut echo = new_fx(PATCHER + 2, FxKind::Delay, bpm);
    echo.mix = 0.5;
    let lim = new_fx(PATCHER + 3, FxKind::Limit, bpm);
    p.inserts[k].fx.push(patcher(
        vec![verb, echo, lim],
        vec![
            cable(PATCHER + 4, PatchEnd::Input, m(PATCHER + 1)),
            cable(PATCHER + 5, m(PATCHER + 1), m(PATCHER + 2)),
            cable(PATCHER + 6, m(PATCHER + 2), PatchEnd::Output),
            cable(PATCHER + 7, PatchEnd::Input, m(PATCHER + 3)),
            cable(PATCHER + 8, m(PATCHER + 3), PatchEnd::Output),
        ],
        bpm,
    ));
    let e = Engine::new(p, Arc::new(NoPlugins));
    // 8 beats of music, then 30 s of ringing and silence: the patch parks, then stays parked
    let on = e.render(0.0, 8.0, 30.0, 48000).unwrap();
    e.set_silence_skip(false);
    let off = e.render(0.0, 8.0, 30.0, 48000).unwrap();
    assert!(peak(&off[off.len() / 4..off.len() / 2]) > 0.0, "the tail rings into the gap");
    let d = max_diff(&on, &off);
    assert!(d < 1e-6, "skipping changed the render by {d} (> -120 dB)");
}
