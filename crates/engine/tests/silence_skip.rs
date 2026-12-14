//! Silence skipping of effect chains must not be audible: renders with skipping on and off
//! agree to better than -120 dB, also across a long gap that parks every chain.

use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::*;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// A demo project whose inserts carry the built-in effects that have audible tails.
fn tail_heavy() -> Project {
    let mut p = Project::sketch();
    let bpm = p.bpm;
    let mut next = 9000;
    // The sketch plays three inserts. One more exercises a loaded chain with no input.
    for (k, ins) in p.inserts.iter_mut().enumerate().skip(1).take(4) {
        if k <= 2 {
            // the pitch/voice/noise effects (and the rider) idle after a second of silence by
            // themselves. The rider rides wherever it sits in a vocal chain: here it sees the
            // clips directly, so its gain does not scale the float-level residue differences
            // the tails further down leave (-130 dB; amplified, they would exceed the limit)
            for kind in [FxKind::Denoise, FxKind::Tune, FxKind::Voice, FxKind::Rider] {
                next += 1;
                let mut fx = new_fx(next, kind, bpm);
                if kind == FxKind::Rider {
                    // short look-ahead: the wake-up test listens for sound within ~1 s
                    fx.params.insert("look".into(), 0.0);
                }
                ins.fx.push(fx);
            }
        }
        for kind in [FxKind::Eq, FxKind::Comp, FxKind::Sat, FxKind::Delay, FxKind::Reverb, FxKind::Deess, FxKind::Fet, FxKind::Limit] {
            next += 1;
            let mut fx = new_fx(next, kind, bpm);
            if kind == FxKind::Reverb || kind == FxKind::Delay {
                fx.mix = 0.5;
            }
            ins.fx.push(fx);
        }
    }
    p
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0f32, |m, (x, y)| {
        assert!(x.is_finite() && y.is_finite(), "non-finite sample: {x} vs {y}");
        m.max((x - y).abs())
    })
}

#[test]
fn skipping_preserves_the_tail_and_parallel_render_is_bit_identical() {
    let e = Engine::new(tail_heavy(), Arc::new(NoPlugins));
    // 8 beats of music, then 40 s of ringing and silence: tails, parking, long silence
    e.set_render_workers(6);
    let on = e.render(0.0, 8.0, 40.0, 48000).unwrap();
    // The first three seconds of that tail also serve as the parallel reference.
    e.set_render_workers(1);
    let serial = e.render(0.0, 8.0, 3.0, 48000).unwrap();
    assert_eq!(on.len() - serial.len(), 37 * 48000 * 2);
    assert!(serial.iter().zip(&on).all(|(a, b)| a.to_bits() == b.to_bits()), "worker threads changed the render");
    e.set_render_workers(6);
    e.set_silence_skip(false);
    let off = e.render(0.0, 8.0, 40.0, 48000).unwrap();
    let d = max_diff(&on, &off);
    assert!(rms(&off[..96000]) > 0.01, "the project must make sound");
    assert!(d < 1e-6, "skipping changed the render by {d} (> -120 dB)");
}

#[test]
fn skipping_wakes_up_on_new_signal() {
    // music, a long gap that parks every chain, then music again: the second burst must match
    let mut p = tail_heavy();
    const SR: u32 = 24000;
    let shift = 200.0; // beats
    for c in p.clips.clone() {
        let mut c = c;
        c.id += 100_000;
        c.start += shift;
        p.clips.push(c);
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    let to = shift + 8.0;
    let on = e.render(0.0, to, 2.0, SR).unwrap();
    e.set_silence_skip(false);
    let off = e.render(0.0, to, 2.0, SR).unwrap();
    let d = max_diff(&on, &off);
    if d >= 1e-6 {
        let peak = on.iter().zip(&off).position(|(a, b)| (a - b).abs() == d).unwrap() / 2;
        // Only on failure, narrow the divergence to a section of the chain on this platform.
        for last in [FxKind::Rider, FxKind::Sat, FxKind::Delay, FxKind::Reverb, FxKind::Deess, FxKind::Fet] {
            let mut probe = e.project();
            for ins in probe.inserts.iter_mut().skip(1).take(4) {
                let keep = ins.fx.iter().position(|fx| fx.kind == last).map_or(0, |i| i + 1);
                ins.fx.truncate(keep);
            }
            let engine = Engine::new(probe, Arc::new(NoPlugins));
            let a = engine.render(0.0, to, 2.0, SR).unwrap();
            engine.set_silence_skip(false);
            let b = engine.render(0.0, to, 2.0, SR).unwrap();
            eprintln!("through {last:?}: {}", max_diff(&a, &b));
        }
        panic!("skipping changed the render by {d} at sample {peak}");
    }
    assert!(rms(&off[off.len() - 2 * SR as usize..]) > 1e-4, "the second burst must sound");
}

#[test]
fn silent_inserts_are_parked_and_wake_up_live() {
    let e = Engine::new(tail_heavy(), Arc::new(NoPlugins));
    let mut rt = e.create_rt(48000.0, 512);
    let (mut l, mut r) = (vec![0f32; 512], vec![0f32; 512]);
    // nothing plays: after the longest tail every insert (master included) is parked
    let inserts = e.project().inserts.len();
    for _ in 0..(48000 * 60 / 512) {
        rt.process(&mut l, &mut r, None);
        if rt.parked_inserts() == inserts {
            break;
        }
    }
    assert_eq!(rt.parked_inserts(), inserts);
    e.play(0.0);
    let mut energy = 0f32;
    for _ in 0..100 {
        rt.process(&mut l, &mut r, None);
        energy += rms(&l);
    }
    assert!(energy > 0.5, "nothing playing after waking up ({energy})");
    assert!(rt.parked_inserts() < e.project().inserts.len());
}

/// Inserts with no effects at all, only their strip EQ and filters (which ring on after the
/// input stops, most of all a steep low high-pass).
fn eq_only() -> Project {
    let mut p = Project::sketch();
    for ins in p.inserts.iter_mut() {
        ins.fx.clear();
        ins.eq = StripEq { lo: 9.0, lo_f: 60.0, hp: 45.0, lp: 6000.0, slope: FilterSlope::Hard, ..StripEq::default() };
    }
    p
}

#[test]
fn skipping_keeps_the_strip_eq_tail_and_wakes_it_clean() {
    // music, a gap that parks every chain, then music again: the EQ's ring-down after the
    // first burst and its start on the second must match a render that never skips
    let mut p = eq_only();
    let shift = 64.0; // beats
    for c in p.clips.clone() {
        let mut c = c;
        c.id += 100_000;
        c.start += shift;
        p.clips.push(c);
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    let to = shift + 8.0;
    let on = e.render(0.0, to, 2.0, 48000).unwrap();
    e.set_silence_skip(false);
    let off = e.render(0.0, to, 2.0, 48000).unwrap();
    assert!(rms(&off[..96000]) > 0.01, "the project must make sound");
    let d = max_diff(&on, &off);
    assert!(d < 1e-6, "skipping changed the render by {d} (> -120 dB)");
}
