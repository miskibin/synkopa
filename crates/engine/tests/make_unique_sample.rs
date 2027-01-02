//! "Make unique as sample": an audio clip gets a file holding only the part of the recording it
//! plays. It must sound exactly as before, and nothing else in the project may change.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;
/// The recording's own rate: the file it is cut into must keep it.
const FILE_SR: u32 = 44100;

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wave-unique-sample-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Eight seconds of busy audio, different on every frame and in each side, with its loudest
/// moment in the first half second. `mono`: the same on both sides.
fn recording(path: &Path, mono: bool) -> Vec<f32> {
    let mut seed = 7u32;
    let mut low = [0f32; 2];
    let data: Vec<f32> = (0..FILE_SR as usize * 8)
        .flat_map(|i| {
            let loud = if i < FILE_SR as usize / 2 { 0.9 } else { 0.3 };
            for l in &mut low {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *l += 0.4 * ((seed >> 8) as f32 / 8_388_608.0 - 1.0 - *l);
            }
            if mono {
                low[1] = low[0];
            }
            [low[0] * loud, low[1] * loud]
        })
        .collect();
    sources::write_wav(path, &data, FILE_SR).unwrap();
    data
}

/// The recording on track 0 as a clip of beats 3..8.5 of it at beat 2, a second clip of it at
/// beat 20 and a third on track 1. 133 BPM: no edge falls on a frame of the file.
fn setup(tag: &str, mono: bool) -> (Arc<Engine>, PathBuf, Vec<f32>, [Clip; 3]) {
    let dir = tmp(tag);
    let wav = dir.join("guitar.wav");
    let data = recording(&wav, mono);
    let mut p = Project::empty();
    p.bpm = 133.0;
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_scratch_dir(dir.join("scratch"));
    let (_, ids, ..) = e.import_audio(&[wav], Some((0, 0.0))).unwrap();
    let whole = clip(&e, ids[0]);
    let a = Clip { start: 2.0, offset: 3.0, len: 5.5, ..whole.clone() };
    let b = Clip { id: 70_001, start: 20.0, ..whole.clone() };
    let c = Clip { id: 70_002, track: 1, start: 24.0, ..a.clone() };
    put(&e, &[a.clone(), b.clone(), c.clone()]);
    (e, dir, data, [a, b, c])
}

fn clip(e: &Engine, id: Id) -> Clip {
    e.project().clips.into_iter().find(|c| c.id == id).unwrap()
}

fn source(e: &Engine, id: Id) -> Source {
    e.project().sources.into_iter().find(|s| s.id == id).unwrap()
}

fn put(e: &Engine, clips: &[Clip]) {
    e.apply(&[Op::PutClips { clips: clips.to_vec() }], false, None).unwrap();
}

fn song(e: &Engine) -> Vec<f32> {
    e.render(0.0, 44.0, 0.0, SR).unwrap()
}

/// The largest difference between two renders, and that the first is not silence.
fn null(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().any(|x| x.abs() > 0.05), "the song plays");
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs()))
}

fn no_temp_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |d| d.flatten().all(|f| !f.file_name().to_string_lossy().starts_with(".tmp-")))
}

