//! Mix assistant (`wave_engine::masking`): the masking detector and its fix, an ordinary EQ whose
//! dynamic band is keyed from the protected insert through the standard sidechain (`Fx::key`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::masking::{fix_fx, Collision, Detector};
use wave_engine::model::*;
use wave_engine::{Engine, NoPlugins, Op, ProcessCtx, Processor};

const SR: f32 = 48000.0;

fn engine(p: Project) -> Arc<Engine> {
    Engine::new(p, Arc::new(NoPlugins))
}

fn scan(e: &Engine, from: f64, to: f64) -> Vec<Collision> {
    e.masking_scan(from, to, &AtomicBool::new(false)).unwrap()
}

fn insert_id(p: &Project, name: &str) -> Id {
    p.inserts.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("no insert {name}")).id
}

/// The empty project: inserts 1 and 2 at indices 1 and 2, more after them.
fn two_inserts() -> Project {
    let p = Project::empty();
    assert_eq!((p.inserts[1].id, p.inserts[2].id), (1, 2));
    p
}

// ---- deterministic test signals (120 BPM: a kick every 0.5 s)

const BEAT: usize = SR as usize / 2;

/// An 808-style kick: a sine sweeping 90 ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢ 48 Hz in 40 ms, decaying with a 120 ms time constant,
/// on every beat. Frame `i` of the song.
fn kick(i: usize) -> f32 {
    let t = (i % BEAT) as f32 / SR;
    // phase of the exponential sweep f(t) = 48 + 42ÃƒÆ’Ã¢â‚¬Å¡Ãƒâ€šÃ‚Â·e^(ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢t/0.01)
    let ph = std::f32::consts::TAU * (48.0 * t + 42.0 * 0.01 * (1.0 - (-t / 0.01).exp()));
    0.8 * ph.sin() * (-t / 0.12).exp()
}

/// A held 808 bass: 50 Hz, steady, a little under the kick's peak.
fn bass(i: usize) -> f32 {
    0.3 * (std::f32::consts::TAU * 50.0 * i as f32 / SR).sin()
}

/// A hi-hat stand-in: an 8 kHz tone burst on the off-beats, nowhere near the bass.
fn hat(i: usize) -> f32 {
    let t = ((i + BEAT / 2) % BEAT) as f32 / SR;
    0.3 * (std::f32::consts::TAU * 8000.0 * i as f32 / SR).sin() * (-t / 0.03).exp()
}

/// Feeds `seconds` of three lanes (1 = kick, 2 = bass, 3 = hat) to a detector configured for `p`.
fn listen(p: &Project, seconds: f32) -> Detector {
    listen_to(p, seconds, &[(1, kick), (2, bass), (3, hat)])
}

/// A played bass line: eighth notes (0.25 s) stepping 41 → 49 → 55 → 49 Hz, each held for most of
/// its length with a short release, at about the kick's level.
fn bass_line(i: usize) -> f32 {
    let note = i / (BEAT / 2);
    let t = (i % (BEAT / 2)) as f32 / SR;
    let f = [41.2, 49.0, 55.0, 49.0][note % 4];
    let env = if t < 0.2 { 1.0 } else { (-(t - 0.2) / 0.02).exp() };
    0.5 * env * (std::f32::consts::TAU * f * i as f32 / SR).sin()
}

/// A long wobble-bass sample: 49 Hz held for the whole bar, its level pumped by a quarter-note LFO
/// (a sound that moves a lot, yet never stops).
fn wobble(i: usize) -> f32 {
    let t = i as f32 / SR;
    let lfo = 0.55 + 0.45 * (std::f32::consts::TAU * 2.0 * t).cos();
    0.6 * lfo * (std::f32::consts::TAU * 49.0 * t).sin()
}

/// A one-shot kick sample: the kick, cut off where the sample ends (250 ms), silent until the next hit.
fn kick_sample(i: usize) -> f32 {
    if i % BEAT < SR as usize / 4 {
        kick(i)
    } else {
        0.0
    }
}

