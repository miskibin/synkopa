//! Played endings: a small drummer on the factory kits, the cymbal swell, and the drop with its impact.
use super::*;

/// One stroke: sixteenths from the start of the bar that ends on the boundary, drum, velocity.
/// Negative steps belong to the bar before it.
struct Hit(f32, usize, f32);

struct Drum {
    /// Takes in rotation, so that a repeated stroke is not the same recording.
    files: &'static [&'static str],
    pan: f32,
    gain: f32,
}

const fn drum(files: &'static [&'static str], pan: f32, gain: f32) -> Drum {
    Drum { files, pan, gain }
}

#[derive(Clone, Copy)]
struct Kit {
    drums: &'static [Drum],
    bar: &'static [Hit],
    /// The bar before, when the fill is two bars long.
    before: &'static [Hit],
    /// What lands on the downbeat of the next section.
    landing: &'static [(&'static str, f32)],
    room: f64,
    wet: f32,
    /// Delay of every second sixteenth, as a share of one.
    swing: f32,
}

const ROCK: &[Drum] = &[
    drum(&["kick-rock-punch.flac", "kick-rock-tight.flac"], 0., 0.95),
    drum(&["snare-rock-full.flac", "snare-rock-live.flac"], -0.05, 0.92),
    drum(&["snare-ghost.flac"], -0.05, 0.6),
    drum(&["tom-rock-high.flac"], -0.38, 0.92),
    drum(&["tom-rock-rack.flac"], 0.05, 0.95),
    drum(&["tom-rock-floor-round.flac"], 0.42, 0.88),
    drum(&["hat-rock-natural.flac"], -0.3, 0.45),
    drum(&["hat-rock-open-smooth.flac"], -0.3, 0.42),
];

const TOMS: Kit = Kit {
    drums: ROCK,
    bar: &[
        Hit(0., 0, 0.9),
        Hit(0., 6, 0.6),
        Hit(2., 6, 0.45),
        Hit(4., 1, 0.9),
        Hit(4., 6, 0.55),
        Hit(6., 6, 0.45),
        Hit(7., 2, 0.35),
        Hit(8., 0, 0.8),
        Hit(8., 1, 0.92),
        Hit(9., 2, 0.4),
        Hit(10., 3, 0.86),
        Hit(11., 3, 0.56),
        Hit(12., 0, 0.75),
        Hit(12., 4, 0.95),
        Hit(13., 4, 0.6),
        Hit(14., 5, 0.95),
        Hit(15., 5, 0.76),
    ],
    before: &[
        Hit(-16., 0, 0.9),
        Hit(-16., 6, 0.6),
        Hit(-14., 6, 0.45),
        Hit(-12., 1, 0.88),
        Hit(-12., 6, 0.55),
        Hit(-10., 6, 0.45),
        Hit(-9., 2, 0.33),
        Hit(-8., 0, 0.85),
        Hit(-8., 6, 0.6),
        Hit(-6., 6, 0.45),
        Hit(-4., 1, 0.9),
        Hit(-3., 2, 0.33),
        Hit(-2., 3, 0.6),
    ],
    landing: &[("crash-rock-16-soft.flac", 0.3), ("kick-rock-punch.flac", 0.9)],
    room: 0.7,
    wet: 0.3,
    swing: 0.04,
};

const BREAKBEAT: Kit = Kit {
    drums: ROCK,
    bar: &[
        Hit(0., 0, 0.92),
        Hit(0., 6, 0.6),
        Hit(2., 6, 0.45),
        Hit(3., 0, 0.65),
        Hit(4., 1, 0.95),
        Hit(4., 6, 0.5),
        Hit(6., 7, 0.5),
        Hit(8., 0, 0.85),
        Hit(9., 2, 0.38),
        Hit(10., 1, 0.72),
        Hit(11., 0, 0.7),
        Hit(12., 1, 0.95),
        Hit(13., 2, 0.42),
        Hit(14., 5, 0.84),
        Hit(14., 7, 0.5),
    ],
    before: &[
        Hit(-16., 0, 0.9),
        Hit(-16., 6, 0.6),
        Hit(-14., 6, 0.45),
        Hit(-12., 1, 0.92),
        Hit(-10., 6, 0.5),
        Hit(-9., 2, 0.35),
        Hit(-8., 6, 0.55),
        Hit(-6., 0, 0.85),
        Hit(-5., 0, 0.55),
        Hit(-4., 1, 0.92),
        Hit(-2., 7, 0.5),
    ],
    landing: &[("crash-rock-16-soft.flac", 0.27), ("kick-rock-punch.flac", 0.9)],
    room: 0.5,
    wet: 0.22,
    swing: 0.14,
};

