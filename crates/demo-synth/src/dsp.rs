//! The sound of Synkopa Amber, independent of VST3: parameters, presets, voices, rendering.
//!
//! A subtractive synth: two oscillators (band-limited saw or square, or a triangle), a sine an
//! octave down and noise, a resonant low-pass (TPT state-variable filter) with its own decaying
//! envelope and opened by the mod wheel, an ADSR on the amplitude, one LFO for vibrato and filter
//! movement, then drive and a stereo chorus. 16 voices (the oldest is stolen) or one gliding one.
//! Everything is allocated in [`Synth::new`]; [`Synth::render`] and the event methods never
//! allocate.
//!
//! The first eleven parameters are the Synkopa Demo Synth this grew from: with every later one at
//! its default, it renders the same samples, so projects saved with it keep their sound.

/// Parameter ids (the VST3 `ParamID`s). Append only: projects store values by position.
pub mod id {
    pub const WAVE: u32 = 0;
    pub const CUTOFF: u32 = 1;
    pub const RESONANCE: u32 = 2;
    pub const ATTACK: u32 = 3;
    pub const DECAY: u32 = 4;
    pub const SUSTAIN: u32 = 5;
    pub const RELEASE: u32 = 6;
    pub const VOLUME: u32 = 7;
    pub const MOD_WHEEL: u32 = 8;
    /// Mapped from MIDI pitch bend; not listed for people.
    pub const BEND: u32 = 9;
    /// Mapped from MIDI CC 64; not listed for people.
    pub const PEDAL: u32 = 10;
    /// Level of the second oscillator, its interval and its detune.
    pub const OSC2: u32 = 11;
    pub const OSC2_PITCH: u32 = 12;
    pub const DETUNE: u32 = 13;
    pub const SUB: u32 = 14;
    pub const NOISE: u32 = 15;
    /// The filter's own envelope: how far it opens (or closes) at the note's start, and how fast it returns.
    pub const FILTER_ENV: u32 = 16;
    pub const FILTER_DECAY: u32 = 17;
    pub const LFO_RATE: u32 = 18;
    pub const VIBRATO: u32 = 19;
    pub const WOBBLE: u32 = 20;
    pub const DRIVE: u32 = 21;
    pub const CHORUS: u32 = 22;
    pub const GLIDE: u32 = 23;
    pub const MONO: u32 = 24;
}

/// How a parameter maps its normalized 0..1 value, and how it reads.
#[derive(Clone, Copy, Debug)]
pub struct ParamDef {
    pub id: u32,
    pub name: &'static str,
    pub units: &'static str,
    /// Normalized default: what an older project without the parameter means, and a reset.
    pub def: f64,
    /// Discrete positions minus one (0 = continuous).
    pub steps: i32,
    /// Shown to people (false: driven by a MIDI controller only).
    pub listed: bool,
}

/// Number of parameters.
pub const N: usize = 25;

const fn def(id: u32, name: &'static str, units: &'static str, def: f64, steps: i32, listed: bool) -> ParamDef {
    ParamDef { id, name, units, def, steps, listed }
}

pub const PARAMS: [ParamDef; N] = [
    def(id::WAVE, "Waveform", "", 0.0, 2, true),
    def(id::CUTOFF, "Cutoff", "Hz", 0.693, 0, true),
    def(id::RESONANCE, "Resonance", "%", 0.2, 0, true),
    def(id::ATTACK, "Attack", "ms", 0.2117, 0, true),
    def(id::DECAY, "Decay", "ms", 0.593, 0, true),
    def(id::SUSTAIN, "Sustain", "%", 0.7, 0, true),
    def(id::RELEASE, "Release", "ms", 0.634, 0, true),
    def(id::VOLUME, "Volume", "dB", 30.0 / 42.0, 0, true),
    def(id::MOD_WHEEL, "Mod Wheel", "%", 0.0, 0, true),
    def(id::BEND, "Pitch Bend", "st", 0.5, 0, false),
    def(id::PEDAL, "Sustain Pedal", "", 0.0, 1, false),
    def(id::OSC2, "Osc 2", "%", 0.0, 0, true),
    def(id::OSC2_PITCH, "Osc 2 Pitch", "st", 0.5, 48, true),
    def(id::DETUNE, "Detune", "ct", 0.0, 0, true),
    def(id::SUB, "Sub", "%", 0.0, 0, true),
    def(id::NOISE, "Noise", "%", 0.0, 0, true),
    def(id::FILTER_ENV, "Filter Envelope", "%", 0.5, 0, true),
    def(id::FILTER_DECAY, "Filter Decay", "ms", 0.6, 0, true),
    def(id::LFO_RATE, "LFO Rate", "Hz", 0.74, 0, true),
    def(id::VIBRATO, "Vibrato", "ct", 0.0, 0, true),
    def(id::WOBBLE, "Filter LFO", "%", 0.0, 0, true),
    def(id::DRIVE, "Drive", "%", 0.0, 0, true),
    def(id::CHORUS, "Chorus", "%", 0.0, 0, true),
    def(id::GLIDE, "Glide", "ms", 0.0, 0, true),
    def(id::MONO, "Voices", "", 0.0, 1, true),
];

pub const WAVE_NAMES: [&str; 3] = ["Saw", "Square", "Triangle"];

/// The plain value of parameter `id` at normalized `v`.
pub fn plain(id: u32, v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    match id {
        id::WAVE => (v * 2.0).round(),
        id::CUTOFF => 20.0 * 1000f64.powf(v),
        id::ATTACK => 2000f64.powf(v),                                       // 1 ms .. 2 s
        id::DECAY | id::RELEASE | id::FILTER_DECAY => 5.0 * 1000f64.powf(v), // 5 ms .. 5 s
        id::VOLUME => -36.0 + 42.0 * v,
        id::BEND => (v - 0.5) * 4.0, // ±2 semitones
        id::PEDAL | id::MONO => (v >= 0.5) as u8 as f64,
        id::OSC2_PITCH => (v * 48.0).round() - 24.0,
        id::DETUNE => v * 50.0,
        id::FILTER_ENV => v * 2.0 - 1.0,
        id::LFO_RATE => 0.1 * 200f64.powf(v), // 0.1 .. 20 Hz
        id::VIBRATO => v * v * 100.0,
        id::GLIDE => v * v * 1000.0,
        _ => v,
    }
}