/// A test signal: frame `i` of the song.
type Signal = fn(usize) -> f32;

/// Feeds `seconds` of the given lanes to a detector configured for `p`; other lanes hear silence.
fn listen_to(p: &Project, seconds: f32, lanes: &[(usize, Signal)]) -> Detector {
    let mut d = Detector::new(SR);
    d.configure(p);
    let n = (seconds * SR) as usize;
    let block = 512;
    let mut buf = vec![0f32; block];
    for at in (0..n).step_by(block) {
        for lane in 1..p.inserts.len() {
            let f = lanes.iter().find(|(l, _)| *l == lane).map(|&(_, f)| f);
            for (j, x) in buf.iter_mut().enumerate() {
                *x = f.map_or(0.0, |f| f(at + j));
            }
            d.push(lane, &buf);
        }
    }
    d
}

#[test]
fn a_held_808_under_a_kick_is_reported_after_a_few_seconds_and_the_808_gives_way() {
    let p = two_inserts();
    // 2 s: still warming up, nothing yet (one loud bar is not a problem)
    assert!(listen(&p, 2.0).collisions().is_empty());
    let found = listen(&p, 8.0).collisions();
    let c = found.iter().find(|c| [c.masker, c.protect] == [2, 1]).unwrap_or_else(|| panic!("808 over kick: {found:?}"));
    assert!(c.lo >= 25.0 && c.hi <= 120.0 && c.lo < 50.0 && c.hi > 50.0, "the sub range, got {}..{} Hz", c.lo, c.hi);
    assert!(c.overlap > 0.4, "most of the time: {}", c.overlap);
    // the hat shares nothing with either
    assert!(!found.iter().any(|c| c.masker == 3 || c.protect == 3), "{found:?}");
    assert!(!found.iter().any(|c| [c.masker, c.protect] == [1, 2]), "never both directions");
}

#[test]
fn the_longer_sound_gives_way_whatever_the_insert_order() {
    // a kick added after the bass (bass on insert 1, kick on 2), held or played: the bass ducks
    let cases: [(&str, Signal, Signal); 6] = [
        ("held 808", bass, kick),
        ("bass line", bass_line, kick),
        ("held 808, kick sample", bass, kick_sample),
        ("bass line, kick sample", bass_line, kick_sample),
        ("wobble bass", wobble, kick),
        ("wobble bass, kick sample", wobble, kick_sample),
    ];
    for (name, b, kick) in cases {
        let found = listen_to(&two_inserts(), 8.0, &[(1, b), (2, kick)]).collisions();
        assert!(found.iter().any(|c| (c.masker, c.protect) == (1, 2)), "{name}: the bass makes room for the kick: {found:?}");
        assert!(!found.iter().any(|c| (c.masker, c.protect) == (2, 1)), "{name}: never the kick for the bass: {found:?}");
        let found = listen_to(&two_inserts(), 8.0, &[(1, kick), (2, b)]).collisions();
        assert!(found.iter().any(|c| (c.masker, c.protect) == (2, 1)), "{name}, kick first: {found:?}");
    }
}

