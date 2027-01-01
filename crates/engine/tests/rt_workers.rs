//! Multi-core playback: a stream whose synth instances and insert chains run on worker
//! threads sounds exactly like a single-threaded one, and neither the audio thread nor the
//! workers allocate while it plays.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::*;

// ---- allocation counter: the test thread (the "callback") and the pool's `wave-audio-*` threads
static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// 0 = not looked up yet, 1 = an audio worker, 2 = another thread.
    static ROLE: Cell<u8> = const { Cell::new(0) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn note_alloc() {
    if !COUNTING.load(SeqCst) {
        return;
    }
    let _ = ROLE.try_with(|role| {
        if role.get() == 0 && !BUSY.with(|b| b.replace(true)) {
            // looking the name up may allocate itself: BUSY keeps that out of the count
            let audio = std::thread::current().name().is_some_and(|n| n.starts_with("wave-audio"));
            role.set(if audio { 1 } else { 2 });
            BUSY.with(|b| b.set(false));
        }
        if role.get() == 1 || ARMED.with(|a| a.get()) {
            ALLOCS.fetch_add(1, SeqCst);
        }
    });
}

struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note_alloc();
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note_alloc();
        System.realloc(p, l, n)
    }
}
#[global_allocator]
static A: Counting = Counting;

/// The allocation count is process-wide (any `wave-audio` thread counts): the tests here run
/// one at a time, so one test's threads starting up never count against another's.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const SR: f32 = 48000.0;
const BLOCK: usize = 256;

/// 8 synth channels on 8 inserts with effect chains, plus the master chain.
fn project() -> Project {
    let mut p = Project::routed();
    let presets: Vec<&str> = poly::catalog().presets.iter().map(|x| x.name).collect();
    let chains: [&[FxKind]; 4] =
        [&[FxKind::Eq, FxKind::Comp], &[FxKind::Sat, FxKind::Delay], &[FxKind::Chorus, FxKind::Reverb], &[FxKind::Eq, FxKind::Limit]];
    while p.inserts.len() < 9 {
        let id = p.alloc_id();
        p.inserts.push(Insert {
            id,
            name: format!("Bus {id}"),
            color: "#4f8ef7".into(),
            vol: VOL_UNITY,
            pan: 0.0,
            width: 1.0,
            muted: false,
            solo: false,
            fx: vec![],
            sends: vec![],
            master: true,
            eq: Default::default(),
        });
    }
    for k in 1..9 {
        let fx: Vec<Fx> = chains[k % 4].iter().map(|kind| new_fx(p.alloc_id(), *kind, p.bpm)).collect();
        p.inserts[k].fx = fx;
    }
    let mut notes = vec![];
    for k in 0..8 {
        let id = p.alloc_id();
        let name = presets[(k * 5) % presets.len()];
        p.channels.push(Channel {
            func: Default::default(),
            midi_out: None,
            frozen: false,
            id,
            name: name.into(),
            color: "#9b7cf8".into(),
            src: ChannelSrc::Synth { synth: poly::preset_state(name).unwrap() },
            vol: VOL_UNITY,
            pan: (k as f32 - 3.5) / 4.0,
            mute: false,
            solo: false,
            insert: Some(p.inserts[1 + k].id),
            root: 60,
            group: None,
            harmony_of: None,
        });
        for s in 0..8 {
            notes.push(Note::new(id, (s * 4) as f32, 3.0, Some(48 + ((k * 3 + s * 5) % 24) as u8)));
        }
    }
    let pid = p.alloc_id();
    p.patterns = vec![Pattern {
        id: pid,
        name: "P".into(),
        color: "#4f8ef7".into(),
        len: 8.0,
        min_len: 8.0,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: std::collections::BTreeMap::new(),
        channel_rates: std::collections::BTreeMap::new(),
        channel_loop_modes: std::collections::BTreeMap::new(),
    }];
    let cid = p.alloc_id();
    p.clips = vec![Clip {
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        id: cid,
        track: 0,
        start: 0.0,
        len: 8.0,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: pid,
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
    }];
    p
}

