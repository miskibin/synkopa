//! Synkopa's instruments that contain no recordings: every sound is computed while it is played.
//!
//! The engine keeps them in banks, one per channel ([`instbank`]). Nothing here knows about projects,
//! mixers or windows, so an instrument also runs by itself.

pub mod choir;
pub mod flute;
pub mod guitar;
pub mod instbank;
pub mod knobs;
pub mod piano;

/// What an instrument is told apart by: the channel it plays for.
pub type Id = u64;

/// Where a voice plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dest {
    /// A playlist track (then its fader and its insert).
    Track(usize),
    /// Straight into a mixer insert (by index).
    Insert(usize),
    /// The metronome bus.
    Click,
}

/// Balance pan law shared with the mixer: the far side is attenuated linearly.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    (if pan > 0.0 { 1.0 - pan } else { 1.0 }, if pan < 0.0 { 1.0 + pan } else { 1.0 })
}

/// While alive, the calling thread treats denormal floats as zero (x86-64: MXCSR FTZ + DAZ,
/// AArch64: FPCR FZ); the previous mode comes back on drop.
///
/// Every recursive filter, envelope follower and feedback line decays towards zero after its
/// input stops, and passes through the denormal range (below ~1e-38) on the way. Arithmetic on
/// denormals is done in microcode, tens of times slower than normal floats: without this, the
/// seconds after a phrase ends (the chain is not parked until its tail is over) are the most
/// expensive blocks of a song, in every effect at once. The values dropped are 760 dB down.
pub struct NoDenormals(#[allow(dead_code)] u64);

impl NoDenormals {
    #[inline]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut old: u32 = 0;
            // SAFETY: stmxcsr/ldmxcsr read and write the calling thread's SSE control register
            // through a valid pointer to a u32; SSE is part of the x86-64 baseline.
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut old, options(nostack, preserves_flags));
                let new: u32 = old | 0x8040; // FTZ (bit 15) | DAZ (bit 6)
                std::arch::asm!("ldmxcsr [{}]", in(reg) &new, options(nostack, preserves_flags, readonly));
            }
            Self(old as u64)
        }
        #[cfg(target_arch = "aarch64")]
        {
            let old: u64;
            // SAFETY: FPCR is the calling thread's floating-point control register, readable and
            // writable at EL0.
            unsafe {
                std::arch::asm!("mrs {}, fpcr", out(reg) old, options(nomem, nostack, preserves_flags));
                std::arch::asm!("msr fpcr, {}", in(reg) old | (1 << 24), options(nomem, nostack, preserves_flags));
            }
            Self(old)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        Self(0)
    }
}

impl Default for NoDenormals {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for NoDenormals {
    #[inline]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        {
            let old = self.0 as u32;
            // SAFETY: as in `new`; restores the value read there.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &old, options(nostack, preserves_flags, readonly)) };
        }
        #[cfg(target_arch = "aarch64")]
        // SAFETY: as in `new`; restores the value read there.
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.0, options(nomem, nostack, preserves_flags));
        }
    }
}