/// A project with two library samplers on inserts 1 and 2 (`first` added first), 8 bars of
/// `first_notes` and `second_notes` patterns ((step, length, key); key 0 plays the sample as is).
fn two_samples(first: &str, first_notes: &[(f32, f32, u8)], second: &str, second_notes: &[(f32, f32, u8)]) -> Project {
    let mut p = Project::empty();
    let a = p.factory_channel(first).unwrap();
    let b = p.factory_channel(second).unwrap();
    for c in p.channels.iter_mut() {
        c.insert = if c.id == a {
            Some(1)
        } else if c.id == b {
            Some(2)
        } else {
            c.insert
        };
    }
    let pat = |id: Id, ch: Id, notes: &[(f32, f32, u8)]| Pattern {
        id,
        name: format!("P{id}"),
        color: "#888".into(),
        len: 4.0,
        min_len: 4.0,
        bar: 4.0,
        notes: notes.iter().map(|&(s, l, k)| Note::new(ch, s, l, (k > 0).then_some(k))).collect(),
        swing: 0.0,
        channel_loops: Default::default(),
        channel_rates: Default::default(),
        channel_loop_modes: Default::default(),
    };
    p.patterns = vec![pat(1, a, first_notes), pat(2, b, second_notes)];
    let mut clips = p.clips.clone();
    clips.clear();
    for (track, source) in [(0u32, 1u64), (1, 2)] {
        for bar in 0..8u64 {
            clips.push(Clip {
                id: 100 + source * 10 + bar,
                track,
                start: bar as f64 * 4.0,
                len: 4.0,
                offset: 0.0,
                kind: ClipKind::Pat,
                source,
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
                root: CLIP_ROOT,
                warp: Vec::new(),
                polarity: false,
                swap_stereo: false,
                group: None,
            });
        }
    }
    p.clips = clips;
    p
}

#[test]
fn library_808s_make_room_for_the_kick_added_after_them() {
    // four on the floor, and an 808 held for the bar or played as a line (16th steps)
    let four: &[(f32, f32, u8)] = &[(0.0, 1.0, 0), (4.0, 1.0, 0), (8.0, 1.0, 0), (12.0, 1.0, 0)];
    let held: &[(f32, f32, u8)] = &[(0.0, 16.0, 33)];
    let line: &[(f32, f32, u8)] = &[(0.0, 6.0, 33), (6.0, 2.0, 36), (8.0, 4.0, 31), (12.0, 4.0, 33)];
    // pairs the old "steadier sound gives way" rule got backwards (it ducked the kick)
    for (bass, kick, notes) in [
        ("bass-808.flac", "kick-808.flac", held),
        ("bass-808.flac", "kick-808-boom.flac", held),
        ("bass-808-deep.flac", "kick-808-punch.flac", held),
        ("bass-808-mid.flac", "kick-808.flac", line),
        ("bass-808.flac", "kick-studio.flac", held),
        ("bass-808-drill.flac", "kick-808-long.flac", held),
    ] {
        for kick_first in [false, true] {
            let p = if kick_first { two_samples(kick, four, bass, notes) } else { two_samples(bass, notes, kick, four) };
            let (b, k) = if kick_first { (2, 1) } else { (1, 2) };
            let found = scan(&engine(p), 0.0, 32.0);
            let pair: Vec<_> = found.iter().filter(|c| [c.masker, c.protect].contains(&b) && [c.masker, c.protect].contains(&k)).collect();
            assert!(!pair.is_empty(), "{bass} / {kick} collide: {found:?}");
            assert!(
                pair.iter().all(|c| (c.masker, c.protect) == (b, k)),
                "{bass} makes room for {kick} (kick first: {kick_first}): {pair:?}"
            );
        }
    }
}

#[test]
fn ignored_and_related_pairs_are_not_reported_but_existing_keys_are_checked() {
    let mut p = two_inserts();
    p.mask_ignore = vec![[1, 2]];
    assert!(listen(&p, 8.0).collisions().is_empty());
    // the kick goes into the 808's insert: one contains the other
    let mut p = two_inserts();
    p.inserts[1].sends.push(InsertSend { to: 2, gain: 1.0 });
    assert!(listen(&p, 8.0).collisions().is_empty());
    // the 808 already ducks under the kick: a keyed Compressor (classic sidechain), or the fix
    let mut p = two_inserts();
    let mut comp = wave_engine::catalog::new_fx(900, FxKind::Comp, 120.0);
    comp.key = Some(1);
    p.inserts[2].fx.push(comp.clone());
    assert!(wave_engine::masking::compared_pairs(&p).contains(&(1, 2)));
    comp.bypass = true;
    p.inserts[2].fx = vec![comp];
    assert!(!listen(&p, 8.0).collisions().is_empty(), "a bypassed one does not count");
}

