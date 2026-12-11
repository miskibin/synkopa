//! The phonemizer/timing layer: per-note lyrics become phoneme groups, the
//! bank's duration model predicts per-phone lengths inside each group, and the
//! groups are stretched onto the note grid with the ms→frame convention the
//! models were trained on (cumulative boundaries, half-even ties). The
//! renderer's truncated head — a fixed 8-frame SP plus the first word's
//! predicted leading consonants, the rest of the 500 ms pad dropped — is part
//! of this layer.
//!
//! Every rule here was validated in the M0 spike against OpenUtau 0.1.576's
//! own tensor caches and its audible reference render ("you are my sunshine",
//! Chiaki bank): vowel groups (`SP` + leading consonants of the first note, a
//! group starting at each later note's first vowel, its consonants joining the
//! previous group), group-0 consonants keeping their predicted milliseconds
//! anchored to end at the first note, later groups stretched proportionally,
//! one cumulative rounding pass.

use crate::{boundary, VoiceNote, HEAD_FRAMES, PAD_MS, TAIL_FRAMES};

/// Per-note g2p output.
pub(crate) struct NotePhones {
    pub phones: Vec<String>,
    /// Lyric `-`: the note renders as SP (silence).
    pub rest: bool,
    /// Lyric `br`: the note renders as AP (breath).
    pub breath: bool,
}

/// One phoneme of a group: its base symbol (`aa`, `SP`, `AP`) and whether it
/// is a special (`SP`/`AP`, language id 0). The group — not the phone —
/// carries the score tone (the duration model's per-group pitch).
#[derive(Clone)]
pub(crate) struct GroupPhone {
    pub symbol: String,
    pub special: bool,
}

/// A vowel group: the unit the duration model aligns over. Group 0 is the
/// phrase head (`SP` + note 0's leading consonants); every other group starts
/// at a note's first vowel (or is a rest/breath note), and a note's
/// pre-vowel consonants join the previous group — they are sung inside the
/// previous note's span.
pub(crate) struct Group {
    pub phones: Vec<GroupPhone>,
    /// The note the group sings (the note of the vowel that started it); the
    /// head group returns `None`.
    pub note: Option<usize>,
}

/// ARPAPlus's `Process` replacement rules that apply to any bank
/// (DiffSingerARPAPlusEnglishPhonemizer.Process): a syllabic `n dx` coalesces
/// to `n` when the bank knows both, and `ax` falls back to `ah` when the bank
/// lacks it. The bank-conditional `q`/`cl`/`vf` voiceless-fill rules are not
/// ported; Chiaki-class banks resolve them to plain `q` anyway.
pub(crate) fn replace_phonemes(phones: Vec<String>, has: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::with_capacity(phones.len());
    let mut i = 0;
    while i < phones.len() {
        if phones[i] == "ax" && !has("ax") && has("ah") {
            out.push("ah".to_string());
            i += 1;
            continue;
        }
        if phones.len() - i >= 2 && phones[i] == "n" && has("n") && phones[i + 1] == "dx" && has("dx") {
            out.push("n".to_string());
            i += 2;
            continue;
        }
        // a doubled consonant the bank can't name but whose single-letter twin
        // it has (ARPAbet spells the same sound both `hh` and `h`): map over
        let sym = phones[i].as_str();
        if !has(sym) && sym.len() == 2 {
            let mut doubled = sym.chars();
            let (a, b) = (doubled.next(), doubled.next());
            if a.is_some_and(|c| c.is_ascii_alphabetic()) && a == b && has(&sym[..1]) {
                out.push(sym[..1].to_string());
                i += 1;
                continue;
            }
        }
        // a symbol the bank cannot name is dropped, like OpenUtau's phonemizer
        // filters singer-unsupported symbols (Chiaki has no /h/ at all) — the
        // word sings without it; render_voice errors when a word loses ALL of
        // its phones
        if has(sym) {
            out.push(phones[i].clone());
        }
        i += 1;
    }
    out
}

