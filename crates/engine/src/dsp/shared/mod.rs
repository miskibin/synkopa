//! Sound code shared by StinStudio's own devices, so one engine serves every device that needs
//! it and they all sound and behave alike: the state-variable filter, the sweep filter, noise
//! sources, the roll clock and a splice pitch shifter. Build uses all of them today; the suite's
//! plugins reuse them.
//! sources and the roll clock. Build uses all four today; the suite's plugins reuse them.
//! Forge added the nonlinear and dynamics parts: oversampling ([`oversample`]), the waveshaper
//! library ([`shaper`]), phase-coherent band splitting ([`bands`]) and level detection with gain
//! curves ([`detector`]).
//!
//! Everything here is sample-rate independent and safe on the audio thread (the pitch shifter
//! sizes its delay line in `prepare`, nothing allocates while processing).

pub mod bands;
pub mod detector;
pub mod noise;
pub mod oversample;
pub mod pitch;
pub mod roll;
pub mod shaper;
pub mod svf;
pub mod sweep;