/// Test the actual keyed EQ output with effective and ineffective thresholds.
#[test]
fn keyed_eq_is_judged_by_its_output_not_its_presence() {
    let mut p = two_inserts();
    let c = Collision { masker: 2, protect: 1, lo: 44.5, hi: 56.1, center: 50.0, overlap: 0.9, key_db: -10.0 };
    let mut fx = fix_fx(1000, &c);
    p.inserts[2].fx.push(fx.clone());
    let mut d = Detector::new(SR);
    d.configure(&p);
    let ctx = ProcessCtx { sample_rate: SR, ..Default::default() };
    let mut eq = wave_engine::dsp::Eq::default();
    eq.prepare(SR, 512);
    let mut at = 0usize;
    let cases = [(-60.0, 1.0, false), (-60.0, 0.5, true), (-60.0, 1.0, false), (-3.0, 1.0, true), (-60.0, 1.0, false)];
    for (threshold, key_gain, expect_warning) in cases {
        fx.bands.as_mut().unwrap()[0].dynamic.as_mut().unwrap().thr = threshold;
        eq.set_params(&wave_engine::catalog::param_block(&fx));
        for _ in 0..(16 * 48000 / 512) {
            let mut l: Vec<f32> = (at..at + 512).map(bass).collect();
            let mut r = l.clone();
            let key: Vec<f32> = l.iter().map(|x| x * key_gain).collect();
            eq.process_keyed(&mut l, &mut r, &key, &ctx);
            d.push(1, &key);
            d.push(2, &l);
            for lane in 3..p.inserts.len() {
                d.push(lane, &[0.0; 512]);
            }
            at += 512;
        }
        let found = d.collisions();
        assert_eq!(found.iter().any(|c| (c.masker, c.protect) == (2, 1)), expect_warning, "{found:?}");
        assert!(!found.iter().any(|c| (c.masker, c.protect) == (1, 2)));
    }
}

/// The fix, sample by sample on the deterministic signals: the 808's band goes down while the
/// kick hits and stays where it was between hits.
#[test]
fn the_fix_ducks_the_808_only_while_the_kick_hits() {
    let c = listen(&two_inserts(), 8.0).collisions().into_iter().find(|c| c.masker == 2).expect("a collision");
    let fx = fix_fx(1000, &c);
    assert_eq!(fx.kind, FxKind::Eq);
    assert_eq!(fx.key, Some(1), "keyed from the kick through the standard sidechain");
    let band = &fx.bands.as_ref().unwrap()[0];
    assert!(band.dynamic.is_some() && band.g == 0.0, "flat until the kick plays: {band:?}");

    let ctx = ProcessCtx { sample_rate: SR, ..Default::default() };
    let run = |keyed: bool| {
        let mut eq = wave_engine::dsp::Eq::default();
        eq.prepare(SR, 512);
        eq.set_params(&wave_engine::catalog::param_block(&fx));
        let n = 8 * BEAT;
        let mut out = Vec::with_capacity(n);
        for at in (0..n).step_by(512) {
            let mut l: Vec<f32> = (at..at + 512).map(bass).collect();
            let mut r = l.clone();
            let key: Vec<f32> = (at..at + 512).map(kick).collect();
            if keyed {
                eq.process_keyed(&mut l, &mut r, &key, &ctx);
            } else {
                eq.process(&mut l, &mut r, &ctx);
            }
            out.extend_from_slice(&l);
        }
        out
    };
    let (dry, wet) = (run(false), run(true));
    // the 808 is steady: without the key the band's own level would duck it all the time, so the
    // reference is the unprocessed bass
    let rms_db = |x: &[f32], a: f32, b: f32| {
        let (mut e, mut k) = (0f64, 0usize);
        for (i, v) in x.iter().enumerate().skip(2 * BEAT) {
            let ph = (i % BEAT) as f32 / BEAT as f32;
            if ph >= a && ph < b {
                e += (v * v) as f64;
                k += 1;
            }
        }
        10.0 * (e / k as f64).log10() as f32
    };
    let orig: Vec<f32> = (0..8 * BEAT).map(bass).collect();
    let hit = rms_db(&orig, 0.0, 0.15) - rms_db(&wet, 0.0, 0.15);
    let gap = rms_db(&orig, 0.7, 1.0) - rms_db(&wet, 0.7, 1.0);
    eprintln!(
        "808 ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢{hit:.1} dB on kick hits, ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢{gap:.2} dB between (own-signal run ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢{:.1} dB)",
        rms_db(&orig, 0.7, 1.0) - rms_db(&dry, 0.7, 1.0)
    );
    assert!(hit > 3.0, "the 808 makes room while the kick hits: {hit} dB");
    assert!(gap < 0.5, "and is itself between hits: {gap} dB");
}

