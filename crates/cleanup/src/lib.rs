//! *Clean up recording*: an offline pass over a whole take that first measures what is wrong
//! with it ([`analyze`]) and then repairs it ([`process`]), in the order the repairs depend on
//! each other (iZotope's "deepest and most local defects first, broadband noise last"):
//!
//! 1. **De-click** ([`declick`]): clicks, pops and mouth clicks found as spikes in the residual of
//!    a linear-prediction (autoregressive) model and rebuilt by least-squares AR interpolation
//!    (Vaseghi, Rayner and Godsill). First, because a click smears energy over every frequency and
//!    would bias the hum and noise estimates.
//! 2. **De-hum** ([`dehum`]): mains hum (50/60 Hz and its harmonics, found by [`analyze`] in the
//!    pauses so a bass note does not pass for hum) removed with narrow zero-phase notches. Before
//!    the denoiser, so it does not carve the voice's low fundamental to chase a steady tone.
//! 3. **Denoise**: hiss, rumble and background. For speech, DeepFilterNet3 ([`dfn`], a 2.3 M
//!    parameter full-band network, MIT/Apache-2.0) also removes non-stationary noise (traffic, a
//!    TV, a fan changing speed). Singing and instruments go to [`gate`] instead, a spectral gate
//!    against the take's own noise profile (FL Studio Edison's method, the profile learnt from the
//!    take's pauses by [`activity`]): what stands above the noise passes untouched, so the voice
//!    keeps its breath and air. Speech networks hear a held note or a chord as noise and fade it.
//!
//! Every stage leaves the timing untouched (the output lines up sample for sample with the take),
//! and `Amount` limits how deep the denoiser may cut, so the result never sounds "underwater".

pub mod activity;
pub mod analysis;
pub mod declick;
pub mod dehum;
pub mod dfn;
pub mod gate;
pub mod kind;
pub mod stft;

use std::sync::atomic::{AtomicBool, Ordering};

pub use analysis::{analyze, Analysis, Click, Hum};
pub use kind::SourceKind;

/// What [`process`] does.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// 0..1: how deep the denoiser may cut ([`max_reduction_db`]) and how much hum is removed.
    pub amount: f32,
    pub declick: bool,
    pub dehum: bool,
    pub denoise: bool,
    /// Which denoiser runs: `None` follows the analysis ([`Analysis::kind`]).
    pub kind: Option<SourceKind>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { amount: DEFAULT_AMOUNT, declick: true, dehum: true, denoise: true, kind: None }
    }
}

/// The dialog's starting Amount: 15 dB of noise reduction, where practitioners and the
/// published comparisons agree spectral denoisers still sound natural.
pub const DEFAULT_AMOUNT: f32 = 0.5;

/// The deepest the denoiser may cut at `amount` (0..1): 0 to 30 dB.
pub fn max_reduction_db(amount: f32) -> f32 {
    30.0 * amount.clamp(0.0, 1.0)
}

impl Settings {
    /// Settings for a take: the repairs the analysis found a reason for.
    pub fn suggested(a: &Analysis) -> Self {
        Self { amount: DEFAULT_AMOUNT, declick: !a.clicks.is_empty(), dehum: a.hum.is_some(), denoise: a.noisy(), kind: None }
    }
}

/// Something that removes background noise from speech (DeepFilterNet3 in the app). Takes and
/// returns 48 kHz mono-compatible channels; `reduction_db` limits how far it may cut.
pub trait SpeechDenoiser {
    /// Denoises `channels` (equal lengths, 48 kHz) in place. `progress` gets 0..1 and returns
    /// false to cancel.
    fn denoise(&self, channels: &mut [Vec<f32>], reduction_db: f32, progress: &mut dyn FnMut(f32) -> bool) -> Result<(), Error>;
}

#[derive(Debug)]
pub enum Error {
    Cancelled,
    /// The speech model is needed and not available.
    NoModel(String),
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "cancelled"),
            Error::NoModel(s) | Error::Failed(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}

/// The stage [`process`] is in, for a progress bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Declick,
    Dehum,
    Denoise,
}

impl Stage {
    pub fn id(self) -> &'static str {
        match self {
            Stage::Declick => "declick",
            Stage::Dehum => "dehum",
            Stage::Denoise => "denoise",
        }
    }
}

