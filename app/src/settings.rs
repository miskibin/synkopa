//! Per-user settings that are not part of a song: audio device and library folders.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use wave_audio_io::AudioConfig;
use wave_engine::synth::MetronomeSound;
use wave_midi_in::{MidiDevice, VelocityCurve};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub audio: AudioConfig,
    /// The MIDI keyboard to reopen at startup (`None` = no device).
    pub midi_device: Option<MidiDevice>,
    /// The MIDI keyboard plays every key at this velocity (`None` = the keyboard's own).
    pub midi_fixed_velocity: Option<u8>,
    /// How the MIDI keyboard's own velocity is shaped (touch curve and output range).
    pub midi_velocity_curve: VelocityCurve,
    /// The MIDI output ports transport sync goes out on (by exact name; issue #477).
    pub midi_clock_ports: Vec<String>,
    /// The MIDI action buttons (saved under this name before actions grew past transport).
    pub midi_transport: wave_midi_in::controls::Config,
    /// The Mackie Control surface: enabled flag and the claimed port pair (PR #738).
    pub midi_surface: crate::mcu::McuSurfaceConfig,
    pub folders: Vec<String>,
    pub last_project: Option<String>,
    /// Projects opened or saved lately, newest first, at most [`RECENT_MAX`] (File → Open recent).
    pub recent: Vec<String>,
    /// The app version whose release notes were last shown (`None` = fresh install).
    pub seen_version: Option<String>,
    /// True when the user turned the automatic update check off (the default is on).
    pub no_auto_update: bool,
    /// Downloads skip the certificate check (a company proxy whose root is not installed).
    pub ignore_cert_errors: bool,
    /// The toolbar's main volume (FL Studio's): a fader position, `None` = 0 dB. How loud the
    /// app plays, not part of any project.
    pub program_volume: Option<f32>,
    pub metronome_sound: MetronomeSound,
    /// Song info every new project starts with (Project info ▸ "Use for new projects"):
    /// only who made it and the license — the fields that stay the same from song to song.
    pub meta_defaults: wave_engine::ProjectMeta,
}

/// How many projects File → Open recent keeps.
pub const RECENT_MAX: usize = 10;

/// Two paths name the same file: on Windows case and slash direction do not matter.
fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| {
        let p = p.replace('\\', "/");
        if cfg!(windows) {
            p.to_lowercase()
        } else {
            p
        }
    };
    norm(a) == norm(b)
}

fn path() -> PathBuf {
    wave_engine::engine::scratch_dir().parent().unwrap().join("settings.json")
}