/// Real material: the demo song (Obsidian 2093). Its 808 and its kick are separate inserts that
/// meet only on the Beat Bus, and they share the sub range on every downbeat. The fix goes in
/// through the engine (the graph orders the key before the 808) and keeps working in a stem.
#[test]
fn the_demo_songs_808_masks_its_kick_and_the_fix_ducks_it() {
    let p = wave_engine::demo::obsidian_project();
    let (kick, b808) = (insert_id(&p, "Kick"), insert_id(&p, "808"));
    let e = engine(p);
    // 6 bars where both play
    let (from, to) = (100.0, 124.0);
    let found = scan(&e, from, to);
    for c in &found {
        eprintln!("{c:?}");
    }
    let c = found.iter().find(|c| (c.masker, c.protect) == (b808, kick)).expect("808 over kick reported, 808 gives way").clone();
    assert!(c.lo >= 20.0 && c.hi <= 250.0, "a sub/bass range, got {}..{} Hz", c.lo, c.hi);

    let no = AtomicBool::new(false);
    let mono = |st: Vec<f32>| -> Vec<f32> { st.chunks(2).map(|c| 0.5 * (c[0] + c[1])).collect() };
    let kick_alone = mono(e.render_stem(kick, from, to, 0.0, 48000, &no).unwrap());
    let before = mono(e.render_stem(b808, from, to, 0.0, 48000, &no).unwrap());
    let next = e.project().next_id;
    e.apply(&[Op::PutFx { insert_id: b808, fx: fix_fx(next, &c), index: None }], false, None).unwrap();
    let o = wave_engine::routing::order(&e.project());
    let (ki, bi) =
        (e.project().inserts.iter().position(|m| m.id == kick).unwrap(), e.project().inserts.iter().position(|m| m.id == b808).unwrap());
    assert!(o.keys.contains(&(ki, bi)) && o.level[bi] > o.level[ki], "the key runs first");
    let after = mono(e.render_stem(b808, from, to, 0.0, 48000, &no).unwrap());

    // where the kick is loud (its envelope within 10 dB of its peak) vs where it is silent
    let env: Vec<f32> = {
        let mut a = 0f32;
        let k = (-1.0 / (SR * 0.01)).exp();
        kick_alone
            .iter()
            .map(|&x| {
                a = (x * x).max(a * k);
                a
            })
            .collect()
    };
    let peak = env.iter().copied().fold(0.0, f32::max);
    let f = c.fix();
    let band = |x: &[f32], mask: &dyn Fn(usize) -> bool| band_db(x, f.freq as f32, f.q as f32, mask);
    let on = |i: usize| env.get(i).is_some_and(|&v| v > peak * 0.1);
    let off = |i: usize| env.get(i).is_some_and(|&v| v < peak * 1e-4);
    let duck_hit = band(&before, &on) - band(&after, &on);
    let duck_gap = band(&before, &off) - band(&after, &off);
    eprintln!("808 at {:.0} Hz: ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢{duck_hit:.1} dB on kick hits, ÃƒÆ’Ã‚Â¢Ãƒâ€¹Ã¢â‚¬Â ÃƒÂ¢Ã¢â€šÂ¬Ã¢â€žÂ¢{duck_gap:.2} dB between them", f.freq);
    assert!(duck_hit > 3.0, "the 808 makes room while the kick hits: {duck_hit} dB");
    assert!(duck_gap < 0.5, "and stays itself between hits: {duck_gap} dB");

    // Residual competition may remain, but never reverse the existing sidechain.
    let again = scan(&e, from, to);
    assert!(!again.iter().any(|x| (x.masker, x.protect) == (kick, b808)));
    // and the clash it fixed does not come back one level up, against the bus the kick feeds
    // (a second "make room" there would duck the 808 twice, and on every other drum too)
    assert!(
        !again.iter().any(|x| x.masker == b808 && x.protect != kick && x.lo < c.hi && c.lo < x.hi),
        "the fixed clash is reported again: {again:?}"
    );
}

