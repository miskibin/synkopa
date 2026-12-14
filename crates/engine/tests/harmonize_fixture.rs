//! The browser mock must harmonize like the engine: `ui/src/lib/harmonize.ts` is a hand port
//! of `harmonize::plan`, and this test is their contract. It runs fixed melodies through the
//! real harmonizer and writes `ui/src/lib/__fixtures__/harmonize.json`; the UI replays the
//! same melodies through the port (`harmonize.test.ts`). Every run regenerates the expected
//! text and compares, so an engine change the port has not caught up with fails CI —
//! `WAVE_WRITE_FIXTURES=1 cargo test -p wave-engine --test harmonize_fixture` rewrites the file.

use serde_json::{json, Value};

use wave_engine::harmonize::{self, HarmonyStyle, MelodyNote};

fn n(start: f64, len: f64, key: u8) -> MelodyNote {
    MelodyNote { start, len, key, vel: 1.0 }
}

/// "Twinkle": C C G G | A A G– | F F E E | D D C–  (four bars).
fn twinkle() -> Vec<MelodyNote> {
    let mut v = vec![];
    let mut t = 0.0;
    for (keys, len) in [
        (vec![60, 60, 67, 67], 1.0),
        (vec![69, 69], 1.0),
        (vec![67], 2.0),
        (vec![65, 65, 64, 64], 1.0),
        (vec![62, 62], 1.0),
        (vec![60], 2.0),
    ] {
        for k in keys {
            v.push(n(t, len, k));
            t += len;
        }
    }
    v
}

