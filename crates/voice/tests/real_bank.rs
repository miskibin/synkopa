//! Full-pipeline regression against a real voicebank: renders the M0 reference
//! phrase ("you are my sunshine" on the OpenUtau quarter-note grid, Chiaki
//! bank) and pins the exact frame count OpenUtau's own render produced
//! (261 mel frames = 133 632 samples), then — when the M0 spike's passed
//! render is available — compares shape and loudness against it.
//!
//! Ignored by default: it needs a real bank (~500 MB) and the g2p pack on
//! disk, which are user-installed, never bundled or downloaded by tests:
//!
//! ```text
//! # Linux first: the ONNX Runtime the G2P model loads (a clean checkout has none)
//! node scripts/fetch-onnxruntime.mjs
//! # the bank, the g2p pack and (optionally) a wav to compare against as
//! # environment variables, all on the ONE command line that runs the test —
//! # an assignment on its own line is gone by the time cargo starts:
//! SYNKOPA_VOICE_TEST_BANK=/path/to/Chiaki \
//! SYNKOPA_VOICE_TEST_G2P=/path/to/g2p-arpabet-plus-unpacked \
//! SYNKOPA_VOICE_SPIKE_WAV=/path/to/render.wav \
//! cargo test -p wave-voice --test real_bank -- --ignored --nocapture
//! ```
//!
//! Diffusion sampling is unseeded (OpenUtau seeds per phrase hash; `ort` does
//! not), so two runs differ run-to-run: the comparison thresholds are loose by
//! design. The exact sample count is the tight layout regression.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use wave_voice::{render_with, Bank, G2pEn, RenderOpts, Sessions, VoiceNote};

fn required_env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!(
            "this test needs {name} to point at real data (a DiffSinger bank / the g2p-arpabet-plus pack); \
             see the module docs"
        )
    })
}

/// The M0 reference grid: quarter notes at 120 BPM, last note 750 ms, tones
/// G4–E4–E4–E4–C4 (67/64/64/64/60).
fn reference_phrase() -> Vec<VoiceNote> {
    [("you", 67.0, 0.5), ("are", 64.0, 0.5), ("my", 64.0, 0.5), ("sun", 64.0, 0.5), ("shine", 60.0, 0.75)]
        .into_iter()
        .map(|(lyric, midi, dur)| VoiceNote { lyric: Some(lyric.into()), midi, dur_s: dur })
        .collect()
}

#[test]
#[ignore]
fn renders_the_reference_phrase_like_the_m0_spike() {
    let bank_dir = required_env("SYNKOPA_VOICE_TEST_BANK");
    let bank = Bank::load(Path::new(&bank_dir)).unwrap();
    let g2p_dir_string = required_env("SYNKOPA_VOICE_TEST_G2P");
    let g2p_dir = Path::new(&g2p_dir_string);
    let g2p = G2pEn::open(&g2p_dir.join("dict.txt"), &g2p_dir.join("phones.txt"), Some(&g2p_dir.join("g2p.onnx"))).unwrap();

    // The dictionary path the reference phrase exercises.
    assert_eq!(g2p.query("sunshine").unwrap(), ["s", "ah", "n", "sh", "ay", "n"]);

    let sessions = Arc::new(Sessions::load(&bank).unwrap());
    let opts = RenderOpts::default();
    let t = Instant::now();
    let rendered = render_with(&sessions, &bank, &g2p, &reference_phrase(), &opts).unwrap();
    let elapsed = t.elapsed();
    println!(
        "rendered {} samples ({:.2} s at {} Hz) in {:.2?}",
        rendered.samples.len(),
        rendered.samples.len() as f64 / rendered.sample_rate as f64,
        rendered.sample_rate,
        elapsed
    );

    // 261 mel frames × hop 512: [SP 8][y 8][44+43+43+43+64][SP 8] — the exact
    // length of OpenUtau's cached reference render. Any layout drift moves it.
    assert_eq!(rendered.sample_rate, 44100);
    assert_eq!(rendered.samples.len(), 261 * 512, "phrase layout changed");

    // Audible and at the reference level: the M0 spike measured −9…−11 dB
    // sustain for our render vs −17/−18 dB for OpenUtau's (pre-gain work), so
    // the band is wide but silence fails.
    let peak = rendered.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = (rendered.samples.iter().map(|s| s * s).sum::<f32>() / rendered.samples.len() as f32).sqrt();
    println!("peak {:.1} dBFS, rms {:.1} dBFS", 20.0 * peak.log10(), 20.0 * rms.log10());
    assert!(peak > 0.05, "render is near-silent (peak {peak})");
    assert!(rms > 0.01, "render has no energy (rms {rms})");

    // Optional dump for differential debugging (run-to-run determinism checks).
    if let Ok(out) = std::env::var("SYNKOPA_VOICE_RENDER_OUT") {
        let spec =
            hound::WavSpec { channels: 1, sample_rate: rendered.sample_rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&out, spec).unwrap();
        for s in &rendered.samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        println!("wrote {out}");
    }

    if let Ok(spike) = std::env::var("SYNKOPA_VOICE_SPIKE_WAV") {
        let mut reader = hound::WavReader::open(&spike).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 1, "spike render is mono");
        let reference: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Int => reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32767.0).collect(),
            hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.unwrap()).collect(),
        };
        assert_eq!(reference.len(), rendered.samples.len(), "same phrase, same length");
        let dot: f64 = reference.iter().zip(&rendered.samples).map(|(a, b)| (*a as f64) * (*b as f64)).sum();
        let na: f64 = reference.iter().map(|a| (*a as f64) * (*a as f64)).sum();
        let nb: f64 = rendered.samples.iter().map(|b| (*b as f64) * (*b as f64)).sum();
        let cosine = dot / (na.sqrt() * nb.sqrt()).max(1e-12);
        println!("cosine vs M0 spike render: {cosine:.4}");
        assert!(cosine > 0.8, "diverged from the M0 render (cosine {cosine})");
    }
}