/// The normalized value whose [`plain`] value is `p`.
pub fn norm(id: u32, p: f64) -> f64 {
    let v = match id {
        id::WAVE => p / 2.0,
        id::CUTOFF => (p.max(1.0) / 20.0).ln() / 1000f64.ln(),
        id::ATTACK => p.max(1.0).ln() / 2000f64.ln(),
        id::DECAY | id::RELEASE | id::FILTER_DECAY => (p.max(1.0) / 5.0).ln() / 1000f64.ln(),
        id::VOLUME => (p + 36.0) / 42.0,
        id::BEND => p / 4.0 + 0.5,
        id::OSC2_PITCH => (p + 24.0) / 48.0,
        id::DETUNE => p / 50.0,
        id::FILTER_ENV => (p + 1.0) / 2.0,
        id::LFO_RATE => (p.max(0.01) / 0.1).ln() / 200f64.ln(),
        id::VIBRATO => (p.max(0.0) / 100.0).sqrt(),
        id::GLIDE => (p.max(0.0) / 1000.0).sqrt(),
        _ => p,
    };
    v.clamp(0.0, 1.0)
}

/// What a person reads for parameter `id` at normalized `v`.
pub fn display(id: u32, v: f64) -> String {
    let p = plain(id, v);
    match id {
        id::WAVE => WAVE_NAMES[p as usize].to_owned(),
        id::CUTOFF if p >= 1000.0 => format!("{:.2} kHz", p / 1000.0),
        id::CUTOFF => format!("{p:.0} Hz"),
        id::ATTACK | id::DECAY | id::RELEASE | id::FILTER_DECAY if p >= 1000.0 => format!("{:.2} s", p / 1000.0),
        id::GLIDE if p < 0.5 => "Off".to_owned(),
        id::ATTACK | id::DECAY | id::RELEASE | id::FILTER_DECAY | id::GLIDE => format!("{p:.0} ms"),
        id::VOLUME => format!("{p:+.1} dB"),
        id::BEND => format!("{p:+.2} st"),
        id::OSC2_PITCH => signed(p, "st"),
        id::DETUNE | id::VIBRATO => format!("{p:.0} ct"),
        id::FILTER_ENV => signed(p * 100.0, "%"),
        id::LFO_RATE => format!("{p:.1} Hz"),
        id::PEDAL => if p > 0.5 { "Down" } else { "Up" }.to_owned(),
        id::MONO => if p > 0.5 { "Mono" } else { "Poly" }.to_owned(),
        _ => format!("{:.0} %", v * 100.0),
    }
}

/// A whole number with its sign, and none on zero.
fn signed(v: f64, unit: &str) -> String {
    if v.abs() < 0.5 {
        format!("0 {unit}")
    } else {
        format!("{v:+.0} {unit}")
    }
}

/// A sound to start from: plain values for what differs from the defaults.
pub struct Preset {
    pub name: &'static str,
    set: &'static [(u32, f64)],
}

impl Preset {
    /// Normalized values by id. The wheel, bend and pedal belong to the player and stay out of it.
    pub fn values(&self) -> [f64; N] {
        let mut v: [f64; N] = std::array::from_fn(|i| PARAMS[i].def);
        for &(id, p) in self.set {
            v[id as usize] = norm(id, p);
        }
        v
    }
}

/// Whether a preset sets parameter `id`.
pub fn in_preset(id: u32) -> bool {
    !matches!(id, id::MOD_WHEEL | id::BEND | id::PEDAL)
}

/// The preset these values are, if none was changed since.
pub fn preset_of(values: &[f64; N]) -> Option<usize> {
    PRESETS.iter().position(|p| p.values().iter().zip(values).enumerate().all(|(i, (a, b))| !in_preset(i as u32) || (a - b).abs() < 1e-4))
}