/// Mean energy (dB) of `x` (mono, 48 kHz) in a band, over the frames where `mask` is set.
fn band_db(x: &[f32], f0: f32, q: f32, mask: &dyn Fn(usize) -> bool) -> f32 {
    // a band-pass biquad (RBJ, constant 0 dB peak gain)
    let w = std::f32::consts::TAU * f0 / SR;
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
    let (mut e, mut n) = (0f64, 0usize);
    for (i, &v) in x.iter().enumerate() {
        let y = b0 * v + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = v;
        y2 = y1;
        y1 = y;
        if mask(i) {
            e += (y * y) as f64;
            n += 1;
        }
    }
    assert!(n > 0, "the kick envelope must select frames for this measurement");
    10.0 * ((e / n as f64).max(1e-20)).log10() as f32
}

#[test]
fn ignored_pairs_are_kept_sorted_unique_and_dropped_with_their_insert() {
    let e = engine(two_inserts());
    e.apply(&[Op::SetMaskIgnore { pairs: vec![[2, 1], [1, 2]] }], false, None).unwrap();
    assert_eq!(e.project().mask_ignore, vec![[1, 2]]);
    assert!(e.apply(&[Op::SetMaskIgnore { pairs: vec![[0, 1]] }], false, None).is_err());
    assert!(e.apply(&[Op::SetMaskIgnore { pairs: vec![[1, 1]] }], false, None).is_err());
    assert!(e.apply(&[Op::SetMaskIgnore { pairs: vec![[1, 77]] }], false, None).is_err());
    assert!(!wave_engine::masking::compared_pairs(&e.project()).contains(&(1, 2)));
    assert!(e.undo());
    assert!(e.project().mask_ignore.is_empty());
    assert!(e.redo());
    // saved with the project
    let back: Project = serde_json::from_value(serde_json::to_value(e.project()).unwrap()).unwrap();
    assert_eq!(back.mask_ignore, vec![[1, 2]]);
    e.apply(&[Op::RemoveInsert { id: 2 }], false, None).unwrap();
    assert!(e.project().mask_ignore.is_empty());
}

#[test]
fn an_eq_takes_the_standard_sidechain() {
    let e = engine(two_inserts());
    let id = e.project().next_id;
    let mut eq = fix_fx(id, &Collision { masker: 2, protect: 1, lo: 40.0, hi: 63.0, center: 50.0, overlap: 0.5, key_db: -12.0 });
    // the same validation as every keyed effect (ops::validate_key)
    eq.key = Some(0);
    assert!(e.apply(&[Op::PutFx { insert_id: 2, fx: eq.clone(), index: None }], false, None).is_err(), "master");
    eq.key = Some(2);
    assert!(e.apply(&[Op::PutFx { insert_id: 2, fx: eq.clone(), index: None }], false, None).is_err(), "itself");
    eq.key = Some(1);
    e.apply(&[Op::PutFx { insert_id: 2, fx: eq, index: None }], false, None).unwrap();
    let o = wave_engine::routing::order(&e.project());
    assert_eq!(o.keys, vec![(1, 2)]);
    assert!(o.level[2] > o.level[1]);
    // removing the key's insert returns the EQ to its own signal
    e.apply(&[Op::RemoveInsert { id: 1 }], false, None).unwrap();
    assert_eq!(e.project().find_fx(id).unwrap().1.key, None);
}

