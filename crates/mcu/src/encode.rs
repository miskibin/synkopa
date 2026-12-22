//! Host → device messages.

use crate::{Button, Led, DEVICE_MCU, MASTER_STRIP, STRIPS, SYSEX_MFR};

/// A value the encoder refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// An LCD write would run past the 2×56 character buffer.
    LcdOutOfBounds { offset: u8, len: usize },
}

/// Fader `strip` (0..8, 8 = master) to `raw` 14-bit position: a pitch bend.
pub fn fader_position(strip: u8, raw: u16) -> Vec<u8> {
    let ch = strip.min(MASTER_STRIP);
    vec![0xE0 | ch, (raw & 0x7F) as u8, (raw >> 7) as u8]
}

/// Light a button's LED. The device lights it on the Note On alone; no
/// Note Off is sent (that is the device→host press direction). The velocity
/// carries the state: `0x7F` lights it solid, `0x01` flashes it, `0x00` is
/// dark (values between read as off on most units).
pub fn led(button: Button, state: Led) -> Vec<u8> {
    let vel = match state {
        Led::Off => 0x00,
        Led::On => 0x7F,
        Led::Blink => 0x01,
    };
    vec![0x90, button.note(), vel]
}

/// Draw the single-dot V-Pot ring of a strip (0..8) at `value` (0..=11,
/// higher is clamped). The v1 surface does not use rings yet; the encoder is
/// here so the codec covers the protocol class. Ring modes other than the
/// single dot (fan, spread, trim) pack into the same CC value's upper
/// nibble and are not modelled.
pub fn vpot_ring_dot(strip: u8, value: u8) -> Vec<u8> {
    let strip = strip.min((STRIPS as u8).saturating_sub(1));
    vec![0xB0, 0x30 + strip, value.min(0x0B)]
}

/// Write `chars` into the 2×56 LCD character buffer at `offset` (0..=0x6F;
/// `0x00`..`0x37` is the upper line, `0x38`..`0x6F` the lower line). At most
/// 112 characters fit in one frame.
pub fn lcd_write(offset: u8, chars: &[u8]) -> Result<Vec<u8>, EncodeError> {
    if chars.is_empty() || chars.len() > 112 || offset > 0x6F || chars.len() > 0x70 - offset as usize {
        return Err(EncodeError::LcdOutOfBounds { offset, len: chars.len() });
    }
    let mut msg = Vec::with_capacity(chars.len() + 10);
    msg.extend_from_slice(&[0xF0]);
    msg.extend_from_slice(&SYSEX_MFR);
    msg.push(DEVICE_MCU);
    msg.push(0x12);
    msg.push(offset);
    msg.extend_from_slice(chars);
    msg.push(0xF7);
    Ok(msg)
}

/// Host connection query: ask the device to identify itself.
pub fn device_query() -> Vec<u8> {
    sysex(&[0x00])
}

/// Host connection reply: answer the device's challenge with the serial it
/// reported and the computed response (see [`crate::connection_response`]),
/// addressed to [`DEVICE_MCU`].
pub fn host_connection_reply(serial: &[u8; 7], response: &[u8; 4]) -> Vec<u8> {
    host_connection_reply_for(DEVICE_MCU, serial, response)
}

/// Host connection reply addressed to a specific Mackie/Logic device id
/// (echoing the `device` byte from [`crate::Event::HostConnectionQuery`], so
/// Logic Control `0x10` and XT extenders `0x11`/`0x15` accept the answer).
pub fn host_connection_reply_for(device: u8, serial: &[u8; 7], response: &[u8; 4]) -> Vec<u8> {
    let mut params = Vec::with_capacity(12);
    params.push(0x02);
    params.extend_from_slice(serial);
    params.extend_from_slice(response);
    sysex_for(device & 0x7F, &params)
}

/// A SysEx frame on the MCU device id with `params` as the payload.
fn sysex(params: &[u8]) -> Vec<u8> {
    sysex_for(DEVICE_MCU, params)
}