const BALLAD: Kit = Kit {
    drums: &[
        drum(&["kick-studio-soft.flac"], 0., 0.8),
        drum(&["tom-studio-high.flac"], -0.35, 1.1),
        drum(&["tom-studio-low.flac"], 0.05, 1.15),
        drum(&["tom-studio-floor.flac"], 0.4, 1.2),
        drum(&["crossstick-studio.flac"], -0.1, 0.4),
    ],
    bar: &[
        Hit(0., 0, 0.7),
        Hit(4., 4, 0.62),
        Hit(7., 0, 0.5),
        Hit(8., 0, 0.62),
        Hit(10., 1, 0.5),
        Hit(12., 2, 0.74),
        Hit(13., 2, 0.5),
        Hit(14., 3, 0.98),
    ],
    before: &[Hit(-16., 0, 0.7), Hit(-12., 4, 0.6), Hit(-8., 0, 0.65), Hit(-4., 4, 0.6), Hit(-2., 1, 0.42)],
    landing: &[("crash-rock-16-soft.flac", 0.18), ("kick-studio-soft.flac", 0.8)],
    room: 1.2,
    wet: 0.3,
    swing: 0.,
};

const ELECTRO: Kit = Kit {
    drums: &[
        drum(&["kick-808-short.flac"], 0., 0.9),
        drum(&["clap-tr8.flac"], 0., 0.8),
        drum(&["snare-808-snappy.flac", "snare-808-tight.flac"], 0., 0.75),
        drum(&["tom-808-high.flac"], -0.45, 0.8),
        drum(&["tom-808-mid.flac"], 0., 0.85),
        drum(&["tom-808-low.flac"], 0.45, 0.9),
        drum(&["hat-808-closed.flac"], 0.2, 0.4),
        drum(&["hat-808-open-short.flac"], 0.2, 0.36),
    ],
    bar: &[
        Hit(0., 0, 0.92),
        Hit(0., 6, 0.6),
        Hit(2., 7, 0.5),
        Hit(4., 1, 0.8),
        Hit(4., 2, 0.7),
        Hit(6., 6, 0.55),
        Hit(7., 0, 0.6),
        Hit(8., 0, 0.88),
        Hit(8., 6, 0.6),
        Hit(10., 2, 0.55),
        Hit(10., 7, 0.5),
        Hit(11., 0, 0.7),
        Hit(12., 2, 0.85),
        Hit(12., 1, 0.6),
        Hit(13., 2, 0.5),
        Hit(14., 2, 0.72),
        Hit(14.5, 2, 0.5),
        Hit(15., 5, 0.8),
    ],
    before: &[
        Hit(-16., 0, 0.9),
        Hit(-14., 7, 0.5),
        Hit(-12., 1, 0.8),
        Hit(-12., 2, 0.65),
        Hit(-10., 7, 0.5),
        Hit(-8., 0, 0.9),
        Hit(-6., 7, 0.5),
        Hit(-4., 1, 0.85),
        Hit(-4., 2, 0.65),
        Hit(-2., 6, 0.5),
    ],
    landing: &[("cymbal-808.flac", 0.2), ("kick-808-punch.flac", 0.9)],
    room: 0.9,
    wet: 0.26,
    swing: 0.,
};