/// The live path: the stream taps every insert while playing, the housekeeping thread analyses
/// what arrives, and the engine reports it; switched off, nothing is reported or tapped.
#[test]
fn a_live_stream_reports_what_it_played_and_stops_when_switched_off() {
    let p = wave_engine::demo::obsidian_project();
    let (kick, b808) = (insert_id(&p, "Kick"), insert_id(&p, "808"));
    let e = engine(p);
    let mut rt = e.create_rt(48000.0, 512);
    let (mut l, mut r) = (vec![0f32; 512], vec![0f32; 512]);
    e.play(64.0);
    // Give the live analyser up to 28 s of audio. Its first report for this pair
    // exercises the whole path; further blocks only repeat the same observation.
    let reported = || e.collisions().iter().any(|c| (c.masker, c.protect) == (b808, kick));
    for blk in 0..(28 * 48000 / 512) {
        rt.process(&mut l, &mut r, None);
        if blk % 8 == 7 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            if reported() {
                break;
            }
        }
    }
    // Drain the final tap batch if the last audio block supplied the evidence.
    if !reported() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(reported(), "expected the live 808/kick collision: {:?}", e.collisions());
    e.set_mix_assistant(false);
    assert!(e.collisions().is_empty());
    assert!(!e.mix_assistant());
    assert!(!e.shared().assist.load(std::sync::atomic::Ordering::Relaxed), "the audio thread stops tapping");
}

/// The report is derived again only for new audio or a new routing: deriving it on every tick kept
/// a stopped app busy (#933).
#[test]
fn a_report_stands_until_something_new_is_heard() {
    let p = two_inserts();
    let mut d = listen(&p, 8.0);
    assert!(d.take_changed());
    let found = d.collisions();
    assert!(!found.is_empty());
    assert!(!d.take_changed(), "nothing was heard since");
    d.push(1, &[0.0; 64]);
    assert!(!d.take_changed(), "not enough for an analysis");
    assert_eq!(d.collisions(), found);
    d.push(1, &[0.0; 4096]);
    assert!(d.take_changed());
    assert!(!d.take_changed());
    d.configure(&p);
    assert!(d.take_changed(), "the pairs to compare may be others now");
}

/// The collisions of a telemetry frame: how many it carries, `None` when it says "as before".
fn frame_collisions(f: &[u8]) -> Option<u32> {
    let u32_at = |o: usize| u32::from_le_bytes(f[o..o + 4].try_into().unwrap());
    let fx = 36 + u32_at(32) as usize * 20;
    assert_eq!((u32_at(fx), u32_at(fx + 4)), (0, 0), "no watched effect, no take");
    // the pattern position and the underruns come before the count
    Some(u32_at(fx + 8 + 8 + 4)).filter(|&n| n != u32::MAX)
}