/// [`project`] with only `synths` of its synths, and two channels of sampler-pool voices
/// (ten-note chords) that share inserts with the first two.
fn with_voices(synths: usize) -> Project {
    let mut p = project();
    let mut left = synths;
    for c in p.channels.iter_mut().filter(|c| matches!(c.src, ChannelSrc::Synth { .. })) {
        c.mute = left == 0;
        left = left.saturating_sub(1);
    }
    for k in 0..2 {
        let id = p.alloc_id();
        let mut ch = Channel::new(id, "Box", "#cf8e52", ChannelSrc::MusicBox { music_box: Default::default() });
        ch.insert = Some(p.inserts[1 + k].id);
        p.channels.push(ch);
        for s in 0..4 {
            p.patterns[0].notes.extend((0..10).map(|j| Note::new(id, (s * 8) as f32, 6.0, Some(50 + (j * 3 + k * 2) as u8))));
        }
    }
    p
}

/// Plays the project from the start for `blocks` blocks on a stream with `workers` threads.
fn play(workers: usize, blocks: usize, count: bool) -> (Vec<f32>, u64, usize) {
    play_project(project(), workers, blocks, count)
}

fn play_project(p: Project, workers: usize, blocks: usize, count: bool) -> (Vec<f32>, u64, usize) {
    play_engine(&Engine::new(p, Arc::new(NoPlugins)), workers, blocks, count)
}

fn play_engine(e: &Arc<Engine>, workers: usize, blocks: usize, count: bool) -> (Vec<f32>, u64, usize) {
    e.set_render_workers(workers);
    let mut rt = e.create_rt(SR, BLOCK);
    let pool_threads = rt.workers();
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    // the first blocks take in the graph and the instances (and may warm up lazily)
    for _ in 0..8 {
        rt.process(&mut l, &mut r, None);
    }
    // the pool's threads allocate while they start (Windows converts the thread name for
    // SetThreadDescription): on a busy machine that can happen after the warm-up blocks, so
    // give them time to start and warm up again before anything is counted
    std::thread::sleep(std::time::Duration::from_millis(250));
    for _ in 0..8 {
        rt.process(&mut l, &mut r, None);
    }
    let mut out = Vec::with_capacity(blocks * BLOCK * 2);
    let mut allocs = 0;
    for _ in 0..blocks {
        if count {
            ALLOCS.store(0, SeqCst);
            ARMED.with(|a| a.set(true));
            COUNTING.store(true, SeqCst);
        }
        rt.process(&mut l, &mut r, None);
        if count {
            COUNTING.store(false, SeqCst);
            ARMED.with(|a| a.set(false));
            allocs += ALLOCS.load(SeqCst);
        }
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
    }
    let _ = e.stop();
    (out, allocs, pool_threads)
}

#[test]
fn workers_sound_exactly_like_one_thread() {
    let _serial = serial();
    let blocks = (SR as usize * 4) / BLOCK; // 4 s: notes start, sustain, release, effect tails
    let (one, _, t1) = play(1, blocks, false);
    let (many, _, t4) = play(4, blocks, false);
    assert_eq!(t1, 0);
    assert_eq!(t4, 3);
    assert!(one.iter().any(|x| x.abs() > 1e-3), "the project is silent");
    let diff = one.iter().zip(&many).filter(|(a, b)| a.to_bits() != b.to_bits()).count();
    assert_eq!(diff, 0, "{diff} samples differ between 1 and 4 threads");
}

/// The sampler's voices render beside the synths: with many synths or with one, in the same
/// inserts, the mix is the one a single thread makes, and nothing allocates.
#[test]
fn voices_beside_the_synths_sound_exactly_like_one_thread() {
    let _serial = serial();
    let blocks = (SR as usize * 4) / BLOCK;
    let (voices, ..) = play_project(with_voices(0), 1, blocks, false);
    assert!(voices.iter().any(|x| x.abs() > 1e-3), "the voices are silent");
    for synths in [8, 1] {
        let (one, ..) = play_project(with_voices(synths), 1, blocks, false);
        let (many, allocs, _) = play_project(with_voices(synths), 4, blocks, true);
        let diff = one.iter().zip(&many).filter(|(a, b)| a.to_bits() != b.to_bits()).count();
        assert_eq!(diff, 0, "{synths} synths: {diff} samples differ between 1 and 4 threads");
        assert_eq!(allocs, 0, "{synths} synths: the audio thread or a worker allocated");
    }
}

