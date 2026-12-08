//! English grapheme-to-phoneme conversion for the ARPAbet-plus phoneme set:
//! a dictionary trie for known words plus a small ONNX seq2seq model for
//! unknown ones. A Rust port of OpenUtau's MIT `G2pDictionary`, `G2pPack` and
//! `ArpabetPlusG2p` (OpenUtau.Core/Api/G2pDictionary.cs, Api/G2pPack.cs,
//! G2p/ArpabetPlusG2p.cs at 0.1.576), including the stress-digit strip, the
//! greedy autoregressive decode and the prediction cache. The data pack is
//! OpenUtau's `g2p-arpabet-plus.zip` (dict.txt, phones.txt, g2p.onnx); it is
//! user-installed like the voicebanks themselves (the bank manager, M1b, wires
//! the download), never bundled.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;

/// Decoder-table alignment: the C# tables start with four unused slots, and
/// grapheme indexes count from the full table (so `'` is 4, `a` is 6).
const GRAPHENE_TABLE_SKIP: usize = 4;

#[derive(Clone, Default)]
struct TrieNode {
    children: HashMap<char, TrieNode>,
    symbols: Option<Arc<[String]>>,
}

#[derive(Clone, Copy)]
struct GraphemeIndex {
    ch: char,
    index: i32,
}

/// The grapheme→index table of ArpabetPlusG2p (letters only; indexes align
/// with the phoneme decoder table).
fn grapheme_indexes() -> Vec<GraphemeIndex> {
    let mut table: Vec<GraphemeIndex> = Vec::new();
    let mut i = GRAPHENE_TABLE_SKIP as i32;
    for g in ["'", "-"] {
        table.push(GraphemeIndex { ch: g.chars().next().unwrap(), index: i });
        i += 1;
    }
    for ch in b'a'..=b'z' {
        table.push(GraphemeIndex { ch: ch as char, index: i });
        i += 1;
    }
    for ch in b'A'..=b'Z' {
        table.push(GraphemeIndex { ch: ch as char, index: i });
        i += 1;
    }
    table
}

/// English g2p. Share it (`Arc`) rather than cloning: the ONNX session and
/// caches are meant to be reused.
pub struct G2pEn {
    root: TrieNode,
    /// The phoneme decoder table (index → symbol, e.g. 6 → "aa").
    phonemes: Vec<String>,
    /// phones.txt symbol → is-vowel, stress digits already stripped.
    vowel_types: HashMap<String, bool>,
    /// Semivowels and liquids (`y`, `w`, `l`, `r`): they join the preceding
    /// vowel's group in the phonemizer.
    glides: std::collections::HashSet<String>,
    session: Option<Mutex<ort::session::Session>>,
    /// Keeps the ONNX Runtime environment alive for as long as the session.
    _env: Option<ort::environment::Environment>,
    cache: Mutex<HashMap<String, Arc<[String]>>>,
}

impl G2pEn {
    /// Load from an unpacked `g2p-arpabet-plus` pack: `dict.txt` (word␣␣phones
    /// lines, `;;;` comments), `phones.txt` (symbol␣type lines) and optionally
    /// `g2p.onnx` for unknown words. Without the model, unknown words fail the
    /// render instead of being guessed.
    pub fn open(dict_txt: &Path, phones_txt: &Path, g2p_model: Option<&Path>) -> Result<G2pEn, String> {
        let phones_text = std::fs::read_to_string(phones_txt).map_err(|e| format!("{}: {e}", phones_txt.display()))?;
        let mut vowel_types = HashMap::new();
        let mut glides = std::collections::HashSet::new();
        for line in phones_text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() != 2 {
                continue;
            }
            let (symbol, kind) = (strip_tail_digits(&parts[0].to_lowercase()), parts[1]);
            vowel_types.insert(symbol.clone(), kind == "vowel");
            if kind == "semivowel" || kind == "liquid" {
                glides.insert(symbol);
            }
        }

        let dict_text = std::fs::read_to_string(dict_txt).map_err(|e| format!("{}: {e}", dict_txt.display()))?;
        let mut root = TrieNode::default();
        for line in dict_text.lines() {
            if line.starts_with(";;;") {
                continue;
            }
            let line = line.trim();
            // Entries separate grapheme and phonemes with two spaces.
            let Some((word, phones)) = line.split_once("  ") else { continue };
            let symbols: Vec<String> =
                phones.split_whitespace().map(|p| strip_tail_digits(&p.to_lowercase())).filter(|p| vowel_types.contains_key(p)).collect();
            // an entry with no pronounceable phone (a stray or unknown word)
            // would swallow the next known word's lookup — skip it
            if !symbols.is_empty() {
                insert_entry(&mut root, &word.to_lowercase(), symbols);
            }
        }

