//! The undo history read verb and the jump: a labels-only listing both sides agree on,
//! indices and step ids that survive the round-trip into `time_travel_to`, one settle per
//! jump, and the truncation + collection that a new edit after a jump back must do.

use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;

fn vol(e: &Engine, v: f32) -> Op {
    let mut t = e.project().tracks[0].clone();
    t.vol = v;
    Op::PutTrack { track: t }
}

fn edit(e: &Engine, v: f32, label: Option<&str>) {
    e.apply_labeled(&[vol(e, v)], false, None, label).unwrap();
}

#[test]
fn the_listing_is_labels_only_oldest_first_and_empty_on_a_fresh_project() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    let h = e.undo_history();
    assert!(h.undo.is_empty() && h.redo.is_empty(), "a fresh project has no steps to list");

    edit(&e, 0.3, Some("First edit"));
    edit(&e, 0.4, Some("Second edit"));
    edit(&e, 0.5, None); // a script ran without --label: the row keeps no name
    let h = e.undo_history();
    assert_eq!(
        h.undo.iter().map(|s| (s.index, s.label.as_deref())).collect::<Vec<_>>(),
        [(0, Some("First edit")), (1, Some("Second edit")), (2, None)],
        "the past, oldest first, each row at its own index"
    );
    assert!(h.redo.is_empty(), "nothing to redo at the newest state");

    e.undo();
    let h = e.undo_history();
    assert_eq!(
        h.redo.iter().map(|s| (s.index, s.label.as_deref())).collect::<Vec<_>>(),
        [(3, None)],
        "the undone step (it had no name) is the redo tail's only row, past the now at 2"
    );
}

#[test]
fn a_jump_lands_exactly_where_repeating_undo_redo_would() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    let start = e.project().tracks[0].vol;
    edit(&e, 0.3, Some("First edit"));
    edit(&e, 0.4, Some("Second edit"));
    edit(&e, 0.5, Some("Third edit"));
    let at_top = e.state().revision;

    // the very bottom: three hops back, the skipped steps become redo entries, nearest first
    e.time_travel_to(0, None).unwrap();
    assert_eq!(e.project().tracks[0].vol, start, "index 0 is the state before the first edit");
    assert_eq!(e.state().revision, at_top + 3, "each hop costs one revision, like three undos");
    let h = e.undo_history();
    assert_eq!(
        h.redo.iter().map(|s| (s.index, s.label.as_deref())).collect::<Vec<_>>(),
        [(1, Some("First edit")), (2, Some("Second edit")), (3, Some("Third edit"))],
        "the redo tail nearest first: one redo would re-apply the First edit"
    );

    // back to the very top: the redo tail replays, the listing is the past again
    e.time_travel_to(3, None).unwrap();
    assert_eq!(e.project().tracks[0].vol, 0.5);
    assert_eq!(e.state().revision, at_top + 6, "each forward hop costs one revision, like three redos");
    assert!(e.undo_history().redo.is_empty());

    // two of the way back (index 1 = after the First edit) — and the listing follows
    e.time_travel_to(1, None).unwrap();
    assert_eq!(e.project().tracks[0].vol, 0.3, "index 1 is the state after the First edit");
    let h = e.undo_history();
    assert_eq!(h.undo.iter().map(|s| (s.index, s.label.as_deref())).collect::<Vec<_>>(), [(0, Some("First edit"))],);
    assert_eq!(
        h.redo.iter().map(|s| (s.index, s.label.as_deref())).collect::<Vec<_>>(),
        [(2, Some("Second edit")), (3, Some("Third edit"))],
        "the now sits between index 1 and index 2"
    );

    // jumping to the current position changes nothing, and reports it
    let rev = e.state().revision;
    e.time_travel_to(1, None).unwrap();
    assert_eq!(e.state().revision, rev, "the now is not a hop");
}

#[test]
fn a_new_edit_after_a_jump_back_truncates_the_redo_tail() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    for (v, name) in [(0.3, "First"), (0.4, "Second"), (0.5, "Third"), (0.6, "Fourth"), (0.7, "Fifth")] {
        edit(&e, v, Some(name));
    }
    e.time_travel_to(2, None).unwrap();
    let h = e.undo_history();
    assert_eq!((h.undo.len(), h.redo.len()), (2, 3), "the now sits at 2 of 5");
    edit(&e, 0.9, Some("After jump"));
    let h = e.undo_history();
    assert!(h.redo.is_empty(), "a new edit drops the redo tail, exactly as after an undo");
    assert_eq!(h.undo.iter().map(|s| s.label.as_deref()).collect::<Vec<_>>(), [Some("First"), Some("Second"), Some("After jump")],);
    assert_eq!(e.project().tracks[0].vol, 0.9);
}

#[test]
fn an_out_of_range_index_is_an_error_and_the_message_says_what_exists() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    let rev = e.state().revision;
    e.time_travel_to(0, None).unwrap(); // 0 is the now of an empty history: a no-op
    assert_eq!(e.state().revision, rev);
    let err = e.time_travel_to(1, None).unwrap_err().to_string();
    assert_eq!(err, "no undo step at index 1: history holds 0 undo and 0 redo steps (indices 0..=0)");

    edit(&e, 0.3, Some("First edit"));
    let err = e.time_travel_to(2, None).unwrap_err().to_string();
    assert_eq!(err, "no undo step at index 2: history holds 1 undo and 0 redo steps (indices 0..=1)");
}

