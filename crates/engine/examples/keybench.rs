//! Key detection against the key that sample file names state (`sample_info::name_tags`).
//! `cargo run --release -p wave-engine --example keybench -- list.txt [seconds]`: one audio path
//! per line; files whose names state no key are skipped. Prints the MIREX weighted score
//! (exact 1, fifth 0.5, relative 0.3, parallel 0.2) over every key-named file (a file that does
//! not load or gets no key scores 0 and is counted apart), the error kinds, and how far below the
//! best heard key the named key scores, against a name two semitones off (a stale name).
use std::path::Path;
use wave_engine::{music, sample_info, sources::Audio};

/// (file, key its name states, Err(why) or (key heard, best score − named key's, − a name 2 semitones up's))
type Row = (String, (u8, bool), Result<((u8, bool), f32, f32), &'static str>);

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
                            let est = match Audio::load_head(Path::new(&f), secs) {
                                Err(_) => Err("load failed"),
                                Ok((a, _)) => {
                                    let m = music::analyze_audio(&a);
                                    let (cs, _) = m.chroma_sum(0.0, 1e9);
                                    match music::estimate_key(&cs, m.tuning_cents) {
                                        None => Err("no key heard"),
                                        Some(e) => {
                                            let best = e.candidates.first().map_or(0.0, |c| c.score);
                                            let gap = best - music::named_key_score(&cs, k.0, k.1);
                                            let stale = best - music::named_key_score(&cs, (k.0 + 2) % 12, k.1);
                                            Ok(((e.root, e.minor), gap, stale))
                                        }
                                    }
                                }
                            };
                            (f, k, est)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let (mut score, n) = (0.0, results.len());
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    let (mut gaps, mut stales) = (vec![], vec![]);
    for (f, (r, m), est) in &results {
        let ((er, em), gap, stale) = match *est {
            Ok(x) => x,
            Err(why) => {
                *kinds.entry(why).or_default() += 1;
                continue;
            }
        };
        gaps.push(gap);
        stales.push(stale);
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
    let pct = |v: &mut Vec<f32>, q: f32| {
        v.sort_by(f32::total_cmp);
        v.get(((v.len() as f32 - 1.0) * q).round() as usize).copied().unwrap_or(0.0)
    };
    for t in [0.1f32, 0.15, 0.2, 0.25, 0.3, 0.4] {
        let ok = gaps.iter().filter(|&&g| g <= t).count() as f32 / gaps.len().max(1) as f32;
        let fooled = stales.iter().filter(|&&g| g <= t).count() as f32 / stales.len().max(1) as f32;
        println!("trust gap <= {t:.2}: named key trusted {:.1}%, stale name trusted {:.1}%", ok * 100.0, fooled * 100.0);
    }
    println!("named-key gap p50 {:.3} p90 {:.3} p99 {:.3}", pct(&mut gaps, 0.5), pct(&mut gaps, 0.9), pct(&mut gaps, 0.99));
}
