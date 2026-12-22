//! Mackie Control Universal (MCU) protocol codec.
//!
//! The protocol every budget and pro control surface speaks in its Mackie/DAW
//! mode (Behringer X-Touch, iCon, Akai, Korg, FaderPort, …): 8+1 faders as
//! pitch bends, per-strip buttons, V-Pots, a jog wheel, transport, and LED
//! write-back, plus SysEx for the host handshake and the LCD.
//!
//! This crate is a pure message codec — no I/O, no threads, no dependencies.
//! The engine that owns the ports and turns messages into project edits lives
//! in `app/src/mcu.rs`; this layer only encodes and decodes bytes.
//!
//! Conventions (verified against the Logic Control documentation and
//! independent reverse-engineering of the hardware, see `docs` below):
//!
//! * Buttons talk to MIDI channel 0. A press is a Note On with a non-zero
//!   velocity immediately followed by a Note Off ("note bang"); the release
//!   may also arrive as a Note On with velocity 0. LEDs are lit by a plain
//!   Note On whose velocity selects the state: `0x00` off, `0x7F` on,
//!   `0x01` blink.
//! * Fader N (N = 0..8, 8 = master) is the 14-bit pitch bend on MIDI channel
//!   N: 0 = bottom, [`RAW_UNITY`] (8192) = the 0 dB detent, 16383 = top.
//! * V-Pots and the jog wheel report relative ticks as a CC value with bit 6
//!   as the sign (`0x01` = +1 clockwise, `0x41` = −1, `0x0F`/`0x71` = fast).
//! * SysEx frames start `F0 00 00 66 <device>` — Mackie Designs' manufacturer
//!   id and the device id ([`DEVICE_MCU`] for a main unit, [`DEVICE_MCU_XT`]
//!   for an extender, [`DEVICE_LOGIC_CONTROL`] / [`DEVICE_LOGIC_CONTROL_XT`]
//!   for the Logic Control twins).
//!
//! Scope: everything the v1 surface needs (faders, buttons, V-Pot/jog ticks,
//! LEDs, the host handshake) plus LCD writes; timecode/assignment segment
//! displays and LCD meters are not modelled yet.

mod curve;
mod decode;
mod encode;
mod handshake;

pub use curve::{position_to_raw, raw_to_position};
pub use decode::{decode, DecodeError, Decoder, Event};
pub use encode::{
    device_query, fader_position, host_connection_reply, host_connection_reply_for, lcd_write, led, vpot_ring_dot, EncodeError,
};
pub use handshake::connection_response;

/// Channel strips on the surface (the master fader is not one of them).
pub const STRIPS: usize = 8;

/// The master fader's strip number (pitch bend channel 8, touch note `0x70`).
pub const MASTER_STRIP: u8 = 8;

/// Fader raw value: bottom of travel (silence).
pub const RAW_MIN: u16 = 0;

/// Fader raw value of the 0 dB detent; hosts anchor unity here so the
/// hardware's printed scale reads true.
pub const RAW_UNITY: u16 = 0x2000;

/// Fader raw value: top of travel.
pub const RAW_MAX: u16 = 0x3FFF;

/// SysEx device id: Mackie Control (Universal/Pro).
pub const DEVICE_MCU: u8 = 0x14;

/// SysEx device id: Mackie Control extender.
pub const DEVICE_MCU_XT: u8 = 0x15;

/// SysEx device id: Emagic Logic Control.
pub const DEVICE_LOGIC_CONTROL: u8 = 0x10;

/// SysEx device id: Emagic Logic Control XT.
pub const DEVICE_LOGIC_CONTROL_XT: u8 = 0x11;

/// The three manufacturer bytes every Mackie/Logic SysEx frame starts with.
pub const SYSEX_MFR: [u8; 3] = [0x00, 0x00, 0x66];

/// An LED state written back to a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Led {
    Off,
    On,
    Blink,
}

/// Every MCU button, addressed the way the protocol does: a note number.
///
/// Strip buttons carry their strip (0..8); `FaderTouch` covers the nine
/// fader-touch notes (0..=8, 8 = master); the two LEDs at the end
/// (`SmpteLed`/`BeatsLed`/`RudeSoloLed`) are host-driven outputs, never
/// pressed on real hardware, and are listed for completeness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Rec(u8),
    Solo(u8),
    Mute(u8),
    Select(u8),
    VPush(u8),
    AssignTrack,
    AssignSend,
    AssignPan,
    AssignPlugin,
    AssignEq,
    AssignInstrument,
    BankLeft,
    BankRight,
    ChannelLeft,
    ChannelRight,
    Flip,
    GlobalView,
    NameValue,
    SmpteBeats,
    /// The F1..F8 function keys (`n` = 1..=8).
    F(u8),
    MidiTracks,
    Inputs,
    AudioTracks,
    AudioInstruments,
    Aux,
    Busses,
    Outputs,
    User,
    Shift,
    Option,
    Control,
    Alt,
    Read,
    Write,
    Trim,
    Touch,
    Latch,
    Group,
    Save,
    Undo,
    Cancel,
    Enter,
    Markers,
    Nudge,
    Cycle,
    Drop,
    Replace,
    Click,
    MasterSolo,
    Rewind,
    FastForward,
    Stop,
    Play,
    Record,
    CursorUp,
    CursorDown,
    CursorLeft,
    CursorRight,
    Zoom,
    Scrub,
    UserSwitch(u8),
    FaderTouch(u8),
    SmpteLed,
    BeatsLed,
    RudeSoloLed,
}

