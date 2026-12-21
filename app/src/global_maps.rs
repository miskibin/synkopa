//! The app-level global MIDI links (`global-midi-maps.json` beside `settings.json`): CC
//! bindings that survive opening another project, so they live outside the project file.
//! FL's "global links" — a project's own binding on the same CC shadows its global twin
//! until the project link is gone. The targets are restricted to what means the same
//! thing in every project (`wave_engine::is_global_target`): the master mixer insert and
//! the selected channel.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use wave_engine::model::MidiMap;

/// The file's shape: versioned like the project file, so a future target kind can migrate.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GlobalMaps {
    version: u32,
    maps: Vec<MidiMap>,
}

pub const VERSION: u32 = 1;

fn path() -> PathBuf {
    wave_engine::engine::scratch_dir().parent().unwrap().join("global-midi-maps.json")
}

impl GlobalMaps {
    pub fn maps(&self) -> &[MidiMap] {
        &self.maps
    }

    /// Replaces the list with `maps` (already normalized and legality-checked by the
    /// engine) and writes the file. The error travels to the caller: the engine has
    /// already changed, and the UI must say the save failed instead of showing success
    /// while the file still holds the old links.
    pub fn set(&mut self, maps: Vec<MidiMap>) -> Result<(), String> {
        self.version = VERSION;
        self.maps = maps;
        self.save()
    }

    pub fn load() -> Self {
        let Ok(t) = std::fs::read_to_string(path()) else { return Self::default() }; // no links yet
        serde_json::from_str(&t).unwrap_or_else(|e| {
            log::warn!("global-midi-maps.json did not parse ({e}); starting with none");
            Self::default()
        })
    }

    fn save(&self) -> Result<(), String> {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let t = serde_json::to_string_pretty(self).map_err(|e| format!("could not serialize the global MIDI links: {e}"))?;
        // write beside the file and rename: a crash mid-write must not lose the links
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, t).map_err(|e| format!("could not write the global MIDI links: {e}"))?;
        std::fs::rename(&tmp, &p).map_err(|e| format!("could not replace the global MIDI links: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wave_engine::{AutoTarget, CcCurve};

    fn map(cc: u8, target: AutoTarget) -> MidiMap {
        MidiMap {
            channel: None,
            control: Default::default(),
            id: cc as u64 + 1,
            cc,
            target,
            min: 0.0,
            max: 1.0,
            enabled: true,
            curve: CcCurve::Linear,
            time_ms: 0,
        }
    }

    #[test]
    fn maps_round_trip_in_camel_case_and_old_files_load() {
        let g = GlobalMaps { version: VERSION, maps: vec![map(20, AutoTarget::InsertVol { id: 0 })] };
        let t = serde_json::to_string(&g).unwrap();
        assert!(t.contains("\"insertVol\"") && t.contains("\"cc\":20"), "{t}");
        let back: GlobalMaps = serde_json::from_str(&t).unwrap();
        assert_eq!(back.maps.len(), 1);
        assert_eq!(back.maps[0].cc, 20);
        // files from before the feature (and a broken one) load as none
        let old: GlobalMaps = serde_json::from_str("{}").unwrap();
        assert!(old.maps.is_empty());
    }

    #[test]
    fn selected_channel_targets_survive_the_file_round_trip() {
        let g = GlobalMaps { version: VERSION, maps: vec![map(21, AutoTarget::SelChanVol), map(22, AutoTarget::SelChanPan)] };
        let t = serde_json::to_string(&g).unwrap();
        assert!(t.contains("\"selChanVol\"") && t.contains("\"selChanPan\""), "{t}");
        let back: GlobalMaps = serde_json::from_str(&t).unwrap();
        assert_eq!(back.maps.len(), 2);
    }
}
