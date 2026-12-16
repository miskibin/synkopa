//! Build's parameters (order = [`idx`]) and its factory presets.
//!
//! The table uses the catalog's own [`ParamDef`] and [`Preset`] types, so plugging Build into
//! the catalog is one line per list (`FxKind::Build => build::params::PARAMS`).
//!
//! Two slots after the parameters carry what the song decides, the way Bloom gets the song key:
//! [`idx::SONG_DROP`] (the beat of the drop + 1, 0 = no drop known) and [`idx::SONG_BAR`] (beats
//! per bar, 0 = 4). The engine fills them (`catalog::param_block_in`); they are not user
//! parameters and have no entry in [`PARAMS`].

use std::collections::BTreeMap;

use crate::catalog::{ParamDef, Preset};

pub mod idx {
    // the build itself
    pub const BUILD: usize = 0;
    pub const MODE: usize = 1;
    pub const LENGTH: usize = 2;
    pub const CURVE: usize = 3;
    pub const DIR: usize = 4;
    pub const GAP: usize = 5;
    pub const TAILS: usize = 6;
    pub const HIT: usize = 7;
    pub const HEADROOM: usize = 8;
    // Sweep
    pub const SWEEP: usize = 9;
    pub const SWEEP_IN: usize = 10;
    pub const SWEEP_CURVE: usize = 11;
    pub const DIP: usize = 12;
    pub const LOWCUT: usize = 13;
    // Space
    pub const SPACE: usize = 14;
    pub const SPACE_IN: usize = 15;
    pub const SPACE_CURVE: usize = 16;
    pub const ECHO: usize = 17;
    pub const WASH: usize = 18;
    pub const SDUCK: usize = 19;
    // Air
    pub const AIR: usize = 20;
    pub const AIR_IN: usize = 21;
    pub const AIR_CURVE: usize = 22;
    pub const COLOR: usize = 23;
    pub const PEAK: usize = 24;
    pub const TONE: usize = 25;
    pub const TONE_LVL: usize = 26;
    // Roll
    pub const ROLL: usize = 27;
    pub const ROLL_IN: usize = 28;
    pub const ROLL_CURVE: usize = 29;
    pub const RHIT: usize = 30;
    pub const STEPS: usize = 31;
    pub const FILL: usize = 32;
    pub const SWING: usize = 33;
    // Width
    pub const WIDTH: usize = 34;
    pub const WIDTH_IN: usize = 35;
    pub const WIDTH_CURVE: usize = 36;
    pub const MONO_HZ: usize = 37;
    /// Number of user parameters (the length of [`super::PARAMS`]).
    pub const COUNT: usize = 38;
    /// Filled by the engine: beat of the drop + 1 (0 = none known). Not a user parameter.
    pub const SONG_DROP: usize = 46;
    /// Filled by the engine: beats per bar (0 = 4). Not a user parameter.
    pub const SONG_BAR: usize = 47;
}

pub const MODES: [&str; 3] = ["Bars", "Hand", "Wash"];
pub const LENGTHS: [&str; 6] = ["1 bar", "2 bars", "4 bars", "8 bars", "16 bars", "32 bars"];
/// Bars per [`LENGTHS`] entry.
pub const LENGTH_BARS: [f64; 6] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
pub const CURVES: [&str; 4] = ["Linear", "Rise", "S", "Late"];
/// A module's own curve: "Build" follows the global one.
pub const MOD_CURVES: [&str; 5] = ["Build", "Linear", "Rise", "S", "Late"];
pub const DIRS: [&str; 2] = ["Up", "Down"];
pub const GAPS: [&str; 4] = ["Off", "1/4 bar", "1/2 bar", "1 bar"];
/// Bars of silence per [`GAPS`] entry.
pub const GAP_BARS: [f64; 4] = [0.0, 0.25, 0.5, 1.0];
pub const TAILS: [&str; 2] = ["Cut", "Keep"];
pub const HITS: [&str; 5] = ["None", "Impact", "Sub drop", "Reverse kick", "Downlifter"];
pub const ECHOES: [&str; 4] = ["1/4", "Dotted 1/8", "1/8", "1/16"];
/// Delay time in beats per [`ECHOES`] entry.
pub const ECHO_BEATS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];
pub const COLORS: [&str; 2] = ["White", "Pink"];
pub const TONES: [&str; 3] = ["Saw", "Supersaw", "Shepard"];
pub const ROLL_HITS: [&str; 4] = ["909 snare", "Clap", "Noise tick", "Rim"];
pub const STEP_PLANS: [&str; 3] = ["Late", "Even", "Early"];
pub const OFF_ON: [&str; 2] = ["Off", "On"];