impl Settings {
    /// A project was opened or saved at `path`: it is the last project and the newest recent one.
    pub fn remember(&mut self, path: &str) {
        self.last_project = Some(path.to_owned());
        self.recent.retain(|p| !same_path(p, path));
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(RECENT_MAX);
    }
    /// Takes `path` off the recent list, or every entry with `None`.
    pub fn forget(&mut self, path: Option<&str>) {
        match path {
            Some(p) => self.recent.retain(|q| !same_path(q, p)),
            None => self.recent.clear(),
        }
    }
    /// Keeps `meta` as the new-project defaults: sanitized like the op stores it, without a
    /// title (every song has its own).
    pub fn set_meta_defaults(&mut self, meta: wave_engine::ProjectMeta) {
        self.meta_defaults = wave_engine::ProjectMeta { title: None, ..meta }.sanitized();
    }
    /// An empty project that already carries the user's creator and license.
    pub fn new_project(&self) -> wave_engine::Project {
        let mut p = wave_engine::Project::empty();
        p.meta = wave_engine::ProjectMeta { title: None, ..self.meta_defaults.clone() }.sanitized();
        p
    }
    pub fn load() -> Self {
        let Ok(t) = std::fs::read_to_string(path()) else { return Self::default() }; // no settings yet
        match serde_json::from_str(&t) {
            Ok(s) => s,
            Err(e) => {
                // the next save replaces the file: keep what the user had
                let kept = path().with_extension("json.bad");
                let copied = std::fs::write(&kept, &t).is_ok();
                log::warn!("settings.json did not parse ({e}); a copy is kept: {copied} ({})", kept.display());
                Self::salvage(&t)
            }
        }
    }
    /// What can still be read from a settings file that does not parse as a whole: every setting
    /// on its own, so one bad value (a newer version's, a hand edit) costs that setting and not
    /// the library folders, the devices and the recent projects.
    fn salvage(text: &str) -> Self {
        let Ok(serde_json::Value::Object(all)) = serde_json::from_str(text) else { return Self::default() };
        let mut good = serde_json::Map::new();
        for (k, v) in all {
            good.insert(k.clone(), v);
            if serde_json::from_value::<Self>(good.clone().into()).is_err() {
                good.remove(&k);
            }
        }
        serde_json::from_value(good.into()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Err(e) = self.try_save() {
            log::warn!("could not save settings: {e}");
        }
    }

    pub fn try_save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let t = serde_json::to_string_pretty(self)?;
        // Write beside the file and replace it atomically, on the same filesystem.
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, t)?;
        std::fs::rename(tmp, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_are_checked_by_default_and_old_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"folders":["a"],"lastProject":"x.wave"}"#).unwrap();
        assert!(!s.no_auto_update);
        assert_eq!(s.seen_version, None);
        assert!(!s.ignore_cert_errors, "certificates are checked unless the user opts out");
        assert_eq!(s.folders, ["a"]);
    }

    #[test]
    fn one_bad_setting_costs_only_itself() {
        let s = Settings::salvage(r#"{"folders":["a"],"programVolume":"loud","lastProject":"x.synkopa","recent":["x.synkopa"]}"#);
        assert_eq!((s.folders, s.program_volume), (vec!["a".to_string()], None));
        assert_eq!((s.last_project.as_deref(), s.recent.len()), (Some("x.synkopa"), 1));
        assert_eq!(Settings::salvage(r#"{"folders":["a"]"#).folders, Vec::<String>::new(), "a cut-off file");
    }

    #[test]
    fn transport_settings_round_trip_without_changing_legacy_defaults() {
        use wave_midi_in::controls::{Action, ActionBinding, Config, Press, Source, SrcKind};
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.midi_transport, Config::default());
        let device = MidiDevice { id: "software".into(), name: "Software Control".into() };
        let midi_transport = Config {
            input: Some(device.clone()),
            bindings: vec![ActionBinding {
                action: Action::PlayPause,
                device,
                source: Source { kind: SrcKind::Program, channel: 0, number: 44 },
                press: Press::Latched,
            }],
        };
        let settings = Settings { midi_transport: midi_transport.clone(), ..Default::default() };
        let content = serde_json::to_string(&settings).unwrap();
        let reread: Settings = serde_json::from_str(&content).unwrap();
        assert_eq!(reread.midi_transport, midi_transport);
    }

    #[test]
    fn recent_projects_move_to_the_top_without_doubles_and_stay_short() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.remember(&format!("C:/songs/{i}.synkopa"));
        }
        assert_eq!(s.recent.len(), RECENT_MAX);
        assert_eq!(s.recent[0], "C:/songs/11.synkopa");
        assert_eq!(s.last_project.as_deref(), Some("C:/songs/11.synkopa"));
        // opened again (another spelling of the same file on Windows): one entry, at the top
        let again = if cfg!(windows) { "c:\\SONGS\\5.synkopa" } else { "C:/songs/5.synkopa" };
        s.remember(again);
        assert_eq!(s.recent[0], again);
        assert_eq!(s.recent.iter().filter(|p| p.ends_with("5.synkopa") || p.ends_with("5.SYNKOPA")).count(), 1);
        s.forget(Some("C:/songs/11.synkopa"));
        assert!(!s.recent.iter().any(|p| p.ends_with("11.synkopa")));
        s.forget(None);
        assert!(s.recent.is_empty());
        // files from before the list load with an empty one
        let old: Settings = serde_json::from_str(r#"{"lastProject":"x.wave"}"#).unwrap();
        assert!(old.recent.is_empty());
    }

    #[test]
    fn update_fields_round_trip_in_camel_case() {
        let s = Settings { seen_version: Some("0.9.3".into()), no_auto_update: true, ..Default::default() };
        let t = serde_json::to_string(&s).unwrap();
        assert!(t.contains("\"seenVersion\":\"0.9.3\"") && t.contains("\"noAutoUpdate\":true"), "{t}");
        let back: Settings = serde_json::from_str(&t).unwrap();
        assert_eq!(back.seen_version.as_deref(), Some("0.9.3"));
        assert!(back.no_auto_update);
    }

    #[test]
    fn new_projects_carry_the_default_creator_and_license_but_never_a_title() {
        use wave_engine::ProjectMeta;
        let mut s = Settings::default();
        assert!(s.new_project().meta.is_empty(), "no defaults: an empty project has no info");
        s.set_meta_defaults(ProjectMeta {
            title: Some("Last song".into()),
            creator: Some("  DJ Test  ".into()),
            license: Some("CC BY 4.0".into()),
        });
        assert_eq!(s.meta_defaults.title, None, "a title belongs to one song");
        assert_eq!(s.meta_defaults.creator.as_deref(), Some("DJ Test"), "trimmed like the op stores it");
        let p = s.new_project();
        assert_eq!(p.meta, ProjectMeta { title: None, creator: Some("DJ Test".into()), license: Some("CC BY 4.0".into()) });
        // round-trips through settings.json; an old file without the field loads with none
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.meta_defaults, s.meta_defaults);
        assert!(serde_json::from_str::<Settings>("{}").unwrap().meta_defaults.is_empty());
        // empty fields clear the defaults
        s.set_meta_defaults(ProjectMeta { creator: Some("   ".into()), ..Default::default() });
        assert!(s.meta_defaults.is_empty());
    }
}
