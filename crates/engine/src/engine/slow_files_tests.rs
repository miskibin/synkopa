//! Files are written, and plugins asked for their state, without the engine lock: the engine
//! answers meanwhile, and nothing that happens in between is lost.

use std::time::{Duration, Instant};

use super::*;
use crate::sources::write_wav;

const SR: u32 = 48_000;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wave-files-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An engine with `seconds` of a running take on track 1, its project saved in `dir`.
fn recording(dir: &Path, seconds: usize) -> (Arc<Engine>, Rt) {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    for (i, t) in p.tracks.iter_mut().enumerate() {
        t.arm = i == 0;
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.save(&dir.join("song.synkopa")).unwrap();
    let rt = e.create_rt(SR as f32, 256);
    e.set_transport(None, Some(false), Some(true), None);
    e.play(0.0);
    let mut c = e.core.lock();
    let t = c.take.as_mut().expect("a running take");
    t.start = 0.0;
    t.data = vec![0.2; seconds * SR as usize * 2];
    drop(c);
    (e, rt)
}

/// The longest wait for `state()` while `work` runs on another thread.
fn longest_wait<T: Send + 'static>(e: &Arc<Engine>, work: impl FnOnce(Arc<Engine>) -> T + Send + 'static) -> (T, Duration, Duration) {
    let e2 = e.clone();
    let t0 = Instant::now();
    let h = std::thread::spawn(move || work(e2));
    let mut worst = Duration::ZERO;
    while !h.is_finished() {
        let t = Instant::now();
        let _ = e.state();
        worst = worst.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
    (h.join().unwrap(), worst, t0.elapsed())
}

#[test]
fn stopping_a_long_take_does_not_block_the_engine() {
    let d = dir("stop");
    let (e, _rt) = recording(&d, 300);
    let (r, worst, all) = longest_wait(&e, |e| e.stop().map(|_| ()));
    r.unwrap();
    eprintln!("stop: longest state() {worst:.1?} of {all:.1?}");
    assert_eq!(e.project().clips.len(), 1, "the take is in the project when Stop returns");
    assert!(worst < all / 2, "the engine was held {worst:.1?} of the {all:.1?} the take took to write");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_first_save_with_long_recordings_does_not_block_the_engine() {
    let d = dir("save");
    let _ = std::fs::create_dir_all(scratch_dir());
    let scratch = scratch_dir().join(format!("slow files {}.wav", std::process::id()));
    write_wav(&scratch, &vec![0.2; 600 * SR as usize * 2], SR).unwrap();
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    e.import_audio(std::slice::from_ref(&scratch), Some((0, 0.0))).unwrap();
    let to = d.join("song.synkopa");
    let (r, worst, all) = longest_wait(&e, move |e| e.save(&to));
    let _ = std::fs::remove_file(&scratch);
    r.unwrap();
    eprintln!("save: longest state() {worst:.1?} of {all:.1?}");
    assert!(!e.state().dirty);
    assert!(Path::new(&e.project().sources.last().unwrap().path).starts_with(&d), "the project plays the copy next to it");
    assert!(worst < all / 2, "the engine was held {worst:.1?} of the {all:.1?} the save took");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_take_lands_on_the_song_as_it_is_after_edits_made_meanwhile() {
    let d = dir("edits");
    let (e, _rt) = recording(&d, 2);
    let cut = e.cut_take(&mut e.core.lock());
    assert!(cut.is_some());
    let bpm = e.project().bpm;
    let mut t = e.project().tracks[0].clone();
    t.name = "Lead".into();
    e.apply(&[Op::PutTrack { track: t }, Op::SetBpm { bpm: bpm * 2.0 }], false, None).unwrap();
    e.land_take(cut).unwrap();
    let p = e.project();
    assert_eq!(p.sources.last().unwrap().name, "Lead – Take 1");
    assert!((p.clips[0].len - 2.0 * bpm * 2.0 / 60.0).abs() < 1e-6, "two seconds at the new tempo, got {} beats", p.clips[0].len);
    assert!(e.undo());
    let p = e.project();
    assert!(p.clips.is_empty() && p.tracks[0].name == "Lead", "undo takes back the take alone");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn saving_and_new_project_wait_for_a_take_on_its_way() {
    let d = dir("wait");
    let (e, _rt) = recording(&d, 2);
    let cut = e.cut_take(&mut e.core.lock());
    let file = d.join("song.synkopa");
    let (e2, f2) = (e.clone(), file.clone());
    let h = std::thread::spawn(move || {
        e2.save(&f2).unwrap();
        e2.new_project(Project::empty()).unwrap();
    });
    std::thread::sleep(Duration::from_millis(100));
    assert!(!h.is_finished());
    e.land_take(cut).unwrap();
    h.join().unwrap();
    assert!(e.project().clips.is_empty(), "the take did not land in the new project");
    let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
    e.open(&file).unwrap();
    assert_eq!(e.project().clips.len(), 1, "the saved song has the take");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn play_pressed_while_the_song_end_lands_a_take_keeps_its_own_recording() {
    let d = dir("end");
    let (e, _rt) = recording(&d, 60);
    e.midi_configure(None, true);
    e.shared().stopped_at_end.store(true, Relaxed);
    let e2 = e.clone();
    let h = std::thread::spawn(move || e2.housekeeping(1));
    while e.core.lock().take.is_some() {
        std::thread::yield_now();
    }
    e.play(0.0);
    h.join().unwrap();
    assert_eq!(e.project().clips.len(), 1, "the first take landed");
    assert!(e.core.lock().take.is_some(), "the second one is recording");
    assert!(e.midi_take.lock().rec.is_some(), "its notes too");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_take_that_cannot_be_written_holds_nothing_up() {
    let d = dir("fail");
    let (e, _rt) = recording(&d, 2);
    // a file where the audio folder belongs
    std::fs::write(d.join("song Audio"), "x").unwrap();
    let before = e.project();
    assert!(e.stop().is_err());
    assert_eq!(e.project().tracks, before.tracks);
    assert_eq!(e.core.lock().landing, 0);
    e.new_project(Project::empty()).unwrap();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_refused_side_file_leaves_nothing_behind() {
    let d = dir("side");
    drop(SideFile::write(&d, &[0.0; 64], SR).unwrap());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    let a = SideFile::write(&d, &[0.0; 64], SR).unwrap().land("x").unwrap();
    let b = SideFile::write(&d, &[0.0; 64], SR).unwrap().land("x").unwrap();
    assert_ne!(a, b, "a landed file never replaces another");
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_edit_made_during_a_save_stays_unsaved() {
    let d = dir("during");
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    let file = d.join("song.synkopa");
    let stop = Arc::new(AtomicBool::new(false));
    let (e2, s2) = (e.clone(), stop.clone());
    let edits = std::thread::spawn(move || {
        // every edit gives the track a name it never had
        let mut track = e2.project().tracks[0].clone();
        for k in 0.. {
            if s2.load(Relaxed) {
                break;
            }
            track.name = format!("edit {k}");
            e2.apply(&[Op::PutTrack { track: track.clone() }], false, None).unwrap();
        }
    });
    for _ in 0..40 {
        e.save(&file).unwrap();
    }
    stop.store(true, Relaxed);
    edits.join().unwrap();
    let saved = Engine::new(Project::empty(), Arc::new(NoPlugins));
    saved.open(&file).unwrap();
    let s = e.state();
    assert_eq!(s.dirty, saved.project().tracks[0].name != s.project.tracks[0].name, "clean means the file holds this song");
    e.save(&file).unwrap();
    assert!(!e.state().dirty);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn undo_steps_share_one_copy_of_a_plugin_state() {
    let mut p = Project::routed();
    let plugin = PluginRef {
        format: "vst3".into(),
        path: "x".into(),
        cid: "y".into(),
        name: "Z".into(),
        vendor: String::new(),
        state: Some("A".repeat(1 << 20).into()),
    };
    let mut fx = crate::catalog::new_fx(7000, FxKind::Plugin, p.bpm);
    fx.plugin = Some(plugin.clone());
    let insert = p.inserts[1].id;
    p.inserts[1].fx.push(fx);
    p.channels.push(Channel::new(7001, "Z", "#4ea8c9", ChannelSrc::Plugin { plugin }));
    let e = Engine::new(p, Arc::new(NoPlugins));
    for k in 0..20 {
        // as the screen sends it: the whole slot and channel, with states of their own
        let p = e.project();
        let mut fx = p.inserts[1].fx.iter().find(|f| f.id == 7000).unwrap().clone();
        fx.bypass = k % 2 == 0;
        let mut channel = p.channels.iter().find(|c| c.id == 7001).unwrap().clone();
        channel.vol = 0.3 + k as f32 * 0.01;
        let ops: Vec<Op> = serde_json::from_str(
            &serde_json::to_string(&[Op::PutFx { insert_id: insert, fx, index: None }, Op::PutChannel { channel, index: None }]).unwrap(),
        )
        .unwrap();
        e.apply(&ops, false, None).unwrap();
    }
    let c = e.core.lock();
    assert_eq!(c.undo.len(), 20);
    let mut copies = HashSet::new();
    for p in c.undo.iter().map(|s| &s.project).chain([&c.project]) {
        copies.insert(p.inserts[1].fx.iter().find(|f| f.id == 7000).unwrap().plugin.as_ref().unwrap().state.as_ref().unwrap().as_ptr());
        match &p.channels.iter().find(|c| c.id == 7001).unwrap().src {
            ChannelSrc::Plugin { plugin } => copies.insert(plugin.state.as_ref().unwrap().as_ptr()),
            _ => unreachable!(),
        };
    }
    // the slot and the channel start from one state, and nothing ever changed it
    assert_eq!(copies.len(), 1, "one copy over 20 undo steps");
}

/// A plugin that takes its time to say what state it is in.
#[derive(Default)]
struct SlowPlugin {
    instance: std::sync::atomic::AtomicU64,
    /// The slot gets a new instance while the state is read.
    replaced: AtomicBool,
    /// It answers only once this is off, however long that takes.
    held: AtomicBool,
    /// It was asked for its state.
    asked: AtomicBool,
}

const READ: Duration = Duration::from_millis(400);

/// Waits for `done`; the limit only keeps a broken engine from hanging the tests.
fn wait_for(done: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !done() && t0.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl PluginFactory for SlowPlugin {
    fn create(&self, _: Id, p: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Processor>, String> {
        Err(p.name.clone())
    }
    fn state(&self, _: Id) -> Option<String> {
        self.asked.store(true, Relaxed);
        if self.held.load(Relaxed) {
            wait_for(|| !self.held.load(Relaxed));
        } else {
            std::thread::sleep(READ);
        }
        if self.replaced.load(Relaxed) {
            self.instance.fetch_add(1, Relaxed);
        }
        Some("live".into())
    }
    fn instance(&self, _: Id) -> Option<u64> {
        Some(self.instance.load(Relaxed))
    }
}

fn slow_plugin_song() -> (Arc<Engine>, Arc<SlowPlugin>) {
    let plugin = PluginRef {
        format: "vst3".into(),
        path: "x".into(),
        cid: "y".into(),
        name: "Z".into(),
        vendor: String::new(),
        state: Some("saved".into()),
    };
    let mut p = Project::routed();
    p.channels.push(Channel::new(7001, "Z", "#4ea8c9", ChannelSrc::Plugin { plugin }));
    let host = Arc::new(SlowPlugin::default());
    (Engine::new(p, host.clone()), host)
}

fn plugin_state(p: &Project) -> String {
    p.channel(7001).unwrap().plugin().unwrap().state.as_deref().unwrap().to_owned()
}

#[test]
fn a_slow_plugin_does_not_block_the_engine() {
    let d = dir("plugin");
    let file = d.join("song.synkopa");
    type Work = Box<dyn FnOnce(Arc<Engine>) + Send>;
    let (save, copy, zip) = (file.clone(), d.join("copy.synkopa"), d.join("song.zip"));
    let works: [(&str, Work); 4] = [
        ("save", Box::new(move |e| e.save(&save).unwrap())),
        ("recovery copy", Box::new(move |e| e.save_copy(&copy).unwrap())),
        ("zip", Box::new(move |e| e.export_project_zip(&zip, None).unwrap())),
        ("audio device", Box::new(|e| drop(e.create_rt(SR as f32, 256)))),
    ];
    for (what, work) in works {
        let (e, _) = slow_plugin_song();
        let ((), worst, all) = longest_wait(&e, work);
        eprintln!("{what}: longest state() {worst:.1?} of {all:.1?}");
        assert!(all >= READ, "{what} reads the plugin");
        assert!(worst < READ / 2, "{what} held the engine for {worst:.1?}");
        if what != "zip" {
            assert_eq!(plugin_state(&e.project()), "live", "{what}");
        }
    }
    let saved = Engine::new(Project::empty(), Arc::new(NoPlugins));
    saved.open(&file).unwrap();
    assert_eq!(plugin_state(&saved.project()), "live", "the file has what the plugin held");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_state_read_from_a_replaced_plugin_is_not_kept() {
    let d = dir("replaced");
    let (e, host) = slow_plugin_song();
    host.replaced.store(true, Relaxed);
    e.save(&d.join("song.synkopa")).unwrap();
    assert_eq!(plugin_state(&e.project()), "saved", "the new instance started from this one");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_project_opened_while_a_plugin_answers_is_not_written_over_the_one_being_saved() {
    let d = dir("other");
    let other = d.join("other.synkopa");
    Engine::new(Project::empty(), Arc::new(NoPlugins)).save(&other).unwrap();
    type Work = fn(&Engine, &Path) -> Result<(), EngineError>;
    let works: [(&str, Work); 3] =
        [("save", |e, p| e.save(p)), ("copy", |e, p| e.save_copy(p)), ("zip", |e, p| e.export_project_zip(p, None))];
    for (what, work) in works {
        let (e, host) = slow_plugin_song();
        host.held.store(true, Relaxed);
        let to = d.join(what);
        let (e2, to2) = (e.clone(), to.clone());
        let h = std::thread::spawn(move || work(&e2, &to2));
        // the other project opens while the plugin is being asked, however slow the machine is
        wait_for(|| host.asked.load(Relaxed));
        assert!(host.asked.load(Relaxed), "{what} asks the plugin");
        e.open(&other).unwrap();
        host.held.store(false, Relaxed);
        assert!(h.join().unwrap().is_err(), "{what} says it did not happen");
        assert!(!to.exists(), "{what} wrote nothing");
        assert_eq!(e.state().path.as_deref(), Some(other.display().to_string().as_str()), "{what}");
    }
    let _ = std::fs::remove_dir_all(d);
}