const TRAP: Kit = Kit {
    drums: &[
        drum(&["kick-trap-punch.flac"], 0., 0.9),
        drum(&["snare-trap-clean.flac", "snare-trap-crisp.flac"], 0., 0.85),
        drum(&["hat-trap-crisp.flac"], 0.15, 0.45),
        drum(&["hat-trap-open-short.flac"], 0.15, 0.4),
        drum(&["rimshot-tight.flac"], -0.3, 0.5),
    ],
    bar: &[
        Hit(0., 0, 0.92),
        Hit(0., 2, 0.6),
        Hit(2., 2, 0.45),
        Hit(4., 2, 0.55),
        Hit(6., 2, 0.45),
        Hit(7., 0, 0.65),
        Hit(8., 1, 0.92),
        Hit(8., 2, 0.5),
        Hit(10., 2, 0.5),
        Hit(10.667, 2, 0.38),
        Hit(11.333, 2, 0.45),
        Hit(12., 0, 0.75),
        Hit(12., 2, 0.5),
        Hit(13.333, 1, 0.48),
        Hit(14., 1, 0.6),
        Hit(14.667, 1, 0.82),
    ],
    before: &[
        Hit(-16., 0, 0.9),
        Hit(-16., 2, 0.6),
        Hit(-14., 2, 0.45),
        Hit(-12., 2, 0.55),
        Hit(-10., 2, 0.45),
        Hit(-9., 0, 0.65),
        Hit(-8., 1, 0.92),
        Hit(-8., 2, 0.5),
        Hit(-6., 2, 0.45),
        Hit(-4., 2, 0.55),
        Hit(-3., 0, 0.7),
        Hit(-2., 3, 0.45),
    ],
    landing: &[("crash-studio.flac", 0.2), ("kick-trap-punch.flac", 0.9)],
    room: 0.8,
    wet: 0.18,
    swing: 0.,
};

const LATIN: Kit = Kit {
    drums: &[
        drum(&["conga-quinto.flac"], -0.3, 1.1),
        drum(&["conga-tumba.flac"], 0.3, 1.25),
        drum(&["bongo-high.flac"], -0.5, 1.),
        drum(&["bongo-low.flac"], 0.5, 1.),
        drum(&["cajon-slap.flac"], -0.1, 0.75),
        drum(&["shaker.flac"], -0.15, 0.35),
    ],
    bar: &[
        Hit(0., 1, 0.8),
        Hit(0., 5, 0.6),
        Hit(2., 5, 0.45),
        Hit(3., 0, 0.6),
        Hit(4., 5, 0.65),
        Hit(6., 0, 0.72),
        Hit(7., 0, 0.42),
        Hit(8., 1, 0.85),
        Hit(8., 5, 0.55),
        Hit(9., 0, 0.42),
        Hit(10., 4, 0.85),
        Hit(11., 0, 0.55),
        Hit(12., 2, 0.6),
        Hit(13., 2, 0.45),
        Hit(14., 0, 0.92),
        Hit(15., 1, 1.),
    ],
    before: &[
        Hit(-16., 1, 0.8),
        Hit(-16., 5, 0.6),
        Hit(-14., 5, 0.45),
        Hit(-13., 0, 0.6),
        Hit(-12., 5, 0.65),
        Hit(-10., 0, 0.7),
        Hit(-9., 0, 0.4),
        Hit(-8., 5, 0.6),
        Hit(-6., 1, 0.8),
        Hit(-5., 1, 0.5),
        Hit(-4., 5, 0.65),
        Hit(-2., 2, 0.6),
    ],
    landing: &[("crash-rock-16-soft.flac", 0.18), ("conga-tumba.flac", 0.9)],
    room: 0.8,
    wet: 0.28,
    swing: 0.06,
};

fn load(file: &str) -> Result<Audio, EngineError> {
    Audio::load_path(&crate::factory::lib_path(file), Path::new("")).map_err(EngineError::Msg)
}

struct Stroke {
    speed: f64,
    velocity: f32,
    gain: f32,
    pan: f32,
}

