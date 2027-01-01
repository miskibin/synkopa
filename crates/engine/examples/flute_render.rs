//! cargo run --offline -p wave-engine --example flute_render -- events.txt out.wav "Concert Solo" [breath=90 ...]
//! Each line: seconds on MIDI-key velocity duration-in-seconds.

use wave_engine::{
    flute::{params, FluteInst, ROOM},
    piano::hall,
    synth::Dest,
};

const SR: u32 = 48000;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [events, out, preset, settings @ ..] = &args[..] else { return Err("events.txt out.wav preset [name=value ...]".into()) };
    let mut state = params::preset(preset).ok_or("unknown preset")?;
    for s in settings {
        let (id, x) = s.split_once('=').ok_or("expected name=value")?;
        *state.get_mut(id).ok_or("unknown control")? = x.parse()?;
    }
    state.check()?;
    let mut ev = Vec::new();
    let mut end = 0;
    for line in std::fs::read_to_string(events)?.lines().filter(|s| !s.trim().is_empty()) {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [t, "on", key, v, d] = fields[..] else { return Err("expected: seconds on key velocity duration".into()) };
        let at = (t.parse::<f64>()? * SR as f64) as usize;
        let len = (d.parse::<f64>()? * SR as f64) as u32;
        end = end.max(at + len as usize);
        ev.push((at, key.parse::<u8>()?, v.parse::<u8>()?, len));
    }
    ev.sort_by_key(|e| e.0);
    let total = end + SR as usize * 3;
    let mut inst = FluteInst::from_knobs(1, &state.values(), SR as f32, hall::ir(SR as f32, ROOM));
    let (mut l, mut r) = (vec![0.0; total], vec![0.0; total]);
    let _nd = wave_engine::processor::NoDenormals::new();
    let t0 = std::time::Instant::now();
    let mut i = 0;
    for at in (0..total).step_by(256) {
        let hi = (at + 256).min(total);
        while i < ev.len() && ev[i].0 < hi {
            let (t, key, v, len) = ev[i];
            inst.note((t - at) as u32, len, key, v as f32 / 127.0, Dest::Track(0), 0.0, 1.0, 0.0);
            i += 1;
        }
        inst.render_into(&mut l[at..hi], &mut r[at..hi]);
    }
    let load = t0.elapsed().as_secs_f64() * 100.0 * SR as f64 / total as f64;
    let mut w = hound::WavWriter::create(
        out,
        hound::WavSpec { channels: 2, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float },
    )?;
    let mut peak = 0.0_f32;
    for (a, b) in l.into_iter().zip(r) {
        peak = peak.max(a.abs()).max(b.abs());
        w.write_sample(a)?;
        w.write_sample(b)?;
    }
    w.finalize()?;
    println!("{out} load {load:.2}% peak {:.1} dBFS", 20.0 * peak.log10());
    Ok(())
}