/// A SysEx frame on `device` with `params` as the payload.
fn sysex_for(device: u8, params: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(params.len() + 8);
    msg.extend_from_slice(&[0xF0]);
    msg.extend_from_slice(&SYSEX_MFR);
    msg.push(device);
    msg.extend_from_slice(params);
    msg.push(0xF7);
    msg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RAW_MAX;

    #[test]
    fn fader_positions_pin_the_wire_bytes() {
        assert_eq!(fader_position(0, crate::RAW_UNITY), [0xE0, 0x00, 0x40]);
        assert_eq!(fader_position(0, 0), [0xE0, 0x00, 0x00]);
        assert_eq!(fader_position(0, RAW_MAX), [0xE0, 0x7F, 0x7F]);
        // strip → channel, master rides channel 8.
        assert_eq!(fader_position(3, 1), [0xE3, 0x01, 0x00]);
        assert_eq!(fader_position(MASTER_STRIP, 16383), [0xE8, 0x7F, 0x7F]);
        // An out-of-range strip clamps to the master channel instead of
        // aliasing onto some other strip.
        assert_eq!(fader_position(9, 1), [0xE8, 0x01, 0x00]);
    }

    #[test]
    fn leds_pin_the_wire_bytes() {
        assert_eq!(led(Button::Mute(0), Led::Off), [0x90, 0x10, 0x00]);
        assert_eq!(led(Button::Mute(0), Led::On), [0x90, 0x10, 0x7F]);
        assert_eq!(led(Button::Mute(0), Led::Blink), [0x90, 0x10, 0x01]);
        assert_eq!(led(Button::Play, Led::On), [0x90, 0x5E, 0x7F]);
        assert_eq!(led(Button::RudeSoloLed, Led::On), [0x90, 0x73, 0x7F]);
    }

    #[test]
    fn vpot_rings_are_single_dot_by_default() {
        assert_eq!(vpot_ring_dot(0, 0), [0xB0, 0x30, 0x00]);
        assert_eq!(vpot_ring_dot(7, 11), [0xB0, 0x37, 0x0B]);
        assert_eq!(vpot_ring_dot(7, 200), [0xB0, 0x37, 0x0B]);
    }

    #[test]
    fn lcd_frames_pin_the_wire_bytes() {
        assert_eq!(lcd_write(0x38, b"Hi").unwrap(), [0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, 0x38, b'H', b'i', 0xF7]);
        assert_eq!(lcd_write(0, &[b'x'; 112]).unwrap().len(), 112 + 8);
        assert!(matches!(lcd_write(0, &[]), Err(EncodeError::LcdOutOfBounds { offset: 0, len: 0 })));
        assert!(lcd_write(0, &[b'x'; 113]).is_err());
        assert!(lcd_write(0x6F, b"ab").is_err());
        assert!(lcd_write(0x6F, b"a").is_ok());
        assert!(lcd_write(0x70, b"a").is_err());
    }

    #[test]
    fn handshake_frames_pin_the_wire_bytes() {
        assert_eq!(device_query(), [0xF0, 0x00, 0x00, 0x66, 0x14, 0x00, 0xF7]);
        assert_eq!(
            host_connection_reply(b"0000abc", &[1, 2, 3, 4]),
            [0xF0, 0x00, 0x00, 0x66, 0x14, 0x02, b'0', b'0', b'0', b'0', b'a', b'b', b'c', 1, 2, 3, 4, 0xF7]
        );
        assert_eq!(
            host_connection_reply_for(crate::DEVICE_LOGIC_CONTROL, b"0000abc", &[1, 2, 3, 4]),
            [0xF0, 0x00, 0x00, 0x66, 0x10, 0x02, b'0', b'0', b'0', b'0', b'a', b'b', b'c', 1, 2, 3, 4, 0xF7]
        );
    }
}
