//! Device → host messages.

use crate::Button;

/// One decoded surface message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Fader `strip` (0..8, 8 = master) moved to the 14-bit `raw` position.
    FaderMove { strip: u8, raw: u16 },
    /// A button was pressed or released (fader touches included, see
    /// [`Button::FaderTouch`]).
    Button { button: Button, pressed: bool },
    /// V-Pot `strip` rotated `tick` steps (+ clockwise).
    VPot { strip: u8, tick: i8 },
    /// The jog wheel moved `tick` steps.
    Jog { tick: i8 },
    /// The device announced itself (SysEx `0x01`): its device id (e.g.
    /// [`crate::DEVICE_MCU`] `0x14` or [`crate::DEVICE_LOGIC_CONTROL`] `0x10`),
    /// serial, and four-byte challenge to answer with
    /// [`crate::connection_response`] + [`crate::host_connection_reply_for`].
    HostConnectionQuery { device: u8, serial: [u8; 7], challenge: [u8; 4] },
    /// The device accepted the host connection reply (SysEx `0x03`).
    ConnectionConfirmed,
    /// The device's firmware version string (SysEx `0x14`).
    VersionReply([u8; 5]),
    /// A well-formed message this codec does not model (other channels,
    /// metering, timecode CCs, foreign SysEx, …).
    Unhandled,
}

/// Why a byte stream could not be decoded. Never a panic: callers clear
/// their [`Decoder`] and resynchronise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The stream ended inside a message.
    Truncated,
    /// A byte cannot appear where it did (a stray data byte, an undefined
    /// system-common status).
    BadStatus(u8),
    /// A SysEx frame with an impossible shape.
    BadSysEx(&'static str),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Truncated => write!(f, "the stream ended inside a message"),
            DecodeError::BadStatus(b) => write!(f, "byte {b:#04x} cannot appear here"),
            DecodeError::BadSysEx(why) => write!(f, "bad SysEx frame: {why}"),
        }
    }
}

/// Decode a run of complete MIDI messages from a device, in the order they
/// were sent.
///
/// Returns `Truncated` if the run ends inside a message; feed streaming
/// input through [`Decoder`] instead.
pub fn decode(bytes: &[u8]) -> Result<Vec<Event>, DecodeError> {
    let mut d = Decoder::new();
    let events = d.feed(bytes)?;
    if !d.pending().is_empty() {
        return Err(DecodeError::Truncated);
    }
    Ok(events)
}

/// Maximum incomplete tail retained by [`Decoder`] (a runaway unterminated
/// SysEx frame errors instead of growing memory without bound; every MCU SysEx
/// frame is well under this cap).
pub const MAX_PENDING: usize = 512;

/// A streaming decoder: feed it the chunks as the driver delivers them and
/// collect the complete messages. SysEx frames may span any number of feeds.
/// Running status is accepted: the last channel-voice status carries over
/// into following messages that omit it (legal MIDI, and some units send
/// compact fader/touch bursts that way).
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    run: Option<u8>,
}

impl Decoder {
    pub fn new() -> Self {
        Decoder { buf: Vec::new(), run: None }
    }

    /// Bytes held back waiting for the rest of a message.
    pub fn pending(&self) -> &[u8] {
        &self.buf
    }