        let (session, env) = match g2p_model {
            Some(path) => {
                let env = wave_rmvpe::ort_env()?;
                let threads = std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4);
                let mut b = ort::session::Session::builder(&env)
                    .map_err(|e| e.to_string())?
                    .with_intra_threads(threads)
                    .map_err(|e| e.to_string())?;
                let session = b.commit_from_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
                (Some(Mutex::new(session)), Some(env))
            }
            None => (None, None),
        };

        let mut phonemes = vec![String::new(); GRAPHENE_TABLE_SKIP];
        // The decoder table of ArpabetPlusG2p, indexes aligned with the
        // grapheme table (4 unused slots, then aa, ae, ah, … zh).
        phonemes.extend(
            [
                "aa", "ae", "ah", "ao", "aw", "ax", "ay", "b", "ch", "d", "dh", "dr", "dx", "eh", "er", "ey", "f", "g", "hh", "ih", "iy",
                "jh", "k", "l", "m", "n", "ng", "ow", "oy", "p", "q", "r", "s", "sh", "t", "th", "tr", "uh", "uw", "v", "w", "y", "z",
                "zh",
            ]
            .into_iter()
            .map(String::from),
        );

        Ok(G2pEn { root, phonemes, vowel_types, glides, session, _env: env, cache: Mutex::new(HashMap::new()) })
    }

    pub fn is_vowel(&self, symbol: &str) -> bool {
        self.vowel_types.get(symbol).copied().unwrap_or(false)
    }

    pub fn is_glide(&self, symbol: &str) -> bool {
        self.glides.contains(symbol)
    }

    /// Does the dictionary's phoneme set contain this symbol at all (the
    /// phonemizer's `HasPhoneme` for replacement rules)?
    pub fn has_phoneme(&self, symbol: &str) -> bool {
        self.vowel_types.contains_key(symbol)
    }

    /// Phonemes for one word (lowercase on the way in, like OpenUtau's
    /// `prepGrapheme`): dictionary first, neural fallback for unknown words,
    /// stress digits always stripped. Fails for punctuation and, without a
    /// successful prediction, unknown words — the caller surfaces that as the
    /// "unknown word" lyric-strip state rather than guessing silently.
    pub fn query(&self, word: &str) -> Result<Vec<String>, String> {
        let word = word.trim().to_lowercase();
        if word.is_empty() || word.chars().all(|c| c.is_ascii_punctuation()) {
            return Err(format!("\"{word}\" is not a singable word"));
        }
        if let Some(symbols) = lookup(&self.root, &word) {
            return Ok(symbols.to_vec());
        }
        if let Some(hit) = self.cache.lock().get(&word) {
            return Ok(hit.to_vec());
        }
        let predicted = self.predict(&word)?;
        if predicted.is_empty() {
            return Err(format!("unknown word \"{word}\" (no g2p prediction)"));
        }
        let predicted: Arc<[String]> = predicted.into();
        self.cache.lock().insert(word, predicted.clone());
        Ok(predicted.to_vec())
    }

    /// Every word of a multi-word lyric, phonemes concatenated.
    pub fn query_lyric(&self, lyric: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for word in lyric.split_whitespace() {
            out.extend(self.query(word)?);
        }
        if out.is_empty() {
            return Err(format!("\"{lyric}\" produced no phonemes"));
        }
        Ok(out)
    }

    /// Greedy autoregressive decode (G2pPack.Predict): the model emits one
    /// phoneme index per step; index 2 (EOS) advances the step counter `t`
    /// instead of extending the target. Stops at the source length or 48
    /// phonemes, whichever comes first.
    fn predict(&self, word: &str) -> Result<Vec<String>, String> {
        let Some(session) = &self.session else {
            return Err(format!("unknown word \"{word}\" (g2p model not installed)"));
        };
        let indexes = grapheme_indexes();
        let mut src: Vec<i32> = Vec::new();
        let mut unsupported: Vec<char> = Vec::new();
        for c in word.chars() {
            match indexes.iter().find(|g| g.ch == c) {
                Some(g) => src.push(g.index),
                // dropping a character silently would pronounce a different
                // word (and cache that pronunciation under this spelling)
                None => unsupported.push(c),
            }
        }
        if !unsupported.is_empty() {
            let chars: String = unsupported.iter().collect();
            return Err(format!("\"{word}\" has characters the g2p pack cannot read ({chars}): retype them the way they sound"));
        }
        if src.is_empty() {
            return Ok(Vec::new());
        }
        let src_len = src.len() as i32;
        let mut tgt: Vec<i32> = vec![2]; // the C# decoder starts from this seed token
        let mut t = 0i32;
        let mut session = session.lock();
        while t < src_len && tgt.len() < 48 {
            let src_t = ort::value::Tensor::from_array(([1usize, src.len()], src.clone())).map_err(|e| e.to_string())?;
            let tgt_t = ort::value::Tensor::from_array(([1usize, tgt.len()], tgt.clone())).map_err(|e| e.to_string())?;
            let t_t = ort::value::Tensor::from_array(([1usize], vec![t])).map_err(|e| e.to_string())?;
            let out =
                session.run(ort::inputs!["src" => src_t, "tgt" => tgt_t, "t" => t_t]).map_err(|e| format!("g2p prediction failed: {e}"))?;
            let (_, data) = out[0].try_extract_tensor::<i32>().map_err(|e| e.to_string())?;
            let pred = data.first().copied().unwrap_or(2);
            if pred != 2 {
                // an id the phoneme list cannot name — or one it reserves with
                // an empty entry — is a broken prediction, not an empty phone
                // string that fails later as a bank token
                if self.phonemes.get(pred as usize).map_or(true, |s| s.is_empty()) {
                    return Err(format!("\"{word}\": the g2p model predicted phoneme #{pred}, which the pack does not define"));
                }
                tgt.push(pred);
            } else {
                t += 1;
            }
        }
        if t < src_len {
            // the decoder hit its target limit before consuming the source: a
            // partial pronunciation would sing a partial word as if complete
            return Err(format!("\"{word}\": the g2p model could not pronounce the whole word"));
        }
        Ok(tgt[1..].iter().map(|i| self.phonemes.get(*i as usize).cloned().unwrap_or_default()).collect())
    }
}

