//! A plugin host in a real child process (this test binary, re-run as one), with test plugins
//! that misbehave on demand: the parent must keep running, go silent for that slot, and say why.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wave_engine::{InstEvent, InstMsg, Instrument, ProcessCtx, Processor, Sidechain};
use wave_plugin_sandbox::{Audio, Control, Host, IsolatedAudio, IsolatedEffect, Loaded, OpenSpec, Spawn};

const TEST_HOST: &str = "WAVE_SANDBOX_TEST_HOST";

/// The child's entry point: a no-op in the parent's own run.
#[test]
fn host_entry() {
    if std::env::var_os(TEST_HOST).is_some() {
        wave_plugin_sandbox::serve_if_requested(open_test_plugin, || std::time::Duration::from_millis(10));
        unreachable!("serve_if_requested exits the process");
    }
}

fn spawn() -> Spawn {
    Spawn::Command(Arc::new(|| {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "host_entry", "--nocapture", "--test-threads=1"])
            .env(wave_plugin_scan::worker::FORMAT_ENV, wave_plugin_sandbox::FORMAT)
            .env(TEST_HOST, "1");
        c
    }))
}

// ------------------------------------------------------------------ the test plugins

/// Parameters every test plugin understands.
const GAIN: u32 = 0;
const CRASH_IN_PROCESS: u32 = 99;
const HANG_IN_PROCESS: u32 = 98;
const CRASH_IN_OWN_THREAD: u32 = 97;
const CRASH_ON_MAIN: u32 = 96;
const SLEEP_MS: u32 = 95;
/// Prints to stdout, the way a chatty plugin does: here, what looks like a host event.
const PRINT: u32 = 94;
/// Control parameters: the latency the plugin reports, and a stuck main thread (seconds).
const SET_LATENCY: u32 = 93;
const HANG_ON_MAIN: u32 = 92;
const LATENCY: usize = 32;

fn crash() -> ! {
    // a wild write, the way a plugin bug ends: SIGSEGV / access violation, not a panic
    unsafe { std::ptr::without_provenance_mut::<u32>(16).write_volatile(1) };
    unreachable!()
}

struct Gain {
    gain: Arc<AtomicU32>,
    sleep_ms: f32,
}

impl Processor for Gain {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
        if self.sleep_ms > 0.0 {
            std::thread::sleep(Duration::from_secs_f32(self.sleep_ms / 1000.0));
        }
        let g = f32::from_bits(self.gain.load(Ordering::Relaxed));
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= g;
        }
    }
    fn set_plugin_param(&mut self, id: u32, v: f32) {
        match id {
            GAIN => self.gain.store(v.to_bits(), Ordering::Relaxed),
            CRASH_IN_PROCESS if v > 0.5 => crash(),
            HANG_IN_PROCESS if v > 0.5 => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            CRASH_IN_OWN_THREAD if v > 0.5 => {
                // like a sample streamer's worker thread: dies on its own, nobody calling in
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(20));
                    crash();
                });
            }
            SLEEP_MS => self.sleep_ms = v * 1000.0,
            PRINT if v > 0.5 => {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(b"WAVE-HOST {\"event\":\"printed\"}\n").and_then(|_| out.flush());
            }
            _ => {}
        }
    }
}

/// An effect with a sidechain input: its output is its input plus the key's left on the left
/// and the key's right on the right (nothing without one).
struct SideAdd;

impl Processor for SideAdd {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: &ProcessCtx) {}
    fn process_sidechain(&mut self, l: &mut [f32], r: &mut [f32], key: Sidechain<'_>, _: &ProcessCtx) {
        for (x, k) in l.iter_mut().zip(key.l) {
            *x += k;
        }
        for (x, k) in r.iter_mut().zip(key.r) {
            *x += k;
        }
    }
    fn has_sidechain_input(&self) -> bool {
        true
    }
}

/// Writes each note-on's velocity at its offset (and the key into the right channel), and
/// -1 for a note-off: the test sees exactly where every event landed. Counting, it writes
/// instead how many note-offs (`l[0]`) and note-ons (`l[1]`) the block brought.
struct Marks {
    sleep_ms: f32,
    count: bool,
}

