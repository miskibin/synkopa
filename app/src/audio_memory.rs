//! What Synkopa remembers about audio devices besides the ones in use: every driver's own
//! device, rate and buffer (switching WASAPI ⇄ ASIO brings them back), and the recording
//! offset measured for each setup. An offset belongs to the driver, device, sample rate and
//! buffer it was measured with: used with another it moves takes off the beat.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wave_audio_io::{AudioConfig, AudioStatus};

/// Offsets kept, newest first.
const MAX_OFFSETS: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioMemory {
    /// The last settings of each driver left behind, by host id.
    drivers: BTreeMap<String, AudioConfig>,
    offsets: Vec<SavedOffset>,
}

/// The setup an offset holds for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setup {
    host: String,
    /// The device that really opened, so the system default and its name are one setup.
    output: String,
    /// The microphone by name, also when it is the system default (ASIO inputs belong to the
    /// output).
    input: Option<String>,
    rate: u32,
    /// `None` = Auto. ASIO reports the size it really runs at, so there Auto follows a change
    /// made in the driver's own panel.
    buffer: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedOffset {
    #[serde(flatten)]
    setup: Setup,
    ms: f32,
}

/// The offset to use: `ms` is `None` when nothing is known for the device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub ms: Option<f32>,
    /// Set for the same devices at another rate or buffer.
    pub estimated: bool,
}

impl Setup {
    fn of(st: &AudioStatus) -> Option<Self> {
        if !st.running {
            return None;
        }
        let host = st.actual_host.to_ascii_lowercase();
        let asio = host == "asio";
        Some(Self {
            output: st.actual_output.clone(),
            input: if asio { None } else { st.recording_input.clone().or_else(|| st.config.input.clone()) },
            rate: st.actual_rate,
            buffer: if asio { Some(st.actual_buffer) } else { st.config.buffer_size },
            host,
        })
    }

    fn same_devices(&self, o: &Self) -> bool {
        self.host == o.host && self.output == o.output && self.input == o.input
    }
}

impl AudioMemory {
    /// The user goes from `old` to `new`. On another driver, the settings left behind are
    /// kept, and a `new` that names nothing but the driver gets back the ones it had.
    /// `host_id` turns "" (system default) into the driver it stands for.
    pub fn switch(&mut self, old: &AudioConfig, new: AudioConfig, host_id: impl Fn(&str) -> String) -> AudioConfig {
        let (from, to) = (host_id(&old.host), host_id(&new.host));
        if from == to {
            return new;
        }
        self.drivers.insert(from, old.clone());
        let only_driver = AudioConfig { host: new.host.clone(), ..Default::default() } == new;
        match self.drivers.get(&to) {
            Some(had) if only_driver => AudioConfig { host: new.host, ..had.clone() },
            _ => new,
        }
    }