/// Adds one stroke. A soft stroke is darker as well as quieter, as on a real drum.
fn strike(to: &mut [Frame], a: &Audio, at: usize, stroke: Stroke, sr: f32) {
    let Stroke { speed, velocity, gain, pan } = stroke;
    let mut lp = Svf::default();
    let hz = 1800. * 11f32.powf(velocity);
    let g = gain * velocity.powf(1.5) / a.peak().max(1e-3);
    let step = f64::from(a.sr) / f64::from(sr) * speed;
    for (i, v) in to.iter_mut().skip(at).enumerate() {
        let pos = i as f64 * step;
        if pos >= a.frames as f64 {
            break;
        }
        let (l, r) = a.sample(pos);
        let s = lp.run([l, r], hz, 0.71, sr)[0];
        // Recordings trimmed in their tail still end quietly.
        let end = ((a.frames as f64 - pos) / (f64::from(a.sr) * 0.03)).min(1.) as f32;
        v[0] += s[0] * g * end * (1. - pan.max(0.));
        v[1] += s[1] * g * end * (1. + pan.min(0.));
    }
}

/// Reproducible looseness for stroke `k`, -1..1.
fn loose(k: usize) -> f32 {
    ((k as f32 * 12.9898).sin() * 43758.547).fract()
}