/// Repairs `channels` (equal lengths, rate `sr`) in place, as `s` says, with what `a` measured on
/// the same take. `speech` is needed when the speech denoiser runs (else [`Error::NoModel`]).
pub fn process(
    channels: &mut [Vec<f32>],
    sr: u32,
    a: &Analysis,
    s: &Settings,
    speech: Option<&dyn SpeechDenoiser>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Stage, f32),
) -> Result<(), Error> {
    let len = channels.first().map_or(0, Vec::len);
    if len == 0 || sr == 0 || channels.iter().any(|c| c.len() != len) {
        return Ok(());
    }
    let check = || if cancel.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { Ok(()) };
    let kind = s.kind.unwrap_or(a.kind);
    let speech_path = s.denoise && s.amount > 0.0 && kind == SourceKind::Speech;
    if speech_path && speech.is_none() {
        return Err(Error::NoModel("the speech denoising model is not installed".into()));
    }
    let ch_count = channels.len() as f32;
    if s.declick && s.amount > 0.0 {
        progress(Stage::Declick, 0.0);
        for (i, c) in channels.iter_mut().enumerate() {
            check()?;
            declick::repair(c, sr, s.amount);
            progress(Stage::Declick, (i + 1) as f32 / ch_count);
        }
    }
    if s.dehum && s.amount > 0.0 {
        if let Some(h) = &a.hum {
            progress(Stage::Dehum, 0.0);
            for (i, c) in channels.iter_mut().enumerate() {
                check()?;
                dehum::remove(c, sr, h, s.amount);
                progress(Stage::Dehum, (i + 1) as f32 / ch_count);
            }
        }
    }
    if s.denoise && s.amount > 0.0 {
        check()?;
        progress(Stage::Denoise, 0.0);
        let db = max_reduction_db(s.amount);
        match (kind, speech) {
            (SourceKind::Speech, Some(model)) => {
                let mut f = |x: f32| {
                    progress(Stage::Denoise, x);
                    !cancel.load(Ordering::Relaxed)
                };
                denoise_at_48k(channels, sr, db, model, &mut f)?;
            }
            _ => {
                let mut f = |x: f32| {
                    progress(Stage::Denoise, x);
                    !cancel.load(Ordering::Relaxed)
                };
                gate::denoise(channels, sr, &a.noise, db, &mut f)?;
            }
        }
    }
    Ok(())
}

/// Runs `model` at 48 kHz: resampled there and back when the take has another rate, cut or
/// padded to the exact length so nothing moves.
fn denoise_at_48k(
    channels: &mut [Vec<f32>],
    sr: u32,
    db: f32,
    model: &dyn SpeechDenoiser,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<(), Error> {
    if sr == dfn::SR {
        return model.denoise(channels, db, progress);
    }
    let len = channels[0].len();
    let mut at48: Vec<Vec<f32>> = channels.iter().map(|c| resample(c, sr, dfn::SR)).collect();
    model.denoise(&mut at48, db, progress)?;
    for (c, x) in channels.iter_mut().zip(at48) {
        let mut back = resample(&x, dfn::SR, sr);
        back.resize(len, 0.0);
        *c = back;
    }
    Ok(())
}

/// Band-limited (windowed-sinc) resampling with no delay.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    wave_stems::resample(x, f64::from(from), f64::from(to))
}

/// Seconds a long take is processed in at a time (bounded memory whatever its length).
const CHUNK_S: f32 = 30.0;
/// Seconds of context either side of a chunk, so the estimators have settled where it starts.
const CHUNK_PAD_S: f32 = 2.0;
/// The cross-fade between neighbouring chunks, seconds.
const CHUNK_XFADE_S: f32 = 0.02;