/// The first is what a new Amber plays.
#[rustfmt::skip] // a sound reads better in a few lines than in one line per value
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Honey Keys",
        set: &[
            (id::OSC2, 0.7), (id::DETUNE, 8.0), (id::SUB, 0.3), (id::CUTOFF, 900.0), (id::RESONANCE, 0.15), (id::FILTER_ENV, 0.35),
            (id::FILTER_DECAY, 700.0), (id::ATTACK, 4.0), (id::DECAY, 1400.0), (id::SUSTAIN, 0.45), (id::RELEASE, 350.0), (id::CHORUS, 0.45),
        ],
    },
    Preset {
        name: "Resin Pad",
        set: &[
            (id::OSC2, 0.9), (id::DETUNE, 14.0), (id::SUB, 0.2), (id::CUTOFF, 1100.0), (id::RESONANCE, 0.1), (id::ATTACK, 700.0),
            (id::DECAY, 2500.0), (id::SUSTAIN, 0.85), (id::RELEASE, 1800.0), (id::LFO_RATE, 0.25), (id::WOBBLE, 0.25), (id::CHORUS, 0.8),
        ],
    },
    Preset {
        name: "Baltic Strings",
        set: &[
            (id::OSC2, 1.0), (id::OSC2_PITCH, 12.0), (id::DETUNE, 9.0), (id::CUTOFF, 2600.0), (id::RESONANCE, 0.05), (id::ATTACK, 180.0),
            (id::SUSTAIN, 0.9), (id::RELEASE, 700.0), (id::LFO_RATE, 5.2), (id::VIBRATO, 6.0), (id::CHORUS, 1.0), (id::VOLUME, -9.0),
        ],
    },
    Preset {
        name: "Sap Pluck",
        set: &[
            (id::OSC2, 0.6), (id::OSC2_PITCH, 12.0), (id::DETUNE, 5.0), (id::CUTOFF, 420.0), (id::RESONANCE, 0.35), (id::FILTER_ENV, 0.85),
            (id::FILTER_DECAY, 260.0), (id::ATTACK, 1.0), (id::DECAY, 420.0), (id::SUSTAIN, 0.0), (id::RELEASE, 300.0), (id::CHORUS, 0.3),
        ],
    },
    Preset {
        name: "Cognac Brass",
        set: &[
            (id::OSC2, 1.0), (id::DETUNE, 11.0), (id::CUTOFF, 700.0), (id::RESONANCE, 0.15), (id::FILTER_ENV, 0.6), (id::FILTER_DECAY, 500.0),
            (id::ATTACK, 14.0), (id::DECAY, 500.0), (id::SUSTAIN, 0.6), (id::RELEASE, 160.0), (id::DRIVE, 0.25), (id::CHORUS, 0.25),
        ],
    },
    Preset {
        name: "Glass Bells",
        set: &[
            (id::WAVE, 2.0), (id::OSC2, 0.5), (id::OSC2_PITCH, 19.0), (id::DETUNE, 3.0), (id::CUTOFF, 6000.0), (id::RESONANCE, 0.0),
            (id::ATTACK, 1.0), (id::DECAY, 1600.0), (id::SUSTAIN, 0.0), (id::RELEASE, 1500.0), (id::CHORUS, 0.5), (id::VOLUME, -3.0),
        ],
    },
    Preset {
        name: "Bark Bass",
        set: &[
            (id::SUB, 0.8), (id::CUTOFF, 260.0), (id::RESONANCE, 0.25), (id::FILTER_ENV, 0.45), (id::FILTER_DECAY, 220.0), (id::ATTACK, 2.0),
            (id::DECAY, 600.0), (id::SUSTAIN, 0.7), (id::RELEASE, 90.0), (id::DRIVE, 0.3), (id::MONO, 1.0), (id::GLIDE, 25.0),
            (id::VOLUME, -2.0),
        ],
    },
    Preset {
        name: "Acid Line",
        set: &[
            (id::CUTOFF, 240.0), (id::RESONANCE, 0.86), (id::FILTER_ENV, 0.7), (id::FILTER_DECAY, 280.0), (id::ATTACK, 1.0), (id::DECAY, 900.0),
            (id::SUSTAIN, 0.4), (id::RELEASE, 60.0), (id::DRIVE, 0.55), (id::MONO, 1.0), (id::GLIDE, 60.0), (id::VOLUME, -9.0),
        ],
    },
    Preset {
        name: "Seabed Sub",
        set: &[
            (id::WAVE, 2.0), (id::SUB, 1.0), (id::CUTOFF, 180.0), (id::RESONANCE, 0.0), (id::ATTACK, 3.0), (id::DECAY, 1800.0),
            (id::SUSTAIN, 0.6), (id::RELEASE, 180.0), (id::DRIVE, 0.35), (id::MONO, 1.0), (id::GLIDE, 70.0),
            (id::VOLUME, 0.0),
        ],
    },
    Preset {
        name: "Ember Lead",
        set: &[
            (id::OSC2, 1.0), (id::DETUNE, 18.0), (id::SUB, 0.2), (id::CUTOFF, 4200.0), (id::RESONANCE, 0.2), (id::ATTACK, 3.0), (id::SUSTAIN, 0.8),
            (id::RELEASE, 220.0), (id::LFO_RATE, 5.5), (id::VIBRATO, 8.0), (id::DRIVE, 0.3), (id::CHORUS, 0.7), (id::MONO, 1.0), (id::GLIDE, 80.0),
            (id::VOLUME, -6.0),
        ],
    },
    Preset {
        name: "Chip Square",
        set: &[
            (id::WAVE, 1.0), (id::CUTOFF, 9000.0), (id::RESONANCE, 0.0), (id::ATTACK, 1.0), (id::DECAY, 250.0), (id::SUSTAIN, 0.5),
            (id::RELEASE, 40.0), (id::LFO_RATE, 6.0), (id::VIBRATO, 5.0), (id::VOLUME, -12.0),
        ],
    },
    Preset {
        name: "Sea Wind",
        set: &[
            (id::WAVE, 2.0), (id::NOISE, 0.7), (id::CUTOFF, 1300.0), (id::RESONANCE, 0.5), (id::ATTACK, 350.0), (id::SUSTAIN, 0.8),
            (id::RELEASE, 900.0), (id::LFO_RATE, 0.4), (id::WOBBLE, 0.4), (id::CHORUS, 0.6),
        ],
    },
    Preset { name: "Init", set: &[] },
];

/// Most voices sounding at once.
pub const VOICES: usize = 16;
/// Samples between updates of the filter and pitch modulation.
const CTL: usize = 16;
/// Octaves the filter envelope (at 100 %) and the LFO (at 100 %) move the cutoff.
pub const ENV_OCT: f64 = 6.0;
const WOBBLE_OCT: f64 = 2.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Off,
    Attack,
    Decay,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    stage: Stage,
    key: u8,
    note_id: i32,
    vel: f32,
    /// Held by the pedal after its note-off.
    pedal_held: bool,
    phase: f64,
    phase2: f64,
    sub: f64,
    /// Sounding pitch as a MIDI key: on its way to `key` while gliding.
    pitch: f64,
    env: f32,
    /// The filter's envelope, 1 at the note's start.
    fenv: f64,
    /// Filter state (TPT SVF).
    ic1: f32,
    ic2: f32,
    /// When it started, for stealing the oldest.
    age: u64,
}

impl Voice {
    const OFF: Voice = Voice {
        stage: Stage::Off,
        key: 0,
        note_id: -1,
        vel: 0.0,
        pedal_held: false,
        phase: 0.0,
        phase2: 0.0,
        sub: 0.0,
        pitch: 0.0,
        env: 0.0,
        fenv: 0.0,
        ic1: 0.0,
        ic2: 0.0,
        age: 0,
    };
}

/// PolyBLEP correction of a discontinuity at phase 0 (`t` in 0..1, `dt` the phase step).
#[inline]
fn blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// One sample of waveform `wave` at phase `t`.
#[inline]
pub fn osc(wave: u8, t: f64, dt: f64) -> f64 {
    match wave {
        0 => 2.0 * t - 1.0 - blep(t, dt),
        1 => {
            let half = (t + 0.5) % 1.0;
            (if t < 0.5 { 1.0 } else { -1.0 }) + blep(t, dt) - blep(half, dt)
        }
        _ => 1.0 - 4.0 * (t - 0.5).abs(),
    }
}

/// The low-pass's coefficients at `cutoff` (Hz) and damping `k`.
#[inline]
fn svf(cutoff: f64, k: f32, sr: f64) -> (f32, f32, f32) {
    let g = (std::f64::consts::PI * cutoff.clamp(16.0, sr * 0.45) / sr).tan() as f32;
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    (a1, a2, g * a2)
}

