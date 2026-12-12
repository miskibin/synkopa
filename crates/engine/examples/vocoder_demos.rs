//! Listening demos for Vocoder (`docs/vocoder.md`):
//! `cargo run -p wave-engine --release --example vocoder_demos -- <out dir>`
//!
//! Renders MP3 listening demos (dry excerpt, 0.4 s silence, then vocoded excerpt with tail):
//! - Real vocal (`site/docs/audio/voice-demo.mp3`) through key internal presets (Classic 24-Band,
//!   Daft Robot, Choir Pad, Glottal Talkbox LPC, Deep Monster, Crystal Whisper, Ethereal Traces)
//! - Real vocal with an external chordal saw/pad carrier routed via `process_keyed` sidechain
//! - Factory percussion loop through Self-vocoding (`Drum Resynth`)
//!
//! Prints RMS levels, true peaks, and real-time CPU load at 128-sample blocks.

use std::f32::consts::TAU;
use std::path::Path;

use wave_engine::catalog::{load_preset, new_fx, param_block_in, presets};
use wave_engine::dsp::create;
use wave_engine::{sources, FxKind, ProcessCtx};

#[allow(clippy::too_many_arguments)]
fn render_bank(
    fx: &wave_engine::Fx,
    l: &[f32],
    r: &[f32],
    key: Option<&[f32]>,
    sr: f32,
    song_key: u8,
    scale: u32,
    block: usize,
) -> (Vec<f32>, Vec<f32>, f64) {
    let mut p = create(FxKind::Vocoder).unwrap();
    p.prepare(sr, block);
    p.set_params(&param_block_in(fx, Some(song_key), scale));
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    let t0 = std::time::Instant::now();
    let mut at = 0usize;
    while at < l.len() {
        let end = (at + block).min(l.len());
        let ctx = ProcessCtx { sample_rate: sr, bpm: 120.0, beat: at as f64 * 2.0 / sr as f64, playing: true };
        match key {
            Some(k) => p.process_keyed(&mut l[at..end], &mut r[at..end], &k[at..end], &ctx),
            None => p.process(&mut l[at..end], &mut r[at..end], &ctx),
        }
        at = end;
    }
    (l, r, t0.elapsed().as_secs_f64())
}

fn interleave(segs: &[(&[f32], &[f32])], sr: f32) -> Vec<f32> {
    let gap = (sr * 0.4) as usize;
    let mut out = Vec::new();
    for (i, (l, r)) in segs.iter().enumerate() {
        if i > 0 {
            out.extend(std::iter::repeat_n(0.0, gap * 2));
        }
        for (&a, &b) in l.iter().zip(*r) {
            out.push(a.clamp(-1.0, 1.0));
            out.push(b.clamp(-1.0, 1.0));
        }
    }
    out
}

/// Lush detuned supersaw chord progression (Am7 -> Fmaj7 -> Cmaj7 -> G6) for external sidechain demos.
fn synth_chord_carrier(n: usize, sr: f32) -> (Vec<f32>, Vec<f32>) {
    // 4 chords across the clip duration
    let chords: [[f32; 4]; 4] = [
        [110.00, 164.81, 196.00, 261.63], // Am7
        [87.31, 130.81, 164.81, 220.00],  // Fmaj7
        [130.81, 164.81, 196.00, 246.94], // Cmaj7
        [98.00, 146.83, 196.00, 246.94],  // G
    ];
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut ph_l = [0.0f32; 4];
    let mut ph_r = [0.13f32; 4];
    let step = (n / 4).max(1);
    for i in 0..n {
        let ch = chords[(i / step).min(3)];
        let mut sl = 0.0f32;
        let mut sr_s = 0.0f32;
        for v in 0..4 {
            let fl = ch[v] * 0.996;
            let fr = ch[v] * 1.004;
            ph_l[v] = (ph_l[v] + fl / sr).fract();
            ph_r[v] = (ph_r[v] + fr / sr).fract();
            // Rich band-bright saw + subtle second harmonic
            sl += (2.0 * ph_l[v] - 1.0) + 0.25 * (TAU * ph_l[v]).sin();
            sr_s += (2.0 * ph_r[v] - 1.0) + 0.25 * (TAU * ph_r[v]).sin();
        }
        l[i] = sl * 0.16;
        r[i] = sr_s * 0.16;
    }
    (l, r)
}