impl Instrument for Marks {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, events: &[InstEvent], l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
        if self.sleep_ms > 0.0 {
            std::thread::sleep(Duration::from_secs_f32(self.sleep_ms / 1000.0));
        }
        l.fill(0.0);
        r.fill(0.0);
        if self.count {
            l[0] = events.iter().filter(|e| matches!(e.msg, InstMsg::NoteOff { .. })).count() as f32;
            l[1] = events.iter().filter(|e| matches!(e.msg, InstMsg::NoteOn { .. })).count() as f32;
            return;
        }
        for e in events {
            match e.msg {
                InstMsg::NoteOn { key, vel, .. } => {
                    l[e.offset as usize] = vel;
                    r[e.offset as usize] = f32::from(key);
                }
                InstMsg::NoteOff { key, .. } => {
                    l[e.offset as usize] = -1.0;
                    r[e.offset as usize] = f32::from(key);
                }
                _ => {}
            }
        }
    }
    fn set_plugin_param(&mut self, id: u32, v: f32) {
        if id == SLEEP_MS {
            self.sleep_ms = v * 1000.0;
        }
    }
}

/// The gain, and the latency it reports (changed through [`SET_LATENCY`]).
struct GainControl(Arc<AtomicU32>, AtomicUsize);

impl Control for GainControl {
    fn state(&self) -> Result<Vec<u8>, String> {
        Ok(self.0.load(Ordering::Relaxed).to_le_bytes().to_vec())
    }
    fn params(&self) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!([{ "id": GAIN, "name": "Gain", "value": f32::from_bits(self.0.load(Ordering::Relaxed)) }]))
    }
    fn set_param(&self, id: u32, value: f64) -> Result<(), String> {
        match id {
            GAIN => self.0.store((value as f32).to_bits(), Ordering::Relaxed),
            CRASH_ON_MAIN => crash(),
            SET_LATENCY => self.1.store(value as usize, Ordering::Relaxed),
            // its main thread stuck (a modal dialog, a deadlock), its audio thread fine
            HANG_ON_MAIN => std::thread::sleep(Duration::from_secs_f64(value)),
            _ => return Err(format!("no parameter {id}")),
        }
        Ok(())
    }
    fn latency(&self) -> usize {
        self.1.load(Ordering::Relaxed)
    }
    /// The window calls: `echo` answers with its value and also sends it back unasked, the
    /// way a click in the plugin's window reaches the parent.
    fn ui(&self, call: serde_json::Value) -> Result<serde_json::Value, String> {
        match call["op"].as_str() {
            Some("echo") => {
                assert!(wave_plugin_sandbox::send_event(serde_json::json!({ "echoed": call["v"] })));
                Ok(call["v"].clone())
            }
            _ => Err("unknown call".into()),
        }
    }
}

fn open_test_plugin(spec: &OpenSpec, state: Option<&[u8]>) -> Result<Loaded, String> {
    let gain = Arc::new(AtomicU32::new(state.and_then(|s| s.try_into().ok()).map(u32::from_le_bytes).unwrap_or(1.0f32.to_bits())));
    match spec.cid.as_str() {
        "gain" => Ok(Loaded {
            audio: Audio::Effect(Box::new(Gain { gain: gain.clone(), sleep_ms: 0.0 })),
            control: Box::new(GainControl(gain, AtomicUsize::new(LATENCY))),
        }),
        "side" => Ok(Loaded { audio: Audio::Effect(Box::new(SideAdd)), control: Box::new(GainControl(gain, AtomicUsize::new(0))) }),
        "marks" => Ok(Loaded {
            audio: Audio::Instrument(Box::new(Marks { sleep_ms: 0.0, count: false })),
            control: Box::new(GainControl(gain, AtomicUsize::new(LATENCY))),
        }),
        "count" => Ok(Loaded {
            audio: Audio::Instrument(Box::new(Marks { sleep_ms: 0.0, count: true })),
            control: Box::new(GainControl(gain, AtomicUsize::new(LATENCY))),
        }),
        "crash-on-open" => crash(),
        other => Err(format!("no test plugin {other}")),
    }
}

// ------------------------------------------------------------------ helpers

fn spec(cid: &str, instrument: bool, max_block: u32) -> OpenSpec {
    OpenSpec {
        format: "test".into(),
        path: String::new(),
        cid: cid.into(),
        name: format!("Test {cid}"),
        instrument,
        offline: false,
        state: None,
        sample_rate: 48_000.0,
        max_block,
    }
}

fn effect(cid: &str, max_block: u32) -> (Host, IsolatedEffect) {
    match Host::open(&spawn(), spec(cid, false, max_block)).unwrap() {
        (h, IsolatedAudio::Effect(e)) => (h, e),
        _ => panic!("an effect was asked for"),
    }
}

