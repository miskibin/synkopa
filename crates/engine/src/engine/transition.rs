//! Clip endings. All buffers and factory sounds belong to the offline bounce.
use super::*;
use crate::{
    catalog,
    dsp::reverb_v2::{idx, ReverbV2},
    ProcessCtx,
};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionKind {
    TapeStop,
    Stutter,
    ReverseReverb,
    FilterSweep,
    DrumFill,
    SnareRoll,
    Pickup,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum TransitionMode {
    Original,
    Preview,
    Apply,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub kind: TransitionKind,
    pub beats: f64,
    pub amount: f32,
    pub mode: TransitionMode,
    pub revision: u64,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum TransitionResult {
    Preview { seconds: f64 },
    Applied(InPlace),
}

impl TransitionKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::TapeStop => "Tape Stop",
            Self::Stutter => "Stutter",
            Self::ReverseReverb => "Reverse Reverb",
            Self::FilterSweep => "Filter Sweep",
            Self::DrumFill => "Drum Fill",
            Self::SnareRoll => "Snare Roll",
            Self::Pickup => "Pickup",
        }
    }
}

fn ramp(x: f32) -> f32 {
    let v = x.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|a| a * a).sum::<f32>() / x.len() as f32).sqrt()
}

impl Transition {
    pub(super) fn process(&self, x: &mut [f32], rate: u32, tempo: &tempo::TempoMap, start_beat: f64) -> Result<(), EngineError> {
        let n = x.len() / 2;
        let sr = rate as f32;
        let level = rms(x);
        if n < 128 || !level.is_finite() || level < 1e-6 {
            return Err(EngineError::Msg("Choose an ending with audible material".into()));
        }
        // Grid the ending in beats. Equal sample counts would drift on tempo ramps.
        let origin = tempo.seconds_at(start_beat);
        let mut grid: [usize; 17] = std::array::from_fn(|i| {
            let at = tempo.seconds_at(start_beat + self.beats * i as f64 / 16.);
            (((at - origin) * f64::from(rate)).round() as usize).min(n)
        });
        grid[16] = n;
        let mut wet = x.to_vec();
        let amt = self.amount;
        match self.kind {
            TransitionKind::TapeStop => {
                // Integrate a linearly falling playback rate. Amount moves the brake
                // point rather than mixing a detuned copy over the original.
                let start = (n as f64 * (1. - f64::from(amt))) as usize;
                for i in start..n {
                    let t = (i - start) as f64 / (n - start) as f64;
                    let p = i as f64 - 0.5 * t * (i - start) as f64;
                    let j = (p as usize).min(n - 2);
                    for c in 0..2 {
                        let a = x[2 * j + c];
                        wet[2 * i + c] = (a + (x[2 * j + 2 + c] - a) * (p - j as f64) as f32) * ramp((1. - t as f32) * 5.);
                    }
                }
            }
            TransitionKind::Stutter => {
                // Four eighths of the window, then eight sixteenths.
                let eighths = (0..16).step_by(2);
                let mut seed = 0;
                if rms(&x[..2 * grid[2]]) <= level * 0.2 {
                    seed = eighths
                        .clone()
                        .map(|k| (grid[k], rms(&x[2 * grid[k]..2 * grid[k + 2]])))
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map_or(0, |(start, _)| start);
                }
                for step in eighths.take(4).chain(8..16) {
                    let start = grid[step];
                    let len = grid[step + if step < 8 { 2 } else { 1 }] - start;
                    // If the tempo slows down, play more of the seed at its original pitch.
                    let end = (seed + len).min(n);
                    let gain = (level / rms(&x[2 * seed..2 * end]).max(1e-6)).min(1.);
                    let f = (sr * 0.002).min(len as f32 * 0.2);
                    for i in 0..len {
                        let edge = ramp(i.min(len - i) as f32 / f);
                        for c in 0..2 {
                            wet[2 * (start + i) + c] = x.get(2 * (seed + i) + c).copied().unwrap_or(0.) * edge * gain;
                        }
                    }
                }
            }
            TransitionKind::ReverseReverb => reverse(&mut wet, sr, level),
            TransitionKind::FilterSweep => {
                let mut low = [[0.; 2]; 2];
                let mut step = 0;
                for (i, pair) in wet.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let t = i as f32 / n as f32;
                    let hz = 20. * 150f32.powf(t);
                    let a = 1. - (-std::f32::consts::TAU * hz / sr).exp();
                    while step < 14 && i >= grid[step + 2] {
                        step += 2;
                    }
                    let pulse = (i - grid[step]) as f32 / (grid[step + 2] - grid[step]).max(1) as f32;
                    let gate = 1. - 0.65 * ramp((t - 0.45) * 5.) * ramp((pulse - 0.38) * 4.) * ramp((1. - pulse) * 6.);
                    for (v, l) in pair.iter_mut().zip(&mut low) {
                        for stage in l {
                            *stage += a * (*v - *stage);
                            *v -= *stage;
                        }
                        *v *= gate * ramp((0.936 - t) * 24.);
                    }
                }
            }
            TransitionKind::DrumFill | TransitionKind::SnareRoll | TransitionKind::Pickup => drums(&mut wet, sr, level, &grid, self.kind)?,
        }
        let mix = if matches!(self.kind, TransitionKind::TapeStop) { 1. } else { amt };
        let peak = x.iter().fold(1f32, |a, b| a.max(b.abs()));
        let scale = peak / wet.iter().fold(peak, |a, b| a.max(b.abs()));
        for (i, (a, b)) in x.iter_mut().zip(wet).enumerate() {
            let frame = i / 2;
            let f = ramp(frame as f32 / (sr * 0.004));
            *a += (b * scale - *a) * mix * f;
            *a *= ramp((n - 1 - frame) as f32 / (sr * 0.004));
        }
        Ok(())
    }
}