const fn p(id: &'static str, label: &'static str, min: f64, max: f64, def: f64, unit: &'static str, log: bool) -> ParamDef {
    ParamDef { id, label, min, max, def, unit, log, options: None }
}

const fn choice(id: &'static str, label: &'static str, def: f64, options: &'static [&'static str]) -> ParamDef {
    ParamDef { id, label, min: 0.0, max: (options.len() - 1) as f64, def, unit: "", log: false, options: Some(options) }
}

/// Every user parameter, in [`idx`] order. The defaults are the Classic Lift preset, so a new
/// Build opens ready to use.
pub const PARAMS: &[ParamDef] = &[
    p("build", "BUILD", 0.0, 100.0, 0.0, "%", false),
    choice("mode", "Mode", 0.0, &MODES),
    choice("length", "Length", 3.0, &LENGTHS),
    choice("curve", "Curve", 1.0, &CURVES),
    choice("dir", "Direction", 0.0, &DIRS),
    choice("gap", "Gap", 2.0, &GAPS),
    choice("tails", "Tails", 0.0, &TAILS),
    choice("hit", "Hit", 0.0, &HITS),
    p("headroom", "Headroom", 0.0, 6.0, 3.0, "dB", false),
    // Sweep
    p("sweep", "Sweep", 0.0, 100.0, 70.0, "%", false),
    p("sweep_in", "Sweep entry", 0.0, 90.0, 0.0, "%", false),
    choice("sweep_curve", "Sweep curve", 0.0, &MOD_CURVES),
    choice("dip", "Dip", 0.0, &OFF_ON),
    p("lowcut", "Low cut", 60.0, 400.0, 120.0, "Hz", true),
    // Space
    p("space", "Space", 0.0, 100.0, 60.0, "%", false),
    p("space_in", "Space entry", 0.0, 90.0, 25.0, "%", false),
    choice("space_curve", "Space curve", 0.0, &MOD_CURVES),
    choice("echo", "Echo time", 1.0, &ECHOES),
    choice("wash", "Wash", 0.0, &OFF_ON),
    p("sduck", "Ducking", 0.0, 12.0, 0.0, "dB", false),
    // Air
    p("air", "Air", 0.0, 100.0, 50.0, "%", false),
    p("air_in", "Air entry", 0.0, 90.0, 0.0, "%", false),
    choice("air_curve", "Air curve", 0.0, &MOD_CURVES),
    choice("color", "Noise colour", 0.0, &COLORS),
    p("peak", "Noise peak early", 0.0, 50.0, 25.0, "%", false),
    choice("tone", "Tone", 1.0, &TONES),
    p("tone_lvl", "Tone level", 0.0, 100.0, 0.0, "%", false),
    // Roll
    p("roll", "Roll", 0.0, 100.0, 0.0, "%", false),
    p("roll_in", "Roll entry", 0.0, 90.0, 0.0, "%", false),
    choice("roll_curve", "Roll curve", 0.0, &MOD_CURVES),
    choice("rhit", "Roll hit", 0.0, &ROLL_HITS),
    choice("steps", "Steps", 0.0, &STEP_PLANS),
    p("fill", "Fill", 0.0, 100.0, 0.0, "%", false),
    p("swing", "Swing", 0.0, 50.0, 0.0, "%", false),
    // Width
    p("width", "Width", 0.0, 100.0, 60.0, "%", false),
    p("width_in", "Width entry", 0.0, 90.0, 0.0, "%", false),
    choice("width_curve", "Width curve", 0.0, &MOD_CURVES),
    p("mono_hz", "Mono below", 80.0, 250.0, 150.0, "Hz", true),
];

