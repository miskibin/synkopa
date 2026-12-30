//! Renders Synkopa Choir from a plain event list, for listening checks.
//!
//!   cargo run --release -p wave-engine --example choir_render -- events.txt out.wav [preset=Soprano] [knob=value ...]
//!
//! One event per line: `seconds on KEY VEL SECONDS`, `seconds slide KEY SECONDS` or
//! `seconds KNOB VALUE`. KEY is a MIDI number, VEL 1..127; knobs and presets are those of
//! `choir::params`.

use wave_engine::choir::{params, table, ChoirInst};
use wave_engine::model::ChoirState;
use wave_engine::piano::hall;
use wave_engine::synth::Dest;

const SR: u32 = 48_000;
const BLOCK: usize = 256;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [events, out, sets @ ..] = &args[..] else {
        return Err("events.txt out.wav [preset=NAME] [knob=value ...]".into());
    };
    let index = |id: &str| params::index_of(id).ok_or_else(|| format!("no knob {id}"));
    let mut knobs = ChoirState::default().values();
    for s in sets {
        let (k, v) = s.split_once('=').ok_or("name=value")?;
        if k == "preset" {
            knobs = params::preset(v).ok_or_else(|| format!("no preset {v}"))?.values();
        } else {
            knobs[index(k)?] = v.parse()?;
        }
    }
    let mut ev: Vec<(usize, String, Vec<f32>)> = Vec::new();
    let mut end = 0f32;
    for line in std::fs::read_to_string(events)?.lines().filter(|l| !l.trim().is_empty()) {
        let mut w = line.split_whitespace();
        let t: f32 = w.next().ok_or("time")?.parse()?;
        let kind = w.next().ok_or("kind")?.to_string();
        let v: Vec<f32> = w.map(str::parse).collect::<Result<_, _>>()?;
        let last = *v.last().ok_or("value")?;
        end = end.max(t + if kind == "on" || kind == "slide" { last } else { 0.0 });
        ev.push(((t * SR as f32) as usize, kind, v));
    }
    ev.sort_by_key(|e| e.0);
    let total = ((end + 5.0) * SR as f32) as usize;
    let sr = SR as f32;
    let room = params::resolve(&knobs).room;
    let mut choir = ChoirInst::from_knobs(1, &knobs, table::shapes(sr), hall::ir(sr, room));
    let (mut l, mut r) = (vec![0f32; total], vec![0f32; total]);
    let (mut most, mut worst) = (0, 0f64);
    let _nd = wave_engine::processor::NoDenormals::new();
    let t0 = std::time::Instant::now();
    let mut next = ev.iter().peekable();
    for at in (0..total).step_by(BLOCK) {
        let n = BLOCK.min(total - at);
        while let Some((t, kind, v)) = next.next_if(|e| e.0 < at + n) {
            let (delay, len) = (t.saturating_sub(at) as u32, |s: f32| (s * sr) as u32);
            match (kind.as_str(), &v[..]) {
                ("on", [key, vel, secs]) => choir.note(delay, len(*secs), *key as u8, vel / 127.0, Dest::Track(0), 0.0, 1.0, 0.0),
                ("slide", [key, secs]) => choir.slide(delay, *key as u8, len(*secs)),
                (knob, [x]) => choir.set_knob(index(knob)?, *x),
                _ => return Err(format!("{kind}: wrong number of values").into()),
            }
        }
        let b0 = std::time::Instant::now();
        choir.render_into(&mut l[at..at + n], &mut r[at..at + n]);
        worst = worst.max(b0.elapsed().as_secs_f64() / (n as f64 / SR as f64));
        most = most.max(choir.sounding());
    }
    let load = t0.elapsed().as_secs_f64() / (total as f64 / SR as f64);
    let spec = hound::WavSpec { channels: 2, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(out, spec)?;
    let peak = l.iter().chain(&r).fold(0f32, |a, x| a.max(x.abs()));
    for (a, b) in l.iter().zip(&r) {
        w.write_sample(*a)?;
        w.write_sample(*b)?;
    }
    w.finalize()?;
    println!(
        "{out}: {:.1} s, load {:.1} % (worst block {:.0} %), up to {most} singers, peak {:.1} dBFS",
        total as f32 / sr,
        load * 100.0,
        worst * 100.0,
        20.0 * peak.max(1e-9).log10()
    );
    Ok(())
}
