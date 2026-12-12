//! Maps controller buttons before keyboard processing, never on the audio thread.
use crate::MidiDevice;
use serde::{Deserialize, Serialize};
use wave_engine::midi::MidiMsg;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    PlayPause,
    Stop,
    Record,
    Loop,
    Undo,
    Redo,
    TogglePatternSong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Note,
    Cc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Button {
    pub kind: Kind,
    pub channel: u8,
    pub number: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub action: Action,
    pub device: MidiDevice,
    pub button: Button,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub input: Option<MidiDevice>,
    pub bindings: Vec<Binding>,
}

impl Config {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.bindings.len() > 7 {
            return Err("Too many transport bindings");
        }
        for (i, b) in self.bindings.iter().enumerate() {
            if b.button.channel > 15
                || b.button.number > 127
                || (b.button.kind == Kind::Cc && matches!(b.button.number, 1 | 64 | 120 | 123))
            {
                return Err("Invalid transport button");
            }
            if self.bindings[..i].iter().any(|a| a.action == b.action || (a.button == b.button && a.device == b.device)) {
                return Err("This transport button is already assigned");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub connected: Option<MidiDevice>,
    pub shared: bool,
    pub error: Option<String>,
    pub generation: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub action: Option<Action>,
    pub token: Option<u32>,
    pub device: MidiDevice,
    pub button: Button,
    pub shared: bool,
    pub generation: u32,
}

#[derive(Default)]
pub(crate) struct Router {
    pub config: Config,
    pub generation: u32,
    pub learn: Option<u32>,
    /// Resolved source plus whether that connection is also the keyboard.
    pub active: Option<(String, bool)>,
    pub known: Vec<MidiDevice>,
}

pub(crate) struct Presses {
    cc_down: [u128; 16],
    musical_notes: [[u8; 128]; 16],
    consumed_notes: [u128; 16],
}

impl Default for Presses {
    fn default() -> Self {
        Self { cc_down: [0; 16], musical_notes: [[0; 128]; 16], consumed_notes: [0; 16] }
    }
}

impl Presses {
    pub fn route(&mut self, r: &mut Router, device: &MidiDevice, shared: bool, m: MidiMsg) -> (bool, Option<Event>) {
        let eligible = r.active.as_ref().is_some_and(|(id, s)| id == &device.id && *s == shared);
        let b = match m {
            MidiMsg::NoteOff { ch, key } => {
                let held = &mut self.musical_notes[ch as usize][key as usize];
                let bit = 1u128 << key;
                let consumed = &mut self.consumed_notes[ch as usize];
                if *held > 0 {
                    *held -= 1;
                    return (false, None);
                }
                let swallow = *consumed & bit != 0;
                *consumed &= !bit;
                return (swallow, None);
            }
            MidiMsg::NoteOn { ch, key, .. } => Button { kind: Kind::Note, channel: ch, number: key },
            MidiMsg::Controller { ch, cc, value } => {
                let bit = 1u128 << cc;
                let down = &mut self.cc_down[ch as usize];
                let was_down = *down & bit != 0;
                if value < 64 {
                    *down &= !bit;
                    return (false, None);
                }
                *down |= bit;
                if was_down {
                    return (false, None);
                }
                Button { kind: Kind::Cc, channel: ch, number: cc }
            }
            MidiMsg::AllNotesOff { ch, .. } => {
                self.musical_notes[ch as usize] = [0; 128];
                self.consumed_notes[ch as usize] = 0;
                return (false, None);
            }
            _ => return (false, None),
        };
        let mut event = None;
        let held = b.kind == Kind::Note && self.musical_notes[b.channel as usize][b.number as usize] > 0;
        if eligible && !held {
            let candidate = r.learn.take();
            let found = r
                .config
                .bindings
                .iter()
                .find(|bind| bind.button == b && crate::resolve_device(&bind.device, &r.known).is_some_and(|d| d.id == device.id));
            if candidate.is_some() || found.is_some() {
                event = Some(Event {
                    action: if candidate.is_some() { None } else { found.map(|a| a.action) },
                    token: candidate,
                    device: device.clone(),
                    button: b,
                    shared,
                    generation: r.generation,
                });
            }
        }
        let consume = b.kind == Kind::Note && event.is_some();
        if b.kind == Kind::Note {
            if consume {
                self.consumed_notes[b.channel as usize] |= 1u128 << b.number;
            } else {
                let held = &mut self.musical_notes[b.channel as usize][b.number as usize];
                *held = held.saturating_add(1);
            }
        }
        (consume, event)
    }
}
