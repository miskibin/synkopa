//! StinStudio regression: in a long song an audio clip on a beat still starts on its own
//! sample in live playback.
//!
//! The transport used to advance its beat by re-reading the time of the previous block's
//! beat and adding the block, so float error built up with every block. Twelve minutes in, at
//! small buffer sizes, the drift passed the edge tolerance and a clip on a beat lost its first
//! sample (its first hit). The transport now counts whole frames from where it started.

use std::sync::Arc;

use wave_engine::*;

const SR: u32 = 48000;

fn engine(at_beat: f64) -> Arc<Engine> {
    let mut p = Project::routed();
    for m in p.inserts.iter_mut() {
        m.fx.clear();
    }
    let e = Engine::new(p, Arc::new(NoPlugins));
    let dir = std::env::temp_dir().join(format!("stin-long-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("ramp.wav");
    let x: Vec<f32> = (0..SR as usize / 10)
        .flat_map(|k| {
            let v = 0.25 + 0.5 * k as f32 / (SR / 10) as f32;
            [v, v]
        })
        .collect();
    sources::write_wav(&wav, &x, SR).unwrap();
    e.import_audio(std::slice::from_ref(&wav), Some((1, at_beat))).unwrap();
    e
}

#[test]
fn a_clip_on_a_beat_twelve_minutes_in_keeps_its_first_sample() {
    // 128 BPM at 48 kHz: a beat is exactly 22500 frames, beat 1600 is frame 36 000 000 (12.5 min)
    let beat = 1600.0;
    let e = engine(beat);
    assert_eq!(e.project().bpm, 128.0);
    let want = 36_000_000usize;
    for block in [16usize, 128] {
        let mut rt = e.create_rt(SR as f32, block);
        let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
        rt.process(&mut l, &mut r, None);
        e.play(0.0);
        let mut at = 0usize;
        let mut first = None;
        while at < want + 4 * block && first.is_none() {
            rt.process(&mut l, &mut r, None);
            if at + block > want - 4 * block {
                first = l.iter().position(|v| v.abs() > 1e-7).map(|i| (at + i, l[i]));
            }
            at += block;
        }
        let _ = e.stop();
        let (frame, v) = first.expect("the clip plays");
        assert_eq!(frame, want, "block {block}: the clip starts on frame {frame}, not {want}");
        assert!((v - 0.25).abs() < 1e-5, "block {block}: the clip starts with its first sample (got {v})");
    }
}
