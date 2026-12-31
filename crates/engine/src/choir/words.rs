//! What a choir pronounces: the sounds of a syllable, how each is made, and where they fall. A
//! singer puts the vowel on the beat, so the consonants that open a syllable are sung at the end of
//! the note before ([`join`]), or ahead of the beat after a rest.

use super::latin;
use super::table::{Rush, ELL, FRONT, HUM, NG, NN};
use crate::model::{Id, Note};
use crate::rt::NoteRt;

/// One sound of speech.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phone {
    #[default]
    None,
    A,
    E,
    I,
    O,
    U,
    /// Half a vowel, on the way to the next.
    J,
    W,
    P,
    B,
    T,
    D,
    K,
    G,
    F,
    V,
    S,
    Z,
    /// As in "sciens", and its voiced twin, as in "regina" after a D.
    Sh,
    Zh,
    M,
    N,
    /// As in "agnus", and before K and G.
    Ny,
    Ng,
    L,
    /// One tap of the tongue, and a roll.
    R,
    Rr,
}

/// How a sound is made.
#[derive(Clone, Copy)]
pub struct Form {
    /// Seconds in all, and of them with the mouth shut.
    pub long: f32,
    pub closed: f32,
    /// Level of the voice meanwhile, dB (−60: none), and after the mouth opens, until the end.
    pub voice: f32,
    pub after: f32,
    /// How far the mouth shuts, and what it then sounds like (a step of the table).
    pub shut: f32,
    pub at: usize,
    /// Where on the plane of the vowels the mouth heads for, and how much it wants to.
    pub place: [f32; 2],
    pub pull: f32,
    /// Air through the narrow place, against the voice, dB; and the burst when a shut mouth opens.
    pub air: Option<(Rush, f32)>,
    pub burst: Option<(Rush, f32)>,
}

const OFF: f32 = -60.0;

impl Phone {
    pub fn vowel(self) -> Option<[f32; 2]> {
        Some(match self {
            Phone::A => [0.5, 1.0],
            Phone::E => [0.95, 0.42],
            Phone::I => [0.98, 0.04],
            Phone::O => [0.0, 0.5],
            Phone::U => [0.0, 0.02],
            _ => return None,
        })
    }

    fn stop(self) -> bool {
        matches!(self, Phone::P | Phone::B | Phone::T | Phone::D | Phone::K | Phone::G)
    }

    /// Lengths and levels follow measurements of spoken Italian (Cerrato 1998; Sorianello; the GEMMA
    /// corpus), shortened for a sung line.
    pub fn form(self) -> Form {
        let still = Form {
            long: 0.0,
            closed: 0.0,
            voice: 0.0,
            after: 0.0,
            shut: 0.0,
            at: HUM,
            place: [0.5, 0.5],
            pull: 0.0,
            air: None,
            burst: None,
        };
        // a stop: seconds shut, seconds from its burst to the voice, the voice behind it
        let stop = |closed: f32, vot: f32, voice: f32, place: [f32; 2], burst: (Rush, f32)| Form {
            long: closed + vot,
            closed,
            voice,
            after: if voice > OFF { 0.0 } else { OFF },
            shut: 1.0,
            place,
            pull: 1.0,
            burst: Some(burst),
            ..still
        };
        // a narrow place the air hisses through
        let hiss = |long: f32, voice: f32, place: [f32; 2], air: (Rush, f32)| Form {
            long,
            closed: long,
            voice,
            shut: 0.85,
            place,
            pull: 1.0,
            air: Some(air),
            ..still
        };
        let ring = |long: f32, voice: f32, at: usize, place: [f32; 2]| Form {
            long,
            closed: long,
            voice,
            shut: 1.0,
            at,
            place,
            pull: 1.0,
            ..still
        };
        const LIPS: [f32; 2] = [0.05, 0.1];
        const TEETH: [f32; 2] = [0.7, 0.12];
        const PALATE: [f32; 2] = [1.0, 0.0];
        const BACK: [f32; 2] = [0.85, 0.1];
        match self {
            Phone::None => still,
            v @ (Phone::A | Phone::E | Phone::I | Phone::O | Phone::U) => {
                Form { long: 0.085, place: v.vowel().unwrap_or_default(), pull: 1.0, ..still }
            }
            Phone::J => Form { long: 0.07, voice: -3.0, place: [1.0, 0.0], pull: 1.0, ..still },
            Phone::W => Form { long: 0.07, voice: -3.0, place: [0.0, 0.0], pull: 1.0, ..still },
            Phone::P => stop(0.065, 0.020, OFF, LIPS, (Rush::Lips, -7.0)),
            Phone::B => stop(0.050, 0.008, -17.0, LIPS, (Rush::Lips, -14.0)),
            Phone::T => stop(0.060, 0.026, OFF, TEETH, (Rush::Teeth, -5.0)),
            Phone::D => stop(0.045, 0.008, -16.0, TEETH, (Rush::Teeth, -12.0)),
            Phone::K => stop(0.060, 0.036, OFF, BACK, (Rush::Palate, -5.0)),
            Phone::G => stop(0.048, 0.010, -17.0, BACK, (Rush::Palate, -12.0)),
            Phone::F => hiss(0.095, OFF, LIPS, (Rush::F, -15.0)),
            Phone::V => hiss(0.080, -9.0, LIPS, (Rush::F, -26.0)),
            Phone::S => hiss(0.100, OFF, TEETH, (Rush::S, -9.0)),
            Phone::Z => hiss(0.080, -12.0, TEETH, (Rush::S, -14.0)),
            Phone::Sh => hiss(0.100, OFF, PALATE, (Rush::Sh, -7.0)),
            Phone::Zh => hiss(0.065, -13.0, PALATE, (Rush::Sh, -12.0)),
            Phone::M => ring(0.080, -5.0, HUM, LIPS),
            Phone::N => ring(0.075, -5.0, NN, TEETH),
            Phone::Ny => ring(0.105, -5.0, NG, PALATE),
            Phone::Ng => ring(0.075, -6.0, NG, BACK),
            Phone::L => ring(0.070, -4.0, ELL, [0.4, 0.3]),
            Phone::R => Form { long: 0.045, closed: 0.030, voice: -20.0, shut: 0.8, at: FRONT + 2, place: TEETH, pull: 0.5, ..still },
            Phone::Rr => Form { long: 0.135, ..Phone::R.form() },
        }
    }