/// `G2pPack.RemoveTailDigits`: stress markers (`uw1`, `er0`) are stripped on
/// load; DiffSinger phoneme sets are unstressed.
fn strip_tail_digits(s: &str) -> String {
    let s = s.to_string();
    let mut end = s.len();
    while end > 0 && s[..end].ends_with(|c: char| c.is_ascii_digit()) {
        end -= 1;
    }
    s[..end].to_string()
}

fn lookup<'a>(node: &'a TrieNode, word: &str) -> Option<&'a [String]> {
    let mut node = node;
    for c in word.chars() {
        node = node.children.get(&c)?;
    }
    node.symbols.as_deref()
}

fn insert_entry(node: &mut TrieNode, word: &str, symbols: Vec<String>) {
    let mut node = node;
    for c in word.chars() {
        node = node.children.entry(c).or_default();
    }
    node.symbols = Some(symbols.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
        std::fs::create_dir_all(dir).unwrap();
        let dict = dir.join("dict.txt");
        std::fs::write(&dict, ";;; comment line\nsunshine  s ah n sh ay n\nyou  y uw1\nwinner  w ih n dx er\ncat  k ae t\n").unwrap();
        let phones = dir.join("phones.txt");
        std::fs::write(
            &phones,
            "aa\tvowel\nah\tvowel\nae\tvowel\ner\tvowel\nih\tvowel\nuw\tvowel\nay\tvowel\nn\tnasal\ndh\tfricative\n\
             dx\tstop\ns\tfricative\nsh\tfricative\nk\tstop\nt\tstop\nw\tsemivowel\ny\tsemivowel\nl\tliquid\n",
        )
        .unwrap();
        (dict, phones)
    }

    #[test]
    fn dictionary_lookup_strips_stress() {
        let dir = std::env::temp_dir().join(format!("wave-voice-g2p-{}", std::process::id()));
        let (dict, phones) = fixture(&dir);
        let g2p = G2pEn::open(&dict, &phones, None).unwrap();
        assert_eq!(g2p.query("sunshine").unwrap(), ["s", "ah", "n", "sh", "ay", "n"]);
        // Stress marker on the dict entry, stripped on load.
        assert_eq!(g2p.query("You").unwrap(), ["y", "uw"]);
        // Case-insensitive query, like the lowercased dictionary.
        assert_eq!(g2p.query("CAT").unwrap(), ["k", "ae", "t"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_word_fails_without_the_neural_model() {
        let dir = std::env::temp_dir().join(format!("wave-voice-g2p2-{}", std::process::id()));
        let (dict, phones) = fixture(&dir);
        let g2p = G2pEn::open(&dict, &phones, None).unwrap();
        let err = g2p.query("zzzqqq").unwrap_err();
        assert!(err.contains("g2p model not installed"), "{err}");
        assert!(g2p.query("...").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn multi_word_lyrics_concatenate() {
        let dir = std::env::temp_dir().join(format!("wave-voice-g2p3-{}", std::process::id()));
        let (dict, phones) = fixture(&dir);
        let g2p = G2pEn::open(&dict, &phones, None).unwrap();
        assert_eq!(g2p.query_lyric("you cat").unwrap(), ["y", "uw", "k", "ae", "t"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn syllabic_n_coalesces_like_arpa_plus() {
        // The ARPAPlus phonemizer coalesces "n dx" → "n" ("winner [w ih nx er]").
        let dir = std::env::temp_dir().join(format!("wave-voice-g2p4-{}", std::process::id()));
        let (dict, phones) = fixture(&dir);
        let g2p = G2pEn::open(&dict, &phones, None).unwrap();
        let phones = g2p.query("winner").unwrap();
        let has = |s: &str| g2p.has_phoneme(s);
        assert_eq!(crate::phonemizer::replace_phonemes(phones, &has), ["w", "ih", "n", "er"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