impl Job<'_> {
    /// Peak of an accented stroke. Drums stand well above the RMS of the music they lead.
    fn stroke(&self) -> f32 {
        (self.level * 5.8).clamp(0.06, 0.85)
    }

    pub(super) fn drum_fill(&self, out: &mut [Frame], style: FillStyle, kick: bool) -> Result<(), EngineError> {
        let kit = match style {
            FillStyle::Toms => TOMS,
            FillStyle::Breakbeat => BREAKBEAT,
            FillStyle::Ballad => BALLAD,
            FillStyle::Electro => ELECTRO,
            FillStyle::Trap => TRAP,
            FillStyle::Latin => LATIN,
        };
        let sounds: Vec<Vec<Audio>> =
            kit.drums.iter().map(|d| d.files.iter().map(|f| load(f)).collect::<Result<_, _>>()).collect::<Result<_, _>>()?;
        let mut hits = vec![[0f32; 2]; out.len()];
        let first = 16. - self.beats as f32 * 4.;
        for (k, &Hit(step, d, velocity)) in kit.before.iter().chain(kit.bar).enumerate() {
            // Amount is how much the drummer plays: ghost notes and quiet strokes go first.
            if step < first || velocity < 0.62 * (1. - self.amount) {
                continue;
            }
            if kick && kit.drums[d].files[0].starts_with("kick") {
                continue; // the song's own kick is still playing
            }
            let late = if step.fract() == 0. && step.rem_euclid(2.) == 1. { kit.swing } else { 0. };
            let at = self.clock.at(f64::from(step + late - first) / 4.) as f32 + loose(k) * 0.006 * self.sr;
            let v = (velocity * (1. + 0.05 * loose(k + 40)) * mix(0.75, 1., self.amount)).min(1.);
            let drum = &kit.drums[d];
            let take = &sounds[d][k % sounds[d].len()];
            let speed = 1. + 0.008 * f64::from(loose(k + 80));
            strike(&mut hits, take, at.max(0.) as usize, Stroke { speed, velocity: v, gain: drum.gain, pan: drum.pan }, self.sr);
        }
        self.land(&mut hits, kit.landing)?;
        self.play(out, &hits, kit.room, kit.wet);
        Ok(())
    }

    fn land(&self, hits: &mut [Frame], landing: &[(&str, f32)]) -> Result<(), EngineError> {
        for &(file, gain) in landing {
            let from = hits[self.n..].to_vec();
            let gain = gain * 1.54 * mix(0.6, 1., self.amount);
            strike(hits, &load(file)?, self.n, Stroke { speed: 1., velocity: 0.75, gain, pan: 0. }, self.sr);
            // The hit marks the downbeat and gets out of the way of the bar it opens.
            for (i, (v, was)) in hits[self.n..].iter_mut().zip(from).enumerate() {
                let g = self.leave(self.n + i, 4.);
                *v = std::array::from_fn(|c| was[c] + (v[c] - was[c]) * g);
            }
        }
        Ok(())
    }

    /// Puts dry strokes in a room and lays them over the music.
    fn play(&self, out: &mut [Frame], hits: &[Frame], seconds: f64, wet: f32) {
        let room = reverb(hits, self.sr, Room { seconds, space: 1., lo: 140., hi: 9000. });
        let g = self.stroke();
        for ((v, h), r) in out.iter_mut().zip(hits).zip(room) {
            for c in 0..2 {
                v[c] += (h[c] + r[c] * wet) * g;
            }
        }
    }

    /// The project sampler played the roll; a soft hit lands it.
    pub(super) fn roll_landing(&self, out: &mut [Frame]) -> Result<(), EngineError> {
        let mut hits = vec![[0f32; 2]; out.len()];
        self.land(&mut hits, &[("crash-rock-16-soft.flac", 0.24), ("kick-rock-punch.flac", 0.7)])?;
        self.play(out, &hits, 0.7, 0.3);
        Ok(())
    }

    /// A suspended cymbal rolled up to the boundary, ringing on after it.
    pub(super) fn cymbal_swell(&self, out: &mut [Frame]) -> Result<(), EngineError> {
        let a = load(if self.n as f32 > 2.6 * self.sr { "cymbal-swell-long.flac" } else { "cymbal-swell.flac" })?;
        let step = f64::from(a.sr) / f64::from(self.sr);
        let len = (a.frames as f64 / step) as usize;
        let s: Vec<Frame> = (0..len).map(|i| a.sample(i as f64 * step)).map(|(l, r)| [l, r]).collect();
        let block = (self.sr * 0.05) as usize;
        let peak = s.chunks(block).map(rms).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |v| v.0) * block;
        let g = self.amount * self.stroke() * 0.26 / a.peak().max(1e-3);
        let (mut lp, mut hp) = (Svf::default(), Svf::default());
        // The loudest moment falls on the boundary, whatever the recording's length.
        for (i, v) in out.iter_mut().enumerate() {
            let Some(w) = (i + peak).checked_sub(self.n).and_then(|j| s.get(j)) else { continue };
            let open = ramp(self.t(i)) * self.leave(i, 3.) * mix(1., 0.65, ramp(i.saturating_sub(self.n) as f32 / (self.sr * 0.06)));
            let w = hp.run(lp.run(*w, 8500., 0.71, self.sr)[0], 450., 0.71, self.sr)[2];
            for c in 0..2 {
                v[c] += w[c] * g * open;
            }
        }
        Ok(())
    }

    /// Everything stops for a breath: a hall tail falls away to silence, and the next section hits.
    pub(super) fn drop_out(&self, out: &mut [Frame]) -> Result<(), EngineError> {
        let x = self.window();
        let rest = self.beats * 0.25 * f64::from(self.amount);
        let rest = ((rest * 4.).round() / 4.).clamp(0.25, 2.);
        let cut = self.clock.at(self.beats - rest);
        let fade = self.sr * 0.008;
        let throw = self.clock.at(1.).min(cut);
        let send: Vec<Frame> = (0..out.len())
            .map(|i| x[i].map(|s| s * ramp((i as f32 - (cut - throw) as f32) / fade) * ramp((cut as f32 - i as f32) / fade)))
            .collect();
        let wet = reverb(&send, self.sr, Room { seconds: 1.5, space: 2., lo: 160., hi: 7000. });
        let gain = (self.level * 0.85 / rms(&wet[cut..(cut + self.clock.at(0.25)).min(self.n)]).max(1e-6)).min(6.);
        // The last sixteenth or so before the hit is empty: that is where the tension sits.
        let breath = (self.n - cut) as f32;
        for (i, v) in out.iter_mut().enumerate() {
            let clear = ramp((self.n as f32 - breath * 0.2 - i as f32) / (breath * 0.5));
            for c in 0..2 {
                v[c] = x[i][c] * ramp((cut as f32 - i as f32) / fade)
                    + wet[i][c] * gain * ramp((i as f32 - (cut - throw) as f32) / throw as f32) * clear;
            }
        }
        let mut hits = vec![[0f32; 2]; out.len()];
        self.land(&mut hits, &[("crash-rock-16-soft.flac", 0.3), ("kick-rock-big.flac", 0.95)])?;
        self.play(out, &hits, 1.6, 0.35);
        Ok(())
    }
}