/// Groups for a phrase. `notes` must be non-empty and the first note must
/// carry a lyric (a phrase cannot start by carrying a vowel that does not
/// exist). `is_vowel` classifies base symbols (the g2p's phones.txt types).
pub(crate) fn build_groups(notes: &[NotePhones], is_vowel: &dyn Fn(&str) -> bool) -> Result<Vec<Group>, String> {
    if notes.is_empty() {
        return Err("the phrase has no notes".to_string());
    }
    if notes[0].rest {
        return Err("the phrase cannot start with a rest".to_string());
    }
    // a leading breath sings its AP; only a carry has nothing to start from
    if notes[0].phones.is_empty() && !notes[0].breath {
        return Err("the first note needs a lyric (nothing to carry a vowel from)".to_string());
    }
    let mut groups: Vec<Group> = vec![Group { phones: vec![GroupPhone { symbol: "SP".to_string(), special: true }], note: None }];
    // the last group that sang a vowel (never an SP/AP padding group): a carry
    // extends it, and a carry that follows a rest or a breath restarts it
    let mut vowel_group: Option<usize> = None;
    for (w, note) in notes.iter().enumerate() {
        if note.rest {
            groups.push(Group { phones: vec![GroupPhone { symbol: "SP".to_string(), special: true }], note: Some(w) });
            continue;
        }
        if note.breath {
            groups.push(Group { phones: vec![GroupPhone { symbol: "AP".to_string(), special: true }], note: Some(w) });
            continue;
        }
        if note.phones.is_empty() {
            // a carry extends the previous syllable's vowel — but across a
            // rest or a breath there is no vowel to extend into, so the
            // syllable restarts here: its vowel group sings again over this
            // note's span (a vowel-less phrase still errors below)
            match vowel_group {
                Some(_) if groups.last().is_some_and(|g| g.phones.iter().all(|p| !p.special)) => {}
                Some(idx) => {
                    groups.push(Group { phones: groups[idx].phones.clone(), note: Some(w) });
                    continue;
                }
                None => {
                    return Err("the first note needs a lyric (nothing to carry a vowel from)".to_string());
                }
            }
            continue; // contiguous carry: its span extends that group
        }
        let vowel = note.phones.iter().position(|p| is_vowel(p)).unwrap_or(note.phones.len() - 1);
        for (i, ph) in note.phones.iter().enumerate() {
            let entry = GroupPhone { symbol: ph.clone(), special: false };
            if i < vowel {
                if w == 0 {
                    groups[0].phones.push(entry);
                } else {
                    groups.last_mut().unwrap().phones.push(entry);
                }
            } else if i == vowel {
                groups.push(Group { phones: vec![entry], note: Some(w) });
            } else {
                groups.last_mut().unwrap().phones.push(entry);
            }
        }
        vowel_group = Some(groups.len() - 1);
    }
    Ok(groups)
}

/// Grid span of each group: from its own note's start to the next group's
/// note's start (carried notes extend the previous group); the head group
/// spans the pad; the last group runs to the phrase end. Also the duration
/// model's `word_dur` budgets (head first at the pad).
pub(crate) fn group_spans(groups: &[Group], note_frames: &[i64], pad_frames: i64) -> Vec<i64> {
    let mut starts: Vec<i64> = vec![pad_frames];
    let mut acc = pad_frames;
    for f in note_frames {
        acc += f;
        starts.push(acc);
    }
    groups
        .iter()
        .enumerate()
        .map(|(g, group)| match (group.note, groups.get(g + 1).and_then(|next| next.note)) {
            (None, _) => pad_frames,
            (Some(w), Some(next_w)) => starts[next_w] - starts[w],
            (Some(w), None) => starts[note_frames.len()] - starts[w],
        })
        .collect()
}

/// A timed phoneme segment of the final phrase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seg {
    pub token: i64,
    pub lang: i64,
    pub frames: i64,
}

/// Maps a group phone to its bank token id and language id.
pub(crate) type TokenResolve<'a> = &'a dyn Fn(&GroupPhone) -> Result<(i64, i64), String>;

/// The aligned phrase plus the length of its rendered head (fixed SP + the
/// first word's consonants) — the melody grid starts notes after it.
pub(crate) struct Alignment {
    pub segs: Vec<Seg>,
    pub head_total: i64,
}

