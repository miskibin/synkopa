//! Hardware controls: what a control sends ([`Source`]), what kind of control it is
//! ([`Control`], told apart while the user moves it during a learn), the app-level
//! action bindings ([`Config`]), and the incoming-message monitor the mappings window
//! shows. Runs on the MIDI driver thread, never on the audio thread.
//!
//! Every message that arrives is decoded once ([`decode`]). A message whose source is bound
//! to an action fires the action and goes no further (a bound key never plays, a bound
//! CC never reaches a parameter). Everything else goes on to the keyboard path.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wave_engine::model::EncoderMode;

use crate::MidiDevice;

/// The kind of message a control sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SrcKind {
    Cc,
    Note,
    Program,
    PitchBend,
    /// Channel pressure (aftertouch); the Roland A-49's D-BEAM [ASSIGN] sends it.
    Pressure,
}

/// One physical control as the computer sees it: the message kind, the channel (0..=15)
/// and the controller, key or program number (0 for pitch bend and pressure).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: SrcKind,
    pub channel: u8,
    pub number: u8,
}

/// How a button sends its presses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Press {
    /// On while held: a high value on press, a low one on release.
    #[default]
    Momentary,
    /// One message per press (a program change, or a latching button that sends 127 and 0
    /// on alternate presses).
    Latched,
}

/// What kind of control a learn saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Control {
    /// Absolute: a knob, fader, wheel or pitch bend lever.
    Knob,
    /// Endless: each message is a step up or down.
    Encoder {
        mode: EncoderMode,
    },
    Button {
        press: Press,
    },
}

/// A decoded control message: where it came from and its value (7-bit, or 0..=16383 for
/// pitch bend; a note-off is a note with value 0).
pub fn decode(raw: &[u8]) -> Option<(Source, u16)> {
    let status = *raw.first()?;
    if !(0x80..0xF0).contains(&status) {
        return None;
    }
    let channel = status & 0x0F;
    let d1 = *raw.get(1)?;
    if d1 > 0x7F {
        return None;
    }
    let d2 = || raw.get(2).copied().filter(|x| *x <= 0x7F);
    let src = |kind, number| Source { kind, channel, number };
    Some(match status & 0xF0 {
        0x80 => (src(SrcKind::Note, d1), 0),
        0x90 => (src(SrcKind::Note, d1), d2()? as u16),
        0xB0 => (src(SrcKind::Cc, d1), d2()? as u16),
        0xC0 => (src(SrcKind::Program, d1), 127),
        0xD0 => (src(SrcKind::Pressure, 0), d1 as u16),
        0xE0 => (src(SrcKind::PitchBend, 0), (d2()? as u16) << 7 | d1 as u16),
        _ => return None,
    })
}

/// What a CC gesture was, from the values it sent in order. `released` = it ended on a
/// low value right after a high one (a momentary button let go).
pub fn classify(values: &[u8]) -> Control {
    let Some(&first) = values.first() else { return Control::Knob };
    // a button sends only the two ends: 127 (or another high value) and 0
    let ends = values.iter().all(|&v| v == 0 || v == 127);
    // 127 again and again with no 0 between: a two's-complement encoder turned slowly left
    if values.len() >= 3 && values.iter().all(|&v| v == 127) {
        return Control::Encoder { mode: EncoderMode::TwosComplement };
    }
    if ends {
        let pressed = values.iter().position(|&v| v == 127);
        let released = pressed.is_some_and(|i| values[i..].contains(&0));
        return Control::Button { press: if released { Press::Momentary } else { Press::Latched } };
    }
    if values.len() == 1 {
        // one in-between value and nothing more: a knob nudged by one step
        return if first == 0 || first == 127 { Control::Button { press: Press::Latched } } else { Control::Knob };
    }
    // An encoder sends small steps around a centre and repeats itself (turning one way sends
    // the same value again and again); a knob sends each position once, in a sweep.
    let repeats = values.windows(2).filter(|w| w[0] == w[1]).count();
    // (a third of the steps repeating is far more than any knob does: it never sends a value twice)
    let repetitive = repeats * 3 >= values.len() - 1;
    let all = |f: fn(u8) -> bool| values.iter().all(|&v| f(v));
    if repetitive {
        if all(|v| (1..=15).contains(&v) || (113..=127).contains(&v)) {
            return Control::Encoder { mode: EncoderMode::TwosComplement };
        }
        if all(|v| (49..=79).contains(&v) && v != 64) {
            return Control::Encoder { mode: EncoderMode::BinaryOffset };
        }
        if all(|v| (1..=15).contains(&v) || (65..=79).contains(&v)) {
            return Control::Encoder { mode: EncoderMode::SignedBit };
        }
    }
    Control::Knob
}

