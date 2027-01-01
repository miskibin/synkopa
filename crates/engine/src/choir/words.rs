//! Assign syllables to project notes and carry consonants across note boundaries.
use super::latin;
use crate::model::{Id, Note};
use crate::rt::NoteRt;
pub use wave_instruments::choir::words::*;

/// Notes that start together, in 16ths.
const CHORD: f32 = 0.25;

/// Whether the lyric of `n` is a rest or a breath: nothing is sung on it.
fn rests(n: &Note) -> bool {
    matches!(n.lyric.as_deref().map(str::trim), Some("-" | "br"))
}

/// Reads the lyrics of a pattern: what each of its notes sings, for the channels `choir` picks.
/// Notes struck together share a syllable or a rest; a note without one carries on the last.
pub fn read(notes: &[Note], choir: impl Fn(Id) -> bool) -> Vec<Option<Sung>> {
    let mut out = vec![None; notes.len()];
    let mut order: Vec<usize> = (0..notes.len()).filter(|&i| !notes[i].muted && !notes[i].slide && choir(notes[i].ch)).collect();
    if !order.iter().any(|&i| notes[i].lyric.is_some()) {
        return out;
    }
    order.sort_by(|&a, &b| (notes[a].ch, notes[a].step).partial_cmp(&(notes[b].ch, notes[b].step)).unwrap_or(std::cmp::Ordering::Equal));
    let near = |g: &[usize], key: Option<u8>, f: &dyn Fn(usize) -> bool| {
        g.iter().copied().filter(|&j| f(j)).min_by_key(|&j| notes[j].p.unwrap_or(60).abs_diff(key.unwrap_or(60)))
    };
    // Match the Piano roll: measure the window from the first attack. Comparing neighbours
    // would chain a run of close notes into a single chord.
    let mut chords = Vec::new();
    let mut remaining = order.as_slice();
    while let Some((&first, tail)) = remaining.split_first() {
        let start = &notes[first];
        let count = tail.iter().take_while(|&&i| notes[i].ch == start.ch && notes[i].step - start.step < CHORD).count();
        let (chord, rest) = remaining.split_at(1 + count);
        chords.push(chord);
        remaining = rest;
    }
    let text = |i: usize| notes[i].lyric.as_deref().map(str::trim).filter(|s| !latin::holds(s) && !rests(&notes[i]));
    let has = |k: usize| text(k).is_some();
    // a rest on one note of a chord is the chord's, unless another of its notes has a syllable
    let silent = |g: &[usize]| g.iter().any(|&i| rests(&notes[i])) && !g.iter().any(|&i| has(i));
    for (c, g) in chords.iter().enumerate() {
        let ch = notes[g[0]].ch;
        let back = || (0..c).rev().map(|d| chords[d]).take_while(|g| notes[g[0]].ch == ch);
        let on = || chords[c + 1..].iter().take_while(|g| notes[g[0]].ch == ch);
        // the last notes sung, and whether a rest came between
        let last = back().find(|g| !silent(g));
        let parted = back().next().is_some_and(silent);
        let mut held = false;
        for &i in *g {
            let key = notes[i].p;
            if silent(g) || rests(&notes[i]) {
                out[i] = Some(Sung { rest: true, ..Sung::default() });
            } else if let Some(j) = near(g, key, &has) {
                let prev = back().find_map(|g| near(g, key, &has));
                let next = on().find_map(|g| near(g, key, &has));
                out[i] = Some(latin::syllable(prev.and_then(text), text(j).unwrap_or(""), next.and_then(text)));
            } else if let Some(j) = last.and_then(|g| near(g, key, &|j| out[j].is_some_and(|s| !s.rest))) {
                // carried on: the vowel, and the sounds that end the syllable unless a rest cut it off
                let from: Sung = out[j].unwrap_or_default();
                let after = if parted { Default::default() } else { from.after };
                out[i] = Some(Sung { before: Default::default(), after, ..from });
                held = !parted;
            }
        }
        if held {
            for &j in last.into_iter().flatten() {
                if let Some(s) = &mut out[j] {
                    s.after = Default::default();
                }
            }
        }
    }
    out
}

