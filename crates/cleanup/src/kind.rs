//! Speech, or singing / an instrument? It decides the denoiser: speech networks remove far more
//! background from talking, but hear a held note or a ringing chord as noise and fade it.
//!
//! Speech glides: its pitch rarely holds one note for long (a vowel lasts 100–200 ms). Singing
//! and melodic instruments hold notes (vibrato included) for much of their voiced time. When the
//! take gives no clear answer it is called music, the safe side: the music denoiser leaves speech
//! a little noisier, the speech one can damage music.

use wave_engine::pitch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Speech,
    /// Singing, rap with held notes, instruments.
    Music,
}

impl SourceKind {
    pub fn id(self) -> &'static str {
        match self {
            SourceKind::Speech => "speech",
            SourceKind::Music => "music",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "speech" => Some(SourceKind::Speech),
            "music" => Some(SourceKind::Music),
            _ => None,
        }
    }
}

/// The rate the pitch tracker runs at (it needs nothing above a few kHz).
const RATE: u32 = 16_000;
/// A note held this long (at most a semitone from its own average) counts as sung.
const HELD_S: f32 = 0.3;
/// Speech holds notes for less than this share of its voiced time.
const SPEECH_MAX_HELD: f32 = 0.12;

/// The share of the voiced time spent on held notes, and the share of the take that is voiced.
pub fn held_share(mono: &[f32], sr: u32) -> (f32, f32) {
    let x = crate::resample(mono, sr, RATE);
    let a = pitch::analyze(&x, RATE as f32);
    let curve = &a.curve;
    let min_run = (HELD_S * a.rate) as usize;
    let voiced = curve.iter().filter(|c| c.is_finite()).count();
    let (mut held, mut start, mut sum) = (0usize, 0usize, 0f32);
    let close = |held: &mut usize, start: usize, end: usize| {
        if end - start >= min_run {
            *held += end - start;
        }
    };
    for (i, &c) in curve.iter().enumerate() {
        let n = (i - start) as f32;
        let inside = c.is_finite() && (n == 0.0 || (c - sum / n).abs() <= 1.0);
        if inside {
            sum += c;
        } else {
            close(&mut held, start, i);
            start = i;
            sum = 0.0;
            if c.is_finite() {
                sum = c;
            } else {
                start = i + 1;
            }
        }
    }
    close(&mut held, start.min(curve.len()), curve.len());
    let live = a.levels.iter().filter(|&&l| l > 1e-3).count().max(1);
    (held as f32 / voiced.max(1) as f32, voiced as f32 / live as f32)
}

pub fn classify(mono: &[f32], sr: u32) -> SourceKind {
    let (held, voiced) = held_share(mono, sr);
    if voiced > 0.1 && held < SPEECH_MAX_HELD {
        SourceKind::Speech
    } else {
        SourceKind::Music
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like buzz (harmonics of `f0(t)`) that sounds in `on(t)`.
    fn voice(sr: u32, secs: f32, f0: impl Fn(f32) -> f32, on: impl Fn(f32) -> bool) -> Vec<f32> {
        let mut ph = 0f32;
        (0..(sr as f32 * secs) as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                ph += f0(t) / sr as f32;
                if !on(t) {
                    return 0.0;
                }
                (1..8).map(|k| (std::f32::consts::TAU * ph * k as f32).sin() / k as f32).sum::<f32>() * 0.2
            })
            .collect()
    }

    #[test]
    fn gliding_syllables_are_speech() {
        let sr = 44_100;
        // 150 ms syllables whose pitch falls and rises, with short gaps
        let x = voice(sr, 6.0, |t| 140.0 + 40.0 * (t * 9.0).sin() + 15.0 * (t * 23.0).sin(), |t| (t % 0.2) < 0.15);
        assert_eq!(classify(&x, sr), SourceKind::Speech);
    }

    #[test]
    fn held_notes_with_vibrato_are_music() {
        let sr = 48_000;
        // one-second notes on a scale, with a 5.5 Hz ±30 cent vibrato
        let x = voice(
            sr,
            6.0,
            |t| {
                [220.0, 247.0, 262.0, 294.0, 330.0, 349.0][t as usize % 6] * 2f32.powf(0.3 / 12.0 * (t * 5.5 * std::f32::consts::TAU).sin())
            },
            |t| (t % 1.0) < 0.9,
        );
        assert_eq!(classify(&x, sr), SourceKind::Music);
    }
}