/// The app-level actions a button can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    PlayPause,
    Stop,
    Record,
    Loop,
    Undo,
    Redo,
    TogglePatternSong,
    Metronome,
    PrevChannel,
    NextChannel,
    PrevPattern,
    NextPattern,
    Rewind,
    Forward,
}

impl Action {
    pub const ALL: [Action; 14] = [
        Self::PlayPause,
        Self::Stop,
        Self::Record,
        Self::Loop,
        Self::Undo,
        Self::Redo,
        Self::TogglePatternSong,
        Self::Metronome,
        Self::PrevChannel,
        Self::NextChannel,
        Self::PrevPattern,
        Self::NextPattern,
        Self::Rewind,
        Self::Forward,
    ];
}

/// One button bound to an action. Saved before this model as `{ action, device, button:
/// { kind: "note" | "cc", channel, number } }`, which still reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionBinding {
    pub action: Action,
    pub device: MidiDevice,
    #[serde(alias = "button")]
    pub source: Source,
    #[serde(default)]
    pub press: Press,
}

impl ActionBinding {
    /// Does this message press the button? Updates `held` (the CC buttons that are down).
    fn fires(&self, value: u16, held: &mut bool) -> bool {
        match self.source.kind {
            SrcKind::Note => value > 0,
            SrcKind::Program => true,
            SrcKind::Cc => match self.press {
                Press::Latched => true,
                Press::Momentary => {
                    let down = value >= 64;
                    let rising = down && !*held;
                    *held = down;
                    rising
                }
            },
            SrcKind::PitchBend | SrcKind::Pressure => false,
        }
    }
}

/// The action bindings and the optional separate control port (`input`; `None` = the
/// keyboard's own port carries the controls too).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub input: Option<MidiDevice>,
    pub bindings: Vec<ActionBinding>,
}

impl Config {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.bindings.len() > Action::ALL.len() {
            return Err("Too many action bindings");
        }
        for (i, b) in self.bindings.iter().enumerate() {
            let s = b.source;
            if s.channel > 15 || s.number > 127 {
                return Err("Invalid MIDI control");
            }
            if !matches!(s.kind, SrcKind::Cc | SrcKind::Note | SrcKind::Program) {
                return Err("Only buttons, keys and program changes can run an action");
            }
            if s.kind == SrcKind::Cc && matches!(s.number, 1 | 64 | 120 | 123) {
                return Err("The mod wheel, the sustain pedal and all-notes-off keep their meaning");
            }
            if self.bindings[..i].iter().any(|a| a.action == b.action) {
                return Err("This action already has a control");
            }
            if self.bindings[..i].iter().any(|a| a.source == s && a.device == b.device) {
                return Err("This control already runs another action");
            }
        }
        Ok(())
    }
}

/// The state of the control port as the mappings window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlStatus {
    /// The port the controls are read from (the keyboard's when `shared`).
    pub connected: Option<MidiDevice>,
    pub shared: bool,
    pub error: Option<String>,
    /// Bumped whenever the bindings or the port change: an action event from before is stale.
    pub generation: u32,
}

/// A button pressed: the UI runs the action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionEvent {
    pub action: Action,
    pub generation: u32,
}

/// What a learn saw: the control the user moved and what kind it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnResult {
    pub token: u32,
    pub device: MidiDevice,
    pub source: Source,
    pub control: Control,
}

/// One received message, for the monitor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorEntry {
    pub seq: u64,
    pub device: String,
    pub source: Source,
    pub value: u16,
}

/// The messages received after a given sequence number, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    /// The newest sequence number (pass it back to read only what came after).
    pub seq: u64,
    pub entries: Vec<MonitorEntry>,
}