/// Longest chorus delay (s).
const CHORUS_MAX_S: f64 = 0.02;

/// Two taps of one line, moving in opposite directions: mono in, wide out.
struct Chorus {
    line: Vec<f32>,
    at: usize,
    phase: f64,
    /// Wet amount as the last sample had it.
    wet: f32,
}

impl Chorus {
    fn new(sr: f64) -> Self {
        Self { line: vec![0.0; ((sr * CHORUS_MAX_S) as usize + 4).next_power_of_two()], at: 0, phase: 0.0, wet: 0.0 }
    }

    fn clear(&mut self) {
        self.line.fill(0.0);
        self.wet = 0.0;
    }

    /// `x` through the chorus at the smoothed `amount`.
    #[inline]
    fn tick(&mut self, x: f32, amount: f32, k: f32, sr: f64) -> (f32, f32) {
        let mask = self.line.len() - 1;
        self.at = (self.at + 1) & mask;
        self.line[self.at] = x;
        self.wet += (amount - self.wet) * k;
        self.phase = (self.phase + 0.55 / sr) % 1.0;
        let s = (self.phase * std::f64::consts::TAU).sin();
        let read = |ms: f64| {
            let d = ms * 0.001 * sr;
            let i = d as usize;
            let f = (d - i as f64) as f32;
            let a = self.line[(self.at + mask + 1 - i) & mask];
            a + (self.line[(self.at + mask - i) & mask] - a) * f
        };
        let (a, b) = (read(9.0 + 3.0 * s), read(9.0 - 3.0 * s));
        let level = 1.0 / (1.0 + 0.35 * self.wet);
        ((x + a * self.wet) * level, (x + b * self.wet) * level)
    }
}

/// A key held down in Mono, most recent last.
#[derive(Clone, Copy)]
struct Held {
    key: u8,
    note_id: i32,
}

pub struct Synth {
    sr: f64,
    params: [f64; N],
    voices: [Voice; VOICES],
    clock: u64,
    /// Output gain as the previous sample had it (glides to the volume parameter).
    gain: f32,
    lfo: f64,
    noise: u32,
    /// The last key played, where a glide starts.
    last: Option<f64>,
    held: [Held; VOICES],
    nheld: usize,
    /// Drive as the previous sample had it.
    drive: f32,
    chorus: Chorus,
}