#[test]
fn flute_live_returns_and_steals_do_not_allocate() {
    let _serial = serial();
    let mut c = flute::FluteInst::from_knobs(1, &FluteState::default().values(), SR, piano::hall::Ir::none());
    let dest = synth::Dest::Track(0);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    ALLOCS.store(0, SeqCst);
    ARMED.with(|a| a.set(true));
    COUNTING.store(true, SeqCst);
    c.key_down(60, 0.8, dest);
    for _ in 0..8 {
        c.render_into(&mut l, &mut r);
    }
    c.key_down(62, 0.8, dest);
    c.render_into(&mut l, &mut r);
    c.key_up(62);
    c.render_into(&mut l, &mut r);
    for key in 63..80 {
        c.key_down(key, 0.8, dest);
        c.render_into(&mut l, &mut r);
    }
    c.silence();
    COUNTING.store(false, SeqCst);
    ARMED.with(|a| a.set(false));
    assert_eq!(ALLOCS.load(SeqCst), 0);
}

#[test]
fn workers_do_not_allocate_while_playing() {
    let _serial = serial();
    let (_, allocs, threads) = play(4, 400, true);
    assert_eq!(threads, 3);
    assert_eq!(allocs, 0, "the audio thread or a worker allocated");
}

// ---- plugin instruments: heavy ones render side by side

mod plugins {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    /// Where the instances ran, per class id: on the callback's thread, elsewhere.
    #[derive(Default)]
    struct Ran {
        here: AtomicUsize,
        elsewhere: AtomicUsize,
        running: AtomicUsize,
        /// Most instances inside `process` at once while a one-core instance was.
        beside_one_core: AtomicUsize,
    }

    /// A decaying tone per note that takes `work` to render.
    struct Tone {
        level: f32,
        phase: f32,
        freq: f32,
        work: Duration,
        one_core: bool,
        callback: std::thread::ThreadId,
        ran: Arc<Ran>,
    }

    impl Instrument for Tone {
        fn prepare(&mut self, _: f32, _: usize) {}
        fn process(&mut self, events: &[InstEvent], l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
            let beside = self.ran.running.fetch_add(1, SeqCst);
            let here = std::thread::current().id() == self.callback;
            if here { &self.ran.here } else { &self.ran.elsewhere }.fetch_add(1, SeqCst);
            for i in 0..l.len() {
                for e in events.iter().filter(|e| e.offset as usize == i) {
                    if let InstMsg::NoteOn { key, vel, .. } = e.msg {
                        (self.level, self.freq) = (vel * 0.1, f32::from(key) * 0.0021);
                    }
                }
                self.phase = (self.phase + self.freq).fract();
                self.level *= 0.9999;
                l[i] = (self.phase * std::f32::consts::TAU).sin() * self.level;
                r[i] = l[i] * 0.7;
            }
            let t0 = Instant::now();
            while t0.elapsed() < self.work {
                std::hint::spin_loop();
            }
            if self.one_core {
                self.ran.beside_one_core.fetch_max(beside, SeqCst);
            }
            self.ran.running.fetch_sub(1, SeqCst);
        }
        fn one_core(&self) -> bool {
            self.one_core
        }
    }

    struct Tones {
        work: Duration,
        callback: std::thread::ThreadId,
        many: Arc<Ran>,
    }

