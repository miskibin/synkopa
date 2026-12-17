//! What the visualizer knows about the song beyond its mixdown: the arrangement (clips, patterns
//! and their notes, markers), the mixer inserts and, per video frame, every insert's level from
//! the render itself. The caller (the app) builds it from the project; nothing here reads the
//! project model, so the scenes stay pure functions of (frame, song, analysis).

/// One clip on the timeline, in beats.
#[derive(Clone, Debug, PartialEq)]
pub struct SongClip {
    pub row: u32,
    pub start: f64,
    pub end: f64,
    /// Beats into the pattern where the clip begins.
    pub offset: f64,
    pub color: [u8; 3],
    /// Insert index the clip's track plays into.
    pub insert: Option<usize>,
    /// Index into [`Song::patterns`] of a pattern clip.
    pub pattern: Option<usize>,
}

/// A note of a pattern: `step` and `len` in 16ths, like the project's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongNote {
    pub ch: usize,
    pub step: f32,
    pub len: f32,
    pub key: u8,
    pub vel: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongPattern {
    /// Loop length in beats.
    pub len: f64,
    pub notes: Vec<SongNote>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongChannel {
    /// The Channel Rack name (a drum lane's label on Key & notes).
    pub name: String,
    pub color: [u8; 3],
    /// Plays pitches (a synth, an instrument, a pitched sample): drum hits are not notes of a chord.
    pub pitched: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongInsert {
    pub name: String,
    pub color: [u8; 3],
    pub pan: f32,
    pub width: f32,
    pub muted: bool,
}

/// Every insert's level per video frame, from the render ([`wave_engine::LevelTap`] in the app):
/// `peak` and `rms` are `frames × inserts`, `beats` the song beat at the end of each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub inserts: usize,
    pub beats: Vec<f64>,
    pub peak: Vec<f32>,
    pub rms: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub bpm: f64,
    /// "E minor", or empty without a key.
    pub key_name: String,
    /// Root pitch class and scale mask (bit `i` = `root + i` is in the key).
    pub key: Option<(u8, u16)>,
    /// Where the video starts, in beats (its first frame's beat without levels).
    pub from: f64,
    /// The span the song map shows, in beats.
    pub len: f64,
    pub tracks: u32,
    /// Sorted by start.
    pub clips: Vec<SongClip>,
    pub patterns: Vec<SongPattern>,
    pub channels: Vec<SongChannel>,
    /// `(beat, name)`, sorted.
    pub markers: Vec<(f64, String)>,
    /// Beat where each bar starts on the song's signature map, ascending from 0; empty = 4/4.
    pub bar_starts: Vec<f64>,
    pub inserts: Vec<SongInsert>,
    pub levels: Levels,
}

impl Song {
    /// The 0-based bar `beat` falls in, where it starts and how long it is (in beats), on the
    /// signature map; past its end (and without one) bars of the last length (4/4) go on.
    pub fn bar_of(&self, beat: f64) -> (i64, f64, f64) {
        let b = &self.bar_starts;
        if b.len() < 2 {
            let bar = (beat / 4.0).floor();
            return (bar as i64, bar * 4.0, 4.0);
        }
        let last = b.len() - 1;
        if beat >= b[last] {
            let len = (b[last] - b[last - 1]).max(0.25);
            let k = ((beat - b[last]) / len).floor();
            return (last as i64 + k as i64, b[last] + k * len, len);
        }
        let i = b.partition_point(|x| *x <= beat + 1e-9).saturating_sub(1);
        (i as i64, b[i], (b[i + 1] - b[i]).max(0.25))
    }

    /// Bars in the song (the bar holding its last beat, counted).
    pub fn bars(&self) -> i64 {
        self.bar_of((self.len - 1e-6).max(0.0)).0 + 1
    }
}

/// A note as it plays in the arrangement, in beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub at: f64,
    pub end: f64,
    pub key: u8,
    pub ch: usize,
    pub vel: f32,
    /// The clip's row (track).
    pub row: u32,
}

/// Every note the arrangement plays, sorted by start: each pattern clip's notes, looped over the
/// clip from its offset and cut at its end.
pub fn events(song: &Song) -> Vec<Event> {
    let mut out = vec![];
    for c in &song.clips {
        let Some(p) = c.pattern.and_then(|i| song.patterns.get(i)) else { continue };
        if p.len <= 0.0 {
            continue;
        }
        // the loop pass that holds the clip's start, then on until the clip ends
        let first = (c.offset / p.len).floor();
        let mut k = first;
        loop {
            let base = c.start - c.offset + k * p.len;
            if base >= c.end {
                break;
            }
            for n in &p.notes {
                let at = base + f64::from(n.step) / 4.0;
                if at < c.start || at >= c.end || n.vel <= 0.0 {
                    continue;
                }
                let end = (at + f64::from(n.len.max(0.5)) / 4.0).min(c.end);
                out.push(Event { at, end, key: n.key, ch: n.ch, vel: n.vel.clamp(0.0, 1.0), row: c.row });
            }
            k += 1.0;
        }
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
    out
}

/// Index of the first event starting at or after `beat`.
pub fn first_at(ev: &[Event], beat: f64) -> usize {
    ev.partition_point(|e| e.at < beat)
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// "C", "F#": a pitch class's name.
pub fn note_name(pc: u8) -> &'static str {
    NAMES[pc as usize % 12]
}

/// Chord shapes, most specific first: (intervals above the root, suffix).
const SHAPES: [(&[u8], &str); 16] = [
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 3, 6, 10], "m7b5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 2, 3, 7], "madd9"),
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 5, 7], "sus4"),
    (&[0, 2, 7], "sus2"),
    (&[0, 7], "5"),
];