impl Synth {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(1.0);
        Self {
            sr,
            params: std::array::from_fn(|i| PARAMS[i].def),
            voices: [Voice::OFF; VOICES],
            clock: 0,
            gain: 0.0,
            lfo: 0.0,
            noise: 0x2545_f491,
            last: None,
            held: [Held { key: 0, note_id: -1 }; VOICES],
            nheld: 0,
            drive: 0.0,
            chorus: Chorus::new(sr),
        }
    }

    /// Not on the audio thread: the chorus line is sized for the rate.
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sr = sample_rate.max(1.0);
        self.chorus = Chorus::new(self.sr);
    }

    /// Normalized parameter values, by id.
    pub fn params(&self) -> &[f64; N] {
        &self.params
    }

    pub fn set_param(&mut self, id: u32, v: f64) {
        if let Some(slot) = self.params.get_mut(id as usize) {
            *slot = v.clamp(0.0, 1.0);
        }
        if id == id::PEDAL && plain(id, v) < 0.5 {
            for voice in self.voices.iter_mut().filter(|v| v.pedal_held) {
                voice.pedal_held = false;
                voice.stage = Stage::Release;
            }
        }
    }

    fn p(&self, id: u32) -> f64 {
        plain(id, self.params[id as usize])
    }

    /// Voices sounding (any stage but off).
    pub fn active(&self) -> usize {
        self.voices.iter().filter(|v| v.stage != Stage::Off).count()
    }

    pub fn note_on(&mut self, key: u8, vel: f32, note_id: i32) {
        self.clock += 1;
        let key = key.min(127);
        let mono = self.p(id::MONO) > 0.5;
        if mono {
            if self.nheld == VOICES {
                self.held.copy_within(1.., 0);
                self.nheld -= 1;
            }
            self.held[self.nheld] = Held { key, note_id };
            self.nheld += 1;
            // the one voice: the newest that still sounds; any other ends
            let keep = (0..VOICES).filter(|&i| self.voices[i].stage != Stage::Off).max_by_key(|&i| self.voices[i].age);
            for (i, v) in self.voices.iter_mut().enumerate() {
                if v.stage != Stage::Off && Some(i) != keep {
                    v.pedal_held = false;
                    v.stage = Stage::Release;
                }
            }
            if let Some(v) = keep.map(|i| &mut self.voices[i]) {
                let legato = v.stage != Stage::Release && !v.pedal_held && self.nheld > 1;
                (v.key, v.note_id, v.pedal_held, v.age) = (key, note_id, false, self.clock);
                if !legato {
                    // struck again from where its level is: no click
                    (v.stage, v.vel, v.fenv) = (Stage::Attack, vel.clamp(0.0, 1.0), 1.0);
                }
                self.last = Some(f64::from(key));
                return;
            }
        }
        let from = if self.p(id::GLIDE) >= 0.5 { self.last } else { None };
        self.last = Some(f64::from(key));
        let slot = self
            .voices
            .iter()
            .position(|v| v.stage == Stage::Off)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let v = &mut self.voices[slot];
        let restart = v.stage != Stage::Off;
        *v = Voice {
            stage: Stage::Attack,
            key,
            note_id,
            vel: vel.clamp(0.0, 1.0),
            pedal_held: false,
            // a stolen voice starts from where it was: no click
            phase: if restart { v.phase } else { 0.0 },
            phase2: if restart { v.phase2 } else { 0.0 },
            sub: if restart { v.sub } else { 0.0 },
            pitch: from.unwrap_or(f64::from(key)),
            env: if restart { v.env } else { 0.0 },
            fenv: 1.0,
            ic1: v.ic1,
            ic2: v.ic2,
            age: self.clock,
        };
    }

    /// Ends the note `note_id` (or, with -1, every note of `key`).
    pub fn note_off(&mut self, key: u8, note_id: i32) {
        let is = |k: u8, n: i32| (note_id != -1 && n == note_id) || (note_id == -1 && k == key);
        // Mono: back to the key still held under the one let go
        let mut kept = 0;
        for i in 0..self.nheld {
            if !is(self.held[i].key, self.held[i].note_id) {
                self.held[kept] = self.held[i];
                kept += 1;
            }
        }
        self.nheld = kept;
        let under = (self.p(id::MONO) > 0.5 && kept > 0).then(|| self.held[kept - 1]);
        let pedal = self.p(id::PEDAL) > 0.5;
        for v in self.voices.iter_mut().filter(|v| v.stage != Stage::Off && v.stage != Stage::Release) {
            if is(v.key, v.note_id) {
                if let Some(h) = under {
                    (v.key, v.note_id) = (h.key, h.note_id);
                    self.last = Some(f64::from(h.key));
                } else if pedal {
                    v.pedal_held = true;
                } else {
                    v.stage = Stage::Release;
                }
            }
        }
    }

    /// Silences everything at once (deactivation).
    pub fn reset(&mut self) {
        self.voices = [Voice::OFF; VOICES];
        self.gain = 0.0;
        self.drive = 0.0;
        self.nheld = 0;
        self.last = None;
        self.chorus.clear();
    }

    /// Adds `l.len()` frames of sound into `l` and `r`.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut at = 0;
        while at < n {
            let m = (n - at).min(BLOCK);
            self.block(&mut l[at..at + m], &mut r[at..at + m]);
            at += m;
        }
    }

    fn block(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let sr = self.sr;
        let wave = self.p(id::WAVE) as u8;
        let attack = (1.0 / (self.p(id::ATTACK) * 0.001 * sr).max(1.0)) as f32;
        // exponential segments: about -60 dB over the set time
        let fall = |ms: f64| (-6.9 / (ms * 0.001 * sr).max(1.0)).exp();
        let dec = fall(self.p(id::DECAY)) as f32;
        let rel = fall(self.p(id::RELEASE)) as f32;
        let sustain = self.p(id::SUSTAIN) as f32;
        let bend = 2f64.powf(self.p(id::BEND) / 12.0);
        // the mod wheel opens the filter by up to three octaves
        let cutoff = (self.p(id::CUTOFF) * 2f64.powf(3.0 * self.p(id::MOD_WHEEL))).min(sr * 0.45);
        let k = (2.0 - 1.9 * self.p(id::RESONANCE)) as f32;
        let still = svf(cutoff, k, sr);
        let target = 10f32.powf(self.p(id::VOLUME) as f32 / 20.0) * 0.25;
        let glide = (1.0 - (-1.0 / (0.01 * sr)).exp()) as f32;
        // the second oscillator and what else is mixed in; levelled so more sources are not louder
        let (osc2, sub, noise) = (self.p(id::OSC2) as f32, self.p(id::SUB) as f32, self.p(id::NOISE) as f32);
        let ratio2 = 2f64.powf((self.p(id::OSC2_PITCH) + self.p(id::DETUNE) / 100.0) / 12.0);
        let mix = 1.0 / (1.0 + osc2 * osc2 * 0.6 + sub * sub * 0.6 + noise * noise * 0.4).sqrt();
        let rich = osc2 > 0.0 || sub > 0.0 || noise > 0.0;
        // modulation, once per CTL samples
        let (env_oct, wobble, vibrato) = (self.p(id::FILTER_ENV) * ENV_OCT, self.p(id::WOBBLE) * WOBBLE_OCT, self.p(id::VIBRATO));
        let moving = env_oct.abs() > 1e-6 || wobble > 0.0;
        // (the filter envelope's fall, the glide) over the `m` samples up to the next look: the host
        // may ask for fewer than CTL
        let (fdec, glide_ms) = (fall(self.p(id::FILTER_DECAY)), self.p(id::GLIDE));
        let over = |m: usize| (fdec.powi(m as i32), if glide_ms >= 0.5 { 1.0 - fall(glide_ms).powi(m as i32) } else { 1.0 });
        let (whole, tail) = (over(CTL), over(n % CTL));
        let lfo_step = self.p(id::LFO_RATE) / sr;
        let lfo_at = |i: usize| ((self.lfo + lfo_step * i as f64) * std::f64::consts::TAU).sin();
        let mut buf = [0f32; BLOCK];
        let mut rng = self.noise;
        for v in self.voices.iter_mut().filter(|v| v.stage != Stage::Off) {
            let mut gain = self.gain;
            let mut coef = still;
            let mut dt = 0.0;
            for (i, out) in buf[..n].iter_mut().enumerate() {
                if i % CTL == 0 {
                    let (fdec, slide) = if n - i >= CTL { whole } else { tail };
                    let key = f64::from(v.key);
                    v.pitch += (key - v.pitch) * slide;
                    if (key - v.pitch).abs() < 1e-3 {
                        v.pitch = key;
                    }
                    dt = 440.0 * 2f64.powf((v.pitch - 69.0) / 12.0) * bend / sr;
                    if vibrato > 0.0 {
                        dt *= 2f64.powf(vibrato * lfo_at(i) / 1200.0);
                    }
                    if moving {
                        // harder notes open the filter further
                        let env = env_oct * v.fenv * (0.4 + 0.6 * f64::from(v.vel));
                        coef = svf(cutoff * 2f64.powf(env + wobble * lfo_at(i)), k, sr);
                    }
                    v.fenv *= fdec;
                }
                match v.stage {
                    Stage::Attack => {
                        v.env += attack;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => v.env = sustain + (v.env - sustain) * dec,
                    Stage::Release => {
                        v.env *= rel;
                        if v.env < 1e-4 {
                            v.stage = Stage::Off;
                            v.env = 0.0;
                            v.ic1 = 0.0;
                            v.ic2 = 0.0;
                            break;
                        }
                    }
                    Stage::Off => break,
                }
                let mut x = osc(wave, v.phase, dt) as f32;
                v.phase += dt;
                if v.phase >= 1.0 {
                    v.phase -= 1.0;
                }
                if rich {
                    let dt2 = (dt * ratio2).min(0.5);
                    x += osc(wave, v.phase2, dt2) as f32 * osc2;
                    v.phase2 = (v.phase2 + dt2).fract();
                    x += (v.sub * std::f64::consts::TAU).sin() as f32 * sub;
                    v.sub = (v.sub + dt * 0.5).fract();
                    rng ^= rng << 13;
                    rng ^= rng >> 17;
                    rng ^= rng << 5;
                    x += (rng as i32 as f32 / i32::MAX as f32) * noise * 0.7;
                    x *= mix;
                }
                // TPT state-variable low-pass
                let (a1, a2, a3) = coef;
                let v3 = x - v.ic2;
                let v1 = a1 * v.ic1 + a2 * v3;
                let v2 = v.ic2 + a2 * v.ic1 + a3 * v3;
                v.ic1 = 2.0 * v1 - v.ic1;
                v.ic2 = 2.0 * v2 - v.ic2;
                gain += (target - gain) * glide;
                *out += v2 * v.env * v.vel * gain;
            }
        }
        self.noise = rng;
        self.lfo = (self.lfo + lfo_step * n as f64).fract();
        // the gain glide is shared: advance it by the block even with no voice
        let mut gain = self.gain;
        for _ in 0..n {
            gain += (target - gain) * glide;
        }
        self.gain = gain;
        self.effects(&buf[..n], l, r, glide);
    }

    /// Drive and chorus. Both at zero (and settled there) leave the sound alone.
    fn effects(&mut self, x: &[f32], l: &mut [f32], r: &mut [f32], k: f32) {
        let (drive, chorus) = (self.p(id::DRIVE) as f32, self.p(id::CHORUS) as f32);
        let driven = drive > 0.0 || self.drive > 1e-4;
        let wide = chorus > 0.0 || self.chorus.wet > 1e-4;
        if !driven {
            self.drive = 0.0;
        }
        if !wide && self.chorus.wet > 0.0 {
            // off: what it still holds must not sound when it is turned on again
            self.chorus.clear();
        }
        for ((&x, l), r) in x.iter().zip(l).zip(r) {
            let mut x = x;
            if driven {
                self.drive += (drive - self.drive) * k;
                // up to 24 dB into a soft curve, most of it taken back after
                let g = 1.0 + 15.0 * self.drive * self.drive + 2.0 * self.drive;
                x += ((x * g).tanh() / g.powf(0.65) - x) * (self.drive * 8.0).min(1.0);
            }
            let (a, b) = if wide { self.chorus.tick(x, chorus, k, self.sr) } else { (x, x) };
            *l += a;
            *r += b;
        }
    }

    /// The parameters as bytes: what the plugin's state stream holds.
    pub fn save(&self) -> Vec<u8> {
        save_params(&self.params)
    }
}

