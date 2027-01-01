//! Latin as it is sung in church (the Roman pronunciation of the Liber Usualis): from the letters of
//! a syllable to its sounds.

use super::words::{Phone, Sung};

/// Whether a lyric only carries the last syllable on.
pub fn holds(s: &str) -> bool {
    s.chars().all(|c| matches!(c, '_' | '+' | '-' | '–' | '—' | '~') || c.is_whitespace())
}

/// Letters of `s` in plain lower case; `true` marks a vowel that stands apart (ë).
fn letters(s: &str, out: &mut Vec<(char, bool)>) {
    let from = out.len();
    for c in s.chars().flat_map(char::to_lowercase) {
        let (a, b, apart) = match c {
            'á' | 'à' | 'â' | 'ā' | 'ă' | 'ã' => ('a', None, false),
            'é' | 'è' | 'ê' | 'ē' | 'ĕ' => ('e', None, false),
            'í' | 'ì' | 'î' | 'ī' | 'ĭ' | 'y' | 'ý' => ('i', None, false),
            'ó' | 'ò' | 'ô' | 'ō' | 'ŏ' => ('o', None, false),
            'ú' | 'ù' | 'û' | 'ū' | 'ŭ' => ('u', None, false),
            'ä' => ('a', None, true),
            'ë' => ('e', None, true),
            'ï' | 'ÿ' => ('i', None, true),
            'ö' => ('o', None, true),
            'ü' => ('u', None, true),
            'æ' | 'ǽ' => ('a', Some('e'), false),
            'œ' => ('o', Some('e'), false),
            c if c.is_ascii_lowercase() => (c, None, false),
            _ => continue,
        };
        out.push((a, apart));
        out.extend(b.map(|b| (b, false)));
    }
    // two vowels on either side of a hyphen are not one
    if let Some(first) = out.get_mut(from) {
        first.1 = true;
    }
}

/// The sounds of the syllable `now`. `prev` and `next` are the lyrics around it, which matter where a
/// hyphen joins them into one word.
pub fn syllable(prev: Option<&str>, now: &str, next: Option<&str>) -> Sung {
    let hyphen = ['-', '–', '—'];
    let mut w = Vec::with_capacity(24);
    if let Some(p) = prev.filter(|p| p.ends_with(hyphen) || now.starts_with(hyphen)) {
        letters(p, &mut w);
    }
    let from = w.len();
    letters(now, &mut w);
    let to = w.len();
    if let Some(n) = next.filter(|n| now.ends_with(hyphen) || n.starts_with(hyphen)) {
        letters(n, &mut w);
    }
    let mut out = Vec::with_capacity(8);
    sounds(&w, |i, p| {
        if (from..to).contains(&i) {
            out.push(p);
        }
    });
    Sung::new(out.into_iter())
}