impl Button {
    /// The note number this button lives on (MIDI channel 0).
    pub fn note(self) -> u8 {
        match self {
            Button::Rec(s) => s.min(7),
            Button::Solo(s) => 0x08 + s.min(7),
            Button::Mute(s) => 0x10 + s.min(7),
            Button::Select(s) => 0x18 + s.min(7),
            Button::VPush(s) => 0x20 + s.min(7),
            Button::AssignTrack => 0x28,
            Button::AssignSend => 0x29,
            Button::AssignPan => 0x2A,
            Button::AssignPlugin => 0x2B,
            Button::AssignEq => 0x2C,
            Button::AssignInstrument => 0x2D,
            Button::BankLeft => 0x2E,
            Button::BankRight => 0x2F,
            Button::ChannelLeft => 0x30,
            Button::ChannelRight => 0x31,
            Button::Flip => 0x32,
            Button::GlobalView => 0x33,
            Button::NameValue => 0x34,
            Button::SmpteBeats => 0x35,
            Button::F(n) => 0x35 + n.clamp(1, 8),
            Button::MidiTracks => 0x3E,
            Button::Inputs => 0x3F,
            Button::AudioTracks => 0x40,
            Button::AudioInstruments => 0x41,
            Button::Aux => 0x42,
            Button::Busses => 0x43,
            Button::Outputs => 0x44,
            Button::User => 0x45,
            Button::Shift => 0x46,
            Button::Option => 0x47,
            Button::Control => 0x48,
            Button::Alt => 0x49,
            Button::Read => 0x4A,
            Button::Write => 0x4B,
            Button::Trim => 0x4C,
            Button::Touch => 0x4D,
            Button::Latch => 0x4E,
            Button::Group => 0x4F,
            Button::Save => 0x50,
            Button::Undo => 0x51,
            Button::Cancel => 0x52,
            Button::Enter => 0x53,
            Button::Markers => 0x54,
            Button::Nudge => 0x55,
            Button::Cycle => 0x56,
            Button::Drop => 0x57,
            Button::Replace => 0x58,
            Button::Click => 0x59,
            Button::MasterSolo => 0x5A,
            Button::Rewind => 0x5B,
            Button::FastForward => 0x5C,
            Button::Stop => 0x5D,
            Button::Play => 0x5E,
            Button::Record => 0x5F,
            Button::CursorUp => 0x60,
            Button::CursorDown => 0x61,
            Button::CursorLeft => 0x62,
            Button::CursorRight => 0x63,
            Button::Zoom => 0x64,
            Button::Scrub => 0x65,
            Button::UserSwitch(n) => 0x65 + n.clamp(1, 2),
            Button::FaderTouch(s) => 0x68 + s.min(MASTER_STRIP),
            Button::SmpteLed => 0x71,
            Button::BeatsLed => 0x72,
            Button::RudeSoloLed => 0x73,
        }
    }