/// Frames mixed at once (a multiple of [`CTL`]).
const BLOCK: usize = 64;

const MAGIC: &[u8; 4] = b"WDSY";

/// `WDSY`, a version (2; 1 had eleven values), the count, then each normalized value as
/// little-endian f64.
pub fn save_params(params: &[f64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + params.len() * 8);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(params.len() as u32).to_le_bytes());
    for v in params {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Reads [`save_params`]' bytes into `params`. A parameter the bytes do not have (a project from
/// before it existed) gets its default; `false`, touching nothing, for bytes that are not such a
/// state.
pub fn load_params(bytes: &[u8], params: &mut [f64]) -> bool {
    if bytes.len() < 12 || &bytes[..4] != MAGIC {
        return false;
    }
    let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let mut saved = bytes[12..].as_chunks::<8>().0.iter().take(count).map(|raw| f64::from_le_bytes(*raw));
    for (slot, p) in params.iter_mut().zip(&PARAMS) {
        *slot = saved.next().filter(|v| v.is_finite()).unwrap_or(p.def).clamp(0.0, 1.0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Synth, frames: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0f32; frames], vec![0f32; frames]);
        s.render(&mut l, &mut r);
        l
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Fundamental by autocorrelation (`lo`..`hi` Hz).
    fn pitch(x: &[f32], sr: f64, lo: f64, hi: f64) -> f64 {
        let (min, max) = ((sr / hi) as usize, (sr / lo) as usize);
        let best = (min..max)
            .max_by(|a, b| {
                let c = |lag: usize| x.iter().zip(&x[lag..]).map(|(p, q)| p * q).sum::<f32>();
                c(*a).total_cmp(&c(*b))
            })
            .unwrap();
        sr / best as f64
    }

    #[test]
    fn a_held_note_sounds_at_its_pitch_and_ends_after_its_release() {
        for wave in [0.0, 0.5, 1.0] {
            let mut s = Synth::new(48_000.0);
            s.set_param(id::WAVE, wave);
            assert_eq!(rms(&run(&mut s, 4800)), 0.0, "silent before a note");
            s.note_on(69, 1.0, 1);
            let held = run(&mut s, 9600);
            let f = pitch(&held[4800..], 48_000.0, 200.0, 1000.0);
            assert!((f - 440.0).abs() < 3.0, "A4 plays at {f} Hz ({})", WAVE_NAMES[plain(id::WAVE, wave) as usize]);
            assert!(rms(&held) > 0.01);
            s.note_off(69, 1);
            run(&mut s, 48_000 * 6);
            assert_eq!(s.active(), 0, "the release ends the voice");
            assert!(rms(&run(&mut s, 4800)) < 1e-6);
        }
    }

    #[test]
    fn overlapping_notes_of_one_key_end_by_id_and_the_pedal_holds_them() {
        let mut s = Synth::new(48_000.0);
        s.note_on(60, 1.0, 1);
        s.note_on(60, 1.0, 2);
        s.note_off(60, 1);
        run(&mut s, 48_000 * 6);
        assert_eq!(s.active(), 1, "note 2 still holds");
        s.set_param(id::PEDAL, 1.0);
        s.note_off(60, 2);
        run(&mut s, 48_000 * 6);
        assert_eq!(s.active(), 1, "the pedal holds it");
        s.set_param(id::PEDAL, 0.0);
        run(&mut s, 48_000 * 6);
        assert_eq!(s.active(), 0);
    }

    #[test]
    fn bend_and_wheel_move_pitch_and_brightness() {
        let mut s = Synth::new(48_000.0);
        s.note_on(57, 1.0, 1);
        run(&mut s, 4800);
        s.set_param(id::BEND, 1.0);
        let up = run(&mut s, 9600);
        let f = pitch(&up[2400..], 48_000.0, 150.0, 600.0);
        assert!((f - 246.9).abs() < 3.0, "two semitones up from A3: {f}");
        s.set_param(id::BEND, 0.5);
        s.set_param(id::CUTOFF, 0.3);
        let dark = run(&mut s, 9600);
        s.set_param(id::MOD_WHEEL, 1.0);
        let bright = run(&mut s, 9600);
        let edge = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        assert!(edge(&bright[4800..]) > edge(&dark[4800..]) * 2.0, "the wheel opens the filter");
    }

    #[test]
    fn more_notes_than_voices_steal_the_oldest_and_stay_finite() {
        let mut s = Synth::new(44_100.0);
        s.set_param(id::RESONANCE, 1.0);
        for k in 0..40 {
            s.note_on(30 + k, 1.0, k as i32);
        }
        assert_eq!(s.active(), VOICES);
        let x = run(&mut s, 44_100);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 8.0));
    }

    #[test]
    fn the_state_round_trips_and_garbage_is_refused() {
        let mut s = Synth::new(48_000.0);
        s.set_param(id::CUTOFF, 0.25);
        s.set_param(id::WAVE, 1.0);
        let bytes = s.save();
        let mut back = [0.0; PARAMS.len()];
        assert!(load_params(&bytes, &mut back));
        assert_eq!(&back, s.params());
        assert!(!load_params(b"nope", &mut back));
        assert_eq!(display(id::CUTOFF, 0.25), format!("{:.0} Hz", 20.0 * 1000f64.powf(0.25)));
        assert_eq!(display(id::WAVE, 1.0), "Triangle");
        assert_eq!(display(id::VOLUME, PARAMS[id::VOLUME as usize].def), "-6.0 dB");
        assert_eq!(display(id::ATTACK, PARAMS[id::ATTACK as usize].def), "5 ms");
    }

    /// The Synkopa Demo Synth's voice, as projects from before Amber heard it.
    fn first_version(params: &[f64], key: u8, vel: f32, held: usize, frames: usize, sr: f64) -> Vec<f32> {
        let p = |id: u32| plain(id, params[id as usize]);
        let attack = (1.0 / (p(id::ATTACK) * 0.001 * sr).max(1.0)) as f32;
        let dec = (-6.9 / (p(id::DECAY) * 0.001 * sr).max(1.0)).exp() as f32;
        let rel = (-6.9 / (p(id::RELEASE) * 0.001 * sr).max(1.0)).exp() as f32;
        let sustain = p(id::SUSTAIN) as f32;
        let cutoff = (p(id::CUTOFF) * 2f64.powf(3.0 * p(id::MOD_WHEEL))).min(sr * 0.45);
        let g = (std::f64::consts::PI * cutoff / sr).tan() as f32;
        let k = (2.0 - 1.9 * p(id::RESONANCE)) as f32;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * (g * a1));
        let target = 10f32.powf(p(id::VOLUME) as f32 / 20.0) * 0.25;
        let glide = (1.0 - (-1.0 / (0.01 * sr)).exp()) as f32;
        let dt = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0) * 2f64.powf(p(id::BEND) / 12.0) / sr;
        let (mut env, mut falling, mut t, mut ic1, mut ic2, mut gain) = (0f32, false, 0f64, 0f32, 0f32, 0f32);
        (0..frames)
            .map(|i| {
                if i >= held {
                    env *= rel;
                    if env < 1e-4 {
                        return 0.0;
                    }
                } else if falling {
                    env = sustain + (env - sustain) * dec;
                } else {
                    env += attack;
                    if env >= 1.0 {
                        (env, falling) = (1.0, true);
                    }
                }
                let half = (t + 0.5) % 1.0;
                let x = match p(id::WAVE) as u8 {
                    0 => 2.0 * t - 1.0 - blep(t, dt),
                    1 => (if t < 0.5 { 1.0 } else { -1.0 }) + blep(t, dt) - blep(half, dt),
                    _ => 1.0 - 4.0 * (t - 0.5).abs(),
                } as f32;
                t += dt;
                if t >= 1.0 {
                    t -= 1.0;
                }
                let v3 = x - ic2;
                let v1 = a1 * ic1 + a2 * v3;
                let v2 = ic2 + a2 * ic1 + a3 * v3;
                (ic1, ic2) = (2.0 * v1 - ic1, 2.0 * v2 - ic2);
                gain += (target - gain) * glide;
                v2 * env * vel * gain
            })
            .collect()
    }

    /// A version 1 state: eleven values.
    fn old_state(values: &[f64; 11]) -> Vec<u8> {
        let mut bytes = b"WDSY".to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(11u32.to_le_bytes());
        values.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
        bytes
    }

    #[test]
    fn a_project_from_the_demo_synth_plays_the_same_samples() {
        let first: [f64; 11] = std::array::from_fn(|i| PARAMS[i].def);
        let mut bright = first;
        (bright[id::WAVE as usize], bright[id::CUTOFF as usize], bright[id::RESONANCE as usize]) = (0.5, 0.9, 0.8);
        let mut soft = first;
        (soft[id::WAVE as usize], soft[id::ATTACK as usize], soft[id::MOD_WHEEL as usize]) = (1.0, 0.7, 0.4);
        for (sr, values) in [(48_000.0, first), (44_100.0, bright), (96_000.0, soft)] {
            // loaded over a sound that used everything new
            let mut now = PRESETS[0].values();
            assert!(load_params(&old_state(&values), &mut now));
            assert_eq!(now[..11], values);
            let mut s = Synth::new(sr);
            now.iter().enumerate().for_each(|(i, v)| s.set_param(i as u32, *v));
            s.note_on(52, 0.8, 1);
            // in uneven blocks, as a host may ask
            let mut out = run(&mut s, 1000);
            out.extend(run(&mut s, 23_000));
            s.note_off(52, 1);
            out.extend(run(&mut s, 777));
            out.extend(run(&mut s, 30_000));
            let want = first_version(&values, 52, 0.8, 24_000, out.len(), sr);
            let off = out.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert_eq!(off, 0.0, "at {sr} Hz");
        }
    }

    #[test]
    fn every_preset_plays_in_tune_with_care_for_the_level_and_ends() {
        let mut levels = vec![];
        for (i, p) in PRESETS.iter().enumerate() {
            let values = p.values();
            assert_eq!(preset_of(&values), Some(i), "{} is told apart from the others", p.name);
            let mut s = Synth::new(48_000.0);
            values.iter().enumerate().for_each(|(i, v)| s.set_param(i as u32, *v));
            for k in [48, 55, 60, 64] {
                s.note_on(k, 0.8, i32::from(k));
            }
            let x = run(&mut s, 48_000);
            let peak = x.iter().fold(0f32, |a, b| a.max(b.abs()));
            let loud = 20.0 * x.chunks(4800).map(rms).fold(0f32, f32::max).log10();
            println!("{:14} peak {peak:.2} rms {loud:.1} dB", p.name);
            assert!(peak < 1.0, "{} clips: {peak}", p.name);
            levels.push((loud, p.name));
            for k in [48, 55, 60, 64] {
                s.note_off(k, i32::from(k));
            }
            run(&mut s, 48_000 * 8);
            assert_eq!(s.active(), 0, "{} ends", p.name);
            assert!(rms(&run(&mut s, 4800)) < 1e-4, "{} is silent after", p.name);
        }
        levels.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(levels[levels.len() - 1].0 - levels[0].0 < 12.0, "presets are of one loudness: {levels:?}");
    }

    #[test]
    fn filter_envelope_and_glide_take_the_same_time_however_the_host_cuts_its_blocks() {
        let play = |cut: usize| {
            let mut s = Synth::new(48_000.0);
            for (id, v) in [(id::MONO, 1.0), (id::GLIDE, 200.0), (id::FILTER_ENV, 0.8), (id::FILTER_DECAY, 400.0)] {
                s.set_param(id, norm(id, v));
            }
            s.note_on(45, 1.0, 1);
            run(&mut s, 960);
            s.note_on(57, 1.0, 2);
            for _ in 0..4800 / cut {
                run(&mut s, cut);
            }
            let v = s.voices.iter().find(|v| v.stage != Stage::Off).unwrap();
            (v.pitch, v.fenv)
        };
        let (pitch, fenv) = play(64);
        assert!(pitch > 46.0 && pitch < 56.9 && fenv > 0.05 && fenv < 0.9, "still moving: {pitch} {fenv}");
        for cut in [1, 5, 8, 24, 100] {
            let (p, f) = play(cut);
            assert!((p - pitch).abs() < 1e-6 && (f - fenv).abs() < 1e-6, "{cut}: {p} {f}, whole blocks {pitch} {fenv}");
        }
    }

    #[test]
    fn a_chorus_turned_on_again_does_not_play_what_it_held() {
        let mut s = Synth::new(48_000.0);
        s.set_param(id::CHORUS, 0.8);
        s.set_param(id::RELEASE, norm(id::RELEASE, 5.0));
        s.note_on(57, 1.0, 1);
        run(&mut s, 9600);
        s.set_param(id::CHORUS, 0.0);
        run(&mut s, 9600);
        s.note_off(57, 1);
        run(&mut s, 9600);
        s.set_param(id::CHORUS, 0.8);
        assert!(run(&mut s, 9600).iter().all(|v| *v == 0.0));
    }

    #[test]
    fn mono_glides_to_the_new_key_and_back_to_the_one_still_held() {
        let mut s = Synth::new(48_000.0);
        s.set_param(id::MONO, 1.0);
        s.set_param(id::GLIDE, norm(id::GLIDE, 60.0));
        s.set_param(id::WAVE, 1.0);
        s.note_on(45, 1.0, 1); // 110 Hz
        run(&mut s, 9600);
        s.note_on(57, 1.0, 2); // 220 Hz
        let sliding = run(&mut s, 960);
        assert!(sliding.iter().all(|v| v.abs() < 1.0));
        run(&mut s, 9600);
        assert_eq!(s.active(), 1, "one voice");
        let up = pitch(&run(&mut s, 9600), 48_000.0, 80.0, 400.0);
        assert!((up - 220.0).abs() < 3.0, "{up}");
        s.note_off(57, 2);
        run(&mut s, 9600);
        let back = pitch(&run(&mut s, 9600), 48_000.0, 80.0, 400.0);
        assert!((back - 110.0).abs() < 2.0, "{back}");
        s.note_off(45, 1);
        run(&mut s, 48_000 * 6);
        assert_eq!(s.active(), 0);
    }

    #[test]
    fn the_filter_envelope_opens_then_closes_and_the_chorus_is_wide() {
        let edge = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        let mut s = Synth::new(48_000.0);
        s.set_param(id::CUTOFF, norm(id::CUTOFF, 300.0));
        s.set_param(id::FILTER_ENV, norm(id::FILTER_ENV, 0.7));
        s.set_param(id::FILTER_DECAY, norm(id::FILTER_DECAY, 400.0));
        s.set_param(id::SUSTAIN, 1.0);
        s.note_on(45, 1.0, 1);
        let x = run(&mut s, 24_000);
        let (open, closed) = (edge(&x[480..2400]), edge(&x[19_200..]));
        assert!(open > closed * 2.0, "{open} {closed}");
        let (mut l, mut r) = (vec![0f32; 24_000], vec![0f32; 24_000]);
        s.render(&mut l, &mut r);
        assert!(l == r, "without the chorus both sides are the same");
        s.set_param(id::CHORUS, 1.0);
        s.render(&mut l, &mut r);
        let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
        assert!(rms(&side) > rms(&l) * 0.1);
    }

    #[test]
    fn turning_any_knob_while_a_chord_sounds_neither_clicks_nor_blows_up() {
        let mut s = Synth::new(48_000.0);
        PRESETS[0].values().iter().enumerate().for_each(|(i, v)| s.set_param(i as u32, *v));
        for k in [40, 52, 59] {
            s.note_on(k, 1.0, i32::from(k));
        }
        run(&mut s, 4800);
        for id in 0..N as u32 {
            let was = s.params()[id as usize];
            for v in [0.0, 1.0, 0.5, was] {
                s.set_param(id, v);
                let x = run(&mut s, 960);
                assert!(x.iter().all(|x| x.is_finite() && x.abs() < 4.0), "{} at {v}", PARAMS[id as usize].name);
            }
        }
    }

    #[test]
    fn values_survive_the_way_to_plain_and_back() {
        for p in &PARAMS {
            for i in 0..=48 {
                let v = f64::from(i) / 48.0;
                let back = plain(p.id, norm(p.id, plain(p.id, v)));
                assert!((back - plain(p.id, v)).abs() < 1e-6 * plain(p.id, v).abs().max(1.0), "{} at {v}", p.name);
            }
        }
    }
}
