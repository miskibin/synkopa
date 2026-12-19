//! Editing a Patcher while it plays (#679): every rewire swaps the graph on the audio thread
//! without a click and without allocating or freeing there, a level glides, and the last of a
//! burst of edits is what plays once the burst is over.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::patch::PatchChange;
use wave_engine::*;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

fn note() {
    if COUNTING.load(SeqCst) && ARMED.try_with(|a| a.get()).unwrap_or(false) {
        ALLOCS.fetch_add(1, SeqCst);
    }
}

struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        System.realloc(p, l, n)
    }
}
#[global_allocator]
static A: Counting = Counting;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const SR: u32 = 48000;
const BLOCK: usize = 256;
const PATCHER: Id = 9000;

fn m(id: Id) -> PatchEnd {
    PatchEnd::Module { id }
}

fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
    Cable { id, from, to, gain: 1.0, mute: false }
}

fn module(fx: Fx) -> PatchModule {
    PatchModule { fx, label: String::new(), x: 0.0, y: 0.0 }
}

/// A steady 20 s tone on track 2 through a Patcher (From → EQ → To, From → To), playing.
fn setup(tag: &str) -> (Arc<Engine>, Rt) {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    p.next_id = PATCHER + 100;
    let ins = p.tracks[1].insert;
    let mut owner = new_fx(PATCHER, FxKind::Patcher, p.bpm);
    owner.patch = Some(Patch {
        modules: vec![module(new_fx(PATCHER + 1, FxKind::Eq, p.bpm))],
        cables: vec![
            cable(PATCHER + 2, PatchEnd::Input, m(PATCHER + 1)),
            cable(PATCHER + 3, m(PATCHER + 1), PatchEnd::Output),
            cable(PATCHER + 4, PatchEnd::Input, PatchEnd::Output),
        ],
    });
    p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.push(owner);
    let e = Engine::new(p, Arc::new(NoPlugins));
    let dir = std::env::temp_dir().join(format!("wave-patcher-live-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("tone.wav");
    let x: Vec<f32> = (0..SR as usize * 2 * 20).map(|i| 0.15 * ((i / 2) as f32 * 0.02).sin() + 0.2).collect();
    wave_engine::sources::write_wav(&wav, &x, SR).unwrap();
    e.import_audio(std::slice::from_ref(&wav), Some((1, 0.0))).unwrap();
    let mut rt = e.create_rt(SR as f32, BLOCK);
    e.play(0.0);
    run(&mut rt, SR as usize);
    (e, rt)
}

/// Runs `n` frames with allocation counting armed on this ("audio") thread.
fn run(rt: &mut Rt, n: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n / BLOCK {
        ARMED.with(|a| a.set(true));
        rt.process(&mut l, &mut r, None);
        ARMED.with(|a| a.set(false));
        out.extend_from_slice(&l);
    }
    out
}

/// The largest step between neighbouring samples: the tone moves by at most ~0.006 per
/// sample, a cut or a jump of a branch by far more.
fn worst_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

fn edit(e: &Engine, changes: Vec<PatchChange>) {
    e.apply(&[Op::EditPatch { patcher_id: PATCHER, changes }], false, None).unwrap();
}

#[test]
fn rewiring_while_playing_is_click_free_and_allocation_free() {
    let _g = serial();
    // the counter itself works: an allocation on this thread while armed is seen
    COUNTING.store(true, SeqCst);
    ALLOCS.store(0, SeqCst);
    ARMED.with(|a| a.set(true));
    drop(std::hint::black_box(vec![1u8; 64]));
    ARMED.with(|a| a.set(false));
    COUNTING.store(false, SeqCst);
    assert!(ALLOCS.load(SeqCst) > 0);
    let (e, mut rt) = setup("rewire");
    let before = run(&mut rt, SR as usize / 4);
    let level = before.iter().map(|v| v.abs()).fold(0.0, f32::max);
    assert!(level > 0.2, "the tone plays through both branches: {level}");
    let calm = worst_step(&before);
    let bpm = e.project().bpm;
    let mut delay = new_fx(PATCHER + 10, FxKind::Limit, bpm);
    delay.params.insert("look".into(), 5.0);
    let edits: Vec<(&str, Vec<PatchChange>)> = vec![
        // a new zero-latency branch fades in
        (
            "add a branch",
            vec![
                PatchChange::Add { module: module(new_fx(PATCHER + 5, FxKind::Sat, bpm)) },
                PatchChange::Connect { cable: cable(PATCHER + 6, PatchEnd::Input, m(PATCHER + 5)) },
                PatchChange::Connect { cable: cable(PATCHER + 7, m(PATCHER + 5), PatchEnd::Output) },
            ],
        ),
        // a branch goes: it fades out on the old graph first
        ("remove a branch", vec![PatchChange::Remove { id: PATCHER + 5 }]),
        // a look-ahead module on a branch moves the alignment: the patch fades down and up
        (
            "move the alignment",
            vec![
                PatchChange::Add { module: module(delay) },
                PatchChange::Connect { cable: cable(PATCHER + 11, PatchEnd::Input, m(PATCHER + 10)) },
                PatchChange::Connect { cable: cable(PATCHER + 12, m(PATCHER + 10), PatchEnd::Output) },
            ],
        ),
        ("a level", vec![PatchChange::Level { id: PATCHER + 4, gain: 0.25 }]),
        ("a mute", vec![PatchChange::Mute { id: PATCHER + 3, mute: true }]),
    ];
    for (what, changes) in edits {
        edit(&e, changes);
        COUNTING.store(true, SeqCst);
        ALLOCS.store(0, SeqCst);
        let out = run(&mut rt, SR as usize / 2);
        COUNTING.store(false, SeqCst);
        assert_eq!(ALLOCS.load(SeqCst), 0, "{what}: the audio thread allocated or freed at the swap");
        let step = worst_step(&out);
        assert!(step < (calm * 4.0).max(0.02), "{what}: a click ({step} against {calm} before)");
        assert!(out[out.len() / 2..].iter().any(|v| v.abs() > 0.05), "{what}: the patch still plays");
    }
}

#[test]
fn the_last_of_a_burst_of_edits_is_what_plays() {
    let _g = serial();
    let (e, mut rt) = setup("burst");
    // twenty level changes before the audio thread runs once: only the newest must count
    for k in 0..20 {
        edit(&e, vec![PatchChange::Level { id: PATCHER + 4, gain: 0.1 * (k % 5) as f32 }]);
    }
    edit(&e, vec![PatchChange::Mute { id: PATCHER + 3, mute: true }, PatchChange::Level { id: PATCHER + 4, gain: 2.0 }]);
    let _ = run(&mut rt, SR as usize / 4);
    let out = run(&mut rt, SR as usize / 4);
    // the dry branch alone at twice its level: 2 × (0.2 ± 0.15) lies in 0.1..0.7
    let lo = out.iter().copied().fold(f32::MAX, f32::min);
    let hi = out.iter().copied().fold(f32::MIN, f32::max);
    assert!(lo > 0.09 && hi < 0.71 && hi > 0.6, "the final level plays: {lo}..{hi}");
    // and a structural burst: add and remove the same branch, then add another
    let bpm = e.project().bpm;
    edit(
        &e,
        vec![
            PatchChange::Add { module: module(new_fx(PATCHER + 20, FxKind::Comp, bpm)) },
            PatchChange::Connect { cable: cable(PATCHER + 21, PatchEnd::Input, m(PATCHER + 20)) },
            PatchChange::Connect { cable: cable(PATCHER + 22, m(PATCHER + 20), PatchEnd::Output) },
        ],
    );
    edit(&e, vec![PatchChange::Remove { id: PATCHER + 20 }]);
    edit(&e, vec![PatchChange::Mute { id: PATCHER + 3, mute: false }]);
    let _ = run(&mut rt, SR as usize / 4);
    let out = run(&mut rt, SR as usize / 4);
    let hi = out.iter().copied().fold(f32::MIN, f32::max);
    assert!(hi > 0.9, "both branches again, the dry one at 2: {hi}");
}
