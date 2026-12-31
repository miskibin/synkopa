//! The guitar's knobs (one table for the project, the automation, MIDI and the panel) and its
//! factory presets. `ui/src/lib/guitar.ts` mirrors both; `guitarParity.test.ts` compares them.

use super::Params;
pub use crate::knobs::Knob;
use crate::knobs::{knobs, Preset};

knobs! {
    /// A Synkopa Guitar channel's settings (percent, except `strum` in ms and `tune` in cents).
    GuitarState "guitar";
    /// What plucks: the flesh of the finger .. a long nail.
    nail: 0.0, 100.0, 50.0, false, true;
    /// Where it plucks: at the bridge .. over the fretboard.
    pluck: 0.0, 100.0, 60.0, false, true;
    /// How much the strength of a stroke changes the level.
    dynamics: 0.0, 150.0, 100.0, false, true;
    /// Time from the first to the last string of a strummed chord.
    strum: 0.0, 120.0, 30.0, false, true;
    /// The palm on the strings at the bridge.
    mute: 0.0, 100.0, 0.0, false, true;
    /// Vibrato of the left hand on held notes (the modulation wheel adds to it).
    vibrato: 0.0, 150.0, 100.0, false, true;
    /// How far notes ring past their end.
    hold: 0.0, 100.0, 60.0, false, true;
    /// Fingertips, nails and changes of position.
    fingers: 0.0, 200.0, 100.0, false, true;
    /// Length of the ring.
    sustain: 25.0, 400.0, 100.0, true, true;
    /// How strongly the other strings answer.
    resonance: 0.0, 200.0, 100.0, false, true;
    /// Cents.
    tune: -100.0, 100.0, 0.0, false, true;
    width: 0.0, 150.0, 100.0, false, true;
    /// Level of the room.
    space: 0.0, 100.0, 40.0, false, true;
    /// Its size.
    room: 0.0, 100.0, 50.0, false, true;
}

pub fn index_of(id: &str) -> Option<usize> {
    KNOBS.iter().position(|k| k.id == id)
}

/// What the knobs mean to the instrument.
pub fn resolve(v: &[f32; N]) -> Params {
    let [nail, pluck, dynamics, strum, mute, vibrato, hold, fingers, sustain, resonance, tune, width, space, room] = v.map(|x| x / 100.0);
    Params {
        attack: 0.57 * nail,
        position: (pluck + 0.035).min(1.0),
        dynamics,
        sustain,
        let_ring: hold,
        resonance,
        noise: 0.98 * fingers,
        strum: strum * 100.0,
        mute,
        vibrato: 0.9 * vibrato,
        width,
        space: 0.97 * space,
        room: (1.04 * room).min(1.0),
        tune,
    }
}

/// Factory presets: what each changes against the defaults.
pub const PRESETS: &[Preset] = &[
    ("Classical Guitar", &[]),
    ("Fingertips", &[("nail", 12.0), ("pluck", 75.0), ("fingers", 120.0), ("space", 32.0), ("room", 35.0)]),
    ("Bright Nails", &[("nail", 85.0), ("pluck", 40.0), ("space", 36.0)]),
    ("By the Bridge", &[("nail", 70.0), ("pluck", 10.0), ("sustain", 90.0), ("space", 30.0)]),
    ("Over the Fretboard", &[("nail", 30.0), ("pluck", 96.0), ("sustain", 115.0)]),
    ("Close Microphones", &[("fingers", 140.0), ("width", 115.0), ("space", 10.0), ("room", 20.0)]),
    (
        "Flamenco",
        &[
            ("nail", 90.0),
            ("pluck", 30.0),
            ("strum", 16.0),
            ("vibrato", 60.0),
            ("hold", 25.0),
            ("sustain", 70.0),
            ("space", 24.0),
            ("room", 25.0),
        ],
    ),
    ("Palm Muted", &[("mute", 70.0), ("hold", 10.0), ("space", 26.0)]),
    ("Open Strings", &[("hold", 100.0), ("sustain", 150.0), ("resonance", 180.0), ("space", 46.0), ("room", 65.0)]),
    ("Chapel", &[("nail", 40.0), ("pluck", 70.0), ("sustain", 125.0), ("space", 70.0), ("room", 90.0)]),
];

/// The state of factory preset `name`.
pub fn preset(name: &str) -> Option<GuitarState> {
    GuitarState::from_preset(PRESETS, name)
}
