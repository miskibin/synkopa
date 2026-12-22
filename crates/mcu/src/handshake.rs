//! The Mackie host handshake.
//!
//! A device announces itself with a SysEx `0x01` frame carrying its serial
//! and a four-byte challenge. Answering it with the response computed here
//! (via [`crate::host_connection_reply`]) completes the handshake on units
//! that require it; units that do not (most third-party surfaces) work
//! without an answer. The algorithm is the one documented by Emagic for the
//! Logic Control and verified against original hardware by independent
//! reverse engineering.

/// The response to a device's four-byte challenge.
pub fn connection_response(challenge: &[u8; 4]) -> [u8; 4] {
    let c = challenge;
    [
        0x7F & c[0].wrapping_add(c[1] ^ 0x0A).wrapping_sub(c[3]),
        0x7F & ((c[2] >> 4) ^ c[0].wrapping_add(c[3])),
        0x7F & (c[3].wrapping_sub(c[2] << 2) ^ (c[0] | c[1])),
        0x7F & c[1].wrapping_sub(c[2]).wrapping_add(0xF0 ^ (c[3] << 4)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic LCG for the property loop.
    fn lcg(state: &mut u32) -> u8 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 24) as u8
    }

    #[test]
    fn responses_stay_seven_bit() {
        let mut state = 0xC0FFEEu32;
        for _ in 0..10_000 {
            let challenge = [lcg(&mut state), lcg(&mut state), lcg(&mut state), lcg(&mut state)];
            for byte in connection_response(&challenge) {
                assert!(byte <= 0x7F, "response byte {byte:#x} out of range");
            }
        }
    }

    #[test]
    fn responses_are_pinned() {
        // 0 ^ 0x0A and 0xF0 ^ 0x00 make the zero challenge non-zero.
        assert_eq!(connection_response(&[0x00, 0x00, 0x00, 0x00]), [0x0A, 0x00, 0x00, 0x70]);
        assert_eq!(connection_response(&[0x11, 0x22, 0x33, 0x44]), [0x75, 0x56, 0x4B, 0x1F]);
        assert_eq!(connection_response(&[0x7F, 0x7F, 0x7F, 0x7F]), [0x75, 0x79, 0x7C, 0x00]);
    }
}