    impl PluginFactory for Tones {
        fn create(&self, _: Id, _: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Processor>, String> {
            Err("instruments only".into())
        }
        fn create_instrument(&self, _: Id, p: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Instrument>, String> {
            let one_core = p.cid == "one";
            Ok(Box::new(Tone {
                level: 0.0,
                phase: 0.0,
                freq: 0.0,
                work: self.work,
                one_core,
                callback: self.callback,
                ran: Arc::clone(&self.many),
            }))
        }
        fn release(&self, _: Id) {}
        fn state(&self, _: Id) -> Option<String> {
            None
        }
    }

    /// The synth project with its channels hosting plugins instead: `ones` of them keep to one core.
    fn hosted(ones: usize) -> Project {
        let mut p = project();
        for (i, c) in p.channels.iter_mut().take(6).enumerate() {
            c.src = ChannelSrc::Plugin {
                plugin: PluginRef {
                    format: "vst3".into(),
                    path: "/toy.vst3".into(),
                    cid: if i < ones { "one" } else { "many" }.into(),
                    name: "Toy".into(),
                    vendor: String::new(),
                    state: None,
                },
            };
        }
        p.channels.truncate(6);
        p
    }

    fn run(ones: usize, work: Duration, workers: usize) -> (Vec<f32>, u64, Arc<Ran>) {
        let ran = Arc::new(Ran::default());
        let e = Engine::new(hosted(ones), Arc::new(Tones { work, callback: std::thread::current().id(), many: Arc::clone(&ran) }));
        let (out, allocs, _) = play_engine(&e, workers, 200, workers > 1);
        (out, allocs, ran)
    }

    #[test]
    fn heavy_instruments_share_the_cores_and_sound_exactly_like_one_thread() {
        let _serial = serial();
        let heavy = Duration::from_micros(150);
        let (one, _, ran) = run(1, heavy, 1);
        assert!(one.iter().any(|x| x.abs() > 1e-3), "the instruments are silent");
        assert_eq!(ran.elsewhere.load(SeqCst), 0);
        let (many, allocs, ran) = run(1, heavy, 4);
        assert!(ran.elsewhere.load(SeqCst) > 0, "nothing was shared");
        assert_eq!(ran.beside_one_core.load(SeqCst), 0, "an instrument ran beside one kept on one core");
        let diff = one.iter().zip(&many).filter(|(a, b)| a.to_bits() != b.to_bits()).count();
        assert_eq!(diff, 0, "{diff} samples differ between 1 and 4 threads");
        assert_eq!(allocs, 0, "the audio thread or a worker allocated");
    }

    #[test]
    fn instruments_kept_on_one_core_never_leave_the_audio_thread() {
        let _serial = serial();
        let (_, _, ran) = run(6, Duration::from_micros(150), 4);
        assert!(ran.here.load(SeqCst) > 0);
        assert_eq!(ran.elsewhere.load(SeqCst), 0);
    }
}

// ---- Community effects: live slots run their guest code on worker threads, never here

mod community {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU8;
    use wave_community_dsp::{
        build_reference_package_zip, guest_calls_outside_live_workers, live_delay_for, verify_package_zip, CommunityDspInstance,
        LiveCommunity, VerifiedPackage, WorkerStall,
    };
    use wave_engine::model::CommunityRef;
    use wave_engine::processor::{ParamBlock, ProcessCtx, Processor, METERS};

    /// What the app's registry builds for a live slot: the worker-backed instance.
    struct LiveProc {
        lane: LiveCommunity,
        stats: Arc<Stats>,
    }

    /// What the tests read of every live slot's lane, summed.
    #[derive(Default)]
    struct Stats {
        hits: AtomicU64,
        missed: AtomicU64,
        /// The latest `missed_until` of any slot (samples since its last reset).
        missed_until: AtomicU64,
        resets: AtomicU64,
        stalls: std::sync::Mutex<Vec<WorkerStall>>,
        latency: std::sync::Mutex<Vec<(Id, Arc<std::sync::atomic::AtomicUsize>)>>,
    }
    impl Processor for LiveProc {
        fn prepare(&mut self, sr: f32, max_block: usize) {
            self.lane.prepare(sr, max_block);
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &ProcessCtx) {
            let before = self.lane.stats();
            self.lane.process(l, r);
            let after = self.lane.stats();
            self.stats.hits.fetch_add(after.hits - before.hits, SeqCst);
            self.stats.missed.fetch_add(after.missed_samples - before.missed_samples, SeqCst);
            self.stats.missed_until.fetch_max(after.missed_until, SeqCst);
        }
        fn device_period(&mut self, frames: usize) {
            self.lane.set_period(frames);
        }
        fn set_params(&mut self, params: &ParamBlock) {
            for (i, &v) in params.values.iter().enumerate().take(4) {
                self.lane.set_param_index(i, v);
            }
        }
        fn reset(&mut self) {
            self.lane.reset();
            self.stats.resets.fetch_add(1, SeqCst);
        }
        fn latency_samples(&self) -> usize {
            self.lane.latency_samples()
        }
        fn meters(&self, out: &mut [f32; METERS]) {
            self.lane.meters(out);
        }
    }