fn reverse(x: &mut [f32], sr: f32, level: f32) {
    // Feed the last phrase backwards through the stock hall, then turn the
    // wet return around. Leave the attack and the dry stereo image intact.
    let mut fx = ReverbV2::default();
    let mut p = catalog::param_block(&catalog::new_fx(1, FxKind::Reverb, 120.));
    p.values[idx::MIX] = 100.;
    p.values[idx::PRE] = 0.;
    p.values[idx::SPACE] = 2.;
    p.values[idx::SIZE] = 4.2;
    p.values[idx::LO] = 190.;
    p.values[idx::HI] = 3200.;
    fx.prepare(sr, 256);
    fx.set_params(&p);
    let ctx = ProcessCtx { sample_rate: sr, beat: 0., bpm: 120., playing: true };
    let n = x.len() / 2;
    let mut l = vec![0.; n];
    let mut r = vec![0.; n];
    let end = x.as_chunks::<2>().0.iter().rposition(|v| v[0].abs().max(v[1].abs()) > level * 0.25).unwrap_or(n - 1);
    let size = (n / 2).min((sr * 0.65) as usize).min(end + 1);
    for j in 0..size {
        let k = 2 * (end - j);
        l[j] = x[k];
        r[j] = x[k + 1];
    }
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        fx.process(a, b, &ctx);
    }
    let gain = (level * 0.75 / ((rms(&l) + rms(&r)) * 0.5).max(1e-6)).min(16.);
    for (j, pair) in x.as_chunks_mut::<2>().0.iter_mut().rev().enumerate() {
        let a = gain * ramp((1. - j as f32 / n as f32) * 1.3);
        pair[0] += l[j] * a;
        pair[1] += r[j] * a;
    }
}

fn drums(x: &mut [f32], sr: f32, level: f32, grid: &[usize; 17], kind: TransitionKind) -> Result<(), EngineError> {
    let mut hits = vec![0.; x.len()];
    let names: &[&str] = match kind {
        TransitionKind::SnareRoll => &["snare-808-snappy"],
        TransitionKind::Pickup => &["snare-pop-tight", "snare-ghost"],
        _ => &["snare-rock-warm", "tom-rock-high", "tom-rock-rack", "tom-rock-floor-live"],
    };
    let mut kit = Vec::new();
    for file in names {
        let path = crate::factory::lib_path(&format!("{file}.flac"));
        kit.push(Audio::load_path(&path, Path::new("")).map_err(EngineError::Msg)?);
    }
    let pattern: &[(usize, usize, f32, f32)] = match kind {
        TransitionKind::SnareRoll => &[
            (0, 0, 0.42, 0.),
            (4, 0, 0.55, 0.),
            (8, 0, 0.66, -0.08),
            (10, 0, 0.57, 0.08),
            (12, 0, 0.82, -0.12),
            (13, 0, 0.54, 0.12),
            (14, 0, 1., 0.),
        ],
        TransitionKind::Pickup => &[(6, 1, 0.32, -0.2), (9, 1, 0.42, 0.2), (10, 0, 0.85, 0.), (14, 0, 1., 0.)],
        _ => &[
            (0, 0, 1., 0.),
            (2, 0, 0.46, 0.),
            (4, 1, 1., -0.32),
            (6, 1, 0.67, -0.32),
            (8, 2, 1., 0.1),
            (11, 3, 1., 0.3),
            (14, 3, 0.78, 0.3),
        ],
    };
    for &(step, index, velocity, pan) in pattern {
        let a = &kit[index];
        let start = grid[step];
        let g = velocity / a.peak().max(0.001);
        for (i, pair) in hits[2 * start..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let pos = i as f64 * f64::from(a.sr) / f64::from(sr);
            if pos >= a.frames as f64 {
                break;
            }
            let (l, r) = a.sample(pos);
            pair[0] += l * g * (1. - pan);
            pair[1] += r * g * (1. + pan);
        }
    }
    let (dry, wet) = match kind {
        TransitionKind::Pickup => (0.95, 0.45),
        TransitionKind::SnareRoll => (0.82, 0.63),
        _ => (0.61, 0.94),
    };
    let gain = (level * wet / rms(&hits).max(1e-6)).min(1.2);
    for (a, b) in x.iter_mut().zip(hits) {
        *a = *a * dry + b * gain;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_transition_stutter_follows_tempo_changes_within_the_window() {
        let map = tempo::TempoMap::compile(&[TempoPoint { beat: 5., bpm: 60., ramp: false }], 120.);
        let t = Transition { kind: TransitionKind::Stutter, beats: 2., amount: 1., mode: TransitionMode::Preview, revision: 0 };
        let mut audio = vec![0.25; 2 * 72000];
        t.process(&mut audio, 48000, &map, 4.).unwrap();
        // One beat takes 24k frames, then 48k. The repeats double at the change.
        for frame in [6000, 12000, 18000, 24000, 30000, 36000, 42000, 48000, 54000, 60000, 66000] {
            assert_eq!(audio[2 * frame], 0.);
            assert_eq!(audio[2 * (frame + 200)], 0.25);
        }
    }
}