#[test]
fn the_clip_gets_a_file_of_only_its_part_and_sounds_the_same() {
    let (e, dir, data, [a, b, c]) = setup("basic", false);
    let (before, heard) = (e.project(), song(&e));
    let original = std::fs::read(&source(&e, a.source).path).unwrap();
    let id = e.make_unique_sample(a.id).unwrap();

    let new = source(&e, id);
    assert_ne!(id, a.source);
    assert_eq!((new.name.as_str(), new.sr, new.ch), ("guitar #2", FILE_SR, 2));
    assert_ne!(new.path, source(&e, a.source).path);
    // exactly the recording's own samples of beats 3..8.5, and the reader's taps around them
    let mut r = hound::WavReader::open(&new.path).unwrap();
    assert_eq!(
        (r.spec().sample_rate, r.spec().channels, r.spec().bits_per_sample, r.spec().sample_format),
        (FILE_SR, 2, 32, hound::SampleFormat::Float)
    );
    let file: Vec<f32> = r.samples::<f32>().map(|x| x.unwrap()).collect();
    let (from, to) = (3.0 * 60.0 / 133.0 * f64::from(FILE_SR), 8.5 * 60.0 / 133.0 * f64::from(FILE_SR));
    let (f0, f1) = (from as usize - 1, to.ceil() as usize + 2);
    assert!(file == data[f0 * 2..f1 * 2], "the file is the recording's frames {f0}..{f1}, bit for bit");
    assert!((new.dur - file.len() as f64 / 2.0 / f64::from(FILE_SR)).abs() < 1e-9);

    // the same place, length and settings; only where its audio comes from is new
    let now = clip(&e, a.id);
    assert_eq!((now.track, now.start, now.len, now.source), (a.track, a.start, a.len, id));
    assert!((0.0..0.001).contains(&now.offset), "it starts at the start of its file: {}", now.offset);
    assert_eq!((clip(&e, b.id), clip(&e, c.id)), (b, c), "the other clips of the recording are untouched");
    let p = e.project();
    assert_eq!((&p.tracks, &p.inserts), (&before.tracks, &before.inserts), "no track and no insert is added");
    assert_eq!(p.sources.iter().find(|s| s.id == a.source), before.sources.iter().find(|s| s.id == a.source));
    assert!(std::fs::read(&source(&e, a.source).path).unwrap() == original, "the original file is not written to");

    assert!(null(&heard, &song(&e)) < 1e-6, "the song changed by {}", null(&heard, &song(&e)));

    // one undo step; the file stays for redo
    assert!(e.undo());
    let back = e.project();
    assert_eq!(Project { next_id: before.next_id, ..back }, before);
    assert!(Path::new(&new.path).exists());
    assert!(null(&heard, &song(&e)) == 0.0);
    assert!(e.redo());
    assert_eq!(e.project(), p);
    assert!(null(&heard, &song(&e)) < 1e-6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_mono_recording_stays_mono_and_names_count_up() {
    let (e, dir, _, [a, _, c]) = setup("mono", true);
    let heard = song(&e);
    let (x, y) = (e.make_unique_sample(a.id).unwrap(), e.make_unique_sample(c.id).unwrap());
    let (x, y) = (source(&e, x), source(&e, y));
    assert_eq!((x.ch, x.name.as_str(), y.name.as_str()), (1, "guitar #2", "guitar #3"));
    assert_ne!(x.path, y.path);
    assert_eq!(hound::WavReader::open(&x.path).unwrap().spec().channels, 1);
    assert!(null(&heard, &song(&e)) < 1e-6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_clips_own_settings_stay_settings_and_still_null() {
    let (e, dir, data, [a, ..]) = setup("settings", false);
    let set = |f: &dyn Fn(&mut Clip)| {
        let mut c = a.clone();
        f(&mut c);
        c
    };
    let cases: Vec<(&str, Clip)> = vec![
        ("reversed", set(&|c| c.rev = true)),
        ("fades", set(&|c| (c.fade_in, c.fade_out) = (0.5, 0.25))),
        ("level", set(&|c| (c.gain, c.pan, c.polarity, c.swap_stereo) = (-4.5, 0.3, true, true))),
        ("slowed like a turntable", set(&|c| (c.stretch, c.resample) = (1.7, true))),
        ("sped up, reversed", set(&|c| (c.stretch, c.resample, c.rev) = (0.6, true, true))),
        ("from the very start", set(&|c| c.offset = 0.0)),
        ("to the very end", set(&|c| c.len = 8.0 * 133.0 / 60.0 - c.offset)),
        ("before the start of the file", set(&|c| (c.start, c.offset) = (4.0, -1.0))),
    ];
    for (what, c) in cases {
        put(&e, std::slice::from_ref(&c));
        let heard = song(&e);
        let id = e.make_unique_sample(c.id).unwrap();
        let now = clip(&e, c.id);
        // everything but where it reads from and the click guard is as it was
        let same = Clip { source: c.source, offset: c.offset, fade_in: c.fade_in, fade_out: c.fade_out, ..now.clone() };
        assert_eq!(same, c, "{what}");
        let d = null(&heard, &song(&e));
        assert!(d < 2e-6, "{what}: the song changed by {d}");
        // nothing is baked in: the file is a run of the recording's frames, forwards
        let file: Vec<f32> = hound::WavReader::open(&source(&e, id).path).unwrap().samples::<f32>().map(|x| x.unwrap()).collect();
        let at = (0..data.len() / 2).find(|i| data[i * 2..].starts_with(&file[..64.min(file.len())])).expect(what);
        assert!(data[at * 2..].starts_with(&file), "{what}");
        assert!(e.undo());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_click_guard_of_a_cut_edge_becomes_the_clips_fade() {
    let (e, dir, _, [a, ..]) = setup("declick", false);
    e.make_unique_sample(a.id).unwrap();
    let now = clip(&e, a.id);
    assert_eq!((now.fade_in, now.fade_out), (DECLICK_S, DECLICK_S));
    e.undo();
    // the file's own start and end had none
    put(&e, &[Clip { offset: 0.0, len: 8.0 * 133.0 / 60.0, ..a.clone() }]);
    e.make_unique_sample(a.id).unwrap();
    let now = clip(&e, a.id);
    assert_eq!((now.fade_in, now.fade_out), (0.0, 0.0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn normalize_keeps_the_gain_it_had() {
    let (e, dir, _, [a, b, c]) = setup("norm", false);
    // the loudest moment is outside the clip: normalizing its own file would play it louder
    let all: Vec<Clip> = [&a, &b, &c].map(|x| Clip { norm: true, ..x.clone() }).into();
    put(&e, &all);
    let heard = song(&e);
    e.make_unique_sample(a.id).unwrap();
    assert!(!clip(&e, a.id).norm);
    assert!(clip(&e, b.id).norm, "the others stay normalized");
    assert!(null(&heard, &song(&e)) < 2e-6);
    e.undo();
    // inside it: the switch stays on, the file is untouched
    put(&e, &[Clip { offset: 0.0, ..all[0].clone() }]);
    let heard = song(&e);
    e.make_unique_sample(a.id).unwrap();
    assert!(clip(&e, a.id).norm);
    assert!(null(&heard, &song(&e)) < 2e-6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tempo_map_is_followed() {
    let (e, dir, _, [a, ..]) = setup("tempo", false);
    let point = |beat: f64, bpm: f64, ramp: bool| TempoPoint { beat, bpm, ramp };
    e.apply(&[Op::SetTempoPoints { points: vec![point(1.0, 90.0, true), point(4.0, 150.0, false)] }], false, None).unwrap();
    let heard = song(&e);
    e.make_unique_sample(a.id).unwrap();
    assert!(null(&heard, &song(&e)) < 2e-6, "{}", null(&heard, &song(&e)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stretched_and_warped_clip_keeps_its_map_over_the_new_file() {
    let (e, dir, _, [a, ..]) = setup("warp", false);
    let marker = |at: f64, to: f64| WarpPoint { at, to };
    let dur = source(&e, a.source).dur;
    // 2.706..7.669 s of the stretched audio; the first marker is before the clip, one 2 ms into it
    let edge = {
        let c = Clip { stretch: 1.25, warp: vec![marker(1.0, 1.3)], ..a.clone() };
        c.warped_from(3.0 * 60.0 / 133.0, dur)
    };
    let mut c = Clip { stretch: 1.25, pitch: 2.0, warp: vec![marker(1.0, 1.3), marker(2.4, 2.9), marker(3.1, 3.9), marker(7.0, 8.0)], ..a };
    let near = edge + 0.002;
    let to = c.warped_to(near, dur);
    c.warp.insert(1, marker(near, to));
    put(&e, std::slice::from_ref(&c));
    let id = e.make_unique_sample(c.id).unwrap();
    let (now, new) = (clip(&e, c.id), source(&e, id));
    assert!(new.dur < 4.5, "only its part: {} s", new.dur);
    assert_eq!((now.len, now.pitch, now.resample), (c.len, c.pitch, c.resample));
    // the same moment of the recording plays at every beat of the clip
    let spb = 60.0 / 133.0;
    let start = c.warped_from(c.offset * spb, dur) - now.warped_from(now.offset * spb, new.dur);
    for k in 0..=55 {
        let beat = f64::from(k) / 10.0;
        let was = c.warped_from((c.offset + beat) * spb, dur);
        let is = now.warped_from((now.offset + beat) * spb, new.dur);
        assert!((was - start - is).abs() < 1e-6, "beat {beat}: {was} s became {is} s (file starts at {start})");
    }
    // the edit paths still take the clip: its map is a valid one
    put(&e, &[Clip { gain: -1.0, ..now }]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pitch_edits_move_with_the_part() {
    let (e, dir, _, [a, ..]) = setup("tune", false);
    let note = |start: f64, end: f64, shift: f32| NoteEdit { start, end, shift, drift: 0.0, formant: 0.0, gain: 0.0, speed: None };
    let s0 = 3.0 * 60.0 / 133.0;
    let tune = ClipTune {
        notes: vec![note(0.2, 0.9, 50.0), note(1.2, 2.0, 100.0), note(2.5, 3.0, -100.0), note(6.0, 7.0, 30.0)],
        pencil: vec![[1.0, 60.0], [2.1, 61.0], [6.5, 62.0]],
        reference: None,
    };
    put(&e, &[Clip { tune: Some(tune), ..a.clone() }]);
    e.make_unique_sample(a.id).unwrap();
    let t = clip(&e, a.id).tune.unwrap();
    assert_eq!(t.notes.iter().map(|n| n.shift).collect::<Vec<_>>(), [100.0, -100.0], "only what it plays");
    assert_eq!(t.notes[0].start, 0.0, "a note across the cut starts with the file");
    assert!((t.notes[1].start - (2.5 - s0)).abs() < 1e-3 && (t.notes[1].end - (3.0 - s0)).abs() < 1e-3);
    assert_eq!(t.pencil.len(), 1);
    assert!((f64::from(t.pencil[0][0]) - (2.1 - s0)).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn drift_and_pencil_keep_their_context_across_a_cut() {
    let (e, dir, _, [a, ..]) = setup("guard", false);
    let at = 3.0 * 60.0 / 133.0;
    let note = NoteEdit { start: 0.5, end: 2.0, shift: 0.0, drift: 1.0, formant: 0.0, gain: 0.0, speed: None };
    let pencil = vec![[(at - 0.01) as f32, 60.0], [(at + 0.01) as f32, 61.0]];
    let tune = ClipTune { notes: vec![note], pencil, reference: None };
    put(&e, &[Clip { tune: Some(tune), ..a.clone() }]);
    e.make_unique_sample(a.id).unwrap();
    let t = clip(&e, a.id).tune.unwrap();
    assert!((t.notes[0].end - t.notes[0].start - 1.5).abs() < 1e-6);
    assert_eq!(t.pencil.len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_new_file_goes_with_the_project() {
    let (e, dir, _, [a, ..]) = setup("save", false);
    let heard = song(&e);
    let id = e.make_unique_sample(a.id).unwrap();
    // undone, saved and redone: the file it had is still there to save
    assert!(e.undo());
    let path = dir.join("song.synkopa");
    e.save(&path).unwrap();
    assert!(e.redo());
    e.save(&path).unwrap();
    let saved = source(&e, id);
    assert!(Path::new(&saved.path).starts_with(dir.join("song Audio")), "it is stored next to the project: {}", saved.path);
    // a crash recovery copy names it too
    let copy = dir.join("copy.synkopa");
    e.save_copy(&copy).unwrap();
    for (file, recovered) in [(&path, false), (&copy, true)] {
        let e2 = Engine::new(Project::empty(), Arc::new(NoPlugins));
        let missing = if recovered { e2.open_recovered(file) } else { e2.open(file) }.unwrap();
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!(clip(&e2, a.id), clip(&e, a.id));
        assert_eq!((source(&e2, id).dur, source(&e2, id).ch), (saved.dur, 2));
        assert!(null(&heard, &song(&e2)) < 1e-6);
    }
    // a new one in a saved project is written there at once, and another project gets its own copy
    let id = e.make_unique_sample(70_002).unwrap();
    assert!(Path::new(&source(&e, id).path).starts_with(dir.join("song Audio")));
    let zip = dir.join("song.zip");
    e.export_project_zip(&zip, None).unwrap();
    assert!(zip.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn refuses_what_it_cannot_do_and_changes_nothing() {
    let (e, dir, _, [a, ..]) = setup("refuse", false);
    let pat = Clip { id: 70_100, kind: ClipKind::Pat, source: 1, start: 40.0, len: 4.0, offset: 0.0, ..a.clone() };
    let past = Clip { id: 70_101, start: 40.0, offset: 30.0, len: 2.0, ..a.clone() };
    put(&e, &[pat, past]);
    let before = (e.project(), e.revision());
    let says = |id: Id, what: &str| {
        let m = e.make_unique_sample(id).unwrap_err().to_string();
        assert!(m.contains(what), "{m}");
        assert_eq!((e.project(), e.revision()), before, "{what}: nothing changes");
    };
    says(999_999, "no such clip");
    says(70_100, "only an audio clip");
    says(70_101, "no part");
    // the audio folder cannot be made: a file has its name
    std::fs::write(dir.join("scratch"), b"in the way").unwrap();
    assert!(e.make_unique_sample(a.id).is_err());
    assert_eq!((e.project(), e.revision()), before, "a failed write changes nothing");
    std::fs::remove_file(dir.join("scratch")).unwrap();
    // it works once there is room again, and leaves no temporary file
    e.make_unique_sample(a.id).unwrap();
    assert!(no_temp_files(&dir.join("scratch")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clip_whose_file_is_missing_is_refused() {
    let (e, dir, _, [a, ..]) = setup("missing", false);
    let path = dir.join("song.synkopa");
    e.save(&path).unwrap();
    std::fs::remove_file(dir.join("guitar.wav")).unwrap();
    e.open(&path).unwrap();
    let before = e.project();
    assert!(e.make_unique_sample(a.id).unwrap_err().to_string().contains("missing"));
    assert_eq!(e.project(), before);
    assert!(no_temp_files(&dir));
    let _ = std::fs::remove_dir_all(dir);
}
