//! The piano's knobs (one table for the project, the automation, MIDI and the panel) and its
//! factory presets. `ui/src/lib/piano.ts` mirrors both; `pianoParity.test.ts` compares them.

use super::Params;
pub use crate::knobs::Knob;
use crate::knobs::{knobs, Preset};

knobs! {
    /// A Synkopa Piano channel's settings (percent, except `tune` in cents).
    PianoState "piano";
    /// Felt hardness: soft and dark .. hard and bright (50 = as built).
    hammer: 0.0, 100.0, 50.0, false, true;
    /// How much the strike's speed changes the level.
    dynamics: 0.0, 150.0, 100.0, false, true;
    /// Mistuning inside each note's three strings (100 = as measured).
    unison: 0.0, 200.0, 100.0, false, true;
    /// Length of the ring.
    sustain: 25.0, 400.0, 100.0, true, true;
    /// How strongly the undamped strings answer.
    resonance: 0.0, 200.0, 100.0, false, true;
    /// Knock of the hammers, thud of keys, dampers and pedal.
    action: 0.0, 200.0, 100.0, false, true;
    /// 0 closed .. 100 fully open.
    lid: 0.0, 100.0, 100.0, false, true;
    /// Microphones: at the strings .. in the hall.
    distance: 0.0, 100.0, 30.0, false, true;
    width: 0.0, 150.0, 90.0, false, true;
    /// Level of the room.
    space: 0.0, 100.0, 40.0, false, true;
    /// Its size: studio, chamber hall, concert hall (80), cathedral.
    room: 0.0, 100.0, 80.0, false, false;
    /// Cents.
    tune: -100.0, 100.0, 0.0, false, true;
    /// The sustain pedal, half pedal between.
    pedal: 0.0, 100.0, 0.0, false, true;
    /// The soft pedal (una corda).
    soft: 0.0, 100.0, 0.0, false, true;
}

pub fn index_of(id: &str) -> Option<usize> {
    KNOBS.iter().position(|k| k.id == id)
}

/// What the knobs mean to the instrument.
pub fn resolve(v: &[f32; N]) -> Params {
    let [hammer, dynamics, unison, sustain, resonance, action, lid, distance, width, space, room, tune, pedal, soft] = v.map(|x| x / 100.0);
    Params {
        hammer,
        dynamics,
        unison,
        sustain,
        resonance,
        knock_db: (action - 1.0) * 9.0,
        noise: action,
        lid,
        distance,
        width,
        space: space * space * 0.94,
        room,
        tune,
        pedal,
        soft,
        ..Params::default()
    }
}

/// Factory presets: what each changes against the defaults.
pub const PRESETS: &[Preset] = &[
    ("Concert Grand", &[]),
    ("Nocturne", &[("hammer", 36.0), ("sustain", 120.0), ("resonance", 130.0), ("distance", 38.0), ("space", 50.0), ("soft", 35.0)]),
    ("Recital Hall", &[("distance", 35.0), ("space", 42.0), ("room", 58.0)]),
    ("Recording Studio", &[("distance", 14.0), ("space", 24.0), ("room", 26.0)]),
    ("Close Strings", &[("resonance", 120.0), ("action", 130.0), ("distance", 0.0), ("width", 115.0), ("space", 14.0), ("room", 45.0)]),
    ("Jazz Trio", &[("hammer", 60.0), ("lid", 45.0), ("distance", 10.0), ("space", 24.0), ("room", 20.0)]),
    ("Bright Pop", &[("hammer", 78.0), ("dynamics", 72.0), ("distance", 5.0), ("width", 110.0), ("space", 20.0), ("room", 40.0)]),
    (
        "Felt",
        &[
            ("hammer", 8.0),
            ("dynamics", 80.0),
            ("action", 165.0),
            ("lid", 55.0),
            ("distance", 4.0),
            ("space", 26.0),
            ("room", 35.0),
            ("soft", 100.0),
        ],
    ),
    ("Cathedral", &[("sustain", 125.0), ("distance", 50.0), ("space", 62.0), ("room", 100.0)]),
    ("Open Strings", &[("sustain", 150.0), ("resonance", 200.0), ("space", 46.0), ("room", 86.0), ("pedal", 100.0)]),
];

/// The state of factory preset `name`.
pub fn preset(name: &str) -> Option<PianoState> {
    PianoState::from_preset(PRESETS, name)
}