/// Hands the opening sounds of each syllable to the note it follows in the same breath. `notes` in
/// time order, `spb` seconds per beat.
pub fn join(notes: &mut [NoteRt], spb: f64) {
    let was: Vec<(usize, f64, f64, u8, Option<Sung>)> = notes.iter().map(|n| (n.chan, n.beat, n.len, n.key, n.sung)).collect();
    if was.iter().all(|n| n.4.is_none()) {
        return;
    }
    let s = |seconds: f64| seconds / spb.max(1e-3);
    for i in 0..notes.len() {
        let (chan, beat, len, key, Some(mine)) = was[i] else { continue };
        let end = beat + len;
        let from = (beat + s(0.04)).max(end - s(0.15));
        let first = was.partition_point(|n| n.1 < from);
        let next = (first..was.len())
            .take_while(|&j| was[j].1 <= end + s(0.06))
            .filter(|&j| was[j].0 == chan && was[j].4.is_some())
            .min_by_key(|&j| was[j].3.abs_diff(key));
        let Some((j, then)) = next.and_then(|j| Some((j, was[j].4?))) else { continue };
        let mut now = Sung { next: then.vowel, cut: ((was[j].1 - beat) / len.max(1e-6)).min(1.0) as f32, ..mine };
        now.append_onset(&then);
        // (what this note was handed itself stays)
        if let Some(sung) = &notes[i].sung {
            (now.before, now.led) = (sung.before, sung.led);
        }
        notes[i].sung = Some(now);
        if let Some(sung) = &mut notes[j].sung {
            sung.led |= then.before[0] != Phone::None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(of: &[(f32, f32, u8, Option<&str>)]) -> Vec<Note> {
        of.iter()
            .map(|(step, len, key, lyric)| Note { lyric: lyric.map(str::to_string), ..Note::new(1, *step, *len, Some(*key)) })
            .collect()
    }

    fn show(s: &Option<Sung>) -> String {
        let Some(s) = s else { return "none".into() };
        let of = |x: &[Phone]| x.iter().filter(|p| **p != Phone::None).map(|p| format!("{p:?}")).collect::<String>();
        if s.rest {
            return "rest".into();
        }
        // in brackets: sung by the note before
        let before = if s.led { format!("({})", of(&s.before)) } else { of(&s.before) };
        format!("{before}|{:?}|{}", s.vowel, of(&s.after))
    }

    /// What the notes sing once each has taken the opening sounds of the next, 60 beats a minute.
    fn joined(notes: &[Note]) -> Vec<String> {
        let rt = |(n, sung): (&Note, Option<Sung>)| NoteRt {
            beat: n.step as f64 / 4.0,
            len: n.len as f64 / 4.0,
            sampler_trigger: None,
            chan: n.ch as usize,
            key: n.p.unwrap_or(60),
            vel: 1.0,
            pan: 0.0,
            fine: 0.0,
            slide: false,
            origin: 0.0,
            glide: 0.0,
            string: None,
            sung,
        };
        let mut all: Vec<NoteRt> = notes.iter().zip(read(notes, |_| true)).map(rt).collect();
        join(&mut all, 1.0);
        all.iter().map(|n| show(&n.sung)).collect()
    }

    #[test]
    fn notes_together_share_a_syllable_and_one_without_carries_it_on() {
        let n = notes(&[
            (0.0, 4.0, 60, None),
            (0.0, 4.0, 67, Some("pas-")),
            (4.0, 4.0, 62, None),
            (4.0, 4.0, 69, None),
            (8.0, 4.0, 60, Some("sum")),
        ]);
        let got: Vec<String> = read(&n, |_| true).iter().map(show).collect();
        assert_eq!(got, ["P|A|", "P|A|", "|A|S", "|A|S", "S|U|M"]);
        assert!(read(&n, |_| false).iter().all(Option::is_none));
        assert!(read(&notes(&[(0.0, 4.0, 60, None)]), |_| true)[0].is_none(), "without words the vowel is the choir's own");
    }

    #[test]
    fn a_rolled_chord_does_not_swallow_the_next_syllable() {
        let n = notes(&[(0.0, 1.0, 60, None), (0.2, 1.0, 67, Some("a")), (0.4, 1.0, 60, Some("e"))]);
        let got: Vec<String> = read(&n, |_| true).iter().map(show).collect();
        assert_eq!(got, ["|A|", "|A|", "|E|"]);
    }

    #[test]
    fn opening_sounds_go_to_the_note_before_unless_there_is_a_rest() {
        let n =
            notes(&[(0.0, 4.0, 60, Some("cor-")), (4.0, 4.0, 62, Some("pus")), (12.0, 4.0, 62, Some("na-")), (16.0, 4.0, 60, Some("tum"))]);
        assert_eq!(joined(&n), ["K|O|RP", "(P)|U|S", "N|A|T", "(T)|U|M"]);
        // chords, each part to the nearest
        let n = notes(&[(0.0, 4.0, 60, Some("a")), (0.0, 4.0, 67, None), (4.0, 4.0, 59, Some("ve")), (4.0, 4.0, 67, None)]);
        assert_eq!(joined(&n), ["|A|V", "|A|V", "(V)|E|", "(V)|E|"]);
    }

    #[test]
    fn a_rest_is_the_chords_and_ends_the_syllable_before_it() {
        let n = notes(&[(0.0, 4.0, 60, Some("pas")), (4.0, 4.0, 60, None), (4.0, 4.0, 67, Some("-")), (8.0, 4.0, 60, None)]);
        let got: Vec<String> = read(&n, |_| true).iter().map(show).collect();
        assert_eq!(got, ["P|A|S", "rest", "rest", "|A|"]);
    }
}