/// The chord a set of pitch classes (`mask` bit `i` = pitch class `i`) spells, read from `bass`
/// first (so C/E reads "C/E"): `None` when it is not one of the common shapes.
pub fn chord_name(mask: u16, bass: u8) -> Option<String> {
    if mask.count_ones() < 2 {
        return None;
    }
    let bass = bass % 12;
    let roots = std::iter::once(bass).chain((0..12u8).filter(|r| *r != bass && mask & (1 << r) != 0));
    let rot = |root: u8| -> u16 { ((u32::from(mask) >> root) | (u32::from(mask) << (12 - root))) as u16 & 0xfff };
    for (shape, suffix) in SHAPES {
        let want = shape.iter().fold(0u16, |m, i| m | 1 << i);
        for root in roots.clone() {
            if mask & (1 << root) != 0 && rot(root) == want {
                let name = format!("{}{}", note_name(root), suffix);
                return Some(if root == bass { name } else { format!("{name}/{}", note_name(bass)) });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        Song {
            patterns: vec![SongPattern {
                len: 4.0,
                notes: vec![
                    SongNote { ch: 0, step: 0.0, len: 4.0, key: 40, vel: 1.0 },
                    SongNote { ch: 1, step: 8.0, len: 1.0, key: 36, vel: 0.8 },
                ],
            }],
            clips: vec![
                SongClip { row: 0, start: 4.0, end: 14.0, offset: 0.0, color: [1, 2, 3], insert: Some(1), pattern: Some(0) },
                SongClip { row: 1, start: 20.0, end: 22.0, offset: 2.0, color: [1, 2, 3], insert: None, pattern: Some(0) },
                SongClip { row: 2, start: 0.0, end: 8.0, offset: 0.0, color: [1, 2, 3], insert: None, pattern: None },
            ],
            ..Song::default()
        }
    }

    #[test]
    fn events_loop_the_pattern_over_the_clip_from_its_offset() {
        let ev = events(&song());
        let ats: Vec<f64> = ev.iter().map(|e| e.at).collect();
        // clip 1: passes at 4, 8, 12 (the third cut at 14: its beat-2 note at 14 is out)
        // clip 2: starts 2 beats into the pattern, so its beat-2 note plays at 20
        assert_eq!(ats, vec![4.0, 6.0, 8.0, 10.0, 12.0, 20.0]);
        assert!(ev.windows(2).all(|w| w[0].at <= w[1].at));
        // a note never rings past its clip
        let last_of_clip1 = ev.iter().filter(|e| e.row == 0).map(|e| e.end).fold(0.0, f64::max);
        assert!(last_of_clip1 <= 14.0);
        assert_eq!(first_at(&ev, 8.0), 2);
        assert_eq!(first_at(&ev, 100.0), ev.len());
    }

    #[test]
    fn chords_are_named_from_their_bass() {
        let m = |pcs: &[u8]| pcs.iter().fold(0u16, |m, p| m | 1 << p);
        assert_eq!(chord_name(m(&[4, 7, 11]), 4).as_deref(), Some("Em"));
        assert_eq!(chord_name(m(&[0, 4, 7]), 4).as_deref(), Some("C/E"));
        assert_eq!(chord_name(m(&[2, 5, 9, 0]), 2).as_deref(), Some("Dm7"));
        assert_eq!(chord_name(m(&[7, 11, 2, 5]), 7).as_deref(), Some("G7"));
        assert_eq!(chord_name(m(&[9, 4]), 9).as_deref(), Some("A5"));
        assert_eq!(chord_name(m(&[0]), 0), None);
        assert_eq!(chord_name(m(&[0, 1, 2]), 0), None);
    }
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    #[test]
    fn bars_follow_the_signature_map() {
        let four = Song { len: 16.0, ..Song::default() };
        assert_eq!(four.bar_of(5.0), (1, 4.0, 4.0));
        assert_eq!(four.bars(), 4);
        // 3/4 for two bars, then 4/4
        let mixed = Song { len: 14.0, bar_starts: vec![0.0, 3.0, 6.0, 10.0, 14.0], ..Song::default() };
        assert_eq!(mixed.bar_of(4.5), (1, 3.0, 3.0));
        assert_eq!(mixed.bar_of(7.0), (2, 6.0, 4.0));
        assert_eq!(mixed.bar_of(15.0), (4, 14.0, 4.0));
        assert_eq!(mixed.bars(), 4);
    }
}
