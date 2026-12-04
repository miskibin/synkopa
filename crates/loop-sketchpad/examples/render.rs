//! Render a reproducible take with the same worker as the desktop Sketchpad.
use std::{env, fs, path::Path};
use wave_loop_sketchpad::{render, Request, Runtime};

fn main() -> Result<(), String> {
    let a: Vec<_> = env::args().skip(1).collect();
    if a.len() != 3 {
        return Err("usage: render <runtime-dir> <request.json> <new-output-dir>".into());
    }
    let req: Request = serde_json::from_slice(&fs::read(&a[1]).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::create_dir(&a[2]).map_err(|e| e.to_string())?;
    let result = render(&Runtime::from_dir(Path::new(&a[0])), &req, Path::new(&a[2]), || false)?;
    println!("{} frames", result.frames);
    Ok(())
}