    struct Host {
        pkg: Arc<VerifiedPackage>,
        stats: Arc<Stats>,
    }

    impl Stats {
        /// Stalls (or frees) every live slot's worker.
        fn stall(&self, on: bool) {
            for s in self.stalls.lock().unwrap().iter() {
                s.set(on);
            }
        }
    }
    impl PluginFactory for Host {
        fn create(&self, _: Id, _: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Processor>, String> {
            Err("no plugins here".into())
        }
        fn create_community(
            &self,
            fx_id: Id,
            c: &CommunityRef,
            sr: f32,
            max_block: usize,
            live: bool,
        ) -> Result<Box<dyn Processor>, String> {
            assert!(live, "only the live stream is built here");
            assert_eq!(c.sha256, self.pkg.sha256);
            let inst = CommunityDspInstance::from_package(&self.pkg, sr, max_block)?;
            let lane = LiveCommunity::start(inst, 4, max_block, Arc::new(AtomicU8::new(0)))?;
            self.stats.stalls.lock().unwrap().extend(lane.worker_stall());
            self.stats.latency.lock().unwrap().push((fx_id, lane.latency_handle()));
            Ok(Box::new(LiveProc { lane, stats: self.stats.clone() }))
        }
        // what the app's factory answers: the lane's latency as it follows the callback
        fn latency(&self, fx_id: Id) -> Option<usize> {
            let all = self.stats.latency.lock().unwrap();
            all.iter().rev().find(|(id, _)| *id == fx_id).map(|(_, l)| l.load(SeqCst))
        }
        fn community_param_ids(&self, _: &CommunityRef) -> Option<Vec<String>> {
            Some(self.pkg.manifest.params.iter().map(|p| p.id.clone()).collect())
        }
    }