/// Telemetry carries the collisions when they changed and about once a second, not in each of its
/// 60 frames a second: a receiver that lost a frame is soon right again. A new subscriber (a
/// reloaded UI) gets the whole list.
#[test]
fn a_frame_carries_the_collisions_when_they_change_and_once_a_second() {
    let p = wave_engine::demo::obsidian_project();
    let e = engine(p);
    let mut rt = e.create_rt(48000.0, 512);
    let (mut l, mut r) = (vec![0f32; 512], vec![0f32; 512]);
    let subscribe = || {
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        let to = seen.clone();
        e.set_frame_sink(Some(Box::new(move |f| to.lock().unwrap().push(frame_collisions(&f)))));
        move || std::mem::take(&mut *seen.lock().unwrap())
    };
    let wait = || std::thread::sleep(std::time::Duration::from_millis(300));
    let seen = subscribe();
    wait();
    let first = seen();
    assert_eq!(first[0], Some(0), "a subscriber starts from the whole list");
    assert!(first.len() > 2 && first[1..].iter().flatten().count() <= 1, "{first:?}");

    e.play(64.0);
    for blk in 0..(28 * 48000 / 512) {
        rt.process(&mut l, &mut r, None);
        if blk % 8 == 7 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            if !e.collisions().is_empty() {
                break;
            }
        }
    }
    e.stop().unwrap();
    for _ in 0..8 {
        rt.process(&mut l, &mut r, None);
    }
    wait();
    let n = e.collisions().len() as u32;
    assert!(n > 0);
    assert_eq!(seen().into_iter().flatten().last(), Some(n), "the UI has what the engine reports");
    // one frame in sixty, counted in frames so that a busy machine changes nothing
    let mut stopped = vec![];
    while stopped.len() < 150 {
        wait();
        stopped.extend(seen());
    }
    let sent: Vec<usize> = (0..stopped.len()).filter(|&i| stopped[i].is_some()).collect();
    assert!(sent.len() >= 2 && sent.windows(2).all(|w| w[1] - w[0] == 60), "{sent:?}");
    assert!(stopped.iter().flatten().all(|&x| x == n));

    let seen = subscribe();
    wait();
    assert_eq!(seen()[0], Some(n));
    e.set_mix_assistant(false);
    wait();
    assert_eq!(seen().into_iter().flatten().last(), Some(0), "switched off, the list goes");
}

/// Listening material for a review (not a check): a kick + 808 loop and the demo's 16 bars, before
/// and after the fix. `MIX_ASSIST_OUT=dir cargo test -p wave-engine --test all mix_assistant:: -- --ignored`.
#[test]
#[ignore]
fn write_before_after_renders() {
    let Ok(dir) = std::env::var("MIX_ASSIST_OUT") else { return };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let write = |name: &str, x: &[f32]| wave_engine::sources::write_wav(&dir.join(name), x, 48000).unwrap();
    // the synthetic loop: 8 bars of kick + held 808, the 808 through the fix keyed from the kick
    let c = listen(&two_inserts(), 8.0).collisions().into_iter().find(|c| c.masker == 2).unwrap();
    let fx = fix_fx(1000, &c);
    let mut eq = wave_engine::dsp::Eq::default();
    eq.prepare(SR, 512);
    eq.set_params(&wave_engine::catalog::param_block(&fx));
    let ctx = ProcessCtx { sample_rate: SR, ..Default::default() };
    let n = 32 * BEAT;
    let (mut before, mut after) = (Vec::with_capacity(2 * n), Vec::with_capacity(2 * n));
    for at in (0..n).step_by(512) {
        let mut l: Vec<f32> = (at..at + 512).map(bass).collect();
        let mut r = l.clone();
        let key: Vec<f32> = (at..at + 512).map(kick).collect();
        for j in 0..512 {
            let x = 0.8 * (l[j] + key[j]);
            before.extend([x, x]);
        }
        eq.process_keyed(&mut l, &mut r, &key, &ctx);
        for j in 0..512 {
            after.extend([0.8 * (l[j] + key[j]), 0.8 * (r[j] + key[j])]);
        }
    }
    write("loop-before.wav", &before);
    write("loop-after.wav", &after);
    // the demo song
    let p = wave_engine::demo::obsidian_project();
    let (kick, b808) = (insert_id(&p, "Kick"), insert_id(&p, "808"));
    let e = engine(p);
    let (from, to) = (64.0, 128.0);
    write("demo-before.wav", &e.render(from, to, 1.0, 48000).unwrap());
    let c = scan(&e, from, to).into_iter().find(|c| (c.masker, c.protect) == (b808, kick)).unwrap();
    eprintln!("{c:?} -> {:?}", c.fix());
    let next = e.project().next_id;
    e.apply(&[Op::PutFx { insert_id: b808, fx: fix_fx(next, &c), index: None }], false, None).unwrap();
    write("demo-after.wav", &e.render(from, to, 1.0, 48000).unwrap());
}