/// The docs' second demo: the full line "you are my sunshine, my only
/// sunshine" with a rest, a breath and a carried syllable in one phrase —
/// the span features the reference phrase never exercises. Ignored like the
/// reference render; `SYNKOPA_VOICE_DEMO_OUT` dumps the wav.
#[test]
#[ignore]
fn renders_the_longer_demo_line() {
    let bank_dir = required_env("SYNKOPA_VOICE_TEST_BANK");
    let bank = Bank::load(Path::new(&bank_dir)).unwrap();
    let g2p_dir_string = required_env("SYNKOPA_VOICE_TEST_G2P");
    let g2p_dir = Path::new(&g2p_dir_string);
    let g2p = G2pEn::open(&g2p_dir.join("dict.txt"), &g2p_dir.join("phones.txt"), Some(&g2p_dir.join("g2p.onnx"))).unwrap();

    let mut phrase: Vec<VoiceNote> = [
        ("you", 60.0, 0.45),
        ("are", 64.0, 0.45),
        ("my", 67.0, 0.45),
        ("sun", 67.0, 0.45),
        ("shine", 69.0, 0.9),
        ("-", 0.0, 0.3),   // a gap the singer holds silent
        ("br", 0.0, 0.35), // a breath before the second half
        ("my", 67.0, 0.45),
        ("on", 65.0, 0.45),
        ("", 64.0, 0.45), // "ly" carries "-on"'s vowel
        ("sun", 62.0, 0.45),
        ("shine", 60.0, 1.0),
    ]
    .into_iter()
    .map(|(lyric, midi, dur)| VoiceNote { lyric: if lyric.is_empty() { None } else { Some(lyric.into()) }, midi, dur_s: dur })
    .collect();
    let sung_s: f64 = phrase.iter().map(|n| n.dur_s).sum();
    let opts = RenderOpts::default();
    let t = Instant::now();
    let rendered = render_with(&Arc::new(Sessions::load(&bank).unwrap()), &bank, &g2p, &std::mem::take(&mut phrase), &opts).unwrap();
    println!(
        "rendered {} samples ({:.2} s at {} Hz, sung {sung_s:.2} s) in {:.2?}",
        rendered.samples.len(),
        rendered.samples.len() as f64 / rendered.sample_rate as f64,
        rendered.sample_rate,
        t.elapsed()
    );

    // Loose: the dur model owns the proportions, the head lead and the pads
    // add around the sung seconds. A layout bug moves it out of this window.
    let secs = rendered.samples.len() as f64 / rendered.sample_rate as f64;
    assert!(secs > sung_s * 0.8 && secs < sung_s * 1.6, "unrealistic length {secs:.2} s for {sung_s:.2} s sung");

    let peak = rendered.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = (rendered.samples.iter().map(|s| s * s).sum::<f32>() / rendered.samples.len() as f32).sqrt();
    println!("peak {:.1} dBFS, rms {:.1} dBFS", 20.0 * peak.log10(), 20.0 * rms.log10());
    assert!(peak > 0.05, "render is near-silent (peak {peak})");
    assert!(rms > 0.01, "render has no energy (rms {rms})");

    if let Ok(out) = std::env::var("SYNKOPA_VOICE_DEMO_OUT") {
        let spec =
            hound::WavSpec { channels: 1, sample_rate: rendered.sample_rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&out, spec).unwrap();
        for s in &rendered.samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        println!("wrote {out}");
    }
}

