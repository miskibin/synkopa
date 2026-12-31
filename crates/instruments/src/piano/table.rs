//! The strings' voicing: for 30 keys (every minor third from A0) the damped modes that make up
//! the note, as measured on a concert grand. No recording is stored, only numbers: each mode's
//! frequency, decay, and strength and phase at the left and right microphone, plus how its
//! strength follows the hammer's speed. `scripts/piano-fit` made the file; the layout is
//! little-endian:
//!
//! ```text
//! "SPN1"  u16 keys
//! per key: u8 midi, u16 modes, f32 f0, f32 contact ms, 8 × (f32 noise dB, f32 noise decay 1/s, f32 dB per layer ×2)
//! per mode: f32 frequency / f0, f32 decay 1/s, u8 partial (0 = soundboard), f32 L re, im, R re, im,
//!           f32 dB at the soft layer, f32 dB at the middle layer (the loud one is the reference)
//! ```

use std::sync::OnceLock;

/// Bands of the hammer's knock noise.
pub const BANDS: usize = 8;
/// Centre of each noise band, Hz.
pub const BAND_HZ: [f32; BANDS] = [95.0, 212.0, 424.0, 849.0, 1697.0, 3394.0, 6788.0, 12500.0];
/// The velocities the three measured layers were played at.
pub const LAYER_VEL: [f32; 3] = [40.0, 68.0, 108.0];

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    /// Frequency relative to the note's fundamental.
    pub ratio: f32,
    /// Decay rate, 1/s (amplitude).
    pub sigma: f32,
    /// Which partial of the string it belongs to; 0 = the soundboard and case.
    pub partial: u8,
    /// Complex amplitude at the left and the right microphone, loud layer.
    pub l: [f32; 2],
    pub r: [f32; 2],
    /// Level of the soft and the middle layer against the loud one, dB.
    pub soft: f32,
    pub mid: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoiseBand {
    pub db: f32,
    pub decay: f32,
    pub soft: f32,
    pub mid: f32,
}

#[derive(Clone, Debug)]
pub struct Key {
    pub midi: u8,
    pub f0: f32,
    /// Hammer contact time, seconds.
    pub contact: f32,
    pub noise: [NoiseBand; BANDS],
    pub modes: Vec<Mode>,
}

/// The most modes any key has (a voice's fixed capacity, a multiple of 4).
pub const MAX_MODES: usize = 320;

static TABLE: OnceLock<Vec<Key>> = OnceLock::new();

/// The parsed table; the first call (off the audio thread) reads it.
pub fn keys() -> &'static [Key] {
    TABLE.get_or_init(|| parse(include_bytes!("table.bin")).unwrap_or_default())
}

/// Partials a [`Blend`] covers.
pub const PARTIALS: usize = 112;

/// What makes a key between two measured ones its own: per partial, the way to go from the
/// nearest measured key a third of the way towards the next one.
#[derive(Clone)]
pub struct Blend {
    /// Level, dB.
    pub db: [f32; PARTIALS],
    /// Decay rate, ×.
    pub sigma: [f32; PARTIALS],
}

static BLEND: OnceLock<Vec<Blend>> = OnceLock::new();

/// One [`Blend`] per key of the piano; the first call works it out (off the audio thread).
pub fn blends() -> &'static [Blend] {
    BLEND.get_or_init(|| {
        let keys = keys();
        // energy and mean decay of every partial of a measured key
        let sums = |k: &Key| {
            let mut out = [(0f32, 0f32); PARTIALS];
            for m in k.modes.iter().filter(|m| m.partial > 0) {
                let e = (m.l[0] * m.l[0] + m.l[1] * m.l[1] + m.r[0] * m.r[0] + m.r[1] * m.r[1]) / m.sigma;
                let o = &mut out[(m.partial as usize).min(PARTIALS - 1)];
                *o = (o.0 + e, o.1 + e * m.sigma.ln());
            }
            out
        };
        let all: Vec<_> = keys.iter().map(sums).collect();
        (0..super::KEYS as i32)
            .map(|i| {
                let mut b = Blend { db: [0.0; PARTIALS], sigma: [1.0; PARTIALS] };
                let own = (i + 1) / 3;
                let next = own + (i - own * 3).signum();
                let (Some(a), Some(z)) = (all.get(own as usize), all.get(next.max(0) as usize)) else { return b };
                if next == own {
                    return b;
                }
                for p in 1..PARTIALS {
                    let ((ea, sa), (ez, sz)) = (a[p], z[p]);
                    if ea > 0.0 && ez > 0.0 {
                        b.db[p] = (10.0 * (ez / ea).log10() / 3.0).clamp(-7.0, 7.0);
                        b.sigma[p] = ((sz / ez - sa / ea) / 3.0).clamp(-0.4, 0.4).exp();
                    }
                }
                b
            })
            .collect()
    })
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (a, b) = self.0.split_at_checked(N)?;
        self.0 = b;
        a.try_into().ok()
    }
    fn f(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes).filter(|x| x.is_finite())
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn u16(&mut self) -> Option<usize> {
        self.take().map(|b| u16::from_le_bytes(b) as usize)
    }
}

fn parse(b: &[u8]) -> Option<Vec<Key>> {
    let mut r = Rd(b);
    if &r.take::<4>()? != b"SPN1" {
        return None;
    }
    let n = r.u16()?;
    let mut keys = Vec::with_capacity(n);
    for _ in 0..n {
        let (midi, count) = (r.u8()?, r.u16()?);
        let (f0, contact) = (r.f()?, r.f()? * 0.001);
        let mut noise = [NoiseBand::default(); BANDS];
        for x in &mut noise {
            *x = NoiseBand { db: r.f()?, decay: r.f()?, soft: r.f()?, mid: r.f()? };
        }
        let mut modes = Vec::with_capacity(count);
        for _ in 0..count {
            modes.push(Mode {
                ratio: r.f()?,
                sigma: r.f()?,
                partial: r.u8()?,
                l: [r.f()?, r.f()?],
                r: [r.f()?, r.f()?],
                soft: r.f()?,
                mid: r.f()?,
            });
        }
        modes.truncate(MAX_MODES);
        keys.push(Key { midi, f0, contact, noise, modes });
    }
    Some(keys)
}