    /// Forget anything held back (after an error).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.run = None;
    }

    /// Decode everything complete in `chunk`; keep an incomplete tail for
    /// the next call. Incomplete tails past [`MAX_PENDING`] bytes fail with
    /// [`DecodeError::BadSysEx`] rather than growing unboundedly.
    pub fn feed(&mut self, mut chunk: &[u8]) -> Result<Vec<Event>, DecodeError> {
        let mut events = Vec::new();
        // Fast path: nothing pending — parse directly out of `chunk` so a large
        // burst of complete messages never allocates a huge staging buffer.
        if self.buf.is_empty() {
            let mut at = 0;
            while at < chunk.len() {
                match parse(&chunk[at..], &mut self.run)? {
                    None => break,
                    Some((len, event)) => {
                        if let Some(event) = event {
                            events.push(event);
                        }
                        at += len;
                    }
                }
            }
            let tail = &chunk[at..];
            if tail.len() > MAX_PENDING {
                self.clear();
                return Err(DecodeError::BadSysEx("incomplete frame exceeds pending limit"));
            }
            self.buf.extend_from_slice(tail);
            return Ok(events);
        }
        // Bounded streaming path: feed in slices so an oversized chunk cannot
        // allocate unboundedly into `self.buf` before hitting `MAX_PENDING`.
        while !chunk.is_empty() {
            let room = (MAX_PENDING + 1).saturating_sub(self.buf.len()).max(1);
            let take = chunk.len().min(room);
            self.buf.extend_from_slice(&chunk[..take]);
            chunk = &chunk[take..];
            let mut at = 0;
            while at < self.buf.len() {
                match parse(&self.buf[at..], &mut self.run)? {
                    None => break, // incomplete tail, wait for more
                    Some((len, event)) => {
                        if let Some(event) = event {
                            events.push(event);
                        }
                        at += len;
                    }
                }
            }
            self.buf.drain(..at);
            if self.buf.len() > MAX_PENDING {
                self.clear();
                return Err(DecodeError::BadSysEx("incomplete frame exceeds pending limit"));
            }
        }
        Ok(events)
    }
}

/// Parse one message at the front of `bytes`: `Ok(None)` when the front is
/// an incomplete message, `Ok(Some((len, event)))` when complete (`event`
/// is `None` for skipped real-time bytes). `run` carries the running status
/// across messages and feeds.
fn parse(bytes: &[u8], run: &mut Option<u8>) -> Result<Option<(usize, Option<Event>)>, DecodeError> {
    let b0 = bytes[0];
    // Real-time bytes may sit between messages; they are skipped (they do
    // not disturb running status).
    if b0 >= 0xF8 {
        return Ok(Some((1, None)));
    }
    if b0 == 0xF0 {
        *run = None; // SysEx cancels running status
        return parse_sysex(bytes);
    }
    // The message either begins with its status byte, or (a data byte) with
    // the running status of the last channel-voice message.
    let (status, head) = if b0 >= 0x80 {
        if (0x80..=0xEF).contains(&b0) {
            *run = Some(b0);
        } else {
            *run = None; // system common cancels running status
        }
        (b0, 1)
    } else {
        match *run {
            Some(s) => (s, 0),
            None => return Err(DecodeError::BadStatus(b0)), // a stray data byte
        }
    };
    // Channel voice / system-common message: status, then a fixed number of
    // data bytes.
    let data_bytes = match status {
        0x80..=0xBF | 0xE0..=0xEF => 2,
        0xC0..=0xDF | 0xF1 | 0xF3 => 1,
        0xF2 => 2,
        _ => return Err(DecodeError::BadStatus(status)), // F4..F7
    };
    if bytes.len() < head + data_bytes {
        return Ok(None);
    }
    let data = &bytes[head..head + data_bytes];
    for d in data {
        if *d >= 0x80 {
            *run = None;
            return Err(DecodeError::BadStatus(*d));
        }
    }
    let event = match status {
        0x80..=0x8F => note_event(status & 0x0F, data[0], false),
        0x90..=0x9F => note_event(status & 0x0F, data[0], data[1] != 0),
        0xB0 => cc_event(data[0], data[1]),
        0xE0..=0xEF => {
            let ch = status & 0x0F;
            let raw = ((data[1] as u16) << 7) | data[0] as u16;
            if ch <= 8 {
                Event::FaderMove { strip: ch, raw }
            } else {
                Event::Unhandled
            }
        }
        // Poly/key aftertouch, program change, channel pressure (the meter
        // direction is host→device), other channels' CCs, undefined system
        // commons: well-formed, out of scope.
        _ => Event::Unhandled,
    };
    Ok(Some((head + data_bytes, Some(event))))
}

