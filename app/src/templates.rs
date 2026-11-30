//! The user's project templates: `File → Save as template…` keeps a named copy of the current
//! project, `File → New from template` opens a fresh unnamed project from one — the drafts
//! mechanism with user-chosen names, no retention (a template stays until overwritten).
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use wave_engine::Engine;

#[derive(Serialize, Deserialize)]
struct Details {
    bpm: f64,
    tracks: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    name: String,
    saved_ms: u64,
    bpm: f64,
    tracks: usize,
}

pub struct Templates {
    dir: PathBuf,
}

impl Templates {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The template's file: its name made a safe stem, so `My Track/` cannot escape the folder
    /// and a duplicate name (any casing) replaces the existing file, the way saving a
    /// template should.
    fn path_for(&self, name: &str) -> Result<PathBuf, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("template name is empty".into());
        }
        let stem = crate::actions::safe_file_stem(trimmed);
        if stem.chars().all(|c| c == '_') {
            // safe_file_stem makes every unusable character an underscore: nothing left is a name
            return Err("template name is empty".into());
        }
        Ok(self.existing(&stem).unwrap_or_else(|| self.dir.join(&stem).with_extension("synkopa")))
    }

    /// The file of an existing template named `stem` (any casing), if there is one.
    fn existing(&self, stem: &str) -> Option<PathBuf> {
        self.list().ok()?.into_iter().find(|t| t.name.eq_ignore_ascii_case(stem)).map(|t| self.dir.join(t.name).with_extension("synkopa"))
    }

    pub fn list(&self) -> std::io::Result<Vec<Template>> {
        let entries = match fs::read_dir(&self.dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            result => result?,
        };
        let mut rows = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("synkopa") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let Ok(time) = path.metadata().and_then(|m| m.modified()) else { continue };
            let saved_ms = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            let details: Option<Details> = fs::read(path.with_extension("json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            let empty = Details { bpm: 120.0, tracks: 0 };
            let d = details.unwrap_or(empty);
            rows.push(Template { name: name.into(), saved_ms, bpm: d.bpm, tracks: d.tracks });
        }
        rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        Ok(rows)
    }

    /// Keep the current project as a template. An existing template of the same name is replaced.
    pub fn save(&self, engine: &Engine, name: &str) -> Result<(), String> {
        let path = self.path_for(name)?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        engine.save_copy(&path).map_err(|e| e.to_string())?;
        let state = engine.state();
        let details = Details { bpm: state.project.bpm, tracks: state.project.tracks.len() };
        if let Ok(bytes) = serde_json::to_vec(&details) {
            let _ = fs::write(path.with_extension("json"), bytes);
        }
        Ok(())
    }

    /// Open a template as a fresh unnamed project (Save asks where to put it).
    pub fn open(&self, engine: &Engine, name: &str, revision: u64) -> Result<Vec<String>, String> {
        let path = self.path_for(name)?;
        if !path.try_exists().map_err(|e| e.to_string())? {
            return Err(format!("no template named {name}"));
        }
        engine.open_draft(&path, revision).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wave_engine::{NoPlugins, Op, Project};

    fn engine_with(bpm: f64) -> Arc<Engine> {
        let e = Engine::new(Project::empty(), Arc::new(NoPlugins));
        e.apply(&[Op::SetBpm { bpm }], false, None).unwrap();
        e
    }

    #[test]
    fn a_saved_template_lists_reopens_and_overwrites_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let t = Templates::new(dir.path().into());
        let e = engine_with(96.0);
        t.save(&e, "My Beat").unwrap();
        t.save(&e, "weird/name:?*").unwrap();
        let rows = t.list().unwrap();
        assert_eq!(rows.len(), 2, "the name is made a safe file stem: {:?}", rows.iter().map(|r| &r.name).collect::<Vec<_>>());
        assert_eq!(rows[0].name, "My Beat");
        assert_eq!(rows[0].bpm, 96.0);
        assert!(rows[0].tracks > 0, "an empty project keeps its starter channels");
        // saving again under the same name (any casing) replaces, not duplicates
        let e2 = engine_with(140.0);
        t.save(&e2, "MY BEAT").unwrap();
        assert_eq!(t.list().unwrap().len(), 2);
        assert_eq!(t.list().unwrap()[0].bpm, 140.0);
        // a fresh engine opens it as an unnamed project at that content
        let e3 = Engine::new(Project::empty(), Arc::new(NoPlugins));
        e3.apply(&[Op::SetBpm { bpm: 88.0 }], false, None).unwrap();
        let rev = e3.revision();
        t.open(&e3, "My Beat", rev).unwrap();
        assert_eq!(e3.project().bpm, 140.0);
        assert!(e3.state().path.is_none(), "a template opens unnamed");
        assert!(e3.state().dirty);
        assert!(t.open(&e3, "Missing", rev).is_err());
    }

    #[test]
    fn an_empty_or_blank_name_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let t = Templates::new(dir.path().into());
        let e = engine_with(120.0);
        assert!(t.save(&e, "").is_err());
        assert!(t.save(&e, "///:?").is_err());
        assert!(t.list().unwrap().is_empty());
    }
}
