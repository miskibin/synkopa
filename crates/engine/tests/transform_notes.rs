//! `transformNotes` selection and bound edge cases: the flam, driven through the op the
//! Piano roll tool and `synkopa transform-notes` build.

use std::sync::Arc;

use wave_engine::*;

/// One step trigger at `step` on `ch` (a flam is for drum hits).
fn hit(ch: Id, step: f32) -> Note {
    Note::trigger(ch, step, None)
}

fn pattern(len_steps: u32, notes: Vec<Note>) -> Pattern {
    Pattern {
        id: 45,
        name: "flam".into(),
        color: "#fff".into(),
        len: len_steps as f64 / 4.0,
        min_len: len_steps as f64 / 4.0,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: Default::default(),
        channel_rates: Default::default(),
        channel_loop_modes: Default::default(),
    }
}

/// A sketch project with the test pattern (one hit) in it; `flam` targets it by id.
fn rig() -> Arc<Engine> {
    let e = Engine::new(Project::sketch(), Arc::new(NoPlugins));
    let ch = e.project().channels[0].id;
    e.apply(&[Op::PutPattern { pattern: pattern(16, vec![hit(ch, 4.0)]) }], false, None).unwrap();
    e
}

fn flam(indices: Option<Vec<usize>>) -> Op {
    Op::TransformNotes {
        pattern: 45,
        verb: wave_engine::transform::TransformVerb::Flam { times: 6, spread: 1.5, falloff: 0.7 },
        seed: None,
        select: indices.map(|indices| wave_engine::ops::TransformSelect::Indices { indices }),
    }
}

fn steps_of(e: &Arc<Engine>) -> Vec<f32> {
    let mut steps = e.project().patterns.iter().find(|p| p.id == 45).unwrap().notes.iter().map(|n| n.step).collect::<Vec<_>>();
    steps.sort_by(|a, b| a.partial_cmp(b).unwrap());
    steps
}

#[test]
fn a_duplicated_selected_index_transforms_once() {
    // `--indices 0,0` used to read as two notes: the flam made two rolls of the same hit
    let e = rig();
    e.apply(&[flam(Some(vec![0, 0]))], false, None).unwrap();
    assert_eq!(steps_of(&e), [4.0, 5.5, 7.0, 8.5, 10.0, 11.5], "one hit flamed once: the original plus the echoes that fit");
}

#[test]
fn the_flam_bound_counts_only_echoes_that_fit_inside_the_pattern() {
    // every hit 2 steps from the end with spread 1.5 makes exactly one echo: the old count
    // (six per note) refused 3 334 hits as 20 004 notes, over the 20 000 bound, though the
    // edit only makes 6 668 — the count now applies the same end check as the generation
    let e = rig();
    let ch = e.project().channels[0].id;
    let hits = (0..3_334).map(|_| hit(ch, 14.0)).collect();
    e.apply(&[Op::PutPattern { pattern: pattern(16, hits) }], false, None).unwrap();
    e.apply(&[flam(None)], false, None).unwrap();
    assert_eq!(steps_of(&e).len(), 3_334 * 2, "each hit gains exactly the echo that fits before step 16");
}

#[test]
fn an_out_of_range_index_still_refuses_after_deduplicating() {
    let e = rig();
    let err = e.apply(&[flam(Some(vec![5, 0, 5]))], false, None).unwrap_err();
    assert!(err.to_string().contains("out of range"), "{err}");
}

#[test]
fn flam_spread_floor_is_a_64th_not_a_128th() {
    let e = rig();
    let err = e
        .apply(
            &[Op::TransformNotes {
                pattern: 45,
                verb: wave_engine::transform::TransformVerb::Flam { times: 3, spread: 0.2, falloff: 0.7 },
                seed: None,
                select: None,
            }],
            false,
            None,
        )
        .unwrap_err();
    assert!(err.to_string().contains("at least 0.25 steps"), "{err}");
    // 0.25 (a 64th) succeeds
    e.apply(
        &[Op::TransformNotes {
            pattern: 45,
            verb: wave_engine::transform::TransformVerb::Flam { times: 3, spread: 0.25, falloff: 0.7 },
            seed: None,
            select: None,
        }],
        false,
        None,
    )
    .unwrap();
    assert_eq!(steps_of(&e), [4.0, 4.25, 4.5]);
}
