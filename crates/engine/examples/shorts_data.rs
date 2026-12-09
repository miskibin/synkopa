//! Prototype data dump for the Shorts video templates: the demo song's project JSON, the mix
//! (WAV) and a per-frame loudness + onset envelope for every stem. Not shipped.
//!
//! cargo run -p wave-engine --example shorts_data --release -- <out_dir> [from_beat] [to_beat]

use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48_000;
const FPS: usize = 30;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(args.get(1).expect("out dir"));
    std::fs::create_dir_all(&out).unwrap();
    let p = demo::demo_project();
    let from: f64 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(0.0);
    let to: f64 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or_else(|| p.clips.iter().map(|c| c.start + c.len).fold(0.0, f64::max));
    let e = Engine::new(p.clone(), Arc::new(NoPlugins));
    let key = e.project_key();
    let go = AtomicBool::new(false);

    let mix = e.render(from, to, 0.0, SR).unwrap();
    write_wav(&out.join("mix.wav"), &mix);

    let hop = SR as usize / FPS;
    let mut stems = Vec::new();
    for (id, name) in Engine::stem_inserts(&e.project()) {
        let s = e.render_stem(id, from, to, 0.0, SR, &go).unwrap();
        let color = p.inserts.iter().find(|m| m.id == id).map(|m| m.color.clone()).unwrap_or_default();
        let (rms, onset) = envelope(&s, hop);
        stems.push(serde_json::json!({ "id": id, "name": name, "color": color, "rms": rms, "onset": onset }));
        eprintln!("stem {name}");
    }
    let (mix_rms, mix_onset) = envelope(&mix, hop);
    let json = serde_json::json!({
        "fps": FPS, "from": from, "to": to, "sr": SR,
        "key": key.current.map(|k| format!("{k:?}")),
        "keyEstimate": key.key.map(|k| format!("{k:?}")),
        "mix": { "rms": mix_rms, "onset": mix_onset },
        "stems": stems,
        "project": serde_json::to_value(&p).unwrap(),
    });
    std::fs::write(out.join("data.json"), serde_json::to_string(&json).unwrap()).unwrap();
}

/// Interleaved stereo in, per-frame (rms, positive rms rise) out.
fn envelope(x: &[f32], hop: usize) -> (Vec<f32>, Vec<f32>) {
    let frames = x.len() / 2 / hop;
    let mut rms = Vec::with_capacity(frames);
    for f in 0..frames {
        let s = &x[f * hop * 2..(f + 1) * hop * 2];
        rms.push((s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt());
    }
    let onset = (0..frames).map(|f| if f == 0 { rms[0] } else { (rms[f] - rms[f - 1]).max(0.0) }).collect();
    (rms.iter().map(|v| (v * 1000.0).round() / 1000.0).collect(), onset)
}

fn write_wav(path: &std::path::Path, x: &[f32]) {
    let mut f = std::fs::File::create(path).unwrap();
    let data = x.len() as u32 * 2;
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&SR.to_le_bytes());
    h.extend_from_slice(&(SR * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    f.write_all(&h).unwrap();
    let pcm: Vec<u8> = x.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    f.write_all(&pcm).unwrap();
}