struct Case {
    name: &'static str,
    melody: Vec<MelodyNote>,
    /// The key handed to `plan`, or the inference answer to check before it.
    key: (u8, bool),
    inferred: Option<(u8, bool)>,
    offsets: [u8; 7],
    style: HarmonyStyle,
    density: u32,
    bar_beats: f64,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "twinkle-basic",
            melody: twinkle(),
            key: (0, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
        Case {
            name: "twinkle-emotional",
            melody: twinkle(),
            key: (0, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Emotional,
            density: 1,
            bar_beats: 4.0,
        },
        Case {
            name: "twinkle-jazz",
            melody: twinkle(),
            key: (0, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Jazz,
            density: 1,
            bar_beats: 4.0,
        },
        Case {
            name: "twinkle-half-bar",
            melody: twinkle(),
            key: (0, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 2,
            bar_beats: 4.0,
        },
        // an A-minor outline, key given
        Case {
            name: "a-minor",
            melody: vec![
                n(0.0, 1.0, 69),
                n(1.0, 1.0, 72),
                n(2.0, 1.0, 76),
                n(3.0, 2.0, 69),
                n(4.0, 1.0, 76),
                n(5.0, 1.0, 72),
                n(6.0, 2.0, 69),
            ],
            key: (9, true),
            inferred: None,
            offsets: harmonize::MINOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
        // the same outline, key inferred (the TS side checks its own inference first)
        Case {
            name: "a-minor-inferred",
            melody: vec![
                n(0.0, 1.0, 69),
                n(1.0, 1.0, 72),
                n(2.0, 1.0, 76),
                n(3.0, 2.0, 69),
                n(4.0, 1.0, 76),
                n(5.0, 1.0, 72),
                n(6.0, 2.0, 69),
            ],
            key: (9, true),
            inferred: Some((9, true)),
            offsets: harmonize::MINOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
        // a C-major outline, key inferred
        Case {
            name: "c-major-inferred",
            melody: vec![
                n(0.0, 1.0, 60),
                n(1.0, 1.0, 64),
                n(2.0, 1.0, 67),
                n(3.0, 2.0, 72),
                n(5.0, 2.0, 67),
                n(7.0, 2.0, 64),
                n(9.0, 2.0, 60),
            ],
            key: (0, false),
            inferred: Some((0, false)),
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
        // D dorian keeps its own chords (a project scale, not plain minor)
        Case {
            name: "d-dorian",
            melody: vec![
                n(0.0, 1.0, 62),
                n(1.0, 1.0, 65),
                n(2.0, 1.0, 69),
                n(3.0, 2.0, 74),
                n(5.0, 1.0, 72),
                n(6.0, 1.0, 69),
                n(7.0, 2.0, 62),
            ],
            key: (2, true),
            inferred: None,
            offsets: [0, 2, 3, 5, 7, 9, 10],
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
        // G major jazz: secondary-dominant targets must normalize (V/V = A7 resolving to D)
        Case {
            name: "g-major-jazz",
            melody: vec![
                n(0.0, 1.0, 67),
                n(1.0, 1.0, 69),
                n(2.0, 1.0, 71),
                n(3.0, 2.0, 74),
                n(5.0, 1.0, 72),
                n(6.0, 1.0, 69),
                n(7.0, 2.0, 67),
            ],
            key: (7, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Jazz,
            density: 1,
            bar_beats: 4.0,
        },
        // A-minor Emotional: add9 colour keeps the minor triads' quality
        Case {
            name: "a-minor-emotional",
            melody: vec![n(0.0, 4.0, 71)],
            key: (9, true),
            inferred: None,
            offsets: harmonize::MINOR_OFFSETS,
            style: HarmonyStyle::Emotional,
            density: 1,
            bar_beats: 4.0,
        },
        // D dorian Emotional: a sustained G (the chord's root and the scale's fourth) makes the
        // top suggestion Gadd9 as IVadd9 — a major numeral the minor-family key would have
        // mislabeled `ivadd9`
        Case {
            name: "d-dorian-emotional",
            melody: vec![n(0.0, 1.0, 62), n(1.0, 1.0, 65), n(2.0, 1.0, 69), n(3.0, 2.0, 74), n(5.0, 1.0, 72), n(6.0, 1.0, 69), n(7.0, 2.0, 62)],
            key: (2, true),
            inferred: None,
            offsets: [0, 2, 3, 5, 7, 9, 10],
            style: HarmonyStyle::Emotional,
            density: 1,
            bar_beats: 4.0,
        },
        // F major spells with flats
        Case {
            name: "f-major",
            melody: vec![n(0.0, 2.0, 65), n(2.0, 2.0, 70), n(4.0, 2.0, 65), n(6.0, 2.0, 67)],
            key: (5, false),
            inferred: None,
            offsets: harmonize::MAJOR_OFFSETS,
            style: HarmonyStyle::Basic,
            density: 1,
            bar_beats: 4.0,
        },
    ]
}

fn fixture() -> Value {
    let rows: Vec<Value> = cases()
        .into_iter()
        .map(|c| {
            let plan = harmonize::plan(&c.melody, c.key, &c.offsets, c.style, c.density, c.bar_beats)
                .unwrap_or_else(|| panic!("case {} produced no plan", c.name));
            let mut plan = json!(plan);
            plan["inferred"] = json!(false);
            json!({
                "name": c.name,
                "melody": c.melody,
                "key": { "root": c.key.0, "minor": c.key.1 },
                "inferred": c.inferred.map(|k| json!({ "root": k.0, "minor": k.1 })),
                "offsets": c.offsets,
                "style": c.style,
                "density": c.density,
                "barBeats": c.bar_beats,
                "plan": plan,
            })
        })
        .collect();
    json!({ "cases": rows })
}

#[test]
fn the_harmonize_fixture_matches() {
    let text = serde_json::to_string_pretty(&fixture()).unwrap() + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/__fixtures__/harmonize.json");
    if std::env::var("WAVE_WRITE_FIXTURES").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(
        on_disk, text,
        "ui/src/lib/__fixtures__/harmonize.json is stale: run with WAVE_WRITE_FIXTURES=1 cargo test -p wave-engine --test harmonize_fixture"
    );
}