fn ctx() -> ProcessCtx {
    ProcessCtx { sample_rate: 48_000.0, bpm: 120.0, beat: 0.0, playing: true }
}

fn signal(n: usize, seed: usize) -> Vec<f32> {
    (0..n).map(|i| (((i + seed) as f32) * 0.0371).sin() * 0.5).collect()
}

/// Process one block, returning the output.
fn run(fx: &mut IsolatedEffect, n: usize, seed: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (signal(n, seed), signal(n, seed + 1));
    fx.process(&mut l, &mut r, &ctx());
    (l, r)
}

/// A live block the host did not answer within its real-time deadline comes back as silence
/// (by design, tested on its own below). On a loaded CI machine any block can miss it, so a
/// test about what an answered block holds runs the block again until one is answered, at
/// most `tries` times. Each retry sends a different signal (the seed moves on), so a late
/// answer to an earlier block cannot pass for this one: the caller checks against the seed
/// returned with the output.
fn run_answered(fx: &mut IsolatedEffect, n: usize, seed: usize, tries: usize) -> (Vec<f32>, Vec<f32>, usize) {
    let mut s = seed;
    let mut out = run(fx, n, s);
    for attempt in 1..tries {
        if out.0.iter().chain(&out.1).any(|x| *x != 0.0) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        s = seed + attempt * 1000;
        out = run(fx, n, s);
    }
    (out.0, out.1, s)
}

