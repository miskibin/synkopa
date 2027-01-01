//! Settings shared by the project, MIDI and automation. See fluteParity.test.ts.

use crate::knobs::{knobs, Preset};

knobs! {
    FluteState "flute";
    breath: 0.0, 200.0, 70.0, false, true;
    brightness: 0.0, 100.0, 54.0, false, true;
    vibrato: 0.0, 100.0, 48.0, false, true;
    rate: 3.0, 8.0, 5.3, false, true;
    attack: 10.0, 300.0, 65.0, true, true;
    release: 25.0, 500.0, 165.0, true, true;
    legato: 0.0, 100.0, 68.0, false, true;
    dynamics: 0.0, 100.0, 74.0, false, true;
    space: 0.0, 100.0, 14.0, false, true;
    tune: -100.0, 100.0, 0.0, false, true;
    section: 0.0, 100.0, 0.0, false, true;
    flutter: 0.0, 100.0, 0.0, false, true;
    body: 0.0, 3.0, 0.0, false, false, true;
}

pub fn index_of(id: &str) -> Option<usize> {
    KNOBS.iter().position(|k| k.id == id)
}

pub const PRESETS: &[Preset] = &[
    ("Concert Solo", &[]),
    (
        "Alto in G",
        &[("body", 1.0), ("brightness", 46.0), ("breath", 83.0), ("vibrato", 51.0), ("rate", 4.7), ("attack", 93.0), ("release", 215.0)],
    ),
    (
        "Wooden Traverso",
        &[("body", 2.0), ("vibrato", 6.0), ("brightness", 71.0), ("breath", 93.0), ("attack", 35.0), ("release", 95.0), ("space", 23.0)],
    ),
    ("Close Whisper", &[("breath", 187.0), ("brightness", 19.0), ("vibrato", 28.0), ("attack", 115.0), ("space", 4.0), ("release", 240.0)]),
    ("Concert Hall", &[("brightness", 60.0), ("vibrato", 64.0), ("space", 64.0), ("release", 218.0), ("attack", 81.0)]),
    ("Flutter Tongue", &[("flutter", 86.0), ("brightness", 68.0), ("breath", 110.0), ("attack", 40.0), ("space", 21.0)]),
    (
        "Piccolo",
        &[
            ("body", 3.0),
            ("brightness", 42.0),
            ("breath", 95.0),
            ("vibrato", 37.0),
            ("rate", 6.0),
            ("attack", 47.0),
            ("release", 125.0),
            ("legato", 70.0),
            ("dynamics", 57.0),
        ],
    ),
    ("Three Flutes", &[("section", 93.0), ("vibrato", 36.0), ("attack", 80.0), ("release", 190.0), ("space", 30.0), ("brightness", 50.0)]),
];

pub fn preset(name: &str) -> Option<FluteState> {
    FluteState::from_preset(PRESETS, name)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Body {
    #[default]
    Concert,
    Alto,
    Traverso,
    Piccolo,
}

impl Body {
    pub fn from_index(index: f32) -> Self {
        match index as u8 {
            1 => Self::Alto,
            2 => Self::Traverso,
            3 => Self::Piccolo,
            _ => Self::Concert,
        }
    }

    pub fn key(self, key: i32) -> u8 {
        let (lo, hi) = match self {
            Self::Concert => (60, 96),
            Self::Alto => (55, 91),
            Self::Traverso => (62, 86),
            Self::Piccolo => (74, 108),
        };
        key.clamp(lo, hi) as u8
    }
}
