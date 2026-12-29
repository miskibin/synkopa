//! Renders Synkopa Piano from a plain event list, for listening checks.
//!
//!   cargo run --release -p wave-engine --example piano_render -- events.txt out.wav [name=value ...]
//!
//! One event per line: `seconds on KEY VEL SECONDS`, `seconds pedal 0..1`, `seconds soft 0..1`.
//! KEY is a MIDI number, VEL 1..127. Settings are the fields of `piano::Params`. `motion=FILE` also
//! writes how the strings move, 60 frames a second, for pictures of the instrument: pedal (0..255),
//! struck[88], ringing along[88] as in the telemetry.

use wave_engine::piano::{Params, PianoInst, KEYS};
use wave_engine::synth::Dest;

const SR: u32 = 48_000;
/// Bytes of one motion frame.
const FRAME: usize = 1 + 2 * KEYS;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [events, out, sets @ ..] = &args[..] else { return Err("events.txt out.wav [name=value ...]".into()) };
    let mut p = Params::default();
    let mut motion: Option<(&str, Vec<u8>)> = None;
    for s in sets {
        let (k, v) = s.split_once('=').ok_or("name=value")?;
        if k == "motion" {
            motion = Some((v, Vec::new()));
            continue;
        }
        let v: f32 = v.parse()?;
        *match k {
            "hammer" => &mut p.hammer,
            "dynamics" => &mut p.dynamics,
            "tilt" => &mut p.tilt,
            "unison" => &mut p.unison,
            "sustain" => &mut p.sustain,
            "resonance" => &mut p.resonance,
            "knock_db" => &mut p.knock_db,
            "noise" => &mut p.noise,
            "lid" => &mut p.lid,
            "distance" => &mut p.distance,
            "width" => &mut p.width,
            "space" => &mut p.space,
            "tune" => &mut p.tune,
            "room" => &mut p.room,
            _ => return Err(format!("no setting {k}").into()),
        } = v;
    }
    let mut ev: Vec<(u64, Vec<f32>, String)> = Vec::new();
    let mut end = 0f32;
    for line in std::fs::read_to_string(events)?.lines().filter(|l| !l.trim().is_empty()) {
        let mut w = line.split_whitespace();
        let t: f32 = w.next().ok_or("time")?.parse()?;
        let kind = w.next().ok_or("kind")?.to_string();
        let v: Vec<f32> = w.map(str::parse).collect::<Result<_, _>>()?;
        end = end.max(t + if kind == "on" { v[2].min(12.0) } else { 0.0 });
        ev.push(((t * SR as f32) as u64, v, kind));
    }
    ev.sort_by_key(|e| e.0);
    let total = ((end + 5.0) * SR as f32) as usize;
    let mut piano = PianoInst::new(1, p, SR as f32);
    let (mut l, mut r) = (vec![0f32; total], vec![0f32; total]);
    let (mut i, mut at, block) = (0, 0usize, 256usize);
    let (mut peak_modes, mut peak_notes, mut worst) = (0, 0, 0f64);
    let _nd = wave_engine::processor::NoDenormals::new();
    let t0 = std::time::Instant::now();
    while at < total {
        let n = block.min(total - at);
        while i < ev.len() && ev[i].0 < (at + n) as u64 {
            let (t, v, kind) = &ev[i];
            match kind.as_str() {
                "on" => piano.note(
                    (*t as usize).saturating_sub(at) as u32,
                    (v[2] * SR as f32) as u32,
                    v[0] as u8,
                    v[1] / 127.0,
                    Dest::Track(0),
                    0.0,
                    1.0,
                    0.0,
                ),
                "pedal" => p.pedal = v[0],
                "soft" => p.soft = v[0],
                _ => {}
            }
            i += 1;
        }
        piano.set_params(&p);
        let b0 = std::time::Instant::now();
        piano.render_into(&mut l[at..at + n], &mut r[at..at + n]);
        worst = worst.max(b0.elapsed().as_secs_f64() / (n as f64 / SR as f64));
        peak_modes = peak_modes.max(piano.modes());
        peak_notes = peak_notes.max(piano.sounding());
        at += n;
        if let Some((_, frames)) = &mut motion {
            while frames.len() / FRAME * SR as usize / 60 < at {
                let mut m = [[0.0; KEYS]; 2];
                piano.motion(&mut m);
                frames.push((piano.pedal() * 255.0) as u8);
                frames.extend(m.iter().flatten().map(|x| (255.0 + 20.0 * x.max(1e-9).log10() / 0.35).clamp(0.0, 255.0) as u8));
            }
        }
    }
    if let Some((file, frames)) = &motion {
        std::fs::write(file, frames)?;
    }
    let el = t0.elapsed().as_secs_f64();
    let mut w = hound::WavWriter::create(
        out,
        hound::WavSpec { channels: 2, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float },
    )?;
    let pk = l.iter().chain(&r).fold(0f32, |a, x| a.max(x.abs()));
    for (a, b) in l.iter().zip(&r) {
        w.write_sample(*a)?;
        w.write_sample(*b)?;
    }
    w.finalize()?;
    println!(
        "{out}: {:.1} s, load {:.1} % (worst block {:.0} %), up to {peak_notes} notes / {peak_modes} modes, peak {:.1} dBFS",
        total as f32 / SR as f32,
        el / (total as f64 / SR as f64) * 100.0,
        worst * 100.0,
        20.0 * pk.max(1e-9).log10()
    );
    Ok(())
}
