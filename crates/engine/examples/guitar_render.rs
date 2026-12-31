//! Renders Synkopa Guitar from a plain event list, for listening checks.
//!
//!   cargo run --release -p wave-engine --example guitar_render -- events.txt out.wav [preset=Flamenco] [knob=value ...]
//!
//! One event per line: `seconds on KEY VEL SECONDS [STRING]`, `seconds slide KEY SECONDS`,
//! `seconds pedal|bend|wheel X` or `seconds KNOB VALUE`. KEY is a MIDI number (24..35 choose the way of
//! playing, see `guitar::art`), VEL 1..127, STRING 1 = the highest; knobs and presets are those of
//! `guitar::params`.

use wave_engine::guitar::{hand, params, Coming, GuitarInst, AHEAD};
use wave_engine::model::GuitarState;
use wave_engine::synth::Dest;

const SR: u32 = 48_000;
const BLOCK: usize = 256;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [events, out, sets @ ..] = &args[..] else {
        return Err("events.txt out.wav [preset=NAME] [knob=value ...]".into());
    };
    let index = |id: &str| params::index_of(id).ok_or_else(|| format!("no knob {id}"));
    let mut knobs = GuitarState::default().values();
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
    for line in std::fs::read_to_string(events)?.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let mut w = line.split_whitespace();
        let t: f32 = w.next().ok_or("time")?.parse()?;
        let kind = w.next().ok_or("kind")?.to_string();
        let v: Vec<f32> = w.map(str::parse).collect::<Result<_, _>>()?;
        end = end.max(t + if kind == "on" { *v.get(2).ok_or("length")? } else { 0.0 });
        ev.push(((t * SR as f32) as usize, kind, v));
    }
    ev.sort_by_key(|e| e.0);
    let total = ((end + 3.0) * SR as f32) as usize;
    let mut g = GuitarInst::from_knobs(1, &knobs, SR as f32);
    let (mut l, mut r) = (vec![0f32; total], vec![0f32; total]);
    let _no_denormals = wave_engine::processor::NoDenormals::new();
    let (mut i, mut at, mut worst) = (0, 0, 0f64);
    let t0 = std::time::Instant::now();
    while at < total {
        let n = BLOCK.min(total - at);
        while i < ev.len() && ev[i].0 < at + n {
            let (t, kind, v) = &ev[i];
            let d = (t - at.min(*t)) as u32;
            let x = |k: usize| v.get(k).copied().unwrap_or(0.0);
            let len = |k: usize| (x(k) * SR as f32) as u32;
            match kind.as_str() {
                "on" => {
                    g.choose(v.get(3).map(|s| *s as u8));
                    g.note(d, len(2), x(0) as u8, x(1) / 127.0, Dest::Track(0), 0.0, 1.0, 0.0);
                }
                "slide" => g.slide(d, x(0) as u8, len(1)),
                "pedal" => g.sustain(x(0) > 0.5),
                "bend" => g.set_bend(x(0)),
                "wheel" => g.set_wheel(x(0)),
                k => g.set_knob(index(k)?, x(0)),
            }
            i += 1;
        }
        // what the sequencer would tell it
        let mut next = Coming::default();
        for (t, _, v) in ev[i..].iter().take_while(|e| e.0 < at + n + (AHEAD * SR as f32) as usize).filter(|e| e.1 == "on") {
            if v[0] as u8 >= hand::LOWEST {
                next.add((t - at) as u32, v[0] as u8);
            }
        }
        g.coming(&next);
        let b = std::time::Instant::now();
        g.render_into(&mut l[at..at + n], &mut r[at..at + n]);
        worst = worst.max(b.elapsed().as_secs_f64() * SR as f64 / n as f64);
        at += n;
    }
    let secs = total as f64 / SR as f64;
    let peak = l.iter().chain(&r).fold(0f32, |a, x| a.max(x.abs()));
    let spec = hound::WavSpec { channels: 2, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(out, spec)?;
    for (a, b) in l.iter().zip(&r) {
        w.write_sample(*a)?;
        w.write_sample(*b)?;
    }
    w.finalize()?;
    println!(
        "{out}: {secs:.1} s, load {:.1} % (worst block {:.0} %), peak {:.1} dBFS",
        t0.elapsed().as_secs_f64() / secs * 100.0,
        worst * 100.0,
        20.0 * peak.max(1e-9).log10()
    );
    Ok(())
}