/// Renders whatever `SYNKOPA_VOICE_DEMO_LYRICS` holds — words separated by
/// spaces (`-` is a rest, punctuation is ignored) — on a generated singable
/// contour, so an example render is one command with no code change.
/// `SYNKOPA_VOICE_DEMO_OUT` dumps the wav, like the other renders.
#[test]
#[ignore]
fn renders_lyrics_from_the_environment() -> Result<(), Box<dyn std::error::Error>> {
    let bank_dir = required_env("SYNKOPA_VOICE_TEST_BANK");
    let bank = Bank::load(Path::new(&bank_dir)).unwrap();
    let g2p_dir_string = required_env("SYNKOPA_VOICE_TEST_G2P");
    let g2p_dir = Path::new(&g2p_dir_string);
    let g2p = G2pEn::open(&g2p_dir.join("dict.txt"), &g2p_dir.join("phones.txt"), Some(&g2p_dir.join("g2p.onnx"))).unwrap();

    let words = std::env::var("SYNKOPA_VOICE_DEMO_LYRICS").unwrap_or_else(|_| "you are my sunshine".into());
    // a C-major-pentatonic-ish contour that cycles; the last note lands on the
    // tonic and holds, so every phrase ends settled
    let contour = [60.0f32, 64.0, 67.0, 69.0, 67.0, 64.0, 62.0, 64.0, 67.0, 72.0, 69.0, 67.0];
    let mut phrase: Vec<VoiceNote> = Vec::new();
    let mut k = 0usize;
    for tok in words.split_whitespace() {
        let clean: String = tok.chars().filter(|c| c.is_alphanumeric()).collect();
        if clean.is_empty() {
            phrase.push(VoiceNote { lyric: Some("-".into()), midi: 0.0, dur_s: 0.3 });
            continue;
        }
        // a multi-syllable word spreads its vowel groups over notes — the
        // word sings on the first note and the other groups carry it, exactly
        // like typing "dra" and "-" in the Piano roll. One note per 6-phone
        // cram is unintelligible ("dragon" in 0.45 s is not a word).
        let phones = g2p.query_lyric(&clean)?;
        let syllables = phones.iter().filter(|p| g2p.is_vowel(p)).count().max(1);
        for v in 0..syllables {
            phrase.push(VoiceNote {
                lyric: if v == 0 { Some(clean.to_ascii_lowercase()) } else { None },
                midi: contour[k % contour.len()],
                dur_s: 0.45,
            });
            k += 1;
        }
    }
    assert!(!phrase.is_empty(), "SYNKOPA_VOICE_DEMO_LYRICS produced no words");
    if phrase.last().is_some_and(|n| n.lyric.as_deref() != Some("-")) {
        phrase.last_mut().unwrap().dur_s = 1.0;
        phrase.last_mut().unwrap().midi = 60.0;
    }
    let sung_s: f64 = phrase.iter().map(|n| n.dur_s).sum();

    let opts = RenderOpts::default();
    let rendered = render_with(&Arc::new(Sessions::load(&bank).unwrap()), &bank, &g2p, &phrase, &opts).unwrap();
    let secs = rendered.samples.len() as f64 / rendered.sample_rate as f64;
    println!("rendered {secs:.2} s (sung {sung_s:.2} s, {} words)", phrase.len());
    assert!(secs > sung_s * 0.8 && secs < sung_s * 1.6, "unrealistic length {secs:.2} s for {sung_s:.2} s sung");
    let peak = rendered.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.05, "render is near-silent (peak {peak})");

    if let Ok(out) = std::env::var("SYNKOPA_VOICE_DEMO_OUT") {
        let spec =
            hound::WavSpec { channels: 1, sample_rate: rendered.sample_rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&out, spec).unwrap();
        for s in &rendered.samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        println!("wrote {out}");
    }
    Ok(())
}