/// Strip button presses land on channel 0; anything else is unhandled.
fn note_event(ch: u8, note: u8, pressed: bool) -> Event {
    if ch != 0 {
        return Event::Unhandled;
    }
    match Button::from_note(note) {
        Some(button) => Event::Button { button, pressed },
        None => Event::Unhandled,
    }
}

/// V-Pots (CC `0x10`..`0x17`) and the jog wheel (`0x3C`) report relative
/// ticks: bit 6 is the sign, the low six bits the magnitude. A zero
/// magnitude carries no movement and is dropped.
fn cc_event(number: u8, value: u8) -> Event {
    let tick = (value & 0x3F) as i8;
    let tick = if value & 0x40 != 0 { -tick } else { tick };
    if tick == 0 {
        return Event::Unhandled;
    }
    match number {
        0x10..=0x17 => Event::VPot { strip: number - 0x10, tick },
        0x3C => Event::Jog { tick },
        _ => Event::Unhandled,
    }
}

/// Parse a whole SysEx frame starting at `bytes[0] == 0xF0`.
///
/// Per MIDI 1.0:
/// * Real-time bytes (`>= 0xF8`) may appear inside a SysEx frame and are ignored
///   without disturbing the payload.
/// * Any non-realtime status byte (`0x80..=0xF6`) terminates an unterminated
///   SysEx frame so the following message is parsed instead of swallowed.
fn parse_sysex(bytes: &[u8]) -> Result<Option<(usize, Option<Event>)>, DecodeError> {
    let mut len = None;
    for (i, &b) in bytes.iter().enumerate().skip(1) {
        if b == 0xF7 {
            len = Some((i, i + 1));
            break;
        }
        if (0x80..0xF8).contains(&b) {
            // Non-realtime status byte aborts the unterminated SysEx; leave
            // that status byte unconsumed for the next `parse` iteration.
            len = Some((i, i));
            break;
        }
    }
    let Some((end, consumed)) = len else {
        return Ok(None);
    };
    let body: Vec<u8> = bytes[1..end].iter().copied().filter(|&b| b < 0x80).collect();
    // Frames we cannot even shape are consumed and unhandled, so one alien
    // frame never desynchronises the stream. `body[4]` is the command byte:
    // fewer than five body bytes cannot carry one.
    if body.len() < 5 || body[0..3] != crate::SYSEX_MFR {
        return Ok(Some((consumed, Some(Event::Unhandled))));
    }
    let device = body[3];
    let cmd = body[4];
    let params = &body[5..];
    let event = match cmd {
        0x01 if params.len() == 11 => {
            let mut serial = [0u8; 7];
            serial.copy_from_slice(&params[..7]);
            let mut challenge = [0u8; 4];
            challenge.copy_from_slice(&params[7..]);
            Event::HostConnectionQuery { device, serial, challenge }
        }
        0x03 if params.len() == 7 => Event::ConnectionConfirmed,
        0x14 if params.len() == 5 => {
            let mut version = [0u8; 5];
            version.copy_from_slice(params);
            Event::VersionReply(version)
        }
        _ => Event::Unhandled,
    };
    Ok(Some((consumed, Some(event))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fader_position, Button};

    #[test]
    fn faders_decode_from_pitch_bends() {
        for strip in 0u8..=8 {
            for raw in [0u16, 1, 0x7F, 0x80, 8192, 16382, 16383] {
                let ev = decode(&fader_position(strip, raw)).unwrap();
                assert_eq!(ev, vec![Event::FaderMove { strip, raw }]);
            }
        }
        // Channels 9..15 are not faders.
        let ev = decode(&[0xE9, 0x01, 0x40]).unwrap();
        assert_eq!(ev, vec![Event::Unhandled]);
    }

    #[test]
    fn a_sysex_with_no_command_byte_is_unhandled_not_a_crash() {
        // the manufacturer tag matches but the body stops before the command byte
        let ev = decode(&[0xF0, 0x00, 0x00, 0x66, 0x14, 0xF7]).unwrap();
        assert_eq!(ev, vec![Event::Unhandled]);
    }

    #[test]
    fn every_button_decodes_pressed_and_released() {
        for note in 0x00u8..=0x73 {
            let button = Button::from_note(note).unwrap();
            assert_eq!(decode(&[0x90, note, 0x7F]).unwrap(), vec![Event::Button { button, pressed: true }]);
            // Note Off…
            assert_eq!(decode(&[0x80, note, 0x00]).unwrap(), vec![Event::Button { button, pressed: false }]);
            // …and the Note On with velocity 0 form of the release.
            assert_eq!(decode(&[0x90, note, 0x00]).unwrap(), vec![Event::Button { button, pressed: false }]);
        }
        // Undefined notes and other channels are unhandled, not errors.
        assert_eq!(decode(&[0x90, 0x74, 0x7F]).unwrap(), vec![Event::Unhandled]);
        assert_eq!(decode(&[0x91, 0x10, 0x7F]).unwrap(), vec![Event::Unhandled]);
    }

    #[test]
    fn vpot_and_jog_ticks_decode_signed() {
        assert_eq!(decode(&[0xB0, 0x10, 0x01]).unwrap(), vec![Event::VPot { strip: 0, tick: 1 }]);
        assert_eq!(decode(&[0xB0, 0x17, 0x41]).unwrap(), vec![Event::VPot { strip: 7, tick: -1 }]);
        assert_eq!(decode(&[0xB0, 0x12, 0x0F]).unwrap(), vec![Event::VPot { strip: 2, tick: 15 }]);
        assert_eq!(decode(&[0xB0, 0x13, 0x71]).unwrap(), vec![Event::VPot { strip: 3, tick: -49 }]);
        // A zero tick carries no movement and is dropped.
        assert_eq!(decode(&[0xB0, 0x10, 0x00]).unwrap(), vec![Event::Unhandled]);
        assert_eq!(decode(&[0xB0, 0x10, 0x40]).unwrap(), vec![Event::Unhandled]);
        assert_eq!(decode(&[0xB0, 0x3C, 0x01]).unwrap(), vec![Event::Jog { tick: 1 }]);
        assert_eq!(decode(&[0xB0, 0x3C, 0x41]).unwrap(), vec![Event::Jog { tick: -1 }]);
        // Ring CCs, other CC numbers and other channels are unhandled.
        assert_eq!(decode(&[0xB0, 0x30, 0x05]).unwrap(), vec![Event::Unhandled]);
        assert_eq!(decode(&[0xB1, 0x10, 0x01]).unwrap(), vec![Event::Unhandled]);
    }

    #[test]
    fn sysex_frames_decode() {
        // Host connection query: F0 00 00 66 14 01 <7 serial> <4 challenge> F7
        let mut frame = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0x01];
        frame.extend_from_slice(b"0000abc");
        frame.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, 0xF7]);
        assert_eq!(
            decode(&frame).unwrap(),
            vec![Event::HostConnectionQuery { device: crate::DEVICE_MCU, serial: *b"0000abc", challenge: [0x11, 0x22, 0x33, 0x44] }]
        );
        // Logic Control device id (0x10) is preserved so the host reply addresses it back.
        let mut lc_frame = vec![0xF0, 0x00, 0x00, 0x66, crate::DEVICE_LOGIC_CONTROL, 0x01];
        lc_frame.extend_from_slice(b"lc00001");
        lc_frame.extend_from_slice(&[0x01, 0x02, 0x03, 0x04, 0xF7]);
        assert_eq!(
            decode(&lc_frame).unwrap(),
            vec![Event::HostConnectionQuery {
                device: crate::DEVICE_LOGIC_CONTROL,
                serial: *b"lc00001",
                challenge: [0x01, 0x02, 0x03, 0x04],
            }]
        );
        // Real-time bytes (clock/active-sensing) embedded inside a SysEx frame are skipped.
        let mut rt_frame = vec![0xF0, 0x00, 0xF8, 0x00, 0x66, 0x14, 0x01];
        rt_frame.extend_from_slice(b"000");
        rt_frame.push(0xFE);
        rt_frame.extend_from_slice(b"0abc");
        rt_frame.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, 0xF7]);
        assert_eq!(
            decode(&rt_frame).unwrap(),
            vec![Event::HostConnectionQuery { device: crate::DEVICE_MCU, serial: *b"0000abc", challenge: [0x11, 0x22, 0x33, 0x44] }]
        );
        // An unterminated SysEx interrupted by a non-realtime status byte ends cleanly and
        // yields the following message instead of swallowing it.
        assert_eq!(
            decode(&[0xF0, 0x00, 0x00, 0x66, 0x90, 0x5E, 0x7F]).unwrap(),
            vec![Event::Unhandled, Event::Button { button: Button::Play, pressed: true }]
        );
        assert_eq!(decode(&[0xF0, 0x00, 0x00, 0x66, 0x14, 0x03, 0, 0, 0, 0, 0, 0, 0, 0xF7]).unwrap(), vec![Event::ConnectionConfirmed]);
        assert_eq!(
            decode(&[0xF0, 0x00, 0x00, 0x66, 0x14, 0x14, b'V', b'1', b'.', b'0', b'0', 0xF7]).unwrap(),
            vec![Event::VersionReply(*b"V1.00")]
        );
        // Wrong parameter lengths, other commands and foreign manufacturers
        // are consumed as unhandled.
        assert_eq!(decode(&[0xF0, 0x00, 0x00, 0x66, 0x14, 0x01, 0, 0, 0, 0xF7]).unwrap(), vec![Event::Unhandled]);
        assert_eq!(decode(&[0xF0, 0x7D, 0x01, 0x02, 0xF7]).unwrap(), vec![Event::Unhandled]);
        // An LCD write back (never sent by a device, but shaped right).
        assert_eq!(decode(&crate::lcd_write(0, b"Hi").unwrap()).unwrap(), vec![Event::Unhandled]);
    }

    #[test]
    fn real_time_bytes_are_skipped_and_malformed_stream_errors() {
        assert_eq!(decode(&[0xF8, 0x90, 0x5E, 0x7F, 0xFE]).unwrap().len(), 1);
        assert_eq!(decode(&[0xF1]).unwrap_err(), DecodeError::Truncated);
        assert_eq!(decode(&[0x90, 0x10]).unwrap_err(), DecodeError::Truncated);
        assert_eq!(decode(&[0xF0, 0x00]).unwrap_err(), DecodeError::Truncated);
        // A data byte without a status, and the undefined system statuses,
        // are errors, never panics.
        assert_eq!(decode(&[0x7F]).unwrap_err(), DecodeError::BadStatus(0x7F));
        assert_eq!(decode(&[0x90, 0x80, 0x7F]).unwrap_err(), DecodeError::BadStatus(0x80));
        assert_eq!(decode(&[0xF4]).unwrap_err(), DecodeError::BadStatus(0xF4));
        assert_eq!(decode(&[0xF7]).unwrap_err(), DecodeError::BadStatus(0xF7));
    }

    #[test]
    fn mixed_messages_decode_in_sent_order() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&fader_position(0, 16383));
        bytes.push(0xF8);
        bytes.extend_from_slice(&[0x90, 0x10, 0x00]); // Mute 1 released
        bytes.extend_from_slice(&[0x80, 0x5E, 0x00]); // play released
        assert_eq!(
            decode(&bytes).unwrap(),
            vec![
                Event::FaderMove { strip: 0, raw: 16383 },
                Event::Button { button: Button::Mute(0), pressed: false },
                Event::Button { button: Button::Play, pressed: false },
            ]
        );
    }

    /// The streaming decoder reassembles a SysEx split at every byte
    /// boundary and keeps incomplete tails pending.
    #[test]
    fn decoder_reassembles_chunked_frames() {
        let mut frame = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0x01];
        frame.extend_from_slice(b"serial1");
        frame.extend_from_slice(&[0x01, 0x02, 0x03, 0x04, 0xF7]);
        frame.extend_from_slice(&[0x90, 0x5E, 0x7F]);
        let whole = decode(&frame).unwrap();
        for split in 0..frame.len() {
            let mut d = Decoder::new();
            let mut events = d.feed(&frame[..split]).unwrap();
            events.extend(d.feed(&frame[split..]).unwrap());
            assert_eq!(events, whole, "split at {split}");
            assert!(d.pending().is_empty());
        }
        // A trailing partial message stays pending: feeding up to just
        // before the last byte completes the SysEx but holds the note-on.
        let mut d = Decoder::new();
        assert_eq!(d.feed(&frame[..frame.len() - 1]).unwrap(), vec![whole[0]]);
        assert_eq!(d.pending(), &[0x90, 0x5E]);
        assert_eq!(d.feed(&frame[frame.len() - 1..]).unwrap(), vec![whole[1]]);
    }

    /// Running status: a fader burst that omits the repeated `E0` status
    /// decodes as moves, across feeds too, and a real-time byte inside it
    /// does not disturb the carried status.
    #[test]
    fn running_status_carries_the_last_channel_status() {
        let mut d = Decoder::new();
        let mut ev = d.feed(&[0xE0, 0x00, 0x40]).unwrap();
        ev.extend(d.feed(&[0x01, 0x40]).unwrap()); // no status: continues the fader
        ev.extend(d.feed(&[0xF8, 0x02, 0x20]).unwrap()); // a clock tick mid-burst
        assert_eq!(
            ev,
            vec![
                Event::FaderMove { strip: 0, raw: 0x2000 },
                Event::FaderMove { strip: 0, raw: 0x2001 },
                Event::FaderMove { strip: 0, raw: 0x1002 },
            ]
        );
        // A fresh status resets the carry; without one, a leading data byte
        // stays the error it was.
        assert_eq!(decode(&[0x7F]).unwrap_err(), DecodeError::BadStatus(0x7F));
        // System common cancels the carry: the next data byte is an error
        // again, not a message on the old status.
        let mut d = Decoder::new();
        d.feed(&[0xE0, 0x00, 0x40, 0xF1, 0x10]).unwrap();
        assert_eq!(d.feed(&[0x20]).unwrap_err(), DecodeError::BadStatus(0x20));
        // And a clear (the driver's resync) forgets the carry.
        let mut d = Decoder::new();
        d.feed(&[0xE0, 0x00, 0x40]).unwrap();
        d.clear();
        assert_eq!(d.feed(&[0x01, 0x40]).unwrap_err(), DecodeError::BadStatus(0x01));
    }

    #[test]
    fn runaway_unterminated_sysex_errors_without_unbounded_buffering() {
        let mut d = Decoder::new();
        let mut junk = vec![0xF0];
        junk.extend(std::iter::repeat_n(0x00u8, MAX_PENDING + 16));
        assert!(matches!(d.feed(&junk), Err(DecodeError::BadSysEx(_))));
        assert!(d.pending().is_empty());
        // A large valid burst (much bigger than MAX_PENDING) still decodes fine.
        let mut burst = Vec::new();
        for _ in 0..300 {
            burst.extend_from_slice(&fader_position(0, 8192));
        }
        assert_eq!(d.feed(&burst).unwrap().len(), 300);
        assert!(d.pending().is_empty());
    }

    /// A fuzz of deterministic pseudo-random buffers must error or decode,
    /// never panic.
    #[test]
    fn fuzz_decode_never_panics() {
        let mut state = 0xBADC0DEu32;
        let mut next = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        };
        for _ in 0..20_000 {
            let len = (next() % 24) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| next()).collect();
            let _ = decode(&bytes);
            let mut d = Decoder::new();
            let _ = d.feed(&bytes);
            let _ = d.feed(&bytes);
        }
    }
}
