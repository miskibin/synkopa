//! The choir's knobs (one table for the project, the automation, MIDI and the panel) and its
//! factory presets. `ui/src/lib/choir.ts` mirrors both; `choirParity.test.ts` compares them.

use super::singer::Direct;
use super::Params;
use crate::knobs::{knobs, Preset};

knobs! {
    /// A Synkopa Choir channel's settings.
    ChoirState "choir";
    /// Who sings: 0 everyone by pitch, 1 women, 2 men, 3 sopranos, 4 altos, 5 tenors, 6 basses.
    section: 0.0, 6.0, 0.0, false, false;
    /// Singers on every note.
    voices: 1.0, 16.0, 12.0, false, false;
    /// Which of the four voices of the section leads.
    singer: 1.0, 4.0, 1.0, false, false;
    /// 0 the vowel alone, 1 on "ma", 2 on "la", 3 a line of words.
    text: 0.0, 3.0, 0.0, false, false;
    /// 1: one line, as one person sings.
    solo: 0.0, 1.0, 0.0, false, false;
    /// 1: sing the lyrics of the notes, as Latin (beta).
    lyrics: 0.0, 1.0, 0.0, false, false;
    /// The vowel: tongue back .. front.
    front: 0.0, 100.0, 50.0, false, true;
    /// The vowel: mouth closed .. open.
    open: 0.0, 100.0, 95.0, false, true;
    /// Lips closing: 100 hums.
    hum: 0.0, 100.0, 0.0, false, true;
    /// Softer or stronger than the notes ask.
    strength: -100.0, 100.0, 0.0, false, true;
    /// Cents to each side.
    vibrato: 0.0, 120.0, 26.0, false, true;
    /// How far singers stray in pitch and time (100 = a trained choir).
    human: 0.0, 200.0, 100.0, false, true;
    /// How much a held voice moves inside (100 = as measured).
    life: 0.0, 200.0, 100.0, false, true;
    /// Air in the voice (100 = as measured).
    breath: 0.0, 300.0, 100.0, false, true;
    /// dB above 2.5 kHz.
    tone: -12.0, 12.0, 0.0, false, true;
    /// Milliseconds.
    attack: 20.0, 2000.0, 220.0, true, true;
    /// Milliseconds.
    release: 20.0, 4000.0, 140.0, true, true;
    /// Time a voice takes from note to note (100 = as sung).
    glide: 25.0, 400.0, 100.0, true, true;
    /// The breath drawn between phrases.
    inhale: 0.0, 200.0, 30.0, false, true;
    width: 0.0, 150.0, 80.0, false, true;
    /// Level of the room.
    space: 0.0, 100.0, 45.0, false, true;
    /// Its size: studio, chamber hall, concert hall (80), cathedral.
    room: 0.0, 100.0, 90.0, false, false;
    /// Cents.
    tune: -100.0, 100.0, 0.0, false, true;
}

pub fn index_of(id: &str) -> Option<usize> {
    KNOBS.iter().position(|k| k.id == id)
}

/// What the knobs mean to the instrument.
pub fn resolve(v: &[f32; N]) -> Params {
    let [section, voices, singer, text, solo, _lyrics, front, open, hum, strength, vibrato, human, life, breath, tone, attack, release, glide, inhale, width, space, room, tune] =
        *v;
    let pick = |x: f32| x.max(0.0).round() as usize;
    Params {
        direct: Direct {
            vowel: [front / 100.0, open / 100.0],
            hum: hum / 100.0,
            swell: strength / 200.0,
            vibrato,
            human: human / 100.0,
            breath: breath / 100.0,
            attack: attack / 1000.0,
            release: release / 1000.0,
            tune: tune / 100.0,
            glide: 100.0 / glide.max(1.0),
            inhale: inhale / 100.0,
            life: life / 100.0,
        },
        who: pick(singer - 1.0),
        voices: pick(voices),
        section: pick(section),
        legato: true,
        mono: solo >= 0.5,
        width: width / 100.0,
        space: space / 100.0,
        room: room / 100.0,
        text: pick(text),
        tone,
    }
}