    /// The offset for the devices that opened (`None` = nothing is open, nothing to decide).
    /// `set`: the user measured or typed it now, for this setup. `old`: the one offset an
    /// older version kept for everything; the first setup of a driver that has none takes it.
    pub fn offset(&mut self, st: &AudioStatus, set: Option<f32>, old: Option<f32>) -> Option<Offset> {
        let setup = Setup::of(st)?;
        let adopted = old.filter(|ms| *ms != 0.0 && !self.offsets.iter().any(|o| o.setup.host == setup.host));
        if let Some(ms) = set.or(adopted) {
            self.offsets.retain(|o| o.setup != setup);
            self.offsets.insert(0, SavedOffset { setup, ms });
            self.offsets.truncate(MAX_OFFSETS);
            return Some(Offset { ms: Some(ms), estimated: false });
        }
        if let Some(o) = self.offsets.iter().find(|o| o.setup == setup) {
            return Some(Offset { ms: Some(o.ms), estimated: false });
        }
        let near = self.offsets.iter().find(|o| o.setup.same_devices(&setup));
        Some(Offset { ms: near.map(|o| o.ms), estimated: near.is_some() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(host: &str, output: Option<&str>, buffer: Option<u32>) -> AudioConfig {
        AudioConfig { host: host.into(), output: output.map(Into::into), buffer_size: buffer, ..Default::default() }
    }
    fn open(c: &AudioConfig, output: &str, buffer: u32) -> AudioStatus {
        AudioStatus {
            config: c.clone(),
            running: true,
            actual_host: c.host.to_uppercase(),
            actual_output: output.into(),
            actual_rate: c.sample_rate.unwrap_or(48000),
            actual_buffer: buffer,
            ..Default::default()
        }
    }
    fn id(h: &str) -> String {
        if h.is_empty() { "wasapi" } else { h }.into()
    }
    const NONE: Option<Offset> = Some(Offset { ms: None, estimated: false });
    fn exact(ms: f32) -> Option<Offset> {
        Some(Offset { ms: Some(ms), estimated: false })
    }

    #[test]
    fn each_driver_gets_its_own_settings_back() {
        let mut m = AudioMemory::default();
        // "" is the system default driver: the same one as "wasapi"
        let wasapi = AudioConfig { input: Some("USB mic".into()), sample_rate: Some(44100), ..cfg("", Some("Speakers"), None) };
        assert_eq!(m.switch(&wasapi, cfg("asio", None, None), id), cfg("asio", None, None), "a new driver starts at its defaults");
        let asio = cfg("asio", Some("Focusrite"), Some(128));
        assert_eq!(m.switch(&asio, cfg("wasapi", None, None), id), AudioConfig { host: "wasapi".into(), ..wasapi.clone() });
        assert_eq!(m.switch(&wasapi, cfg("asio", None, None), id), asio);
        // named devices win over the remembered ones
        assert_eq!(m.switch(&wasapi, cfg("asio", Some("Other"), None), id), cfg("asio", Some("Other"), None));
        // clearing a choice on the same driver is not a switch
        assert_eq!(m.switch(&asio, cfg("asio", None, None), id), cfg("asio", None, None));
    }

    #[test]
    fn an_offset_belongs_to_the_driver_device_rate_and_buffer_it_was_set_for() {
        let mut m = AudioMemory::default();
        let w = cfg("wasapi", None, None);
        let a128 = cfg("asio", None, Some(128));
        assert_eq!(m.offset(&open(&w, "Speakers", 512), Some(25.0), None), exact(25.0));
        assert_eq!(m.offset(&open(&a128, "Focusrite", 128), None, None), NONE, "WASAPI's does not leak into ASIO");
        assert_eq!(m.offset(&open(&a128, "Focusrite", 128), Some(3.0), None), exact(3.0));
        // another buffer or rate: the device's last one, marked as an estimate
        let a256 = cfg("asio", None, Some(256));
        assert_eq!(m.offset(&open(&a256, "Focusrite", 256), None, None), Some(Offset { ms: Some(3.0), estimated: true }));
        assert_eq!(m.offset(&open(&a256, "Focusrite", 256), Some(4.0), None), exact(4.0));
        let rate = AudioConfig { sample_rate: Some(96000), ..a128.clone() };
        assert!(m.offset(&open(&rate, "Focusrite", 128), None, None).unwrap().estimated);
        assert_eq!(m.offset(&open(&a128, "Focusrite", 128), None, None), exact(3.0));
        assert_eq!(m.offset(&open(&w, "Speakers", 512), None, None), exact(25.0));
        assert_eq!(m.offset(&open(&w, "Headphones", 512), None, None), NONE);
        let mic = AudioConfig { input: Some("USB mic".into()), ..w };
        assert_eq!(m.offset(&open(&mic, "Speakers", 512), None, None), NONE, "another microphone is another path");
        // "Default" is whichever microphone the system names; chosen by name it is the same one
        let default_is = |mic: &str| AudioStatus { recording_input: Some(mic.into()), ..open(&cfg("wasapi", None, None), "Speakers", 512) };
        assert_eq!(m.offset(&default_is("Mic A"), Some(9.0), None), exact(9.0));
        assert_eq!(m.offset(&default_is("Mic B"), None, None), NONE);
        assert_eq!(m.offset(&default_is("Mic A"), None, None), exact(9.0));
        let named = AudioConfig { input: Some("Mic A".into()), ..cfg("wasapi", None, None) };
        assert_eq!(m.offset(&open(&named, "Speakers", 512), None, None), exact(9.0));
        // zero set on purpose is remembered, not "unknown"
        assert_eq!(m.offset(&open(&a128, "Focusrite", 128), Some(0.0), None), exact(0.0));
        assert_eq!(m.offset(&open(&a128, "Focusrite", 128), None, None), exact(0.0));
    }

    #[test]
    fn asio_auto_follows_the_buffer_set_in_the_drivers_panel() {
        let mut m = AudioMemory::default();
        let auto = cfg("asio", None, None);
        m.offset(&open(&auto, "Focusrite", 128), Some(3.0), None);
        m.offset(&open(&auto, "Focusrite", 512), Some(5.0), None);
        assert_eq!(m.offset(&open(&auto, "Focusrite", 128), None, None), exact(3.0));
        assert_eq!(m.offset(&open(&cfg("asio", None, Some(512)), "Focusrite", 512), None, None), exact(5.0));
    }

    #[test]
    fn the_single_offset_of_an_older_version_goes_to_the_first_setup_only() {
        let mut m = AudioMemory::default();
        let w = cfg("wasapi", None, None);
        assert_eq!(m.offset(&AudioStatus::default(), None, Some(7.0)), None, "nothing is open: keep it for later");
        assert_eq!(m.offset(&open(&w, "Speakers", 512), None, Some(7.0)), exact(7.0));
        assert_eq!(m.offset(&open(&w, "Headphones", 512), None, Some(7.0)), NONE);
        assert_eq!(m.offset(&open(&w, "Speakers", 512), None, None), exact(7.0));
    }

    #[test]
    fn the_memory_is_bounded_and_survives_the_settings_file() {
        let mut m = AudioMemory::default();
        for i in 0..100u32 {
            m.offset(&open(&cfg("asio", None, None), "Focusrite", 16 + i), Some(i as f32), None);
        }
        m.switch(&cfg("asio", Some("Focusrite"), Some(64)), cfg("wasapi", None, None), id);
        assert_eq!(m.offsets.len(), MAX_OFFSETS);
        assert_eq!(m.offsets[0].ms, 99.0, "the newest stay");
        let back: AudioMemory = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }
}
