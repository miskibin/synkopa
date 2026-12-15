//! Key detection against the key that sample file names state (`sample_info::name_tags`).
//! `cargo run --release -p wave-engine --example keybench -- list.txt [seconds]`: one audio path
//! per line; files whose names state no key are skipped. Prints the MIREX weighted score
//! (exact 1, fifth 0.5, relative 0.3, parallel 0.2) and the error kinds.
use std::path::Path;
use wave_engine::{music, sample_info, sources::Audio};

/// (file, key its name states, key heard)
type Row = (String, (u8, bool), Option<(u8, bool)>);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let list = std::fs::read_to_string(&args[1]).expect("list");
    let secs: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let files: Vec<(String, (u8, bool))> = list
        .lines()
        .filter_map(|l| {
            let stem = Path::new(l).file_stem()?.to_str()?;
            sample_info::name_tags(stem, "").key.map(|k| (l.to_string(), k))
        })
        .collect();
    let n_threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunks: Vec<Vec<(String, (u8, bool))>> =
        (0..n_threads).map(|t| files.iter().skip(t).step_by(n_threads).cloned().collect()).collect();
    let results: Vec<Row> = std::thread::scope(|s| {
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|c| {
                s.spawn(move || {
                    c.into_iter()
                        .map(|(f, k)| {
                            let est = Audio::load_head(Path::new(&f), secs).ok().and_then(|(a, _)| {
                                let m = music::analyze_audio(&a);
                                let (cs, _) = m.chroma_sum(0.0, 1e9);
                                music::estimate_key(&cs, m.tuning_cents).map(|e| (e.root, e.minor))
                            });
                            (f, k, est)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let (mut score, mut n) = (0.0, 0usize);
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    for (f, (r, m), est) in &results {
        let Some((er, em)) = *est else { continue };
        n += 1;
        let d = (er as i32 - *r as i32).rem_euclid(12);
        let kind = if (er, em) == (*r, *m) {
            "exact"
        } else if em == *m && (d == 7 || d == 5) {
            if d == 7 {
                "fifth up"
            } else {
                "fifth down"
            }
        } else if em != *m && ((!*m && d == 9) || (*m && d == 3)) {
            "relative"
        } else if em != *m && d == 0 {
            "parallel"
        } else {
            "other"
        };
        score += match kind {
            "exact" => 1.0,
            "fifth up" | "fifth down" => 0.5,
            "relative" => 0.3,
            "parallel" => 0.2,
            _ => 0.0,
        };
        *kinds.entry(kind).or_default() += 1;
        if std::env::var("KEYBENCH_VERBOSE").is_ok() && kind != "exact" {
            println!(
                "{kind:10} want {} got {}  {}",
                music::key_name(*r, *m),
                music::key_name(er, em),
                f.rsplit(['/', '\\']).next().unwrap()
            );
        }
    }
    println!("files {n}  weighted {:.3}  {:?}", score / n.max(1) as f64, kinds);
}