/// One line per control, shown on hover (the design's plain-language help).
pub fn help(id: &str) -> &'static str {
    match id {
        "build" => "How far the build has gone. In Hand mode you move it; in Bars mode it rises by itself.",
        "mode" => "Bars: the build runs by itself over Length bars and ends at your Drop marker. Hand: you ride BUILD. Wash: one-knob wash-out (filter, space and width only).",
        "length" => "How many bars the build lasts, ending at the drop. 8 is the usual choice.",
        "curve" => "How the build rises: steady, slow then fast (Rise), smooth, or holding back until the end (Late).",
        "dir" => "Up builds into a drop. Down starts full and falls away, to lead into a breakdown.",
        "gap" => "A moment of near-silence just before the drop. Reverb and echo keep ringing through it.",
        "tails" => "Cut: the drop hits completely dry. Keep: the reverb and echo ring on for one bar.",
        "hit" => "A sound that marks the drop: a boom, a falling sub, a reversed kick into the first beat, or a falling sweep.",
        "headroom" => "Turns the build down a little as it rises, so the drop always sounds bigger.",
        "sweep" => "Cuts the low end as the build rises, so the kick and bass hit harder at the drop.",
        "dip" => "Darkens the sound first, then thins it out in the last bar, the tech house way.",
        "lowcut" => "Where the early low cut sits; everything below it is cleared out first.",
        "space" => "Grows reverb and echo as the build rises, washing the sound out.",
        "echo" => "How far apart the echoes are, locked to the tempo.",
        "wash" => "Lets the reverb take over completely at the top of the build.",
        "sduck" => "Keeps the reverb and echo out of the way while the sound plays, so hits stay clear.",
        "air" => "Adds a rising noise sweep (and a riser tone, if Tone level is up) on top of the build.",
        "color" => "White noise is bright and hissy, pink is softer.",
        "peak" => "Lets the noise reach its top a little before the drop while the rest keeps climbing.",
        "tone" => "The riser's sound: one saw, a thick detuned stack, or an endless Shepard climb.",
        "tone_lvl" => "How loud the rising tone is next to the noise. 0 means noise only.",
        "roll" => "A snare roll that speeds up toward the drop, getting louder, higher and longer.",
        "rhit" => "The sound the roll plays.",
        "steps" => "When the roll doubles its speed: late in the build, evenly, or early.",
        "fill" => "Adds extra random hits in the last bar.",
        "swing" => "Pushes every second hit a little late, for a looser feel.",
        "width" => "Spreads the sound wider as the build rises. The low end stays in the middle.",
        "mono_hz" => "Below this, the sound stays mono so the low end stays solid.",
        s if s.ends_with("_in") => "When this part starts moving, as a share of the build. Later entries stagger the layers.",
        s if s.ends_with("_curve") => "This part's own rise shape; Build follows the main Curve.",
        _ => "",
    }
}

fn pr(name: &'static str, kv: &[(&'static str, f64)]) -> Preset {
    Preset { name, params: kv.iter().copied().collect::<BTreeMap<_, _>>(), bands: None }
}

