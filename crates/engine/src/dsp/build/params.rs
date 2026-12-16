//! Build's parameters (order = [`idx`]) and its factory presets.
//!
//! The table uses the catalog's own [`ParamDef`] and [`Preset`] types, so plugging Build into
//! the catalog is one line per list (`FxKind::Build => build::params::PARAMS`).
//!
//! Slots at the end of the block carry what the song decides, the way Bloom gets the song
//! key: [`idx::SONG_DROPS`] (the beats of the Playlist markers named "Drop", + 1, in order, 0 =
//! unused), [`idx::SONG_KEY`] (key root 0..11 + 1, 0 = unknown), [`idx::SONG_DROP`] (the drop to
//! use when there is no Drop marker: the end of the loop range, + 1, 0 = none) and
//! [`idx::SONG_BAR`] (beats per bar, 0 = 4). The engine fills
//! them (`catalog::param_block_for`); they are not user parameters and have no entry in
//! [`PARAMS`]. Build has more parameters than the old 48-slot block held, so it needs
//! `MAX_PARAMS` = 96 (the suite plan's Wave 0 makes the same change).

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
    // Crush
    pub const CRUSH: usize = 38;
    pub const CRUSH_IN: usize = 39;
    pub const CRUSH_CURVE: usize = 40;
    pub const VOICE: usize = 41;
    pub const TILT: usize = 42;
    pub const CRUSH_HIGHS: usize = 43;
    // Pitch
    pub const PITCH: usize = 44;
    pub const PITCH_IN: usize = 45;
    pub const PITCH_CURVE: usize = 46;
    pub const PITCH_MODE: usize = 47;
    pub const KEEP_LOWS: usize = 48;
    // Glue
    pub const GLUE: usize = 49;
    pub const GLUE_TIME: usize = 50;
    // Pump (runs Contour's pump engine once it exists)
    pub const PUMP: usize = 51;
    pub const PUMP_IN: usize = 52;
    pub const PUMP_CURVE: usize = 53;
    pub const PUMP_SHAPE: usize = 54;
    pub const PUMP_PAN: usize = 55;
    pub const PUMP_BAND: usize = 56;
    pub const PUMP_PLACE: usize = 57;
    // Motion (runs Gyre's engines once they exist)
    pub const MOTION: usize = 58;
    pub const MOTION_IN: usize = 59;
    pub const MOTION_CURVE: usize = 60;
    pub const MOTION_TYPE: usize = 61;
    pub const MOTION_SYNC: usize = 62;
    // Stutter (runs Contour's time engine once it exists)
    pub const STUTTER: usize = 63;
    pub const TAPE: usize = 64;
    pub const REVERSE: usize = 65;
    pub const FAKE: usize = 66;
    // In key
    pub const IN_KEY: usize = 67;
    /// Number of user parameters (the length of [`super::PARAMS`]).
    pub const COUNT: usize = 68;
    /// Filled by the engine: the first of [`DROPS_MAX`] slots holding the Drop markers' beats + 1,
    /// in order (0 = unused). Not user parameters.
    pub const SONG_DROPS: usize = 73;
    pub const DROPS_MAX: usize = 20;
    /// Filled by the engine: song key root 0..11 + 1 (0 = unknown). Not a user parameter.
    pub const SONG_KEY: usize = 93;
    /// Filled by the engine: the drop to aim at with no Drop marker (the end of the loop range),
    /// beat + 1 (0 = none known). Not a user parameter.
    pub const SONG_DROP: usize = 94;
    /// Filled by the engine: beats per bar (0 = 4). Not a user parameter.
    pub const SONG_BAR: usize = 95;
    // the song slots sit after the controls and fit in a parameter block
    const _: () = assert!(
        COUNT <= SONG_DROPS
            && SONG_DROPS + DROPS_MAX <= SONG_KEY
            && SONG_KEY < SONG_DROP
            && SONG_DROP < SONG_BAR
            && SONG_BAR < crate::processor::MAX_PARAMS
    );
}