pub const MONITOR_LEN: usize = 24;
/// A CC gesture ends after this long without a message from that control.
pub const LEARN_QUIET: Duration = Duration::from_millis(250);
/// A gesture of only 127s may be a momentary button still held: its release is worth this wait,
/// or it would learn as latched and run its action on the press and again on the release.
pub const LEARN_HELD: Duration = Duration::from_millis(1500);
const LEARN_MAX_VALUES: usize = 64;

/// A learn in progress: the first control moved, and the values it sent so far.
struct Learn {
    token: u32,
    gesture: Option<(MidiDevice, Source, Vec<u8>, Instant)>,
}

/// The shared state of every open port's callback: bindings, learn and monitor.
#[derive(Default)]
pub(crate) struct Router {
    pub config: Config,
    pub generation: u32,
    learn: Option<Learn>,
    /// The control port's resolved id plus whether it is the keyboard's port too.
    pub active: Option<(String, bool)>,
    pub known: Vec<MidiDevice>,
    monitor: VecDeque<MonitorEntry>,
    seq: u64,
}

impl Router {
    pub fn arm_learn(&mut self, token: Option<u32>) {
        self.learn = token.map(|token| Learn { token, gesture: None });
    }

    pub fn learning(&self) -> bool {
        self.learn.is_some()
    }

    /// Ends a CC gesture that has gone quiet (called by the learn timer). Returns the result.
    pub fn finish_quiet(&mut self, now: Instant) -> Option<LearnResult> {
        let quiet = self.learn.as_ref()?.gesture.as_ref().is_some_and(|(_, _, values, t)| {
            let held = values.len() < 3 && values.iter().all(|&v| v == 127);
            now.duration_since(*t) >= if held { LEARN_HELD } else { LEARN_QUIET }
        });
        quiet.then(|| self.finish())?
    }

    fn finish(&mut self) -> Option<LearnResult> {
        let l = self.learn.take()?;
        let (device, source, values, _) = l.gesture?;
        Some(LearnResult { token: l.token, device, source, control: classify(&values) })
    }

    pub fn monitor(&self, since: u64) -> Monitor {
        Monitor { seq: self.seq, entries: self.monitor.iter().filter(|e| e.seq > since).cloned().collect() }
    }

    fn record(&mut self, device: &MidiDevice, source: Source, value: u16) {
        self.seq += 1;
        if self.monitor.len() == MONITOR_LEN {
            self.monitor.pop_front();
        }
        self.monitor.push_back(MonitorEntry { seq: self.seq, device: device.name.clone(), source, value });
    }

    /// Feeds the learn. Returns a result when the gesture ended with this message.
    fn learn_step(&mut self, device: &MidiDevice, source: Source, value: u16, now: Instant) -> Option<LearnResult> {
        let l = self.learn.as_mut()?;
        match source.kind {
            // a key or a program change is a button: one press is enough
            SrcKind::Note | SrcKind::Program => {
                if source.kind == SrcKind::Note && value == 0 {
                    return None; // the release of a key pressed before the learn
                }
                let press = if source.kind == SrcKind::Note { Press::Momentary } else { Press::Latched };
                let token = l.token;
                self.learn = None;
                Some(LearnResult { token, device: device.clone(), source, control: Control::Button { press } })
            }
            SrcKind::PitchBend | SrcKind::Pressure => {
                let token = l.token;
                self.learn = None;
                Some(LearnResult { token, device: device.clone(), source, control: Control::Knob })
            }
            SrcKind::Cc => {
                let v = value as u8;
                match &mut l.gesture {
                    // another control while one is being learned: ignored, the first one wins
                    Some((d, s, _, _)) if *s != source || d.id != device.id => None,
                    Some((_, _, values, t)) => {
                        if values.len() < LEARN_MAX_VALUES {
                            values.push(v);
                        }
                        *t = now;
                        // a momentary button let go: no need to wait for the quiet
                        let released =
                            v == 0 && values.len() >= 2 && values[values.len() - 2] == 127 && values.iter().all(|&x| x == 0 || x == 127);
                        if released {
                            self.finish()
                        } else {
                            None
                        }
                    }
                    None => {
                        l.gesture = Some((device.clone(), source, vec![v], now));
                        None
                    }
                }
            }
        }
    }
}

