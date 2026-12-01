//! A sampler channel made from an audio clip plays exactly the part of the file the clip plays,
//! at its pitch, speed, gain and pan; one undo step takes it back.

use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;

/// A 4 s file at 120 BPM (8 beats) on track 0, and its clip.
fn setup(tag: &str) -> (Arc<Engine>, Clip) {
    setup_secs(tag, 4)
}

/// [`setup`] with a file of `secs` seconds.
fn setup_secs(tag: &str, secs: usize) -> (Arc<Engine>, Clip) {
    let mut p = Project::empty();
    p.bpm = 120.0;
    let e = Engine::new(p, Arc::new(NoPlugins));
    let dir = std::env::temp_dir().join(format!("wave-clipsampler-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("guitar.wav");
    let x: Vec<f32> = (0..SR as usize * secs)
        .flat_map(|i| {
            let s = 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin();
            [s, s]
        })
        .collect();
    sources::write_wav(&wav, &x, SR).unwrap();
    let (_, clips, _) = e.import_audio(std::slice::from_ref(&wav), Some((0, 0.0))).unwrap();
    let clip = e.project().clips.into_iter().find(|c| c.id == clips[0]).unwrap();
    (e, clip)
}

/// What the CLI action does: the prepared sound, then the channel as the undo step.
fn make(e: &Engine, clip: u64, index: Option<usize>) -> (ClipSample, u64) {
    let s = e.clip_sample(clip).unwrap();
    let id = e.project().next_id;
    let mut ch = Channel::sampler(id, &s.name, &s.color, s.source_id);
    ch.root = s.root;
    (ch.vol, ch.pan) = (s.vol, s.pan);
    if let ChannelSrc::Sample { sampler, .. } = &mut ch.src {
        *sampler = s.sampler;
    }
    e.apply(&[Op::PutChannel { channel: ch, index }], false, None).unwrap();
    (s, id)
}

fn sampler_of(e: &Engine, ch: u64) -> (u64, SamplerState, u8) {
    let p = e.project();
    let c = p.channels.iter().find(|c| c.id == ch).unwrap();
    match &c.src {
        ChannelSrc::Sample { source, sampler, .. } => (*source, *sampler, c.root),
        _ => panic!("not a sampler"),
    }
}

#[test]
fn a_trimmed_clip_becomes_a_sampler_of_its_part_of_the_file_in_one_undo_step() {
    let (e, clip) = setup("trim");
    // beats 2..6 of the file (1 s .. 3 s), placed at beat 10, with a 50 ms fade in, rooted at A3
    let c = Clip { start: 10.0, offset: 2.0, len: 4.0, fade_in: 0.05, root: 57, ..clip.clone() };
    e.apply(&[Op::PutClips { clips: vec![c] }], false, None).unwrap();
    let n = e.project().channels.len();
    let (r, ch) = make(&e, clip.id, Some(0));
    assert!(!r.rendered, "a plain clip points at its file");
    assert_eq!(e.project().channels[0].id, ch, "placed where it was dropped");
    let (src, s, root) = sampler_of(&e, ch);
    assert_eq!(src, clip.source);
    assert!((s.start - 0.25).abs() < 1e-4 && (s.end - 0.75).abs() < 1e-4, "{} .. {}", s.start, s.end);
    assert_eq!((s.semi, root), (0, 57));
    assert!((s.fade_in_ms - 50.0).abs() < 1e-3);
    assert!(e.undo());
    assert_eq!(e.project().channels.len(), n, "one undo takes it back");
}

#[test]
fn a_reversed_clip_selects_the_mirrored_part_and_plays_it_backwards() {
    let (e, clip) = setup("rev");
    e.apply(&[Op::PutClips { clips: vec![Clip { offset: 2.0, len: 2.0, rev: true, ..clip.clone() }] }], false, None).unwrap();
    let (_, ch) = make(&e, clip.id, None);
    let (_, s, _) = sampler_of(&e, ch);
    // beats 2..4 of the reversed file are seconds 2..3 of the file
    assert!((s.start - 0.5).abs() < 1e-4 && (s.end - 0.75).abs() < 1e-4, "{} .. {}", s.start, s.end);
    assert!(s.reverse);
}

#[test]
fn a_turntable_stretch_is_the_sampler_pitch() {
    let (e, clip) = setup("turntable");
    // twice as long, resampled: an octave down
    e.apply(&[Op::PutClips { clips: vec![Clip { stretch: 2.0, resample: true, len: 16.0, ..clip.clone() }] }], false, None).unwrap();
    let (r, ch) = make(&e, clip.id, None);
    let (_, s, _) = sampler_of(&e, ch);
    assert!(!r.rendered);
    assert_eq!((s.semi, s.fine.round()), (-12, 0.0));
    assert!((s.start - 0.0).abs() < 1e-4 && (s.end - 1.0).abs() < 1e-4);
}

#[test]
fn a_pitch_keeping_stretch_is_rendered_into_a_file_of_the_clip_s_length() {
    let (e, clip) = setup("stretch");
    // 1.5× longer with the pitch kept, the first 6 beats of it (3 s)
    e.apply(&[Op::PutClips { clips: vec![Clip { stretch: 1.5, len: 6.0, ..clip.clone() }] }], false, None).unwrap();
    let (r, ch) = make(&e, clip.id, None);
    assert!(r.rendered);
    let p = e.project();
    let src = p.sources.iter().find(|s| s.id == r.source_id).unwrap();
    assert!((src.dur - 3.0).abs() < 0.01, "the file is what the clip plays: {} s", src.dur);
    assert!(std::path::Path::new(&src.path).is_file());
    let (s_id, s, _) = sampler_of(&e, ch);
    assert_eq!(s_id, r.source_id);
    assert_eq!((s.start, s.end, s.semi), (0.0, 1.0, 0));
    // one undo takes the channel and the new source
    assert!(e.undo());
    let p = e.project();
    assert!(!p.sources.iter().any(|s| s.id == r.source_id) && !p.channels.iter().any(|c| c.id == ch));
}

#[test]
fn only_audio_clips_become_samplers() {
    let (e, _) = setup("pattern");
    let pat = e.project().clips.iter().find(|c| c.kind != ClipKind::Audio).map(|c| c.id);
    assert!(e.clip_sample(999_999).is_err());
    if let Some(id) = pat {
        assert!(e.clip_sample(id).is_err());
    }
}

#[test]
fn a_fade_longer_than_the_sampler_s_is_rendered_into_the_file() {
    let (e, clip) = setup_secs("longfade", 12);
    // a 12 s clip fading in over 1 s and out over 6 s (the sampler's fades stop at 5 s)
    e.apply(&[Op::PutClips { clips: vec![Clip { fade_in: 1.0, fade_out: 6.0, ..clip.clone() }] }], false, None).unwrap();
    let (r, ch) = make(&e, clip.id, None);
    assert!(r.rendered, "the sampler cannot hold a 6 s fade");
    let (_, s, _) = sampler_of(&e, ch);
    assert_eq!((s.fade_in_ms, s.fade_out_ms), (0.0, 0.0), "the fades are in the file");
    // the file fades: silent at both ends, full in the middle
    let src = e.project().sources.into_iter().find(|x| x.id == r.source_id).unwrap();
    let a = sources::Audio::load(std::path::Path::new(&src.path)).unwrap();
    let c = a.content();
    let peak = |f0: usize, f1: usize| c[f0 * 2..f1 * 2].iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(peak(0, 48) < 0.01 && peak(a.frames - 48, a.frames) < 0.01, "faded edges");
    assert!(peak(SR as usize * 2, SR as usize * 3) > 0.3, "full level between the fades");
}

#[test]
fn the_channel_plays_at_the_clip_s_gain_and_pan() {
    let (e, clip) = setup("gainpan");
    e.apply(&[Op::PutClips { clips: vec![Clip { gain: -6.0, pan: -0.5, ..clip.clone() }] }], false, None).unwrap();
    let (r, ch) = make(&e, clip.id, None);
    assert!(!r.rendered, "a gain the fader reaches needs no render");
    let p = e.project();
    let c = p.channels.iter().find(|c| c.id == ch).unwrap();
    assert!((dsp::gain_to_db(fader_gain(c.vol)) + 6.0).abs() < 0.01, "channel at {} dB", dsp::gain_to_db(fader_gain(c.vol)));
    assert_eq!(c.pan, -0.5);
    // a clip at unity: the channel's fader at unity
    e.apply(&[Op::PutClips { clips: vec![clip.clone()] }], false, None).unwrap();
    let (_, ch) = make(&e, clip.id, None);
    let p = e.project();
    let c = p.channels.iter().find(|c| c.id == ch).unwrap();
    assert!((fader_gain(c.vol) - 1.0).abs() < 1e-4 && c.pan == 0.0);
}

#[test]
fn a_gain_past_the_fader_s_top_is_rendered_into_the_file() {
    let (e, clip) = setup("loud");
    e.apply(&[Op::PutClips { clips: vec![Clip { gain: 12.0, ..clip.clone() }] }], false, None).unwrap();
    let (r, ch) = make(&e, clip.id, None);
    assert!(r.rendered);
    let p = e.project();
    let c = p.channels.iter().find(|c| c.id == ch).unwrap();
    assert_eq!(c.vol, 1.0, "the fader at its top (+6 dB)");
    // the 0.4 sine (-7.96 dB) plus the 6 dB the fader cannot give
    let src = p.sources.iter().find(|s| s.id == r.source_id).unwrap();
    let want = dsp::gain_to_db(0.4) + 12.0 - dsp::gain_to_db(fader_gain(1.0));
    assert!((src.peak_db - want).abs() < 0.1, "peak {} dB, want {want} dB", src.peak_db);
}
