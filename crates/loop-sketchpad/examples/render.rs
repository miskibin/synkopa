//! Render a reproducible take with the same worker as the desktop Sketchpad.
use std::{env, fs, path::Path};
use wave_loop_sketchpad::{render_with_reference, Request, Runtime};

fn main() -> Result<(), String> {
    let a: Vec<_> = env::args().skip(1).collect();
    if !(3..=4).contains(&a.len()) {
        return Err("usage: render <runtime-dir> <request.json> <new-output-dir> [timbre-reference.wav]".into());
    }
    let req: Request = serde_json::from_slice(&fs::read(&a[1]).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::create_dir(&a[2]).map_err(|e| e.to_string())?;
    let result = render_with_reference(&Runtime::from_dir(Path::new(&a[0])), &req, Path::new(&a[2]), || false, a.get(3).map(Path::new))?;
    println!("{}", serde_json::json!({"seed":result.seed,"frames":result.frames,"start":result.start,"maxStart":result.max_start}));
    Ok(())
}