/// What one message did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Routed {
    /// The message ran an action or belongs to one: it goes no further.
    pub consume: bool,
    pub action: Option<ActionEvent>,
    pub learned: Option<LearnResult>,
}

/// Per-port state: which mapped buttons are held, and which keys play.
pub(crate) struct Presses {
    cc_held: [u128; 16],
    /// Keys pressed as music (not bound when they went down): their release plays too.
    musical_notes: [[u8; 128]; 16],
    /// Keys whose press was consumed: their release is too.
    consumed_notes: [u128; 16],
}

impl Default for Presses {
    fn default() -> Self {
        Self { cc_held: [0; 16], musical_notes: [[0; 128]; 16], consumed_notes: [0; 16] }
    }
}

impl Presses {
    /// Routes one raw message from `device`. `controls` = this port carries the controls
    /// (the control port, or the keyboard's port when it is shared or no control port is set).
    pub fn route(&mut self, r: &mut Router, device: &MidiDevice, controls: bool, raw: &[u8], now: Instant) -> Routed {
        let Some((source, value)) = decode(raw) else { return Routed::default() };
        r.record(device, source, value);
        let (ch, n) = (source.channel as usize, source.number);
        // a key released: it goes where its press went
        if source.kind == SrcKind::Note && value == 0 {
            let held = &mut self.musical_notes[ch][n as usize];
            if *held > 0 {
                *held -= 1;
                return Routed::default();
            }
            let bit = 1u128 << n;
            let swallow = self.consumed_notes[ch] & bit != 0;
            self.consumed_notes[ch] &= !bit;
            return Routed { consume: swallow, ..Default::default() };
        }
        let mut out = Routed { learned: r.learn_step(device, source, value, now), ..Default::default() };
        // a key pressed during a learn is the learn's, not music
        let mut consume = out.learned.is_some() && source.kind == SrcKind::Note;
        if controls && out.learned.is_none() && !r.learning() {
            let known = &r.known;
            let bound = r
                .config
                .bindings
                .iter()
                .find(|b| b.source == source && crate::resolve_device(&b.device, known).is_some_and(|d| d.id == device.id));
            if let Some(b) = bound {
                consume = true;
                let mut held = self.cc_held[ch] & (1u128 << n) != 0;
                if b.fires(value, &mut held) {
                    out.action = Some(ActionEvent { action: b.action, generation: r.generation });
                }
                if held {
                    self.cc_held[ch] |= 1u128 << n;
                } else {
                    self.cc_held[ch] &= !(1u128 << n);
                }
            }
        }
        if r.learning() && source.kind == SrcKind::Note {
            consume = true; // a learn is waiting: a key does not play meanwhile
        }
        if source.kind == SrcKind::Note {
            if consume {
                self.consumed_notes[ch] |= 1u128 << n;
            } else {
                let held = &mut self.musical_notes[ch][n as usize];
                *held = held.saturating_add(1);
            }
        }
        out.consume = consume;
        out
    }