/// Runs `f` over `channels` in [`CHUNK_S`] pieces (each with [`CHUNK_PAD_S`] of context either
/// side) and writes the cross-faded results back. `f` returns the processed piece, same shape.
pub(crate) fn chunked(
    channels: &mut [Vec<f32>],
    sr: u32,
    progress: &mut dyn FnMut(f32) -> bool,
    mut f: impl FnMut(&[Vec<f32>]) -> Result<Vec<Vec<f32>>, Error>,
) -> Result<(), Error> {
    let len = channels.first().map_or(0, Vec::len);
    let chunk = (CHUNK_S * sr as f32) as usize;
    let pad = (CHUNK_PAD_S * sr as f32) as usize;
    let h = ((CHUNK_XFADE_S * sr as f32) as usize / 2).max(1);
    let count = len.div_ceil(chunk).max(1);
    let mut out: Vec<Vec<f32>> = channels.iter().map(|c| vec![0f32; c.len()]).collect();
    for k in 0..count {
        if !progress(k as f32 / count as f32) {
            return Err(Error::Cancelled);
        }
        let (a, b) = (k * chunk, ((k + 1) * chunk).min(len));
        let (a0, b0) = (a.saturating_sub(pad), (b + pad).min(len));
        let piece: Vec<Vec<f32>> = channels.iter().map(|c| c[a0..b0].to_vec()).collect();
        let y = f(&piece)?;
        // this chunk's share: rises over [a − h, a + h) and falls over [b − h, b + h)
        let w = |i: usize| -> f32 {
            let up = if k == 0 { 1.0 } else { ((i as f32 - (a as f32 - h as f32)) / (2 * h) as f32).clamp(0.0, 1.0) };
            let down = if k + 1 == count { 1.0 } else { (((b + h) as f32 - i as f32) / (2 * h) as f32).clamp(0.0, 1.0) };
            up.min(down)
        };
        let (lo, hi) = (if k == 0 { 0 } else { a - h }, if k + 1 == count { len } else { (b + h).min(len) });
        for (o, yc) in out.iter_mut().zip(&y) {
            for i in lo..hi {
                o[i] += yc[i - a0] * w(i);
            }
        }
    }
    if !progress(1.0) {
        return Err(Error::Cancelled);
    }
    for (c, o) in channels.iter_mut().zip(out) {
        *c = o;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_reports_full_progress_for_mono_and_handles_cancel_and_missing_model() {
        let sr = 48_000;
        let len = sr as usize * 2;
        let mono: Vec<f32> = (0..len).map(|i| 0.1 * (std::f32::consts::TAU * 220.0 * i as f32 / sr as f32).sin()).collect();
        let mut a = analyze(std::slice::from_ref(&mono), sr);
        a.hum = Some(Hum { f0: 50.0, harmonics: vec![1], level_db: -40.0 });
        a.kind = SourceKind::Music;

        // Speech path without a model returns Error::NoModel.
        let mut ch = vec![mono.clone()];
        let speech_s = Settings { kind: Some(SourceKind::Speech), ..Default::default() };
        let err = process(&mut ch, sr, &a, &speech_s, None, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
        assert!(matches!(err, Error::NoModel(_)), "expected NoModel, got {err:?}");

        // Cancelled token aborts with Error::Cancelled.
        let cancel = AtomicBool::new(true);
        let err = process(&mut ch, sr, &a, &Settings::default(), None, &cancel, &mut |_, _| {}).unwrap_err();
        assert!(matches!(err, Error::Cancelled), "expected Cancelled, got {err:?}");

        // Mono run reaches progress 1.0 on every stage.
        let mut stages = Vec::new();
        process(&mut ch, sr, &a, &Settings::default(), None, &AtomicBool::new(false), &mut |st, p| {
            stages.push((st, p));
        })
        .unwrap();
        for st in [Stage::Declick, Stage::Dehum, Stage::Denoise] {
            let last = stages.iter().rev().find(|&&(s, _)| s == st).map(|&(_, p)| p);
            assert_eq!(last, Some(1.0), "stage {st:?} did not reach 1.0: {stages:?}");
        }
    }

    #[test]
    fn chunked_identity_preserves_multi_chunk_signal_seamlessly() {
        let sr = 8_000;
        let len = (CHUNK_S as usize + 5) * sr as usize;
        let orig: Vec<f32> = (0..len).map(|i| (i as f32 * 0.031).sin() * 0.5).collect();
        let mut ch = vec![orig.clone()];
        chunked(&mut ch, sr, &mut |_| true, |piece| Ok(piece.to_vec())).unwrap();
        let err = orig.iter().zip(&ch[0]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-6, "chunk boundary error {err}");
    }

    #[test]
    fn zero_amount_speech_is_a_noop_and_last_chunk_cancel_aborts() {
        let sr = 48_000;
        let len = sr as usize;
        let orig: Vec<f32> = (0..len).map(|i| 0.1 * (std::f32::consts::TAU * 220.0 * i as f32 / sr as f32).sin()).collect();
        let a = analyze(std::slice::from_ref(&orig), sr);
        let mut ch = vec![orig.clone()];
        let zero_speech = Settings { amount: 0.0, kind: Some(SourceKind::Speech), ..Default::default() };
        process(&mut ch, sr, &a, &zero_speech, None, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(ch[0], orig);

        // Cancelling on the final progress(1.0) callback aborts without overwriting `ch`.
        let mut ch2 = vec![orig.clone()];
        let err = chunked(&mut ch2, sr, &mut |p| p < 1.0, |piece| Ok(vec![vec![0.0; piece[0].len()]])).unwrap_err();
        assert!(matches!(err, Error::Cancelled));
        assert_eq!(ch2[0], orig);
    }
}
