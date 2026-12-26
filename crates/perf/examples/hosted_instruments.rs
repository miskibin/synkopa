//! Dense hosted-instrument playback through the actual Engine/Rt callback.
//!
//! cargo run -p wave-perf --release --example hosted_instruments --
//!   [--instances 1,16,64] [--blocks 64,128,256,512,1024,2048]
//!   [--rates 44100,48000,96000] [--voices 4,32] [--iterations 600]
//!   [--workers 1] [--seek-every 64] [--paced]
//!
//! The factory is a deterministic, allocation-free fake hosted instrument, not a real
//! VST3/CLAP plugin or audio device. Callback timings include scheduling and mixing;
//! allocations are the invoking thread's only (see rt_workers tests for worker allocation).

use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wave_engine::processor::{InstEvent, InstMsg, Instrument, ProcessCtx, Processor};
use wave_engine::*;
use wave_perf::meter::{count_allocs, stats, Counting};

#[global_allocator]
static ALLOC: Counting = Counting;

#[derive(Default)]
struct Probe {
    voices: u32,
}
impl Instrument for Probe {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, events: &[InstEvent], l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
        let mut next = 0;
        for (i, (a, b)) in l.iter_mut().zip(r).enumerate() {
            while next < events.len() && events[next].offset as usize == i {
                match events[next].msg {
                    InstMsg::NoteOn { .. } => self.voices += 1,
                    InstMsg::NoteOff { .. } => self.voices = self.voices.saturating_sub(1),
                    _ => {}
                }
                next += 1;
            }
            // Small deterministic test signal, not plugin DSP: check scheduling/mix output.
            *a = self.voices as f32 * 0.00001;
            *b = -*a;
        }
    }
}

struct Factory;
impl PluginFactory for Factory {
    fn create(&self, _: Id, _: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Processor>, String> {
        Err("instrument-only benchmark".into())
    }
    fn create_instrument(&self, _: Id, _: &PluginRef, _: f32, _: usize, _: bool) -> Result<Box<dyn Instrument>, String> {
        Ok(Box::new(Probe::default()))
    }
}

fn project(instances: usize, voices: usize) -> Project {
    let mut p = Project::routed();
    p.inserts[0].fx.clear();
    p.bpm = 120.0;
    let mut channels = Vec::new();
    for i in 0..instances {
        let id = p.alloc_id();
        let plugin = PluginRef {
            format: if i % 2 == 0 { "vst3" } else { "clap" }.into(),
            path: "/perf-fake-instrument".into(),
            cid: i.to_string(),
            name: "Perf Probe".into(),
            vendor: String::new(),
            state: None,
        };
        p.channels.push(Channel::new(id, "Perf Probe", "#9b7cf8", ChannelSrc::Plugin { plugin }));
        channels.push(id);
    }
    // Chords every sixteenth, long overlapping tails and repeated keys. The first
    // step has the same density as the rest, making seeks reproducible.
    let beats = 32.0;
    let mut notes = Vec::with_capacity(128 * instances * voices);
    for step in 0..128 {
        for &ch in &channels {
            for v in 0..voices {
                let key = 48 + ((v + step % 4) % 32) as u8;
                notes.push(Note::new(ch, step as f32, (2 + v % 12) as f32, Some(key)));
            }
        }
    }
    let pid = p.alloc_id();
    p.patterns.push(Pattern {
        id: pid,
        name: "Hosted stress".into(),
        color: "#4f8ef7".into(),
        len: beats,
        min_len: beats,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: Default::default(),
        channel_rates: Default::default(),
        channel_loop_modes: Default::default(),
    });
    let cid = p.alloc_id();
    p.clips.push(Clip {
        id: cid,
        track: 0,
        start: 0.0,
        len: beats,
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
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
    });
    p
}

#[derive(Clone, Copy)]
struct RunOptions {
    iterations: usize,
    workers: usize,
    seek_every: usize,
    paced: bool,
}

fn run(instances: usize, voices: usize, rate: u32, block: usize, options: RunOptions) -> serde_json::Value {
    let RunOptions { iterations, workers, seek_every, paced } = options;
    let e = Engine::new(project(instances, voices), Arc::new(Factory));
    e.set_render_workers(workers);
    let mut rt = e.create_rt(rate as f32, block);
    e.play(0.0);
    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
    for _ in 0..16 {
        rt.process(&mut l, &mut r, None);
    }
    let period = Duration::from_secs_f64(block as f64 / f64::from(rate));
    let deadline_ms = period.as_secs_f64() * 1000.0;
    let start = Instant::now();
    let mut next = start;
    let mut times = Vec::with_capacity(iterations);
    let mut allocs = 0;
    let mut frees = 0;
    let mut checksum = 0xcbf29ce484222325u64;
    let mut nonzero = false;
    for i in 0..iterations {
        if seek_every != 0 && i % seek_every == 0 {
            e.play((i / seek_every % 8) as f64 * 2.0);
        }
        let t = Instant::now();
        let (_, count) = count_allocs(|| rt.process(&mut l, &mut r, None));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        allocs += count.allocs;
        frees += count.frees;
        // Outside the timed callback: ensure before/after rendered data can be compared.
        for (&a, &b) in l.iter().zip(&r) {
            nonzero |= a != 0.0 || b != 0.0;
            for x in [a, b] {
                checksum = (checksum ^ u64::from(x.to_bits())).wrapping_mul(0x100000001b3);
            }
        }
        if paced {
            next += period;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    }
    let late = times.iter().filter(|&&ms| ms > deadline_ms).count();
    json!({
        "instances": instances, "voices_per_step": voices, "sample_rate": rate, "block": block,
        "workers": workers, "iterations": iterations, "seek_every": seek_every, "paced": paced,
        "deadline_ms": deadline_ms, "callback_ms": stats(times).json(), "late": late,
        "callback_allocs": allocs, "callback_frees": frees, "signal_nonzero": nonzero,
        "checksum": format!("{checksum:016x}"), "wall_s": start.elapsed().as_secs_f64()
    })
}

fn list(arg: &str) -> Vec<usize> {
    arg.split(',').map(|x| x.parse().expect("expected comma-separated integers")).collect()
}

fn main() {
    let a: Vec<_> = std::env::args().skip(1).collect();
    let arg = |flag: &str, default: &str| {
        a.iter().position(|x| x == flag).map(|i| a.get(i + 1).expect("missing argument").as_str()).unwrap_or(default).to_owned()
    };
    let instances = list(&arg("--instances", "1,16,64"));
    let blocks = list(&arg("--blocks", "64,128,256,512,1024,2048"));
    let rates = list(&arg("--rates", "44100,48000,96000"));
    let voices = list(&arg("--voices", "4,32"));
    let iterations = arg("--iterations", "600").parse().expect("iterations");
    let workers = arg("--workers", "1").parse().expect("workers");
    let seek_every = arg("--seek-every", "64").parse().expect("seek interval");
    let paced = a.iter().any(|x| x == "--paced");
    assert!(iterations > 0 && workers > 0);
    assert!(instances.iter().all(|&n| (1..=64).contains(&n)));
    assert!(blocks.iter().all(|&n| (64..=2048).contains(&n)));
    assert!(rates.iter().all(|&n| (8000..=192000).contains(&n)));
    assert!(voices.iter().all(|&n| (1..=128).contains(&n)));
    let options = RunOptions { iterations, workers, seek_every, paced };
    for &n in &instances {
        for &v in &voices {
            for &sr in &rates {
                for &block in &blocks {
                    println!("{}", run(n, v, sr as u32, block, options));
                }
            }
        }
    }
}
