//! Which letter a sounding pitch is written with. A MIDI key says nothing about it (61 is C♯
//! or D♭), so the choice is made from the key signature and the notes around it.
//!
//! The method is Meredith's ps13 (stage 1): every pitch class sounding near a note votes, as
//! if it were the tonic, for the letter the harmonic chromatic scale on that tonic gives the
//! note; the letter with the most votes wins. The tonics' own names come from the key
//! signature, which also votes, so a bare melody still reads in its key.

/// Diatonic steps above a tonic for each semitone of the harmonic chromatic scale
/// (m2 M2 m3 M3 P4 A4 P5 m6 M6 m7 M7).
const HARMONIC_STEP: [i32; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
/// Notes before and after a note that vote on its name.
const BEFORE: usize = 10;
const AFTER: usize = 42;
/// What the key's tonic counts for, in notes.
const KEY_VOTE: f32 = 4.0;

const LETTER_PC: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Letter of a line-of-fifths position (F C G D A E B, C = 0).
const FIFTHS_LETTER: [i32; 7] = [3, 0, 4, 1, 5, 2, 6];

/// The letter a pitch class takes in a key, by the line of fifths: the key's own notes, the
/// raised degrees on the sharp side and the lowered ones on the flat side.
fn letter_in_key(pc: i32, fifths: i32, minor: bool) -> i32 {
    // C major spans E♭ … G♯, A minor B♭ … D♯ (its leading tones are written as sharps)
    let low = fifths - if minor { 2 } else { 3 };
    // a pitch class sits every twelve fifths; `pc * 7` is one of its positions (C = 0)
    let at = low + (pc * 7 - low).rem_euclid(12);
    FIFTHS_LETTER[(at + 1).rem_euclid(7) as usize]
}

/// The alteration that turns `letter` into pitch class `pc`, −2..=2 (0 when none does).
fn alter_of(pc: i32, letter: i32) -> i32 {
    (pc - LETTER_PC[letter as usize] + 6).rem_euclid(12) - 6
}

/// Letter, alteration and octave of a key under the name chosen for it, a place on the line of
/// fifths ([`crate::model::Note::spell`]); `None` when that name is another pitch's by now.
pub fn chosen(midi: u8, spell: i8) -> Option<(u8, i8, i8)> {
    let f = spell as i32;
    if !crate::model::NOTE_SPELL.contains(&spell) || (f * 7 - midi as i32).rem_euclid(12) != 0 {
        return None;
    }
    let alter = (f + 1).div_euclid(7);
    Some((FIFTHS_LETTER[(f + 1).rem_euclid(7) as usize] as u8, alter as i8, ((midi as i32 - alter).div_euclid(12) - 1) as i8))
}

/// Letter (0 = C), alteration and octave (C4 = 60) of each key in `midi`, which is in playing
/// order. `minor` is the mode of the key the signature stands for.
pub fn spell_all(midi: &[u8], fifths: i8, minor: bool) -> Vec<(u8, i8, i8)> {
    let f = fifths as i32;
    let names: [i32; 12] = std::array::from_fn(|pc| letter_in_key(pc as i32, f, minor));
    let tonic = (f * 7 + if minor { 9 } else { 0 }).rem_euclid(12) as usize;
    let mut count = [0f32; 12];
    for &m in midi.iter().take(AFTER) {
        count[m as usize % 12] += 1.0;
    }
    let mut out = Vec::with_capacity(midi.len());
    for (i, &m) in midi.iter().enumerate() {
        if i + AFTER < midi.len() + 1 && i > 0 {
            count[midi[i + AFTER - 1] as usize % 12] += 1.0;
        }
        if i > BEFORE {
            count[midi[i - BEFORE - 1] as usize % 12] -= 1.0;
        }
        let pc = m as i32 % 12;
        let mut votes = [0f32; 7];
        for t in 0..12usize {
            let w = count[t] + if t == tonic { KEY_VOTE } else { 0.0 };
            if w > 0.0 {
                votes[((names[t] + HARMONIC_STEP[(pc - t as i32).rem_euclid(12) as usize]).rem_euclid(7)) as usize] += w;
            }
        }
        // a letter more than a double accidental away cannot carry the pitch; a double one
        // has to beat the plain name clearly
        let mut best = (names[pc as usize], f32::MIN);
        for l in 0..7i32 {
            let a = alter_of(pc, l).abs();
            if a > 2 {
                continue;
            }
            let v = votes[l as usize] * if a == 2 { 0.7 } else { 1.0 } + if l == names[pc as usize] { 0.01 } else { 0.0 };
            if v > best.1 {
                best = (l, v);
            }
        }
        let alter = alter_of(pc, best.0);
        // the octave belongs to the letter: B♯3 sounds as C4, C♭5 as B4
        let octave = (m as i32 - alter).div_euclid(12) - 1;
        out.push((best.0 as u8, alter as i8, octave as i8));
    }
    out
}
