//! Build's audio callback never allocates: every preset, every block size, through a whole
//! build, the drop and its tails, with settings changes and resets on the way.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use wave_engine::dsp::build::{params, Build};
use wave_engine::processor::{ParamBlock, ProcessCtx, Processor};

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    let _ = ARMED.try_with(|a| {
        if a.get() {
            ALLOCS.with(|n| n.set(n.get() + 1));
        }
    });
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
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        System.realloc(p, l, n)
    }
}
#[global_allocator]
static A: Counting = Counting;

#[test]
fn build_never_allocates_in_the_audio_callback() {
    const SR: f32 = 48_000.0;
    const BPM: f64 = 128.0;
    // the counter itself works
    ARMED.with(|a| a.set(true));
    std::hint::black_box(vec![1u8; 16]);
    ARMED.with(|a| a.set(false));
    assert!(ALLOCS.with(|n| n.replace(0)) > 0);

    let drop = 64.0;
    let blocks: Vec<ParamBlock> = params::presets()
        .iter()
        .map(|p| {
            let mut pb = ParamBlock::default();
            pb.values = params::preset_values(p);
            pb.values[params::idx::SONG_DROP] = drop as f32 + 1.0;
            pb.values[params::idx::SONG_BAR] = 4.0;
            pb
        })
        .collect();
    let mut hand = blocks[0];
    hand.values[params::idx::MODE] = 1.0;
    hand.values[params::idx::BUILD] = 80.0;
    let mut l = vec![0f32; 8192];
    let mut r = vec![0f32; 8192];
    for (k, pb) in blocks.iter().enumerate() {
        let mut fx = Build::default();
        fx.set_params(pb);
        fx.prepare(SR, 8192);
        let dbeat = BPM / (60.0 * SR as f64);
        let mut beat = drop - 34.0;
        let mut seed = 1u32;
        let sizes = [64usize, 1, 37, 512, 4096, 8192, 333];
        ARMED.with(|a| a.set(true));
        let mut i = 0;
        while beat < drop + 10.0 {
            let n = sizes[i % sizes.len()];
            for (a, b) in l[..n].iter_mut().zip(r[..n].iter_mut()) {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *a = (seed as f32 / u32::MAX as f32 - 0.5) * 0.6;
                *b = -*a;
            }
            let ctx = ProcessCtx { sample_rate: SR, bpm: BPM, beat, playing: true };
            fx.process(&mut l[..n], &mut r[..n], &ctx);
            beat += n as f64 * dbeat;
            i += 1;
            // settings move while it plays, and the transport jumps once
            if i == 40 {
                fx.set_params(&blocks[(k + 1) % blocks.len()]);
            }
            if i == 80 {
                fx.set_params(&hand);
            }
            if i == 120 {
                fx.set_params(pb);
                fx.reset();
            }
        }
        ARMED.with(|a| a.set(false));
        let n = ALLOCS.with(|n| n.replace(0));
        assert_eq!(n, 0, "preset {k}: {n} allocations in the audio callback");
    }
}