fn wait_for_failure(host: &Host, within: Duration) -> String {
    let t0 = Instant::now();
    loop {
        if let Some(why) = host.failure() {
            return why;
        }
        assert!(t0.elapsed() < within, "the host still runs after {within:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ------------------------------------------------------------------ the tests

#[test]
fn an_isolated_effect_sounds_exactly_like_the_plugin_at_every_block_size() {
    let (host, mut fx) = effect("gain", 512);
    assert_eq!(fx.latency_samples(), LATENCY, "the latency reported at load reaches the engine");
    fx.set_plugin_param(GAIN, 0.5);
    for n in [1, 2, 63, 64, 128, 333, 511, 512] {
        let (l, r, s) = run_answered(&mut fx, n, n, 50);
        let want: Vec<f32> = signal(n, s).iter().map(|x| x * 0.5).collect();
        let want_r: Vec<f32> = signal(n, s + 1).iter().map(|x| x * 0.5).collect();
        assert_eq!(l, want, "left at {n} frames");
        assert_eq!(r, want_r, "right at {n} frames");
    }
    assert_eq!(host.failure(), None);
}

#[test]
fn a_block_longer_than_the_plugin_was_prepared_for_is_split() {
    let (_host, mut fx) = effect("gain", 64);
    // a host just started may miss its first 1.3 ms block on a busy machine (silence, as
    // tested elsewhere): this test is about the split, so it starts warm
    let _ = run(&mut fx, 64, 0);
    std::thread::sleep(Duration::from_millis(20));
    fx.set_plugin_param(GAIN, 0.25);
    let want: Vec<f32> = signal(1000, 3).iter().map(|x| x * 0.25).collect();
    // each 64-frame piece has a real-time deadline; a loaded CI machine can make one miss it
    // (that piece is silence, by design), so a block that comes back whole once proves the split
    let mut l = Vec::new();
    for _ in 0..3 {
        l = run(&mut fx, 1000, 3).0;
        if l == want {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(l, want);
}

#[test]
fn a_sidechain_reaches_an_isolated_plugin_in_stereo_also_in_split_blocks() {
    let (_host, fx) = effect("gain", 64);
    assert!(!fx.has_sidechain_input(), "a plugin without one says so through the open answer");
    let (_host, mut fx) = effect("side", 64);
    assert!(fx.has_sidechain_input());
    // warm up (a host just started may miss its first block)
    let _ = run(&mut fx, 64, 0);
    std::thread::sleep(Duration::from_millis(20));
    let n = 200;
    let (kl, kr) = (signal(n, 7), signal(n, 11));
    let mono: Vec<f32> = kl.iter().zip(&kr).map(|(a, b)| 0.5 * (a + b)).collect();
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    fx.process_sidechain(&mut l, &mut r, Sidechain { mono: &mono, l: &kl, r: &kr }, &ctx());
    assert_eq!(l, kl, "the key's left, every piece of a split block at its own offset");
    assert_eq!(r, kr);
    // without a key the plugin is not handed the last one again
    let (mut l, mut r) = (vec![0.25; 64], vec![0.25; 64]);
    fx.process(&mut l, &mut r, &ctx());
    assert!(l.iter().chain(&r).all(|x| *x == 0.25));
}

#[test]
fn state_parameters_and_latency_go_through_the_control_channel() {
    let (host, mut fx) = effect("gain", 256);
    host.set_param(GAIN, 0.125).unwrap();
    let (l, _) = run(&mut fx, 16, 0);
    assert_eq!(l, signal(16, 0).iter().map(|x| x * 0.125).collect::<Vec<_>>());
    assert_eq!(host.state().unwrap(), 0.125f32.to_bits().to_le_bytes().to_vec());
    let params = host.params().unwrap();
    assert_eq!(params[0]["name"], "Gain");
    assert_eq!(host.latency(), LATENCY);
    assert!(host.set_param(1234, 0.0).unwrap_err().contains("no parameter 1234"));

    // a saved state comes back in a new host
    let mut s = spec("gain", false, 256);
    s.state = Some({
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(host.state().unwrap())
    });
    let (_h2, IsolatedAudio::Effect(mut fx2)) = Host::open(&spawn(), s).unwrap() else { panic!() };
    let (l, _) = run(&mut fx2, 16, 0);
    assert_eq!(l, signal(16, 0).iter().map(|x| x * 0.125).collect::<Vec<_>>());
}

#[test]
fn window_calls_are_answered_and_the_host_reports_clicks_unasked() {
    let (host, _fx) = effect("gain", 64);
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    host.set_event_handler(Arc::new(move |e| {
        let _ = tx.lock().unwrap().send(e);
    }));
    let answer = host.ui(serde_json::json!({ "op": "echo", "v": 42 }), Duration::from_secs(5)).unwrap();
    assert_eq!(answer, 42);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap()["echoed"], 42);
    assert_eq!(host.ui(serde_json::json!({ "op": "nope" }), Duration::from_secs(5)).unwrap_err(), "unknown call");
    // a host without a handler drops its events and goes on answering
    let (quiet, _fx2) = effect("gain", 64);
    assert_eq!(quiet.ui(serde_json::json!({ "op": "echo", "v": 1 }), Duration::from_secs(5)).unwrap(), 1);
    assert_eq!(quiet.latency(), LATENCY);
}

#[test]
fn every_note_lands_on_its_frame_in_an_isolated_instrument() {
    let (_host, IsolatedAudio::Instrument(mut inst)) = Host::open(&spawn(), spec("marks", true, 128)).unwrap() else { panic!() };
    let events: Vec<InstEvent> = [0u32, 1, 64, 127]
        .iter()
        .enumerate()
        .map(|(i, &o)| InstEvent {
            offset: o,
            msg: InstMsg::NoteOn { key: 60 + i as u8, vel: 0.1 * (i + 1) as f32, id: i as i32, tuning: 0.0 },
        })
        .collect();
    let (mut l, mut r) = (vec![9.0; 128], vec![9.0; 128]);
    inst.process(&events, &mut l, &mut r, &ctx());
    for (i, e) in events.iter().enumerate() {
        assert_eq!(l[e.offset as usize], 0.1 * (i + 1) as f32);
        assert_eq!(r[e.offset as usize], (60 + i) as f32);
    }
    assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 4, "{l:?}");

    // a split block re-bases the offsets of its second half
    let late = [InstEvent { offset: 200, msg: InstMsg::NoteOn { key: 70, vel: 0.5, id: 9, tuning: 0.0 } }];
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    inst.process(&late, &mut l, &mut r, &ctx());
    assert_eq!((l[200], r[200]), (0.5, 70.0));
}

/// A key released while the host is still busy with a late block is not lost with the block
/// that is skipped: the note-off reaches the plugin at the start of the next block sent.
#[test]
fn a_note_released_during_a_skipped_block_still_ends() {
    const N: usize = 1024; // 21 ms a block: answered in time even on a busy machine
    let (_host, IsolatedAudio::Instrument(mut inst)) = Host::open(&spawn(), spec("marks", true, N as u32)).unwrap() else { panic!() };
    let on = [InstEvent { offset: 0, msg: InstMsg::NoteOn { key: 60, vel: 0.8, id: 1, tuning: 0.0 } }];
    let (mut l, mut r) = (vec![0.0; N], vec![0.0; N]);
    inst.process(&[], &mut l, &mut r, &ctx()); // warm
    std::thread::sleep(Duration::from_millis(20));
    inst.process(&on, &mut l, &mut r, &ctx());
    assert_eq!((l[0], r[0]), (0.8, 60.0));
    // the next block takes the plugin 300 ms
    inst.set_plugin_param(SLEEP_MS, 0.3);
    inst.process(&[], &mut l, &mut r, &ctx());
    assert!(l.iter().all(|x| *x == 0.0), "late: silence");
    // released while it is still busy: this block is skipped
    let off = [InstEvent { offset: 10, msg: InstMsg::NoteOff { key: 60, id: 1 } }];
    inst.process(&off, &mut l, &mut r, &ctx());
    assert!(l.iter().all(|x| *x == 0.0), "skipped: silence");
    inst.set_plugin_param(SLEEP_MS, 0.0);
    std::thread::sleep(Duration::from_millis(500));
    let again = [InstEvent { offset: 5, msg: InstMsg::NoteOn { key: 62, vel: 0.5, id: 2, tuning: 0.0 } }];
    inst.process(&again, &mut l, &mut r, &ctx());
    assert_eq!((l[0], r[0]), (-1.0, 60.0), "the owed release, at the block's start");
    assert_eq!((l[5], r[5]), (0.5, 62.0), "and this block's own note");
    assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 2, "{l:?}");
    inst.process(&[], &mut l, &mut r, &ctx());
    assert!(l.iter().all(|x| *x == 0.0), "owed once, not again");
}

fn offs(range: std::ops::Range<usize>, offset: u32) -> Vec<InstEvent> {
    range.map(|i| InstEvent { offset, msg: InstMsg::NoteOff { key: (i % 128) as u8, id: i as i32 } }).collect()
}

/// Every note the engine can have sounding is released after a skipped block, even when
/// that is more than one block can carry, and the next block's own releases are not
/// crowded out by them.
#[test]
fn every_release_of_a_full_skipped_block_reaches_the_plugin() {
    const N: usize = 1024;
    let max = wave_engine::MAX_INST_EVENTS;
    let (_host, IsolatedAudio::Instrument(mut inst)) = Host::open(&spawn(), spec("count", true, N as u32)).unwrap() else { panic!() };
    let (mut l, mut r) = (vec![0.0; N], vec![0.0; N]);
    inst.process(&[], &mut l, &mut r, &ctx()); // warm
    std::thread::sleep(Duration::from_millis(20));
    inst.set_plugin_param(SLEEP_MS, 0.3);
    inst.process(&[], &mut l, &mut r, &ctx());
    // a stop while the host is busy: every sounding note is released in a skipped block
    inst.process(&offs(0..max, 3), &mut l, &mut r, &ctx());
    assert!(l.iter().all(|x| *x == 0.0), "skipped: silence");
    inst.set_plugin_param(SLEEP_MS, 0.0);
    std::thread::sleep(Duration::from_millis(500));
    let mut got = 0.0;
    inst.process(&offs(max..max + 5, 7), &mut l, &mut r, &ctx());
    assert_eq!(l[0], max as f32, "a full block of owed releases");
    got += l[0];
    inst.process(&[], &mut l, &mut r, &ctx());
    assert_eq!(l[0], 5.0, "this block's own releases, a block later");
    got += l[0];
    inst.process(&[], &mut l, &mut r, &ctx());
    assert_eq!(l[0], 0.0, "owed once, not again");
    assert_eq!(got, (max + 5) as f32);
}

/// Notes that came and went, or only came, while the host was busy (none of them played)
/// do not crowd out the release of a note that is sounding.
#[test]
fn notes_missed_whole_while_the_host_is_busy_do_not_crowd_out_a_release() {
    const N: usize = 1024;
    let (_host, IsolatedAudio::Instrument(mut inst)) = Host::open(&spawn(), spec("marks", true, N as u32)).unwrap() else { panic!() };
    let (mut l, mut r) = (vec![0.0; N], vec![0.0; N]);
    inst.process(&[], &mut l, &mut r, &ctx()); // warm
    std::thread::sleep(Duration::from_millis(20));
    inst.process(&[InstEvent { offset: 0, msg: InstMsg::NoteOn { key: 60, vel: 0.8, id: 1, tuning: 0.0 } }], &mut l, &mut r, &ctx());
    assert_eq!((l[0], r[0]), (0.8, 60.0));
    inst.set_plugin_param(SLEEP_MS, 0.3);
    inst.process(&[], &mut l, &mut r, &ctx());
    // 1500 short notes in skipped blocks: more releases than any buffer for them holds
    for b in 0..6 {
        let notes: Vec<InstEvent> = (0..250)
            .flat_map(|i| {
                let id = 1000 + b * 250 + i;
                let key = (i % 100) as u8;
                [
                    InstEvent { offset: 2 * i as u32, msg: InstMsg::NoteOn { key, vel: 0.5, id, tuning: 0.0 } },
                    InstEvent { offset: 2 * i as u32 + 1, msg: InstMsg::NoteOff { key, id } },
                ]
            })
            .collect();
        inst.process(&notes, &mut l, &mut r, &ctx());
        assert!(l.iter().all(|x| *x == 0.0), "skipped: silence");
    }
    // and more notes pressed, never released: more than the room for them
    for b in 0..3 {
        let ons: Vec<InstEvent> = (0..450)
            .map(|i| InstEvent {
                offset: i as u32,
                msg: InstMsg::NoteOn { key: (i % 100) as u8, vel: 0.5, id: 5000 + b * 450 + i, tuning: 0.0 },
            })
            .collect();
        inst.process(&ons, &mut l, &mut r, &ctx());
    }
    // then the held note is released, still while the host is busy
    inst.process(&[InstEvent { offset: 4, msg: InstMsg::NoteOff { key: 60, id: 1 } }], &mut l, &mut r, &ctx());
    inst.set_plugin_param(SLEEP_MS, 0.0);
    std::thread::sleep(Duration::from_millis(500));
    inst.process(&[], &mut l, &mut r, &ctx());
    assert_eq!((l[0], r[0]), (-1.0, 60.0), "the sounding note's release");
    assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 1, "and nothing of the notes that never played");
}

/// A block longer than the host's buffers goes in pieces of at most 64 events: releases past
/// that reach the plugin at the next piece's start.
#[test]
fn releases_past_a_split_pieces_room_land_in_the_next_piece() {
    let (_host, IsolatedAudio::Instrument(mut inst)) = Host::open(&spawn(), spec("count", true, 128)).unwrap() else { panic!() };
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    let mut events = offs(0..100, 3);
    events.push(InstEvent { offset: 5, msg: InstMsg::NoteOn { key: 1, vel: 1.0, id: 1000, tuning: 0.0 } });
    events.sort_by_key(|e| e.offset);
    inst.process(&events, &mut l, &mut r, &ctx());
    assert_eq!((l[0], l[1]), (64.0, 0.0), "the first piece's room: releases at offset 3 first");
    assert_eq!((l[128], l[129]), (36.0, 0.0), "the rest of the releases; a note-on past the room is not owed");
}

/// What a plugin prints cannot reach the control channel, also in a host started without
/// a stderr (as from the release app on Windows, which has no console).
#[cfg(unix)]
#[test]
fn a_plugin_printing_in_a_host_without_stderr_leaves_the_channel_alone() {
    use std::os::unix::process::CommandExt;
    let spawn = Spawn::Command(Arc::new(|| {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "host_entry", "--nocapture", "--test-threads=1"])
            .env(wave_plugin_scan::worker::FORMAT_ENV, wave_plugin_sandbox::FORMAT)
            .env(TEST_HOST, "1");
        // SAFETY: only close(2) between fork and exec
        unsafe {
            c.pre_exec(|| {
                libc::close(2);
                Ok(())
            });
        }
        c
    }));
    let (host, IsolatedAudio::Effect(mut fx)) = Host::open(&spawn, spec("gain", false, 64)).unwrap() else { panic!() };
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = seen.clone();
    host.set_event_handler(Arc::new(move |e| s2.lock().unwrap().push(e)));
    fx.set_plugin_param(PRINT, 1.0);
    let _ = run(&mut fx, 64, 0);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(host.state().unwrap(), 1.0f32.to_le_bytes(), "the next reply still reads");
    assert!(seen.lock().unwrap().is_empty(), "printed text reached the channel: {:?}", seen.lock().unwrap());
    assert!(host.failure().is_none());
}