#[test]
fn a_source_the_truncated_tail_was_the_last_to_reference_loses_its_audio() {
    let dir = std::env::temp_dir().join(format!("wave-undo-history-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("take.wav");
    let data: Vec<f32> = (0..SR as usize).flat_map(|_| [0.2f32, 0.2]).collect();
    wave_engine::sources::write_wav(&path, &data, SR).unwrap();

    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    let (srcs, ..) = e.import_audio(std::slice::from_ref(&path), None).unwrap();
    let src = srcs[0];
    edit(&e, 0.3, Some("Vol"));
    e.apply_labeled(&[Op::RemoveSource { id: src }], false, None, Some("Remove")).unwrap();
    assert!(e.source_peaks(src, false, false).is_some(), "an undo entry still holds the source's state, so its audio stays");

    // jump to before the import: the project lost the source, but every skipped step is a
    // redo entry now, and the nearest one still holds the source's state
    e.time_travel_to(0, None).unwrap();
    assert!(!e.project().sources.iter().any(|s| s.id == src), "index 0 is before the import");
    assert!(e.source_peaks(src, false, false).is_some(), "a redo entry still references the source");

    // a new edit drops the redo tail: nothing in project ∪ undo ∪ redo ∪ gesture references
    // the source any more, and the collection happens with the edit, not at some later undo
    edit(&e, 0.9, Some("After jump"));
    assert!(e.source_peaks(src, false, false).is_none(), "the truncated tail's audio is collected");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_jump_takes_the_listings_identity_and_a_stale_row_is_refused() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    let rows = |e: &Engine| e.undo_history();
    // the rows' (index, id) pairs survive the round-trip while nothing moves
    let start = e.project().tracks[0].vol;
    edit(&e, 0.3, Some("First edit"));
    edit(&e, 0.4, Some("Second edit"));
    let h = rows(&e);
    e.time_travel_to(h.undo[1].index, Some(h.undo[1].id)).unwrap();
    assert_eq!(e.project().tracks[0].vol, 0.3, "the row's own identity vouches for it");
    e.time_travel_to(h.undo[0].index, Some(h.undo[0].id)).unwrap();
    assert_eq!(e.project().tracks[0].vol, start);
    e.time_travel_to(0, None).unwrap();
    let redo = rows(&e).redo;
    e.time_travel_to(redo[0].index, Some(redo[0].id)).unwrap();
    assert_eq!(e.project().tracks[0].vol, 0.3, "a redo row keeps its id as it moves between the stacks");

    // at the undo limit an edit shifts every index without changing the length: a row from
    // before that edit names another state now, and jumping by it must refuse, not restore
    // the step that took the clicked one's place
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    for i in 1..=200u32 {
        edit(&e, i as f32 / 1000.0, None);
    }
    let h = rows(&e);
    let named = (h.undo[199].index, h.undo[199].id);
    assert_eq!(named.0, 199);
    edit(&e, 0.201, Some("The shift"));
    let h = rows(&e);
    assert_eq!(h.undo.len(), 200, "the length stayed at the limit");
    assert_ne!(h.undo[199].id, named.1, "index 199 names another step now");
    let rev = e.state().revision;
    let err = e.time_travel_to(named.0, Some(named.1)).unwrap_err().to_string();
    assert_eq!(err, "the history moved since it was listed; refresh the undo history");
    assert_eq!(e.project().tracks[0].vol, 0.201, "the refused jump changed nothing");
    assert_eq!(e.state().revision, rev, "and reported no state event of its own");

    // the same step under its new index jumps exactly where the row pointed
    let there = rows(&e).undo.into_iter().find(|s| s.id == named.1).unwrap();
    e.time_travel_to(there.index, Some(there.id)).unwrap();
    assert_eq!(e.project().tracks[0].vol, 0.199, "the step's own state, not its old index's");
}

#[test]
fn a_refused_jump_leaves_an_open_gesture_to_commit_as_its_own_step() {
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    edit(&e, 0.3, Some("First edit"));
    edit(&e, 0.4, Some("Second edit"));
    let stale = e.undo_history().undo[0].id;
    e.begin_gesture(Some("Drag volume".into()));
    e.apply_labeled(&[vol(&e, 0.7)], true, None, None).unwrap();
    // a row from an older listing: index 1 does not hold that id
    assert!(e.time_travel_to(1, Some(stale)).is_err(), "a stale row is refused");
    assert_eq!(e.project().tracks[0].vol, 0.7, "the refused jump moved nothing");
    e.end_gesture();
    let h = e.undo_history();
    assert_eq!(h.undo.last().and_then(|s| s.label.as_deref()), Some("Drag volume"), "the drag is still its own undo step");
    assert!(e.undo());
    assert_eq!(e.project().tracks[0].vol, 0.4, "and undoing it lands on the state before the drag");
}