/// Factory presets: overrides on top of [`PARAMS`] defaults (which are Classic Lift). Each
/// override turns off the default modules it does not use, so every preset is complete.
///
/// Stage 1 builds Sweep, Space, Air, Roll and Width. Three presets name a module of a later
/// stage; until it exists they play without it: Alien Swell (Motion 30 %), Snare Climb (Pitch
/// Glide 30 %), Endless Climb (Glue 40 %).
pub fn presets() -> Vec<Preset> {
    vec![
        pr("Classic Lift", &[]),
        pr(
            "Dark Dip",
            &[
                ("length", 2.0),
                ("sweep", 80.0),
                ("dip", 1.0),
                ("space", 40.0),
                ("space_in", 0.0),
                ("air", 35.0),
                ("air_in", 60.0),
                ("peak", 0.0),
                ("width", 0.0),
                ("gap", 1.0),
            ],
        ),
        pr(
            "Alien Swell",
            &[("sweep", 0.0), ("space", 100.0), ("space_in", 0.0), ("wash", 1.0), ("air", 40.0), ("width", 70.0), ("gap", 0.0)],
        ),
        pr(
            "Deep Breath",
            &[("sweep", 35.0), ("space", 35.0), ("space_in", 0.0), ("air", 0.0), ("width", 40.0), ("gap", 0.0), ("tails", 1.0)],
        ),
        pr(
            "Gap and Tail",
            &[
                ("sweep", 50.0),
                ("space", 50.0),
                ("space_in", 0.0),
                ("air", 40.0),
                ("width", 0.0),
                ("gap", 3.0),
                ("tails", 1.0),
                ("hit", 3.0),
            ],
        ),
        pr(
            "Snare Climb",
            &[
                ("roll", 85.0),
                ("rhit", 0.0),
                ("sweep", 50.0),
                ("sweep_in", 50.0),
                ("space", 45.0),
                ("space_in", 0.0),
                ("air", 0.0),
                ("width", 0.0),
                ("gap", 1.0),
                ("hit", 1.0),
            ],
        ),
        pr(
            "Endless Climb",
            &[
                ("length", 4.0),
                ("sweep", 0.0),
                ("air", 80.0),
                ("tone", 2.0),
                ("tone_lvl", 100.0),
                ("peak", 0.0),
                ("roll", 60.0),
                ("roll_in", 50.0),
                ("width", 80.0),
                ("space", 50.0),
                ("space_in", 0.0),
                ("gap", 0.0),
                ("hit", 1.0),
                ("headroom", 5.0),
            ],
        ),
        // Wash mode flavours: BUILD is the WASH knob; Air, Roll and the hit stay out
        pr("Wash Easy", &[("mode", 2.0), ("sweep", 70.0), ("space", 65.0), ("space_in", 15.0), ("width", 50.0)]),
        pr("Wash Dark", &[("mode", 2.0), ("sweep", 70.0), ("dip", 1.0), ("space", 50.0), ("width", 30.0)]),
        pr("Wash Wide", &[("mode", 2.0), ("sweep", 55.0), ("space", 55.0), ("width", 90.0), ("mono_hz", 150.0)]),
        pr("Wash Long", &[("mode", 2.0), ("sweep", 60.0), ("space", 100.0), ("wash", 1.0), ("space_in", 30.0), ("width", 60.0)]),
        pr("Wash Club Safe", &[("mode", 2.0), ("sweep", 45.0), ("space", 40.0), ("width", 40.0)]),
    ]
}

/// The values of a preset as a full parameter set (defaults, then the preset's overrides).
pub fn preset_values(preset: &Preset) -> [f32; crate::processor::MAX_PARAMS] {
    let mut v = defaults();
    for (i, d) in PARAMS.iter().enumerate() {
        if let Some(x) = preset.params.get(d.id) {
            v[i] = x.clamp(d.min, d.max) as f32;
        }
    }
    v
}

/// The default parameter values (Classic Lift), with the song slots empty.
pub fn defaults() -> [f32; crate::processor::MAX_PARAMS] {
    let mut v = [0.0; crate::processor::MAX_PARAMS];
    for (i, d) in PARAMS.iter().enumerate() {
        v[i] = d.def as f32;
    }
    v
}