/// The engine asks for the latency twice a second on a thread with other work: the answer
/// never waits for the plugin, follows a change, and stays the last value while the plugin's
/// main thread is stuck.
#[test]
fn the_latency_is_read_without_waiting_and_follows_the_plugin() {
    let (host, _fx) = effect("gain", 64);
    assert_eq!(host.latency(), LATENCY);
    host.set_param(SET_LATENCY, 100.0).unwrap();
    let t0 = Instant::now();
    while host.latency() != 100 {
        assert!(t0.elapsed() < Duration::from_secs(5), "the new latency never arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    let host = Arc::new(host);
    let stuck = std::thread::spawn({
        let host = host.clone();
        move || {
            let _ = host.set_param(HANG_ON_MAIN, 1.5);
        }
    });
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..10 {
        let t = Instant::now();
        assert_eq!(host.latency(), 100, "the last value while it is stuck");
        assert!(t.elapsed() < Duration::from_millis(50), "waited {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(50));
    }
    stuck.join().unwrap();
    host.set_param(SET_LATENCY, 7.0).unwrap();
    let t0 = Instant::now();
    while host.latency() != 7 {
        assert!(t0.elapsed() < Duration::from_secs(5), "the latency stopped following after the stall");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_plugin_crashing_in_process_silences_its_slot_and_the_parent_carries_on() {
    let (host, mut fx) = effect("gain", 256);
    let (l, _) = run(&mut fx, 256, 0);
    assert!(l.iter().any(|x| *x != 0.0));
    fx.set_plugin_param(CRASH_IN_PROCESS, 1.0);
    let (l, r) = run(&mut fx, 256, 0);
    assert!(l.iter().chain(&r).all(|x| *x == 0.0), "a crashed block is silence");
    let why = wait_for_failure(&host, Duration::from_secs(5));
    assert!(why.contains("crashed"), "{why}");
    // from now on: silence at once, no waiting
    let t0 = Instant::now();
    for _ in 0..100 {
        let (l, _) = run(&mut fx, 256, 0);
        assert!(l.iter().all(|x| *x == 0.0));
    }
    assert!(t0.elapsed() < Duration::from_millis(50), "{:?}", t0.elapsed());
    assert!(host.state().unwrap_err().contains("is not running"));
}

#[test]
fn a_plugin_thread_crashing_on_its_own_takes_only_the_host_down() {
    // what the BBC Symphony Orchestra report showed: a plugin's own worker thread dies while
    // nobody is calling into the plugin
    let (host, mut fx) = effect("gain", 256);
    fx.set_plugin_param(CRASH_IN_OWN_THREAD, 1.0);
    let _ = run(&mut fx, 64, 0);
    let why = wait_for_failure(&host, Duration::from_secs(5));
    assert!(why.contains("crashed"), "{why}");
    let (l, _) = run(&mut fx, 64, 0);
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn a_crash_on_the_hosts_main_thread_fails_the_request_and_the_host() {
    let (host, _fx) = effect("gain", 256);
    let err = host.set_param(CRASH_ON_MAIN, 1.0).unwrap_err();
    assert!(err.contains("is not running"), "{err}");
    assert!(wait_for_failure(&host, Duration::from_secs(5)).contains("crashed"));
}

#[test]
fn a_hung_plugin_costs_at_most_its_block_and_is_stopped() {
    let (host, mut fx) = effect("gain", 256);
    fx.set_plugin_param(HANG_IN_PROCESS, 1.0);
    let block = Duration::from_secs_f64(256.0 / 48_000.0);
    let t0 = Instant::now();
    let (l, _) = run(&mut fx, 256, 0);
    let first = t0.elapsed();
    assert!(l.iter().all(|x| *x == 0.0));
    assert!(first < block + Duration::from_millis(20), "the audio thread waited {first:?}");
    // later blocks do not wait at all while it is stuck, and after a while it is stopped
    let t0 = Instant::now();
    while host.failure().is_none() {
        let t = Instant::now();
        let _ = run(&mut fx, 256, 0);
        assert!(t.elapsed() < Duration::from_millis(5), "a stuck host is not waited for again: {:?}", t.elapsed());
        assert!(t0.elapsed() < Duration::from_secs(10), "the stuck host was never stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(host.failure().unwrap().contains("stopped responding"), "{:?}", host.failure());
}

/// An offline block that never comes back fails the render as soon as its wait ends: the
/// block may be the last, and a render that finished first would write silence as a file.
#[test]
fn an_offline_block_that_times_out_fails_the_host_before_the_render_goes_on() {
    wave_plugin_sandbox::set_offline_block_timeout(Duration::from_millis(300));
    let offline = OpenSpec { offline: true, ..spec("gain", false, 256) };
    let (host, mut fx) = match Host::open(&spawn(), offline).unwrap() {
        (h, IsolatedAudio::Effect(e)) => (h, e),
        _ => panic!("an effect was asked for"),
    };
    let (l, _) = run(&mut fx, 256, 0);
    assert_eq!(l, signal(256, 0), "it plays while it answers");
    fx.set_plugin_param(SLEEP_MS, 30.0);
    let t0 = Instant::now();
    let (l, _) = run(&mut fx, 256, 0);
    assert!(l.iter().all(|x| *x == 0.0));
    let why = host.failure().expect("the render sees the failure when the block's wait ends");
    assert!(why.contains("did not finish a block"), "{why}");
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    // the watcher stops the process; the life keeps the first reason
    let pid = host.pid();
    let t0 = Instant::now();
    #[cfg(unix)]
    while unsafe { libc::kill(pid as i32, 0) } == 0 {
        assert!(t0.elapsed() < Duration::from_secs(5), "the stuck host still runs");
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = (pid, t0);
    assert_eq!(host.failure(), Some(why));
}

#[test]
fn a_slow_block_is_silence_once_and_the_next_one_plays() {
    let (host, mut fx) = effect("gain", 64);
    // 64 frames at 48 kHz is 1.3 ms; the plugin takes 5 ms once
    fx.set_plugin_param(SLEEP_MS, 0.005);
    let (l, _) = run(&mut fx, 64, 0);
    assert!(l.iter().all(|x| *x == 0.0), "late: silence");
    fx.set_plugin_param(SLEEP_MS, 0.0);
    // the host carries on: the next block plays (gain 1). A loaded machine may miss a deadline
    // or two more, but the host must recover within a few blocks, not stay silent
    std::thread::sleep(Duration::from_millis(20));
    let (l, _, s) = run_answered(&mut fx, 64, 0, 4);
    assert_eq!(l, signal(64, s), "the next answered block plays (gain 1)");
    assert_eq!(host.failure(), None);
}

#[test]
fn loading_errors_and_crashes_are_reported_without_a_host_left_behind() {
    let err = Host::open(&spawn(), spec("nope", false, 64)).err().unwrap();
    assert!(err.contains("no test plugin nope"), "{err}");
    let err = Host::open(&spawn(), spec("crash-on-open", false, 64)).err().unwrap();
    assert!(err.contains("is not running") && err.contains("crashed"), "{err}");
}

#[test]
fn a_host_closes_when_the_parent_lets_go() {
    let (host, fx) = effect("gain", 64);
    let life = host.life();
    drop(fx);
    drop(host);
    let t0 = Instant::now();
    while !life.is_dead() {
        assert!(t0.elapsed() < Duration::from_secs(5), "the host was not closed");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(life.why().as_deref(), Some("it was closed"));
}

#[test]
fn a_host_exits_when_its_parent_disappears() {
    // the parent "crashes": its end of the control pipe closes without a goodbye
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "host_entry", "--nocapture", "--test-threads=1"])
        .env(wave_plugin_scan::worker::FORMAT_ENV, wave_plugin_sandbox::FORMAT)
        .env(TEST_HOST, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = c.spawn().unwrap();
    drop(child.stdin.take());
    let t0 = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "the orphaned host kept running");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Round trips of a trivial plugin, to see what isolation costs per block.
/// `cargo test -p wave-plugin-sandbox --release --test isolation round_trip -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn round_trip_cost() {
    // back to back (the host is still spinning), then paced like a device callback (the host
    // has gone to sleep in the kernel between blocks: the realistic case)
    for (n, paced) in [(64usize, false), (256, false), (64, true), (256, true)] {
        let (_host, mut fx) = effect("gain", n as u32);
        let (mut l, mut r) = (signal(n, 0), signal(n, 1));
        for _ in 0..500 {
            fx.process(&mut l, &mut r, &ctx());
        }
        let period = Duration::from_secs_f64(n as f64 / 48_000.0);
        let mut times: Vec<Duration> = (0..if paced { 3000 } else { 20_000 })
            .map(|_| {
                if paced {
                    std::thread::sleep(period);
                }
                let t = Instant::now();
                fx.process(&mut l, &mut r, &ctx());
                t.elapsed()
            })
            .collect();
        times.sort();
        let pct = |p: f64| times[((times.len() as f64 - 1.0) * p) as usize];
        println!(
            "{} {n} frames: median {:?}, p95 {:?}, p99 {:?}, worst {:?} (block {:?})",
            if paced { "paced" } else { "back-to-back" },
            pct(0.5),
            pct(0.95),
            pct(0.99),
            times.last().unwrap(),
            period
        );
    }
}