    /// All notes off on a channel: forget which keys play there.
    pub fn all_off(&mut self, ch: u8) {
        self.musical_notes[ch as usize & 15] = [0; 128];
        self.consumed_notes[ch as usize & 15] = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cc(ch: u8, n: u8) -> Source {
        Source { kind: SrcKind::Cc, channel: ch, number: n }
    }

    #[test]
    fn decodes_every_control_message() {
        assert_eq!(decode(&[0xB0, 74, 63]), Some((cc(0, 74), 63)));
        assert_eq!(decode(&[0xC2, 5]), Some((Source { kind: SrcKind::Program, channel: 2, number: 5 }, 127)));
        assert_eq!(decode(&[0x91, 60, 0]), Some((Source { kind: SrcKind::Note, channel: 1, number: 60 }, 0)));
        assert_eq!(decode(&[0x81, 60, 40]), Some((Source { kind: SrcKind::Note, channel: 1, number: 60 }, 0)));
        assert_eq!(decode(&[0xE0, 0, 64]), Some((Source { kind: SrcKind::PitchBend, channel: 0, number: 0 }, 8192)));
        assert_eq!(decode(&[0xD0, 90]), Some((Source { kind: SrcKind::Pressure, channel: 0, number: 0 }, 90)));
        assert_eq!(decode(&[0xF8]), None);
        assert_eq!(decode(&[0xB0, 74]), None, "truncated");
        assert_eq!(decode(&[0xB0, 74, 200]), None, "bad data byte");
    }

    #[test]
    fn tells_knobs_buttons_and_encoders_apart() {
        // the A-49's C1 knob turned (CC74): a sweep, crossing 64 on the way
        assert_eq!(classify(&[60, 62, 63, 65, 67, 70]), Control::Knob);
        // a knob nudged by one step
        assert_eq!(classify(&[71]), Control::Knob);
        // a momentary button: press and release
        assert_eq!(classify(&[127, 0]), Control::Button { press: Press::Momentary });
        // a latching button: one message per press
        assert_eq!(classify(&[127]), Control::Button { press: Press::Latched });
        assert_eq!(classify(&[0]), Control::Button { press: Press::Latched });
        // encoders: the same small step again and again
        assert_eq!(classify(&[1, 1, 1, 2, 1, 1]), Control::Encoder { mode: EncoderMode::TwosComplement });
        assert_eq!(classify(&[127, 127, 127]), Control::Encoder { mode: EncoderMode::TwosComplement });
        assert_eq!(classify(&[127, 127, 126, 127]), Control::Encoder { mode: EncoderMode::TwosComplement });
        assert_eq!(classify(&[65, 65, 65, 66, 65]), Control::Encoder { mode: EncoderMode::BinaryOffset });
        assert_eq!(classify(&[63, 63, 63, 62]), Control::Encoder { mode: EncoderMode::BinaryOffset });
        // a slow knob sweep through low values is not an encoder: no repeats
        assert_eq!(classify(&[1, 2, 3, 4, 5]), Control::Knob);
    }

    fn router() -> (Router, MidiDevice) {
        let d = MidiDevice { id: "a".into(), name: "A-Series Keyboard".into() };
        (Router { known: vec![d.clone()], ..Default::default() }, d)
    }

    #[test]
    fn a_program_change_learns_at_once_as_a_latched_button() {
        let (mut r, d) = router();
        let mut p = Presses::default();
        r.arm_learn(Some(7));
        let out = p.route(&mut r, &d, true, &[0xC0, 3], Instant::now());
        let l = out.learned.expect("learned");
        assert_eq!((l.token, l.source.kind, l.control), (7, SrcKind::Program, Control::Button { press: Press::Latched }));
        assert!(!r.learning());
    }

    #[test]
    fn a_knob_crossing_the_middle_learns_as_a_knob_after_the_quiet() {
        let (mut r, d) = router();
        let mut p = Presses::default();
        r.arm_learn(Some(1));
        let t0 = Instant::now();
        for (i, v) in [60u8, 62, 64, 66, 68].into_iter().enumerate() {
            let out = p.route(&mut r, &d, true, &[0xB0, 74, v], t0 + Duration::from_millis(i as u64 * 20));
            assert!(out.learned.is_none(), "still turning");
        }
        assert!(r.finish_quiet(t0 + Duration::from_millis(100)).is_none(), "not quiet yet");
        let l = r.finish_quiet(t0 + Duration::from_millis(400)).expect("quiet");
        assert_eq!((l.source, l.control), (cc(0, 74), Control::Knob));
    }

    #[test]
    fn a_momentary_button_learns_on_release_and_another_control_is_ignored() {
        let (mut r, d) = router();
        let mut p = Presses::default();
        r.arm_learn(Some(2));
        let t = Instant::now();
        assert!(p.route(&mut r, &d, true, &[0xB0, 80, 127], t).learned.is_none());
        assert!(p.route(&mut r, &d, true, &[0xB0, 74, 50], t).learned.is_none(), "another control mid-gesture");
        let l = p.route(&mut r, &d, true, &[0xB0, 80, 0], t).learned.expect("released");
        assert_eq!((l.source, l.control), (cc(0, 80), Control::Button { press: Press::Momentary }));
    }

    #[test]
    fn a_button_held_through_the_quiet_still_learns_as_momentary() {
        let (mut r, d) = router();
        let mut p = Presses::default();
        r.arm_learn(Some(3));
        let t = Instant::now();
        assert!(p.route(&mut r, &d, true, &[0xB0, 80, 127], t).learned.is_none());
        assert!(r.finish_quiet(t + Duration::from_millis(600)).is_none(), "it may still be down");
        let l = p.route(&mut r, &d, true, &[0xB0, 80, 0], t + Duration::from_millis(700)).learned.expect("released");
        assert_eq!(l.control, Control::Button { press: Press::Momentary });
        // a latching button sends nothing more: it learns once the wait is over
        r.arm_learn(Some(4));
        p.route(&mut r, &d, true, &[0xB0, 81, 127], t);
        let l = r.finish_quiet(t + LEARN_HELD).expect("waited long enough");
        assert_eq!(l.control, Control::Button { press: Press::Latched });
    }

    #[test]
    fn bound_controls_fire_actions_and_never_reach_the_keyboard_path() {
        let (mut r, d) = router();
        let mut p = Presses::default();
        let bind = |action, source, press| ActionBinding { action, device: d.clone(), source, press };
        r.config.bindings = vec![
            bind(Action::PlayPause, Source { kind: SrcKind::Program, channel: 0, number: 1 }, Press::Latched),
            bind(Action::Stop, cc(0, 80), Press::Momentary),
            bind(Action::Record, cc(0, 81), Press::Latched),
        ];
        let t = Instant::now();
        let fired = |p: &mut Presses, r: &mut Router, raw: &[u8]| {
            let o = p.route(r, &d, true, raw, t);
            assert!(o.consume, "{raw:?} is consumed");
            o.action.map(|a| a.action)
        };
        // the A-49's S2 in its default setting: a program change each press
        assert_eq!(fired(&mut p, &mut r, &[0xC0, 1]), Some(Action::PlayPause));
        assert_eq!(fired(&mut p, &mut r, &[0xC0, 1]), Some(Action::PlayPause));
        // momentary: press fires, release and repeats do not
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 80, 127]), Some(Action::Stop));
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 80, 127]), None);
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 80, 0]), None);
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 80, 127]), Some(Action::Stop));
        // latched: 127 and 0 on alternate presses, each one a press
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 81, 127]), Some(Action::Record));
        assert_eq!(fired(&mut p, &mut r, &[0xB0, 81, 0]), Some(Action::Record));
        // an unbound knob passes through
        assert!(!p.route(&mut r, &d, true, &[0xB0, 74, 70], t).consume);
        // a port that does not carry controls fires nothing
        let o = p.route(&mut r, &d, false, &[0xC0, 1], t);
        assert_eq!(o.action, None);
        // the monitor saw them all, newest last, capped
        let m = r.monitor(0);
        assert_eq!(m.entries.last().map(|e| (e.source.kind, e.value)), Some((SrcKind::Program, 127)));
        assert_eq!(r.monitor(m.seq).entries.len(), 0);
    }

    #[test]
    fn a_saved_transport_binding_still_reads() {
        let old = r#"{"input":null,"bindings":[{"action":"playPause","device":{"id":"a","name":"K"},"button":{"kind":"cc","channel":15,"number":106}}]}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert_eq!(c.bindings[0].source, cc(15, 106));
        assert_eq!(c.bindings[0].press, Press::Momentary);
        assert!(c.validate().is_ok());
    }

    #[test]
    fn validation_refuses_doubles_and_controls_that_cannot_press() {
        let d = MidiDevice { id: "a".into(), name: "K".into() };
        let b = |action, source| ActionBinding { action, device: d.clone(), source, press: Press::Momentary };
        let ok = Config { input: None, bindings: vec![b(Action::Stop, cc(0, 80)), b(Action::Loop, cc(1, 80))] };
        assert!(ok.validate().is_ok(), "the same CC on another channel is another control");
        let twice = Config { input: None, bindings: vec![b(Action::Stop, cc(0, 80)), b(Action::Loop, cc(0, 80))] };
        assert!(twice.validate().is_err());
        let bend = Config { input: None, bindings: vec![b(Action::Stop, Source { kind: SrcKind::PitchBend, channel: 0, number: 0 })] };
        assert!(bend.validate().is_err());
        let pedal = Config { input: None, bindings: vec![b(Action::Stop, cc(0, 64))] };
        assert!(pedal.validate().is_err());
    }
}