fn slug(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn load_mono_stereo(path: &Path, max_s: f64) -> (Vec<f32>, Vec<f32>, f32) {
    let d = wave_audio_file::decode_stereo(path, |_| None).expect("decode audio");
    let sr = d.sample_rate as f32;
    let n = ((max_s * d.sample_rate) as usize).min(d.frames);
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        l.push(d.data[i * 2]);
        r.push(d.data[i * 2 + 1]);
    }
    (l, r, sr)
}

fn rms_db(l: &[f32], r: &[f32]) -> f32 {
    let mean = l.iter().chain(r).map(|v| v * v).sum::<f32>() / (l.len() + r.len()).max(1) as f32;
    20.0 * mean.sqrt().max(1e-7).log10()
}

fn peak_db(l: &[f32], r: &[f32]) -> f32 {
    let pk = l.iter().chain(r).map(|v| v.abs()).fold(0.0f32, f32::max);
    20.0 * pk.max(1e-7).log10()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_dir = Path::new(args.get(1).map(String::as_str).unwrap_or("target/vocoder-demos"));
    std::fs::create_dir_all(out_dir).unwrap();

    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let vocal_path = repo.join("site/docs/audio/voice-demo.mp3");
    let (vl, vr, sr) = load_mono_stereo(&vocal_path, 8.0);
    let tail = (sr * 1.6) as usize;
    let mut vlt = vl.clone();
    let mut vrt = vr.clone();
    vlt.extend(std::iter::repeat_n(0.0, tail));
    vrt.extend(std::iter::repeat_n(0.0, tail));

    println!("Source vocal: {} ({:.2} s @ {} Hz, RMS {:.1} dBFS)", vocal_path.display(), vl.len() as f32 / sr, sr, rms_db(&vl, &vr));

    let all_presets = presets(FxKind::Vocoder);
    let mut costs = vec![];

    // 1. Render key internal-carrier presets on real vocal (A minor song key = 9, scale = 2)
    for idx in [0usize, 1, 2, 3, 4, 5, 8] {
        let pr = &all_presets[idx];
        let mut fx = new_fx(1, FxKind::Vocoder, 120.0);
        load_preset(&mut fx, idx, 120.0);
        let (wl, wr, _) = render_bank(&fx, &vlt, &vrt, None, sr, 9, 2, 512);
        let path = out_dir.join(format!("{:02}-{}.mp3", idx + 1, slug(pr.name)));
        sources::write_mp3(&path, &interleave(&[(&vl, &vr), (&wl, &wr)], sr), sr as u32, 192, None as Option<&sources::Mp3Tags>).unwrap();
        let (_, _, el) = render_bank(&fx, &vl, &vr, None, sr, 9, 2, 128);
        let cpu = 100.0 * el / (vl.len() as f64 / sr as f64);
        costs.push((cpu, pr.name));
        println!(
            "  [preset {:02}] {:<18} RMS {:>5.1} dB  Peak {:>5.1} dB  CPU {:>4.2}%  -> {}",
            idx,
            pr.name,
            rms_db(&wl[..vl.len()], &wr[..vr.len()]),
            peak_db(&wl, &wr),
            cpu,
            path.display()
        );
    }

    // 2. External chordal synth carrier via Sidechain (`On Carrier` preset 7 — full stereo synth modulated by vocal!)
    {
        let (cl, cr) = synth_chord_carrier(vlt.len(), sr);
        let mod_mono: Vec<f32> = vlt.iter().zip(&vrt).map(|(a, b)| 0.5 * (a + b)).collect();
        let mut fx = new_fx(2, FxKind::Vocoder, 120.0);
        load_preset(&mut fx, 7, 120.0); // Stereo Pad Mod (On Carrier)
        let (wl, wr, _) = render_bank(&fx, &cl, &cr, Some(&mod_mono), sr, 9, 2, 512);
        let path = out_dir.join("08-external-synth-chord-sidechain.mp3");
        sources::write_mp3(&path, &interleave(&[(&vl, &vr), (&wl, &wr)], sr), sr as u32, 192, None as Option<&sources::Mp3Tags>).unwrap();
        let (_, _, el) = render_bank(&fx, &cl[..vl.len()], &cr[..vr.len()], Some(&mod_mono[..vl.len()]), sr, 9, 2, 128);
        let cpu = 100.0 * el / (vl.len() as f64 / sr as f64);
        costs.push((cpu, "External Synth Chord SC"));
        println!(
            "  [sidechain] {:<18} RMS {:>5.1} dB  Peak {:>5.1} dB  CPU {:>4.2}%  -> {}",
            "Synth Chord SC",
            rms_db(&wl[..vl.len()], &wr[..vr.len()]),
            peak_db(&wl, &wr),
            cpu,
            path.display()
        );
    }

    // 3. Self-vocoding on beat (`site/audio/demo-beat.mp3`) with `Drum Resynth` (preset 9)
    let beat_path = repo.join("site/audio/demo-beat.mp3");
    if beat_path.exists() {
        let (bl, br, bsr) = load_mono_stereo(&beat_path, 6.0);
        let mut fx = new_fx(3, FxKind::Vocoder, 120.0);
        load_preset(&mut fx, 9, 120.0);
        let (wl, wr, _) = render_bank(&fx, &bl, &br, None, bsr, 9, 2, 512);
        let path = out_dir.join("09-drum-resynth-self.mp3");
        sources::write_mp3(&path, &interleave(&[(&bl, &br), (&wl, &wr)], bsr), bsr as u32, 192, None as Option<&sources::Mp3Tags>).unwrap();
        println!(
            "  [self-mod ] {:<18} RMS {:>5.1} dB  Peak {:>5.1} dB            -> {}",
            "Drum Resynth",
            rms_db(&wl, &wr),
            peak_db(&wl, &wr),
            path.display()
        );
    }

    // 4. Showcase montage MP3: Dry vocal -> Classic 24-Band -> Daft Robot -> Choir Pad -> Glottal Talkbox (LPC) -> External Synth Chords
    {
        let short_n = ((sr * 4.5) as usize).min(vl.len());
        let dry_l = &vl[..short_n];
        let dry_r = &vr[..short_n];
        let mut fx0 = new_fx(10, FxKind::Vocoder, 120.0);
        load_preset(&mut fx0, 0, 120.0);
        let (c_l, c_r, _) = render_bank(&fx0, dry_l, dry_r, None, sr, 9, 2, 512);
        let mut fx1 = new_fx(11, FxKind::Vocoder, 120.0);
        load_preset(&mut fx1, 1, 120.0);
        let (r_l, r_r, _) = render_bank(&fx1, dry_l, dry_r, None, sr, 9, 2, 512);
        let mut fx2 = new_fx(12, FxKind::Vocoder, 120.0);
        load_preset(&mut fx2, 2, 120.0);
        let (p_l, p_r, _) = render_bank(&fx2, dry_l, dry_r, None, sr, 9, 2, 512);
        let mut fx3 = new_fx(13, FxKind::Vocoder, 120.0);
        load_preset(&mut fx3, 3, 120.0);
        let (lpc_l, lpc_r, _) = render_bank(&fx3, dry_l, dry_r, None, sr, 9, 2, 512);
        let (sl, sr_c) = synth_chord_carrier(short_n, sr);
        let mod_m: Vec<f32> = dry_l.iter().zip(dry_r).map(|(a, b)| 0.5 * (a + b)).collect();
        let mut fx7 = new_fx(14, FxKind::Vocoder, 120.0);
        load_preset(&mut fx7, 7, 120.0);
        let (sc_l, sc_r, _) = render_bank(&fx7, &sl, &sr_c, Some(&mod_m), sr, 9, 2, 512);

        let montage = out_dir.join("00-vocoder-showcase-montage.mp3");
        sources::write_mp3(
            &montage,
            &interleave(&[(dry_l, dry_r), (&c_l, &c_r), (&r_l, &r_r), (&p_l, &p_r), (&lpc_l, &lpc_r), (&sc_l, &sc_r)], sr),
            sr as u32,
            192,
            None as Option<&sources::Mp3Tags>,
        )
        .unwrap();
        println!("  [montage  ] Dry -> Classic -> Robot -> Choir Pad -> LPC Talkbox -> Synth Chords -> {}", montage.display());
    }

    let avg = costs.iter().map(|c| c.0).sum::<f64>() / costs.len().max(1) as f64;
    println!("Average RT CPU (128-sample blocks): {avg:.2}% of one core");
}