/// Hands every sound of a word to `f`, with the place of the letter it begins at.
fn sounds(w: &[(char, bool)], mut f: impl FnMut(usize, Phone)) {
    use Phone::*;
    let at = |i: usize| w.get(i).map_or(' ', |c| c.0);
    let vowel = |i: usize| matches!(at(i), 'a' | 'e' | 'i' | 'o' | 'u');
    let pair = |i: usize| w.get(i + 1) == Some(&('e', false)) && matches!(at(i), 'a' | 'o');
    // e, i, ae and oe soften the c and g before them
    let soft = |i: usize| matches!(at(i), 'e' | 'i') || pair(i);
    let mut i = 0;
    while i < w.len() {
        let c = at(i);
        let mut say = |p: &[Phone]| p.iter().for_each(|p| f(i, *p));
        let mut used = 1;
        match c {
            _ if pair(i) => {
                say(&[E]);
                used = 2;
            }
            'a' => say(&[A]),
            'e' => say(&[E]),
            'o' => say(&[O]),
            'i' if vowel(i + 1) && !w[i + 1].1 && (i == 0 || vowel(i - 1)) => say(&[J]),
            'i' => say(&[I]),
            'u' if vowel(i + 1) && i > 0 && (at(i - 1) == 'q' || (i > 1 && at(i - 1) == 'g' && at(i - 2) == 'n')) => say(&[W]),
            'u' if vowel(i + 1) && i == 0 => say(&[V]),
            'u' => say(&[U]),
            'j' => say(&[J]),
            'c' if at(i + 1) == 'h' => {
                say(&[K]);
                used = 2;
            }
            'c' if soft(i + 1) => say(&[T, Sh]),
            'c' if at(i + 1) == 'c' && soft(i + 2) => say(&[T]),
            'c' | 'k' | 'q' => say(&[K]),
            's' if at(i + 1) == 'c' && soft(i + 2) => {
                say(&[Sh]);
                used = 2;
            }
            's' if i > 0 && vowel(i - 1) && vowel(i + 1) => say(&[Z]),
            's' => say(&[S]),
            'x' if at(i + 1) == 'c' && soft(i + 2) => {
                say(&[K, Sh]);
                used = 2;
            }
            'x' => say(&[K, S]),
            'g' if at(i + 1) == 'n' => {
                say(&[Ny]);
                used = 2;
            }
            'g' if soft(i + 1) => say(&[D, Zh]),
            'g' => say(&[G]),
            't' if at(i + 1) == 'h' => {
                say(&[T]);
                used = 2;
            }
            't' if i > 0 && at(i + 1) == 'i' && vowel(i + 2) && !matches!(at(i - 1), 's' | 'x' | 't') => say(&[T, S]),
            't' => say(&[T]),
            'p' if at(i + 1) == 'h' => {
                say(&[F]);
                used = 2;
            }
            'p' => say(&[P]),
            'b' => say(&[B]),
            'd' => say(&[D]),
            'f' => say(&[F]),
            'v' | 'w' => say(&[V]),
            'z' => say(&[D, Z]),
            'l' => say(&[L]),
            'm' => say(&[M]),
            'n' if matches!(at(i + 1), 'k' | 'q' | 'x') || matches!(at(i + 1), 'c' | 'g') && !soft(i + 2) => say(&[Ng]),
            'n' => say(&[N]),
            'r' if at(i + 1) == 'r' => {}
            'r' if i == 0 || at(i - 1) == 'r' => say(&[Rr]),
            'r' => say(&[R]),
            // mihi, nihil
            'h' if i > 1 && at(i - 1) == 'i' && at(i + 1) == 'i' && matches!(at(i - 2), 'm' | 'n') => say(&[K]),
            _ => {}
        }
        i += used;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sounds of a hyphenated word, a syllable at a time.
    fn say(word: &str) -> String {
        let parts: Vec<String> = word.split_inclusive('-').map(str::to_string).collect();
        let one = |i: usize| {
            let get = |i: usize| parts.get(i).map(String::as_str);
            let s = syllable(i.checked_sub(1).and_then(get), &parts[i], get(i + 1));
            let all = s.before.iter().chain([&s.vowel]).chain(&s.after);
            all.filter(|p| **p != Phone::None).map(|p| format!("{p:?}").to_lowercase()).collect::<Vec<_>>().join(" ")
        };
        (0..parts.len()).map(one).collect::<Vec<_>>().join(" . ")
    }

    #[test]
    fn church_latin_is_read_as_it_is_sung() {
        for (word, sounds) in [
            ("A-ve", "a . v e"),
            ("ve-rum", "v e . r u m"),
            ("cor-pus", "k o r . p u s"),
            ("cae-li", "t sh e . l i"),
            ("cœ-li", "t sh e . l i"),
            ("re-gi-na", "rr e . d zh i . n a"),
            ("A-gnus", "a . ny u s"),
            ("Ag-nus", "a ny . u s"),
            ("gra-ti-a", "g r a . t s i . a"),
            ("ho-sti-a", "o . s t i . a"),
            ("ex-cel-sis", "e k sh . e l . s i s"),
            ("pax", "p a k s"),
            ("qui", "k w i"),
            ("san-guis", "s a ng . g w i s"),
            ("mi-hi", "m i . k i"),
            ("ni-hil", "n i . k i l"),
            ("ter-ra", "t e . rr a"),
            ("ec-ce", "e t . t sh e"),
            ("lau-da-mus", "l a u . d a . m u s"),
            ("De-us", "d e . u s"),
            ("al-le-lu-ia", "a l . l e . l u . j a"),
            ("Je-su", "j e . z u"),
            ("Ie-su", "j e . z u"),
            ("sci-en-ti-a", "sh i . e n . t s i . a"),
            ("pa-cem", "p a . t sh e m"),
            ("Chri-ste", "k r i . s t e"),
            ("mí-se-ré-re", "m i . z e . r e . r e"),
            ("Mi-cha-ël", "m i . k a . e l"),
            ("Is-ra-el", "i s . r a . e l"),
            ("Pha-ra-o", "f a . r a . o"),
        ] {
            assert_eq!(say(word), sounds, "{word}");
        }
    }

    #[test]
    fn what_is_no_word_holds() {
        assert!(["", "_", "+", "-", " "].iter().all(|s| holds(s)) && !holds("a-"));
        assert_eq!(syllable(None, "123 ♪", None), Sung::new(std::iter::empty()));
    }
}