    /// The same at `t` seconds into it, with its time stretched by `k`: the mouth's shutting and the
    /// voice, dB.
    fn now(self, f: &Form, t: f32, k: f32) -> (f32, f32) {
        // a roll is taps, 22 a second
        let t = if self == Phone::Rr { (t / k) % 0.045 * k } else { t };
        if t < f.closed * k {
            (f.shut, f.voice)
        } else {
            (0.0, f.after)
        }
    }
}

/// How much longer than in speech they may be in a slow line, and in a note of `room` seconds.
const SLOW: f32 = 1.3;
fn slow(room: f32) -> f32 {
    1.0 + (SLOW - 1.0) * ((room - 0.3) / 0.9).clamp(0.0, 1.0)
}

const BEFORE: usize = 6;
pub const AFTER: usize = 10;
/// Seconds the mouth sets off for a consonant before it is there.
const REACH: f32 = 0.045;
/// Most of a note its consonants may take.
const SHARE: f32 = 0.45;

/// What is sung on one note.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sung {
    /// Sounds ahead of the vowel.
    pub before: [Phone; BEFORE],
    /// The vowel held.
    pub vowel: Phone,
    /// Sounds at the end of the note: its own, then those that open the next syllable.
    pub after: [Phone; AFTER],
    /// The vowel of the note that follows in the same breath, if one does.
    pub next: Phone,
    /// Where in the note that one begins, 0..1.
    pub cut: f32,
    /// The note before sings `before` at its end; if that one did not play, they are still to be sung.
    pub led: bool,
    /// Nothing is sung on this note.
    pub rest: bool,
}

fn push(to: &mut [Phone], p: Phone) {
    let Some(i) = to.iter().position(|x| *x == Phone::None) else { return };
    // a doubled stop opens once
    if i == 0 || to[i - 1] != p || !p.stop() {
        to[i] = p;
    }
}

impl Sung {
    /// Puts the sounds of a syllable in their places.
    pub fn new(sounds: impl Iterator<Item = Phone>) -> Self {
        let mut s = Self { cut: 1.0, ..Self::default() };
        for p in sounds {
            match (s.vowel, p.vowel()) {
                (Phone::None, Some(_)) => s.vowel = p,
                (Phone::None, None) => push(&mut s.before, p),
                _ => push(&mut s.after, p),
            }
        }
        s
    }

    /// Seconds its first sounds take ahead of the beat; 0 where it opens with the vowel, or the note
    /// before has them.
    pub fn lead(&self) -> f32 {
        if self.led || self.before[0] == Phone::None {
            return 0.0;
        }
        self.before.iter().map(|p| p.form().long).sum::<f32>() * slow(9.0) + REACH
    }
}