    /// The button on a note number, or `None` where the protocol defines
    /// none (`0x74`..`0x77` — `0x76` is the relay click).
    pub fn from_note(note: u8) -> Option<Button> {
        match note {
            0x00..=0x07 => Some(Button::Rec(note)),
            0x08..=0x0F => Some(Button::Solo(note - 0x08)),
            0x10..=0x17 => Some(Button::Mute(note - 0x10)),
            0x18..=0x1F => Some(Button::Select(note - 0x18)),
            0x20..=0x27 => Some(Button::VPush(note - 0x20)),
            0x28 => Some(Button::AssignTrack),
            0x29 => Some(Button::AssignSend),
            0x2A => Some(Button::AssignPan),
            0x2B => Some(Button::AssignPlugin),
            0x2C => Some(Button::AssignEq),
            0x2D => Some(Button::AssignInstrument),
            0x2E => Some(Button::BankLeft),
            0x2F => Some(Button::BankRight),
            0x30 => Some(Button::ChannelLeft),
            0x31 => Some(Button::ChannelRight),
            0x32 => Some(Button::Flip),
            0x33 => Some(Button::GlobalView),
            0x34 => Some(Button::NameValue),
            0x35 => Some(Button::SmpteBeats),
            0x36..=0x3D => Some(Button::F(note - 0x35)),
            0x3E => Some(Button::MidiTracks),
            0x3F => Some(Button::Inputs),
            0x40 => Some(Button::AudioTracks),
            0x41 => Some(Button::AudioInstruments),
            0x42 => Some(Button::Aux),
            0x43 => Some(Button::Busses),
            0x44 => Some(Button::Outputs),
            0x45 => Some(Button::User),
            0x46 => Some(Button::Shift),
            0x47 => Some(Button::Option),
            0x48 => Some(Button::Control),
            0x49 => Some(Button::Alt),
            0x4A => Some(Button::Read),
            0x4B => Some(Button::Write),
            0x4C => Some(Button::Trim),
            0x4D => Some(Button::Touch),
            0x4E => Some(Button::Latch),
            0x4F => Some(Button::Group),
            0x50 => Some(Button::Save),
            0x51 => Some(Button::Undo),
            0x52 => Some(Button::Cancel),
            0x53 => Some(Button::Enter),
            0x54 => Some(Button::Markers),
            0x55 => Some(Button::Nudge),
            0x56 => Some(Button::Cycle),
            0x57 => Some(Button::Drop),
            0x58 => Some(Button::Replace),
            0x59 => Some(Button::Click),
            0x5A => Some(Button::MasterSolo),
            0x5B => Some(Button::Rewind),
            0x5C => Some(Button::FastForward),
            0x5D => Some(Button::Stop),
            0x5E => Some(Button::Play),
            0x5F => Some(Button::Record),
            0x60 => Some(Button::CursorUp),
            0x61 => Some(Button::CursorDown),
            0x62 => Some(Button::CursorLeft),
            0x63 => Some(Button::CursorRight),
            0x64 => Some(Button::Zoom),
            0x65 => Some(Button::Scrub),
            0x66..=0x67 => Some(Button::UserSwitch(note - 0x65)),
            0x68..=0x6F => Some(Button::FaderTouch(note - 0x68)),
            0x70 => Some(Button::FaderTouch(MASTER_STRIP)),
            0x71 => Some(Button::SmpteLed),
            0x72 => Some(Button::BeatsLed),
            0x73 => Some(Button::RudeSoloLed),
            _ => None,
        }
    }

    /// Strip index carried by a strip-level button (`Rec`, `Solo`, `Mute`,
    /// `Select`, `VPush`, `FaderTouch`), else `None`.
    pub fn strip(self) -> Option<u8> {
        match self {
            Button::Rec(s) | Button::Solo(s) | Button::Mute(s) | Button::Select(s) | Button::VPush(s) | Button::FaderTouch(s) => Some(s),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The full button/note table is its own inverse, and the four undefined
    /// notes stay undefined.
    #[test]
    fn button_note_table_round_trips() {
        for note in 0x00u8..=0x73 {
            let b = Button::from_note(note).unwrap_or_else(|| panic!("note {note:#x} undefined"));
            assert_eq!(b.note(), note, "button {b:?} encodes to the wrong note");
            assert_eq!(Button::from_note(b.note()), Some(b));
        }
        for note in 0x74..=0x7F {
            assert_eq!(Button::from_note(note), None, "note {note:#x} should be undefined");
        }
    }

    /// Strip indexes survive the round trip, including the master touch.
    #[test]
    fn strip_buttons_carry_their_strip() {
        for strip in 0u8..STRIPS as u8 {
            for b in [Button::Rec(strip), Button::Solo(strip), Button::Mute(strip), Button::Select(strip), Button::VPush(strip)] {
                assert_eq!(b.strip(), Some(strip));
            }
            assert_eq!(Button::FaderTouch(strip).strip(), Some(strip));
        }
        assert_eq!(Button::FaderTouch(MASTER_STRIP).strip(), Some(MASTER_STRIP));
        assert_eq!(Button::BankLeft.strip(), None);
    }

    /// Out-of-range payloads clamp into their own note block instead of
    /// overflowing `u8` or aliasing onto another button's note.
    #[test]
    fn out_of_range_button_payloads_clamp_safely() {
        assert_eq!(Button::Rec(255).note(), 0x07);
        assert_eq!(Button::Solo(255).note(), 0x0F);
        assert_eq!(Button::Mute(255).note(), 0x17);
        assert_eq!(Button::Select(255).note(), 0x1F);
        assert_eq!(Button::VPush(255).note(), 0x27);
        assert_eq!(Button::F(0).note(), 0x36);
        assert_eq!(Button::F(255).note(), 0x3D);
        assert_eq!(Button::UserSwitch(0).note(), 0x66);
        assert_eq!(Button::UserSwitch(255).note(), 0x67);
        assert_eq!(Button::FaderTouch(255).note(), 0x70);
    }
}
