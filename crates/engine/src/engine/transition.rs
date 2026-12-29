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
    pub(super) fn process(&self, x: &mut [f32], rate: u32) -> Result<(), EngineError> {
        let n = x.len() / 2;
        let sr = rate as f32;
        let level = rms(x);
        if n < 128 || !level.is_finite() || level < 1e-6 {
            return Err(EngineError::Msg("Choose an ending with audible material".into()));
        }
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
                let seed = if rms(&x[..2 * (n / 8)]) > level * 0.2 {
                    0
                } else {
                    (0..8)
                        .map(|k| (n * k / 8, rms(&x[2 * (n * k / 8)..2 * (n * (k + 1) / 8)])))
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map_or(0, |(start, _)| start)
                };
                // Each acceleration keeps the loudness of a repeated kick in check.
                let gain = [8, 16].map(|div| (level / rms(&x[2 * seed..2 * (seed + n / div)]).max(1e-6)).min(1.));
                for i in 0..n {
                    let div = if i < n / 2 { 8 } else { 16 };
                    let j = (i * div % n) / div;
                    let f = (sr * 0.002).min(n as f32 / div as f32 * 0.2);
                    let edge = ramp(j.min((n / div).saturating_sub(j)) as f32 / f);
                    for c in 0..2 {
                        wet[2 * i + c] = x[2 * (seed + j) + c] * edge * gain[usize::from(div == 16)];
                    }
                }
            }
            TransitionKind::ReverseReverb => reverse(&mut wet, sr, level),
            TransitionKind::FilterSweep => {
                let mut low = [[0.; 2]; 2];
                for (i, pair) in wet.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let t = i as f32 / n as f32;
                    let hz = 20. * 150f32.powf(t);
                    let a = 1. - (-std::f32::consts::TAU * hz / sr).exp();
                    let pulse = (t * 8.).fract();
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
            TransitionKind::DrumFill => drums(&mut wet, sr, level)?,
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

fn drums(x: &mut [f32], sr: f32, level: f32) -> Result<(), EngineError> {
    let n = x.len() / 2;
    let mut hits = vec![0.; x.len()];
    let names = ["snare-rock-warm", "tom-rock-high", "tom-rock-rack", "tom-rock-floor-live"];
    let mut kit = Vec::new();
    for file in names {
        let path = crate::factory::lib_path(&format!("{file}.flac"));
        kit.push(Audio::load_path(&path, Path::new("")).map_err(EngineError::Msg)?);
    }
    for (step, index, velocity, pan) in
        [(0, 0, 1., 0.), (2, 0, 0.46, 0.), (4, 1, 1., -0.32), (6, 1, 0.67, -0.32), (8, 2, 1., 0.1), (11, 3, 1., 0.3), (14, 3, 0.78, 0.3)]
    {
        let a = &kit[index];
        let start = step * n / 16;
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
    let gain = (level * 0.94 / rms(&hits).max(1e-6)).min(1.2);
    for (a, b) in x.iter_mut().zip(hits) {
        *a = *a * 0.61 + b * gain;
    }
    Ok(())
}
