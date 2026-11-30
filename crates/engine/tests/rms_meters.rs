//! Insert RMS meters: the smoothed envelope follows the mix while it plays and fades toward
//! silence once the transport stops (a stopped strip's true RMS is zero, not the last level).

use std::sync::Arc;
use wave_engine::*;

const SR: f32 = 48000.0;
const BLOCK: usize = 256;

#[test]
fn rms_follows_the_mix_stays_under_the_peak_and_fades_on_stop() {
    let e = Engine::new(demo::sketch_project(), Arc::new(NoPlugins));
    let mut rt = e.create_rt(SR, BLOCK);
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    e.play(0.0);
    for _ in 0..40 {
        rt.process(&mut l, &mut r, None);
    }
    let (rl, rr) = e.shared().take_rms(0, true);
    assert!(rl > 1e-3 && rr > 1e-3, "master RMS after 40 blocks of the demo: ({rl}, {rr})");
    let pk = e.shared().take_meter(0).0;
    assert!(pk <= 0.0 || rl <= pk, "RMS {rl} exceeds the peak {pk}");
    e.stop().unwrap();
    // the idle fade: each read at playing=false keeps 0.8 of the stored square, so the
    // reported RMS keeps sqrt(0.8); after 40 reads it is about 1% of the playing level
    let mut last = rl;
    for _ in 0..40 {
        let (now, _) = e.shared().take_rms(0, false);
        assert!(now <= last, "the idle RMS fades (now {now} > last {last})");
        last = now;
    }
    assert!(last < rl * 0.05, "faded well below the playing level: {last} vs {rl}");
    // reading with playing=true does not decay (the engine only fades what nothing feeds)
    let (a, _) = e.shared().take_rms(0, true);
    let (b, _) = e.shared().take_rms(0, true);
    assert_eq!(a, b, "reads at playing=true are non-destructive");
}

#[test]
fn the_frame_carries_the_rms_pair_per_insert() {
    let s = rt::Shared::new();
    let f = telemetry::frame(1, &s, &[0], None, None, &[]);
    // the 60-byte empty frame plus one insert: id + peak pair + rms pair
    assert_eq!(f.len(), 80);
    let base = 32 + 4;
    assert_eq!(u32::from_le_bytes(f[base..base + 4].try_into().unwrap()), 0, "insert id 0");
    let rms_at = base + 12;
    assert_eq!(f32::from_le_bytes(f[rms_at..rms_at + 4].try_into().unwrap()), 0.0);
    assert_eq!(f32::from_le_bytes(f[rms_at + 4..rms_at + 8].try_into().unwrap()), 0.0);
}
