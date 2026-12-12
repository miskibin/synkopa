//! Phase-0 local browser transport probe. Emits 48 kHz stereo f32le from the real engine.
use std::io::{self, Write};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use wave_engine::{Engine, NoPlugins, Project};

const SR: usize = 48_000;
const BLOCK: usize = 480;
const SECONDS: usize = 12;

fn main() -> io::Result<()> {
    let engine = Engine::new(Project::sketch(), Arc::new(NoPlugins));
    let mut rt = engine.create_rt(SR as f32, BLOCK);
    let mut stdout = io::stdout().lock();
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let mut pcm = [0; BLOCK * 8];
    engine.play(0.0);
    let start = Instant::now();
    for frame in 0..SECONDS * SR / BLOCK {
        if let Some(wait) = (start + Duration::from_millis(frame as u64 * 10)).checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
        rt.process(&mut l, &mut r, None);
        for (i, dst) in pcm.chunks_exact_mut(8).enumerate() {
            dst[..4].copy_from_slice(&l[i].to_le_bytes());
            dst[4..].copy_from_slice(&r[i].to_le_bytes());
        }
        // The probe controls a pipe outside Rt::process, not an audio-device callback.
        if let Err(e) = stdout.write_all(&pcm).and_then(|_| stdout.flush()) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e);
        }
    }
    Ok(())
}