pub const MODES: [&str; 4] = ["Bars", "Hand", "Wash", "Trigger"];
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
pub const VOICES: [&str; 4] = ["Warm", "Hard", "Tube", "Fold"];
pub const PITCH_MODES: [&str; 2] = ["Glide", "Step"];
pub const PUMP_SHAPES: [&str; 3] = ["Smooth pump", "Hard gate", "Tremolo"];
pub const PUMP_BANDS: [&str; 2] = ["Whole sound", "Highs only"];
pub const PUMP_PLACES: [&str; 2] = ["Before Space", "After Space"];
pub const MOTION_TYPES: [&str; 3] = ["Phaser", "Flanger", "Chorus"];
pub const STUTTERS: [&str; 4] = ["Off", "Last bar", "Last 2 bars", "Last 4 bars"];
/// Bars of stutter per [`STUTTERS`] entry.
pub const STUTTER_BARS: [f64; 4] = [0.0, 1.0, 2.0, 4.0];
pub const TAPES: [&str; 3] = ["Off", "1/4 beat", "1/2 beat"];
/// Beats of tape stop per [`TAPES`] entry.
pub const TAPE_BEATS: [f64; 3] = [0.0, 0.25, 0.5];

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
    // Crush
    p("crush", "Crush", 0.0, 100.0, 0.0, "%", false),
    p("crush_in", "Crush entry", 0.0, 90.0, 0.0, "%", false),
    choice("crush_curve", "Crush curve", 0.0, &MOD_CURVES),
    choice("voice", "Drive voicing", 0.0, &VOICES),
    p("tilt", "Tone tilt", -100.0, 100.0, 0.0, "%", false),
    choice("crush_highs", "Crush only the highs", 0.0, &OFF_ON),
    // Pitch
    p("pitch", "Pitch", 0.0, 100.0, 0.0, "%", false),
    p("pitch_in", "Pitch entry", 0.0, 90.0, 0.0, "%", false),
    choice("pitch_curve", "Pitch curve", 0.0, &MOD_CURVES),
    choice("pitch_mode", "Pitch mode", 0.0, &PITCH_MODES),
    choice("keep_lows", "Keep lows", 1.0, &OFF_ON),
    // Glue
    p("glue", "Glue", 0.0, 100.0, 0.0, "%", false),
    p("glue_time", "Glue time", 25.0, 400.0, 100.0, "%", true),
    // Pump
    p("pump", "Pump", 0.0, 100.0, 0.0, "%", false),
    p("pump_in", "Pump entry", 0.0, 90.0, 0.0, "%", false),
    choice("pump_curve", "Pump curve", 0.0, &MOD_CURVES),
    choice("pump_shape", "Pump shape", 0.0, &PUMP_SHAPES),
    p("pump_pan", "Pan amount", 0.0, 100.0, 0.0, "%", false),
    choice("pump_band", "Pump bands", 0.0, &PUMP_BANDS),
    choice("pump_place", "Pump place", 0.0, &PUMP_PLACES),
    // Motion
    p("motion", "Motion", 0.0, 100.0, 0.0, "%", false),
    p("motion_in", "Motion entry", 0.0, 90.0, 0.0, "%", false),
    choice("motion_curve", "Motion curve", 0.0, &MOD_CURVES),
    choice("motion_type", "Motion type", 0.0, &MOTION_TYPES),
    choice("motion_sync", "Sync rate", 0.0, &OFF_ON),
    // Stutter
    choice("stutter", "Stutter", 0.0, &STUTTERS),
    choice("tape", "Tape stop", 0.0, &TAPES),
    choice("reverse", "Reverse slices", 0.0, &OFF_ON),
    choice("fake", "Half-time fake drop", 0.0, &OFF_ON),
    // In key
    choice("in_key", "In key", 1.0, &OFF_ON),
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
        "crush" => "Drives and crunches the sound harder as the build rises: more drive, fewer samples, fewer bits.",
        "voice" => "The drive's character: warm and round, hard and edgy, tube-like, or folded and metallic.",
        "tilt" => "Brightens (up) or darkens (down) what goes into the drive.",
        "crush_highs" => "Crushes only above the low end, so the kick and bass stay clean.",
        "pitch" => "Raises the pitch of the whole sound as the build rises, up to an octave.",
        "pitch_mode" => "Glide rises smoothly; Step jumps up one semitone for the last bar.",
        "keep_lows" => "Leaves everything under 200 Hz at its own pitch so the kick stays put.",
        "glue" => "Squeezes the sound from both sides in three bands, so it gets denser and more intense.",
        "glue_time" => "How fast the squeeze reacts. Lower is tighter, higher is smoother.",
        "pump" => "Pumps the volume in time with the beat, faster as the build rises.",
        "pump_shape" => "A smooth sidechain-style pump, a hard on-off gate, or a soft tremolo.",
        "pump_pan" => "Also swings the sound left and right, speeding up with the pump.",
        "pump_band" => "Pump everything, or only the highs so the low end stays steady.",
        "pump_place" => "Before Space pumps the dry sound; after Space the reverb wash pumps too.",
        "motion" => "Adds a swirling phaser, flanger or chorus that speeds up as the build rises.",
        "motion_type" => "Phaser sweeps, flanger whooshes like a jet, chorus thickens.",
        "motion_sync" => "Locks the swirl's speed to the tempo.",
        "stutter" => "Chops the end of the build into repeats that get shorter and shorter.",
        "tape" => "Slows the sound to a stop just before the drop, like a tape machine.",
        "reverse" => "Plays some of the stutter repeats backwards.",
        "fake" => "Plays one bar at half speed before the real drop, to fake out the crowd.",
        "in_key" => "Tunes the riser so it lands on the song's key at the drop. Off keeps it tense and off-key.",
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
/// Pump, Motion and Stutter run on the suite's shared engines (Contour and Gyre); until those
/// exist their presets play without that module: Pump Wash, Swirl, Alien Swell, Crush Ramp,
/// Tape Drop and Fake Out.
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
            &[
                ("sweep", 0.0),
                ("space", 100.0),
                ("space_in", 0.0),
                ("wash", 1.0),
                ("air", 40.0),
                ("width", 70.0),
                ("motion", 30.0),
                ("gap", 0.0),
            ],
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
                ("pitch", 30.0),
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
                ("glue", 40.0),
                ("hit", 1.0),
                ("headroom", 5.0),
            ],
        ),
        pr(
            "Pump Wash",
            &[
                ("pump", 80.0),
                ("pump_place", 1.0),
                ("space", 70.0),
                ("space_in", 0.0),
                ("wash", 1.0),
                ("sweep", 55.0),
                ("air", 30.0),
                ("width", 0.0),
                ("gap", 0.0),
                ("tails", 1.0),
                ("hit", 3.0),
            ],
        ),
        pr(
            "Crush Ramp",
            &[
                ("crush", 85.0),
                ("crush_highs", 1.0),
                ("sweep", 50.0),
                ("pitch", 40.0),
                ("pitch_in", 50.0),
                ("stutter", 1.0),
                ("space", 0.0),
                ("air", 0.0),
                ("width", 0.0),
                ("gap", 0.0),
                ("hit", 2.0),
            ],
        ),
        pr(
            "Tape Drop",
            &[
                ("length", 2.0),
                ("stutter", 2.0),
                ("tape", 2.0),
                ("sweep", 40.0),
                ("space", 30.0),
                ("space_in", 0.0),
                ("air", 0.0),
                ("width", 0.0),
                ("tails", 1.0),
            ],
        ),
        pr(
            "Swirl",
            &[
                ("sweep", 60.0),
                ("motion", 70.0),
                ("pump", 50.0),
                ("pump_in", 70.0),
                ("pump_shape", 2.0),
                ("pump_pan", 100.0),
                ("space", 50.0),
                ("space_in", 0.0),
                ("air", 0.0),
                ("width", 0.0),
                ("gap", 0.0),
            ],
        ),
        pr(
            "Semitone Lift",
            &[
                ("roll", 70.0),
                ("roll_curve", 2.0),
                ("pitch", 100.0),
                ("pitch_mode", 1.0),
                ("sweep", 50.0),
                ("air", 40.0),
                ("tone", 0.0),
                ("tone_lvl", 100.0),
                ("space", 0.0),
                ("width", 0.0),
                ("gap", 0.0),
                ("hit", 1.0),
                ("headroom", 5.0),
            ],
        ),
        pr("Fake Out", &[("fake", 1.0), ("gap", 0.0), ("hit", 1.0)]),
        pr(
            "Downlifter",
            &[
                ("length", 2.0),
                ("dir", 1.0),
                ("sweep", 70.0),
                ("space", 50.0),
                ("space_in", 0.0),
                ("air", 50.0),
                ("peak", 0.0),
                ("width", 0.0),
                ("gap", 0.0),
                ("hit", 4.0),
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
