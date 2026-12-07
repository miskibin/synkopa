//! Renders an audio file through the Master with fixed parameters (no listen), for A/B tests of
//! single controls:
//!
//! ```text
//! cargo run --release -p wave-engine --example master_render -- IN OUT PARAMS.json
//! ```
//!
//! PARAMS is a JSON object of Master parameter ids → values (missing = the defaults); a
//! master_eval output's `params` object works as is. Writes 32-bit float WAV.

use std::collections::BTreeMap;
use std::path::Path;

use wave_engine::autovocal::render_stereo_with;
use wave_engine::dsp::master::Master;
use wave_engine::model::FxKind;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("usage: master_render IN OUT PARAMS.json");
        std::process::exit(2);
    }
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[3]).expect("read params")).expect("params json");
    let obj = v.get("params").unwrap_or(&v).as_object().expect("params object");
    let mut params: BTreeMap<String, f64> = wave_engine::catalog::default_params(FxKind::Master);
    for (k, x) in obj {
        if let Some(x) = x.as_f64() {
            params.insert(k.clone(), x);
        }
    }
    let d = wave_audio_file::decode_stereo(Path::new(&a[1]), |_| None).expect("decode");
    let sr = d.sample_rate as f32;
    let (l, r): (Vec<f32>, Vec<f32>) = d.data.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip();
    let (ol, or) = render_stereo_with(&mut Master::default(), FxKind::Master, &params, &l, &r, sr);
    let inter: Vec<f32> = ol.iter().zip(&or).flat_map(|(x, y)| [*x, *y]).collect();
    wave_engine::sources::write_wav(Path::new(&a[2]), &inter, sr as u32).expect("write");
}