/// Factory presets: what each changes against the defaults.
pub const PRESETS: &[Preset] = &[
    ("Choir", &[]),
    (
        "Soprano",
        &[
            ("section", 3.0),
            ("voices", 1.0),
            ("text", 3.0),
            ("solo", 1.0),
            ("vibrato", 72.0),
            ("human", 130.0),
            ("attack", 100.0),
            ("release", 100.0),
            ("glide", 165.0),
            ("inhale", 80.0),
            ("space", 38.0),
        ],
    ),
    (
        "Alto",
        &[
            ("section", 4.0),
            ("voices", 1.0),
            ("text", 3.0),
            ("solo", 1.0),
            ("vibrato", 74.0),
            ("human", 130.0),
            ("attack", 100.0),
            ("release", 100.0),
            ("glide", 155.0),
            ("inhale", 80.0),
            ("space", 36.0),
        ],
    ),
    (
        "Tenor",
        &[
            ("section", 5.0),
            ("voices", 1.0),
            ("singer", 3.0),
            ("text", 3.0),
            ("solo", 1.0),
            ("vibrato", 62.0),
            ("human", 130.0),
            ("life", 130.0),
            ("tone", -2.0),
            ("attack", 100.0),
            ("release", 100.0),
            ("glide", 145.0),
            ("inhale", 80.0),
            ("space", 34.0),
        ],
    ),
    (
        "Baritone",
        &[
            ("section", 5.0),
            ("voices", 1.0),
            ("singer", 2.0),
            ("text", 3.0),
            ("solo", 1.0),
            ("vibrato", 62.0),
            ("human", 130.0),
            ("life", 140.0),
            ("tone", -3.5),
            ("attack", 100.0),
            ("release", 100.0),
            ("glide", 143.0),
            ("inhale", 80.0),
            ("space", 34.0),
        ],
    ),
    (
        "Bass",
        &[
            ("section", 6.0),
            ("voices", 1.0),
            ("text", 3.0),
            ("solo", 1.0),
            ("vibrato", 38.0),
            ("human", 130.0),
            ("life", 140.0),
            ("tone", -2.0),
            ("attack", 110.0),
            ("release", 110.0),
            ("glide", 143.0),
            ("inhale", 80.0),
            ("space", 34.0),
        ],
    ),
    (
        "Quartet",
        &[
            ("voices", 1.0),
            ("vibrato", 34.0),
            ("attack", 130.0),
            ("release", 110.0),
            ("inhale", 50.0),
            ("width", 60.0),
            ("space", 34.0),
            ("room", 70.0),
        ],
    ),
    ("Chamber Choir", &[("voices", 4.0), ("attack", 150.0), ("release", 110.0), ("inhale", 45.0), ("space", 38.0), ("room", 76.0)]),
    ("Women", &[("section", 1.0), ("open", 80.0), ("space", 48.0)]),
    ("Men", &[("section", 2.0), ("front", 35.0), ("open", 80.0), ("space", 42.0)]),
    (
        "Cathedral",
        &[("voices", 16.0), ("front", 30.0), ("open", 70.0), ("attack", 380.0), ("release", 320.0), ("space", 62.0), ("room", 100.0)],
    ),
    ("Humming", &[("hum", 100.0), ("strength", -15.0), ("breath", 60.0), ("space", 50.0)]),
    (
        "Syllables",
        &[("voices", 8.0), ("text", 3.0), ("attack", 90.0), ("release", 90.0), ("inhale", 50.0), ("space", 38.0), ("room", 80.0)],
    ),
];

/// The state of factory preset `name`.
pub fn preset(name: &str) -> Option<ChoirState> {
    ChoirState::from_preset(PRESETS, name)
}