/// A run of sounds being sung.
#[derive(Clone, Copy, Debug, Default)]
pub struct Talk {
    sounds: [Phone; AFTER],
    i: usize,
    t: f32,
    /// How much the sounds are pressed together.
    k: f32,
    /// The vowel it leads to; none: the last sound stays until the voice is gone.
    pub to: Phone,
}

/// What the mouth does this moment.
#[derive(Clone, Copy)]
pub struct Mouth {
    pub shut: f32,
    pub at: usize,
    pub voice: f32,
    pub place: [f32; 2],
    pub pull: f32,
    pub air: Option<(Rush, f32)>,
}

impl Talk {
    /// Sounds that lead to the vowel `to`, with `room` seconds for the note they share.
    pub fn new(sounds: &[Phone], to: Phone, room: f32) -> Self {
        let mut all = [Phone::None; AFTER];
        all[..sounds.len()].copy_from_slice(sounds);
        let long: f32 = all.iter().map(|p| p.form().long).sum();
        Self { sounds: all, i: 0, t: -REACH, k: (SHARE * room / long.max(1e-3)).clamp(0.3, slow(room)), to }
    }

    /// The same, with `room` seconds for its note.
    pub fn pressed(&self, room: f32) -> Self {
        Self::new(&self.sounds, self.to, room)
    }

    pub fn is_empty(&self) -> bool {
        self.sounds[0] == Phone::None
    }

    pub fn seconds(&self) -> f32 {
        self.sounds.iter().map(|p| p.form().long).sum::<f32>() * self.k + REACH
    }

    /// Moves on by `dt` seconds; `None` once all is sung.
    pub fn step(&mut self, dt: f32) -> Option<Mouth> {
        self.t += dt;
        let get = |i: usize| self.sounds.get(i).copied().unwrap_or_default();
        while get(self.i) != Phone::None && self.t >= get(self.i).form().long * self.k {
            self.t -= get(self.i).form().long * self.k;
            self.i += 1;
        }
        let p = get(self.i);
        if p == Phone::None {
            let last = get(self.i.wrapping_sub(1));
            if self.to != Phone::None || last == Phone::None {
                return None;
            }
            // nothing follows: the mouth stays as it is while the breath ends
            let f = last.form();
            let mute = f.voice < -7.0 || f.burst.is_some();
            return Some(Mouth {
                shut: f.shut,
                at: f.at,
                voice: if mute { OFF } else { f.voice },
                place: f.place,
                pull: f.pull,
                air: None,
            });
        }
        let f = p.form();
        if self.t < 0.0 {
            return Some(Mouth { shut: 0.0, at: f.at, voice: 0.0, place: f.place, pull: f.pull, air: None });
        }
        let (shut, voice) = p.now(&f, self.t, self.k);
        // the burst dies away within a few milliseconds
        let open = self.t - f.closed * self.k;
        let burst = f.burst.filter(|_| open >= 0.0).map(|(r, db)| (r, db - 8.7 * open / if f.voice > OFF { 0.006 } else { 0.014 }));
        Some(Mouth { shut, at: f.at, voice, place: f.place, pull: f.pull, air: burst.or(f.air) })
    }
}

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
    let chords: Vec<&[usize]> = order.chunk_by(|&a, &b| notes[a].ch == notes[b].ch && notes[b].step - notes[a].step < CHORD).collect();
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
        then.before.iter().filter(|p| **p != Phone::None).for_each(|p| push(&mut now.after, *p));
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

    #[test]
    fn sounds_take_less_of_a_short_note_and_stay_when_nothing_follows() {
        let long = |room: f32| Talk::new(&[Phone::S, Phone::P], Phone::A, room).seconds();
        assert!(long(0.2) < 0.2 && long(0.2) < long(0.5) && long(0.5) < long(3.0) && long(3.0) < 0.3);
        let mut t = Talk::new(&[Phone::S], Phone::None, 1.0);
        let last = (0..400).filter_map(|_| t.step(0.001)).last();
        assert!(last.is_some_and(|m| m.voice <= OFF && m.air.is_none()), "the voice does not come back after a last s");
        let mut t = Talk::new(&[Phone::S], Phone::A, 1.0);
        assert!((0..400).map(|_| t.step(0.001)).last().unwrap().is_none(), "before a vowel it does");
    }
}