/// Stretch the duration model's per-phone predictions onto the note grid.
/// `pred` is one value per group phone in order (the `dur.onnx` output, in
/// frames at the model's own scale); `note_frames` are the score spans of all
/// notes (carry notes included); `resolve` maps a group phone to its
/// (token, language id).
pub(crate) fn align(
    pred: &[f32],
    groups: &[Group],
    note_frames: &[i64],
    frame_ms: f64,
    resolve: TokenResolve<'_>,
) -> Result<Alignment, String> {
    let total_phones: usize = groups.iter().map(|g| g.phones.len()).sum();
    if pred.len() != total_phones {
        return Err(format!("duration model predicted {} values for {total_phones} phones", pred.len()));
    }
    let pad_frames = boundary(PAD_MS, frame_ms);
    let spans = group_spans(groups, note_frames, pad_frames);

    // Predicted ms per phone. Group 0: SP is a placeholder (0 ms — the
    // renderer truncates it to the fixed head), note 0's consonants keep their
    // predicted length (dur.onnx speaks frames; convert to ms). Later groups:
    // proportional stretch over the group span (OpenUtau's stretch anchoring).
    let mut phone_ms: Vec<f64> = Vec::with_capacity(total_phones);
    let mut idx = 0usize;
    for (g, group) in groups.iter().enumerate() {
        let count = group.phones.len();
        if g == 0 {
            for (pi, phone) in group.phones.iter().enumerate() {
                phone_ms.push(if pi == 0 && phone.special { 0.0 } else { pred[idx + pi] as f64 * frame_ms });
            }
        } else {
            let sum: f64 = pred[idx..idx + count].iter().map(|v| *v as f64).sum();
            let ratio = spans[g] as f64 * frame_ms / sum.max(1e-6);
            for pi in 0..count {
                phone_ms.push(pred[idx + pi] as f64 * ratio);
            }
        }
        idx += count;
    }

    // One cumulative rounding pass ms → frames over the whole phrase (the
    // training-data convention), then the head truncation.
    let mut segs: Vec<Seg> = Vec::with_capacity(total_phones + 1);
    let mut head_cums: Vec<f64> = Vec::new();
    let mut cum = 0.0f64;
    let mut prev = 0i64;
    let mut idx = 0usize;
    for (g, group) in groups.iter().enumerate() {
        for (pi, phone) in group.phones.iter().enumerate() {
            cum += phone_ms[idx + pi];
            let b = boundary(cum, frame_ms);
            let frames = (b - prev).max(1);
            // advance by the frames EMITTED, not the rounded boundary: a phone
            // floored to one frame must not eat the next phone's budget
            prev += frames;
            if g == 0 && pi > 0 && !group.phones[pi].special {
                head_cums.push(cum);
            }
            let (token, lang) = resolve(phone)?;
            segs.push(Seg { token, lang, frames });
        }
        idx += group.phones.len();
    }

    // The renderer's truncated head: SP fixed at `HEAD_FRAMES`, note 0's
    // consonants keep their predicted length anchored to end at note 0's grid
    // start, the remainder of the pad is dropped (M0, ou15/ou19 — measured
    // against OpenUtau's cached mel).
    segs[0].frames = HEAD_FRAMES;
    let mut prev_head = HEAD_FRAMES;
    for (k, cum_k) in head_cums.iter().enumerate() {
        let b = boundary(HEAD_FRAMES as f64 * frame_ms + cum_k, frame_ms);
        segs[k + 1].frames = (b - prev_head).max(1);
        prev_head = b;
    }
    // the melody starts where the emitted head ENDS — the rounded boundary
    // can sit a frame before the frames the minimums actually emitted
    let head_total = HEAD_FRAMES + head_cums.iter().zip(&segs[1..1 + head_cums.len()]).map(|(_, seg)| seg.frames).sum::<i64>();
    let (tail_token, tail_lang) = resolve(&GroupPhone { symbol: "SP".to_string(), special: true })?;
    segs.push(Seg { token: tail_token, lang: tail_lang, frames: TAIL_FRAMES });
    Ok(Alignment { segs, head_total })
}

/// The flat score melody on every mel frame (OpenUtau's "Create flat pitches"):
/// the note span a frame sits in decides the pitch — consonants sung inside
/// note k's span get note k's tone, head frames get note 0's, and the tail
/// frames past the last note hold the last note's tone. Rest notes pass 0.0
/// (silent frames).
pub(crate) fn flat_melody(note_melody: &[f32], note_frames: &[i64], head_total: i64, n_frames: usize) -> Vec<f32> {
    let mut starts: Vec<i64> = vec![head_total];
    let mut acc = head_total;
    for f in note_frames {
        acc += f;
        starts.push(acc);
    }
    let mut span = 0usize;
    (0..n_frames)
        .map(|i| {
            while span + 1 < starts.len() && starts[span + 1] <= i as i64 {
                span += 1;
            }
            let span = span.min(note_melody.len() - 1);
            note_melody[span]
        })
        .collect()
}

