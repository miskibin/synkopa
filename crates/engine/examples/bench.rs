//! Callback load with a heavy mixer: `cargo run -p wave-engine --example bench --release`.
//! 8 tracks playing, every insert with EQ + compressor + reverb, master limiter, 48 kHz / 128 frames.
//! Then the same eight tracks into a Patcher at its limits (32 modules, 128 cables, branches lined
//! up behind look-ahead modules), played still and then rewired twice a second while it plays.

use std::sync::Arc;
use std::time::Instant;

use wave_engine::catalog::new_fx;
use wave_engine::model::*;
use wave_engine::patch::PatchChange;
use wave_engine::*;

fn main() {
    let (mut p, clips) = (Project::sketch(), busy_clips());
    let mut id = 20_000;
    for m in p.inserts.iter_mut().skip(1) {
        m.fx.clear();
        for k in [FxKind::Eq, FxKind::Comp, FxKind::Reverb] {
            m.fx.push(new_fx(id, k, p.bpm));
            id += 1;
        }
    }
    p.clips = clips.clone();
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.watch_fx(&[20_002, 20_005, 20_008]); // three reverb windows open
    report("mixer", &e, |_| {});

    let mut p = Project::sketch();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    p.clips = clips;
    p.next_id = 60_000;
    let mut owner = new_fx(PATCHER, FxKind::Patcher, p.bpm);
    owner.patch = Some(big_patch(p.bpm));
    p.inserts[0].fx.push(owner);
    let e = Engine::new(p, Arc::new(NoPlugins));
    report("patcher at its limits, still", &e, |_| {});
    let mut on = true;
    report("patcher at its limits, rewired twice a second", &e, |e| {
        // take a skip cable out, then put it back: each is a structural swap on the audio thread
        let change = if on {
            PatchChange::Disconnect { id: PATCHER + 500 }
        } else {
            PatchChange::Connect { cable: cable(PATCHER + 500, PatchEnd::Input, m(PATCHER + 1 + 16)) }
        };
        on = !on;
        e.apply(&[Op::EditPatch { patcher_id: PATCHER, changes: vec![change] }], false, None).unwrap();
    });
}

const PATCHER: Id = 50_000;

fn m(id: Id) -> PatchEnd {
    PatchEnd::Module { id }
}

fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
    Cable { id, from, to, gain: 0.25, mute: false }
}

/// Four rows of eight modules. Each module feeds four in the next row; the input also feeds the
/// third row and the second row also reaches the output, so the branches differ in latency.
fn big_patch(bpm: f64) -> Patch {
    let kinds = [FxKind::Eq, FxKind::Comp, FxKind::Sat, FxKind::Limit, FxKind::Eq, FxKind::Delay, FxKind::Comp, FxKind::Sat];
    let at = |row: u64, col: u64| PATCHER + 1 + row * 8 + col;
    let mut modules = Vec::new();
    for row in 0..4 {
        for col in 0..8 {
            let mut fx = new_fx(at(row, col), kinds[col as usize], bpm);
            if kinds[col as usize] == FxKind::Limit {
                fx.params.insert("look".into(), 2.0 + row as f64);
            }
            modules.push(PatchModule { fx, label: String::new(), x: col as f32, y: row as f32 });
        }
    }
    let mut cables = Vec::new();
    let mut next = PATCHER + 100;
    let mut add = |from, to, cables: &mut Vec<Cable>| {
        cables.push(cable(next, from, to));
        next += 1;
    };
    for col in 0..8 {
        add(PatchEnd::Input, m(at(0, col)), &mut cables);
        add(m(at(3, col)), PatchEnd::Output, &mut cables);
        add(m(at(1, col)), PatchEnd::Output, &mut cables);
        if col > 0 {
            add(PatchEnd::Input, m(at(2, col)), &mut cables);
        }
        for row in 0..3 {
            for k in 0..4 {
                add(m(at(row, col)), m(at(row + 1, (col + k) % 8)), &mut cables);
            }
        }
    }
    cables.push(cable(PATCHER + 500, PatchEnd::Input, m(at(2, 0))));
    assert_eq!((modules.len(), cables.len()), (PATCH_MAX_MODULES, PATCH_MAX_CABLES));
    Patch { modules, cables }
}

/// Plays 20 s of the project at 48 kHz / 128 frames, calling `edit` every half second between
/// blocks, and prints the callback's average, 99.9th-percentile and worst load, and how many
/// blocks missed the period. On a shared machine the worst block is mostly the scheduler's.
fn report(what: &str, e: &Engine, mut edit: impl FnMut(&Engine)) {
    let block = 128;
    let mut rt = e.create_rt(48000.0, block);
    e.play(0.0);
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    let blocks = 48000 * 20 / block;
    let mut times = Vec::with_capacity(blocks);
    for b in 0..blocks {
        if b > 0 && b % (24000 / block) == 0 {
            edit(e);
        }
        let t = Instant::now();
        rt.process(&mut l, &mut r, None);
        times.push(t.elapsed().as_secs_f64());
    }
    let _ = e.stop();
    let period = block as f64 / 48000.0;
    let total: f64 = times.iter().sum();
    let late = times.iter().filter(|t| **t > period).count();
    times.sort_by(f64::total_cmp);
    let p999 = times[blocks * 999 / 1000];
    let worst = times[blocks - 1];
    let ms = |t: f64| format!("{:.3} ms ({:.1} %)", t * 1000.0, t / period * 100.0);
    println!(
        "{what}: average {}, 99.9th percentile {}, worst {} of the {:.2} ms period; {late} of {blocks} blocks late",
        ms(total / blocks as f64),
        ms(p999),
        ms(worst),
        period * 1000.0
    );
}

fn busy_clips() -> Vec<Clip> {
    // a clip on every lane so all eight are busy
    let pats = [1u64, 2, 3];
    (0..8u32)
        .map(|t| Clip {
            warp: Vec::new(),
            polarity: false,
            swap_stereo: false,
            id: 30_000 + t as u64,
            track: t,
            start: 0.0,
            len: 64.0,
            offset: 0.0,
            kind: ClipKind::Pat,
            source: pats[t as usize % 3],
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
        })
        .collect()
}