    fn community_fx(p: &mut Project, pkg: &VerifiedPackage) -> Fx {
        let id = p.alloc_id();
        let params: BTreeMap<String, f64> = pkg.manifest.params.iter().map(|q| (q.id.clone(), q.default)).collect();
        Fx {
            id,
            kind: FxKind::Community,
            bypass: false,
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

    /// The synth project with one live Community slot last on the master, after `before`
    /// (and no other latency): what the master chain delays besides the slot is `before`'s.
    fn master_slot(before: &[FxKind]) -> (Arc<Engine>, Arc<Stats>, Id) {
        let pkg = Arc::new(verify_package_zip(&build_reference_package_zip()).unwrap());
        let mut p = project();
        for ins in p.inserts.iter_mut() {
            ins.fx.clear();
        }
        for kind in before {
            let mut fx = new_fx(p.alloc_id(), *kind, p.bpm);
            if *kind == FxKind::Rider {
                fx.params.insert("look".into(), 0.0); // the short look-ahead
            }
            p.inserts[0].fx.push(fx);
        }
        let fx = community_fx(&mut p, &pkg);
        let id = fx.id;
        p.inserts[0].fx.push(fx);
        let stats = Arc::new(Stats::default());
        let e = Engine::new(p, Arc::new(Host { pkg, stats: stats.clone() }));
        (e, stats, id)
    }

    /// One callback, then about its own length of wall-clock time for the workers.
    fn callback(rt: &mut Rt, l: &mut [f32], r: &mut [f32]) -> f32 {
        rt.process(l, r, None);
        std::thread::sleep(std::time::Duration::from_secs_f32(l.len() as f32 / SR));
        l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn an_instant_start_plays_a_community_slot_wet_from_its_first_audible_sample() {
        let _serial = serial();
        // a look-ahead before the slot: a long pre-roll, most of it rendered ahead of the clock
        let (e, stats, _) = master_slot(&[FxKind::Rider]);
        let mut rt = e.create_rt(SR, BLOCK);
        // what the device stream does: after Play the music is heard at once (an unbounded
        // budget renders the part that may run ahead in the first callback, whatever the
        // machine's speed, so only the held real-time part has to pass with the clock)
        rt.set_instant_start(Some(f32::INFINITY));
        let delay = live_delay_for(BLOCK);
        let latency = e.playback_latency();
        assert!(latency > delay + 4 * BLOCK, "latency {latency}");
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        let mut first = None;
        for k in 0..200 {
            // the worst case: the slot's worker gets no CPU while a callback renders (the
            // pre-roll after Play included), only between callbacks
            stats.stall(true);
            rt.process(&mut l, &mut r, None);
            stats.stall(false);
            std::thread::sleep(std::time::Duration::from_secs_f32(BLOCK as f32 / SR));
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
            if peak > 1e-4 && first.is_none() {
                first = Some(k);
            }
        }
        let _ = e.stop();
        let first = first.expect("the project is silent");
        // the worker's delay passed in real time (muted), not rendered ahead of the clock: the
        // slot is last on the master, so the sample it puts out at `latency` (since Play, which
        // is its first block) is the first one heard. Dry ones before that were not heard; from
        // there on every one is the worker's result
        let until = stats.missed_until.load(SeqCst);
        assert!(until <= latency as u64, "the slot played dry {} samples into the audible output", until - latency as u64);
        assert!(stats.hits.load(SeqCst) > 0);
        // and the rest of the pre-roll still runs ahead of the clock: the music starts well
        // before the whole latency could pass in real time
        assert!((first + 1) * BLOCK + delay < latency, "first audible callback {first}");
    }

    #[test]
    fn callbacks_longer_than_the_block_grow_the_slot_delay_and_the_compensation() {
        let _serial = serial();
        let (e, stats, id) = master_slot(&[]);
        let mut rt = e.create_rt(SR, BLOCK);
        assert_eq!(e.playback_latency(), live_delay_for(BLOCK));
        e.play(0.0);
        // the device delivers 4 blocks per callback (a default buffer larger than planned)
        let period = 4 * BLOCK;
        let (mut l, mut r) = (vec![0f32; period], vec![0f32; period]);
        for _ in 0..4 {
            callback(&mut rt, &mut l, &mut r);
        }
        let wanted = live_delay_for(period);
        // The audio thread must have published the new slot delay, independently of
        // which control-side poll wins. Housekeeping polls the same handles; on a
        // slower runner it can already have re-planned while the callbacks ran.
        let announced = stats.latency.lock().unwrap().iter().rev().find(|(fx, _)| *fx == id).unwrap().1.load(SeqCst);
        assert_eq!(announced, wanted, "the slot did not publish its grown delay");
        // A poll's boolean says whether *that call* observed a change, not whether
        // compensation is correct. If housekeeping has updated the handle but is
        // still installing its graph, wait only for the observable state to land.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while e.playback_latency() != wanted {
            e.refresh_plugin_latency();
            assert!(std::time::Instant::now() < deadline, "compensation did not follow the slot delay");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let state = e.state();
        assert_eq!(state.playback_latency, wanted as u64);
        let expected_ms = wanted as f32 * 1000.0 / SR;
        assert!((state.fx_latency_ms[&id] - expected_ms).abs() < 0.01, "slot latency did not reach the UI");
        let missed = stats.missed.load(SeqCst);
        // steady state: the worker runs only between callbacks, and no chunk plays dry
        for _ in 0..60 {
            stats.stall(true);
            rt.process(&mut l, &mut r, None);
            stats.stall(false);
            std::thread::sleep(std::time::Duration::from_secs_f32(period as f32 / SR));
        }
        let _ = e.stop();
        assert_eq!(stats.missed.load(SeqCst), missed, "chunks played dry at 4-block callbacks");
        assert!(stats.hits.load(SeqCst) > 0);
    }

    #[test]
    fn a_community_slot_restarts_clean_after_blocks_it_skipped() {
        let _serial = serial();
        let (e, stats, id) = master_slot(&[]);
        let mut rt = e.create_rt(SR, BLOCK);
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        for _ in 0..40 {
            callback(&mut rt, &mut l, &mut r);
        }
        let put = |f: &dyn Fn(&mut Fx)| {
            let mut fx = e.project().find_fx(id).unwrap().1.clone();
            f(&mut fx);
            e.apply(&[Op::PutFx { insert_id: 0, fx, index: None }], false, None).unwrap();
        };
        let base = stats.resets.load(SeqCst);
        // Mix at 0: the slot is not run at all
        put(&|f| f.mix = 0.0);
        for _ in 0..20 {
            callback(&mut rt, &mut l, &mut r);
        }
        assert_eq!(stats.resets.load(SeqCst), base, "nothing runs, nothing resets");
        put(&|f| f.mix = 1.0);
        for _ in 0..20 {
            callback(&mut rt, &mut l, &mut r);
        }
        assert_eq!(stats.resets.load(SeqCst), base + 1, "back from Mix 0 without a reset");
        // bypassed until the ramp-out is over, then on again
        put(&|f| f.bypass = true);
        for _ in 0..40 {
            callback(&mut rt, &mut l, &mut r);
        }
        put(&|f| f.bypass = false);
        for _ in 0..40 {
            callback(&mut rt, &mut l, &mut r);
        }
        assert_eq!(stats.resets.load(SeqCst), base + 2, "back from bypass without a reset");
        // running on without gaps never resets
        for _ in 0..40 {
            callback(&mut rt, &mut l, &mut r);
        }
        assert_eq!(stats.resets.load(SeqCst), base + 2);
        assert_eq!(stats.missed.load(SeqCst), 0, "the slot played dry");
        let _ = e.stop();
    }

    #[test]
    fn live_community_slots_neither_allocate_nor_run_guest_code_on_audio_threads() {
        let _serial = serial();
        let pkg = Arc::new(verify_package_zip(&build_reference_package_zip()).unwrap());
        let mut p = project();
        // a Community slot on every synth insert and on the master
        for k in 0..9 {
            let fx = community_fx(&mut p, &pkg);
            p.inserts[k].fx.push(fx);
        }
        let stats = Arc::new(Stats::default());
        let e = Engine::new(p, Arc::new(Host { pkg: pkg.clone(), stats: stats.clone() }));
        e.set_render_workers(4);
        let mut rt = e.create_rt(SR, BLOCK);
        assert_eq!(rt.workers(), 3);
        // every Community slot's worker delay is compensated as plugin latency
        assert!(e.playback_latency() >= live_delay_for(BLOCK), "latency {}", e.playback_latency());
        e.play(0.0);
        let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        for _ in 0..8 {
            rt.process(&mut l, &mut r, None);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        for _ in 0..8 {
            rt.process(&mut l, &mut r, None);
        }
        let guest_before = guest_calls_outside_live_workers();
        let mut allocs = 0;
        let mut heard = 0.0f32;
        for _ in 0..400 {
            ALLOCS.store(0, SeqCst);
            ARMED.with(|a| a.set(true));
            COUNTING.store(true, SeqCst);
            rt.process(&mut l, &mut r, None);
            COUNTING.store(false, SeqCst);
            ARMED.with(|a| a.set(false));
            allocs += ALLOCS.load(SeqCst);
            heard = heard.max(l.iter().fold(0.0, |m, x| m.max(x.abs())));
            // about real time, so the workers keep up and the wet signal plays
            std::thread::sleep(std::time::Duration::from_micros(2_000));
        }
        let _ = e.stop();
        assert_eq!(allocs, 0, "the audio thread or a pool worker allocated with Community slots live");
        assert_eq!(guest_calls_outside_live_workers(), guest_before, "guest code ran outside the Community workers");
        assert!(stats.hits.load(SeqCst) > 0, "no worker result was ever played");
        assert!(heard > 1e-3, "the project is silent");
    }
}