/// Score spans in mel frames: cumulative boundaries in ms, one half-even
/// rounding pass — 500 ms quarter notes at 120 BPM give [44, 43, 43, 43, 64].
pub(crate) fn note_frames(notes: &[VoiceNote], frame_ms: f64) -> Vec<i64> {
    let mut cum = 0.0f64;
    let mut prev = 0i64;
    notes
        .iter()
        .map(|n| {
            cum += n.dur_s * 1000.0;
            let b = boundary(cum, frame_ms);
            let frames = (b - prev).max(1);
            // advance by the frames EMITTED, not the rounded boundary: a phone
            // floored to one frame must not eat the next phone's budget
            prev += frames;
            frames
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_vowel(p: &str) -> bool {
        ["aa", "ae", "ah", "ao", "aw", "ay", "eh", "er", "ey", "ih", "iy", "ow", "oy", "uh", "uw", "ax"].contains(&p)
    }

    fn resolve(p: &GroupPhone) -> Result<(i64, i64), String> {
        // Test token map: SP=2, AP=1, en/aa=10 …
        let token = match p.symbol.as_str() {
            "SP" => 2,
            "AP" => 1,
            s => 10 + s.chars().map(|c| c as usize).sum::<usize>() as i64 % 90,
        };
        Ok((token, if p.special { 0 } else { 3 }))
    }

    const FRAME_MS: f64 = 512.0 / 44100.0 * 1000.0;

    fn note(phones: &[&str]) -> NotePhones {
        NotePhones { phones: phones.iter().map(|s| s.to_string()).collect(), rest: false, breath: false }
    }

    #[test]
    fn groups_follow_the_vowel_rules() {
        // "you are my sunshine": y joins the head group with SP; every later
        // note's pre-vowel consonant joins the previous group.
        let notes = [note(&["y", "uw"]), note(&["aa", "r"]), note(&["m", "ay"]), note(&["s", "ah", "n"]), note(&["sh", "ay", "n"])];
        let groups = build_groups(&notes, &is_vowel).unwrap();
        let symbols: Vec<Vec<&str>> = groups.iter().map(|g| g.phones.iter().map(|p| p.symbol.as_str()).collect()).collect();
        // Later notes' onset consonants join the previous vowel's group (they
        // are sung inside that note's span), so "sun"'s s rides the "ay"
        // group and "shine"'s sh the "ah" group.
        assert_eq!(
            symbols,
            vec![vec!["SP", "y"], vec!["uw"], vec!["aa", "r", "m"], vec!["ay", "s"], vec!["ah", "n", "sh"], vec!["ay", "n"]]
        );
        assert_eq!(groups[0].note, None);
        assert_eq!(groups[2].note, Some(1));
        assert_eq!(groups[3].note, Some(2)); // "ay" of "my" owns its group
        assert_eq!(groups[4].note, Some(3)); // "ah" of "sun" owns its group
    }

    #[test]
    fn rest_and_breath_notes_get_their_own_groups() {
        let notes = [
            note(&["aa"]),
            NotePhones { phones: vec![], rest: true, breath: false },
            NotePhones { phones: vec![], rest: false, breath: true },
        ];
        let groups = build_groups(&notes, &is_vowel).unwrap();
        let symbols: Vec<Vec<&str>> = groups.iter().map(|g| g.phones.iter().map(|p| p.symbol.as_str()).collect()).collect();
        assert_eq!(symbols, vec![vec!["SP"], vec!["aa"], vec!["SP"], vec!["AP"]]);
        assert_eq!(groups[2].note, Some(1));
        assert_eq!(groups[3].note, Some(2));
    }

    /// A leading BREATH sings its AP — it is not the empty-phone carry that
    /// cannot start a phrase (the bake of `br` + a word works).
    #[test]
    fn a_leading_breath_starts_the_phrase() {
        let notes = [NotePhones { phones: vec![], rest: false, breath: true }, note(&["aa"])];
        let groups = build_groups(&notes, &is_vowel).unwrap();
        let symbols: Vec<Vec<&str>> = groups.iter().map(|g| g.phones.iter().map(|p| p.symbol.as_str()).collect()).collect();
        // the head SP pad, the breath's AP, then the word
        assert_eq!(symbols, vec![vec!["SP"], vec!["AP"], vec!["aa"]]);
    }

    #[test]
    fn a_phrase_cannot_start_without_a_lyric() {
        let notes = [NotePhones { phones: vec![], rest: false, breath: false }, note(&["aa"])];
        assert!(build_groups(&notes, &is_vowel).is_err());
        assert!(build_groups(&[], &is_vowel).is_err());
        let resting = [NotePhones { phones: vec![], rest: true, breath: false }];
        assert!(build_groups(&resting, &is_vowel).is_err());
    }

    /// The reference phrase, with OpenUtau's cached duration predictions
    /// (ph_dur_pred[1,13] from the M0 tensorcache comparison): the head must
    /// come out as [SP 8][y 8] = 16 frames, and every group's frames must land
    /// on its note's span ±1.
    #[test]
    fn alignment_reproduces_the_reference_head_and_spans() {
        let notes = [note(&["y", "uw"]), note(&["aa", "r"]), note(&["m", "ay"]), note(&["s", "ah", "n"]), note(&["sh", "ay", "n"])];
        let groups = build_groups(&notes, &is_vowel).unwrap();
        let note_frames = [44, 43, 43, 43, 64];
        let pred = [36.36, 7.7, 44.3, 23.15, 11.94, 9.42, 25.12, 15.32, 18.75, 7.59, 15.99, 51.37, 21.8];
        let a = align(&pred, &groups, &note_frames, FRAME_MS, &resolve).unwrap();
        assert_eq!(a.segs.len(), 14); // 13 phones + tail SP
        assert_eq!((a.segs[0].frames, a.segs[1].frames, a.head_total), (HEAD_FRAMES, 8, 16));
        // "uw" (group 1) fills note 0's 44 frames; the vowel groups land on
        // their note spans ±1 frame of rounding.
        assert_eq!(a.segs[2].frames, 44);
        for (g, group) in groups.iter().enumerate().skip(1) {
            let start: usize = groups[..g].iter().map(|x| x.phones.len()).sum();
            let sum: i64 = a.segs[start..].iter().take(group.phones.len()).map(|s| s.frames).sum();
            let expect = note_frames[group.note.unwrap()];
            assert!((sum - expect).abs() <= 1, "group {g}: {sum} vs {expect}");
        }
        // The tail closes the phrase.
        assert_eq!(*a.segs.last().unwrap(), Seg { token: 2, lang: 0, frames: TAIL_FRAMES });
    }

    #[test]
    fn flat_melody_fills_every_frame_from_the_score_grid() {
        let head = 16;
        let frames = [44, 43, 43, 43, 64];
        let melody = flat_melody(&[67.0, 64.0, 64.0, 64.0, 60.0], &frames, head, 16 + 237 + 8);
        assert_eq!(melody.len(), 261);
        // Head frames sing note 0; each note span its own tone; tail the last.
        assert!(melody[..16].iter().all(|m| *m == 67.0));
        assert!(melody[16..60].iter().all(|m| *m == 67.0));
        assert!(melody[60..103].iter().all(|m| *m == 64.0));
        assert!(melody[253..].iter().all(|m| *m == 60.0));
        // A rest note's span is silent (note 0 sings its 10 frames [8..18],
        // the rest [18..38], the tail holds the last note's silence).
        let with_rest = flat_melody(&[67.0, 0.0], &[10, 20], 8, 8 + 30 + 8);
        assert!(with_rest[..8].iter().all(|m| *m == 67.0));
        assert!(with_rest[8..18].iter().all(|m| *m == 67.0));
        assert!(with_rest[18..].iter().all(|m| *m == 0.0));
    }

    #[test]
    fn score_frames_use_the_cumulative_convention() {
        let notes: Vec<VoiceNote> = [500.0, 500.0, 500.0, 500.0, 750.0]
            .into_iter()
            .map(|ms| VoiceNote { lyric: Some("la".into()), midi: 60.0, dur_s: ms / 1000.0 })
            .collect();
        assert_eq!(note_frames(&notes, FRAME_MS), [44, 43, 43, 43, 64]);
    }

    #[test]
    fn phoneme_replacements() {
        let has = |s: &str| ["w", "ih", "n", "dx", "er", "ah", "h", "ae", "t"].contains(&s); // no "ax", no "hh", no "zh"
        assert_eq!(replace_phonemes(vec!["w".into(), "ih".into(), "n".into(), "dx".into(), "er".into()], &has), ["w", "ih", "n", "er"]);
        assert_eq!(replace_phonemes(vec!["ax".into()], &has), ["ah"]);
        let has_ax = |s: &str| s == "ax";
        assert_eq!(replace_phonemes(vec!["ax".into()], &has_ax), ["ax"]);
        // the doubled consonant maps to its single twin (ARPAbet's `hh` = `h`);
        // a symbol the bank cannot name at all is dropped, like OpenUtau's
        // phonemizer filters singer-unsupported symbols (Chiaki has no /h/)
        assert_eq!(replace_phonemes(vec!["hh".into(), "ae".into(), "t".into()], &has), ["h", "ae", "t"]);
        assert_eq!(replace_phonemes(vec!["zh".into(), "ih".into()], &has), ["ih"]);
    }
}
