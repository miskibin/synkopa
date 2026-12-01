//! Exposed clip edges are declicked: a clip that cuts into its audio fades in and out over
//! `DECLICK_S` (in the timeline only, the project's fades stay), while the halves of a split
//! left side by side play exactly as the clip did, and a file's own start and end stay sharp.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;

/// A project with a 2 s constant (DC 0.5) clip on track 2 at beat 0, no effects anywhere.
fn dc(tag: &str) -> (Arc<Engine>, Clip) {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    let dir = std::env::temp_dir().join(format!("wave-declick-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("dc.wav");
    sources::write_wav(&wav, &vec![0.5f32; SR as usize * 2 * 2], SR).unwrap();
    let (_, clips, _) = e.import_audio(std::slice::from_ref(&wav), Some((2, 0.0))).unwrap();
    let clip = e.project().clips.iter().find(|c| c.id == clips[0]).unwrap().clone();
    (e, clip)
}

fn render(e: &Engine, to: f64) -> Vec<f32> {
    e.render_export(None, 0.0, to, RenderTail::Seconds(0.0), SR, &AtomicBool::new(false)).unwrap().chunks(2).map(|f| f[0]).collect()
}

/// Frame of beat `b`.
fn at(e: &Engine, b: f64) -> usize {
    (b * 60.0 / e.project().bpm * f64::from(SR)).round() as usize
}

/// `clip` cut at beat `b`: the left part keeps its id, the right one gets `id`.
fn split(clip: &Clip, b: f64, id: u64) -> (Clip, Clip) {
    let cut = b - clip.start;
    let left = Clip { len: cut, ..clip.clone() };
    let right = Clip { id, start: b, len: clip.len - cut, offset: clip.offset + cut, ..clip.clone() };
    (left, right)
}

#[test]
fn a_whole_file_keeps_its_own_sharp_start() {
    let (e, clip) = dc("whole");
    let x = render(&e, clip.len);
    let full = x[at(&e, 0.5)];
    assert!(full > 0.1, "level {full}");
    assert!((x[0] - full).abs() < 1e-4, "the file's first frame is not faded: {} vs {full}", x[0]);
}

#[test]
fn split_halves_side_by_side_play_exactly_as_the_clip() {
    let (e, clip) = dc("joined");
    let before = render(&e, clip.len);
    let id = e.project().next_id;
    let (l, r) = split(&clip, 1.0, id);
    e.apply(&[Op::PutClips { clips: vec![l, r] }], false, None).unwrap();
    let after = render(&e, clip.len);
    assert_eq!(before.len(), after.len());
    let worst = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "the join changed the sound by {worst}");
}

#[test]
fn a_moved_half_fades_in_and_the_half_left_behind_fades_out() {
    let (e, clip) = dc("moved");
    let id = e.project().next_id;
    let (l, mut r) = split(&clip, 1.0, id);
    r.start = 6.0;
    e.apply(&[Op::PutClips { clips: vec![l, r.clone()] }], false, None).unwrap();
    let x = render(&e, r.start + r.len);
    let full = x[at(&e, 0.5)];
    let ramp = (DECLICK_S * SR as f32) as usize;
    // the left half: full until the last 4 ms, then down to (nearly) nothing at the cut
    let cut = at(&e, 1.0);
    assert!((x[cut - ramp - 2] - full).abs() < 1e-4, "the fade is no longer than 4 ms");
    assert!(x[cut - 1] < full * 0.05, "the cut edge fades out: {}", x[cut - 1]);
    // the moved half: from (nearly) nothing up to full over 4 ms
    let s = at(&e, 6.0);
    assert!(x[s] < full * 0.05, "the moved edge fades in: {}", x[s]);
    assert!((x[s + ramp + 2] - full).abs() < 1e-4);
    // its end is the file's end: no fade there
    let end = at(&e, r.start + r.len);
    assert!((x[end - 2] - full).abs() < 1e-4, "the file's own end stays sharp: {}", x[end - 2]);
    // the project's own fades are untouched: the declick is the playback's
    assert!(e.project().clips.iter().all(|c| c.fade_in == 0.0 && c.fade_out == 0.0));
}

#[test]
fn a_longer_fade_of_the_user_is_kept() {
    let (e, clip) = dc("longer");
    let id = e.project().next_id;
    let (mut l, mut r) = split(&clip, 1.0, id);
    r.start = 6.0;
    l.fade_out = 0.1;
    e.apply(&[Op::PutClips { clips: vec![l, r] }], false, None).unwrap();
    let x = render(&e, 6.0);
    let full = x[at(&e, 0.25)];
    let cut = at(&e, 1.0);
    // halfway through a 100 ms fade, the level is about half
    let mid = x[cut - (0.05 * SR as f32) as usize];
    assert!((mid / full - 0.5).abs() < 0.05, "{mid} of {full}");
}

#[test]
fn a_clip_overlapping_the_halves_does_not_hide_their_join() {
    let (e, clip) = dc("overlap");
    let before_sum = render(&e, clip.len);
    let id = e.project().next_id;
    let (l, r) = split(&clip, 2.0, id);
    // a short clip of the same file on the same track, starting inside the left half
    let over = Clip { id: id + 1, start: 1.0, len: 0.5, offset: 1.0, ..clip.clone() };
    e.apply(&[Op::PutClips { clips: vec![l, r, over.clone()] }], false, None).unwrap();
    let x = render(&e, clip.len);
    // at the cut (beat 2, past the short clip) the halves play on as before: no dip
    let cut = at(&e, 2.0);
    for k in cut - 300..cut + 300 {
        assert!((x[k] - before_sum[k]).abs() < 1e-6, "a dip at the join, frame {k}: {} vs {}", x[k], before_sum[k]);
    }
}

#[test]
fn halves_at_different_levels_are_declicked_at_the_seam() {
    let (e, clip) = dc("levels");
    let id = e.project().next_id;
    let (l, mut r) = split(&clip, 1.0, id);
    r.gain = -6.0;
    e.apply(&[Op::PutClips { clips: vec![l, r] }], false, None).unwrap();
    let x = render(&e, clip.len);
    let cut = at(&e, 1.0);
    // the level steps at the seam: both sides fade, so it does not click
    assert!(x[cut - 1].abs() < 0.05 && x[cut].abs() < 0.05, "{} {}", x[cut - 1], x[cut]);
}
