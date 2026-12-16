//! Sound code shared by StinStudio's own devices, so one engine serves every device that needs
//! it and they all sound and behave alike: the state-variable filter, the sweep filter, noise
//! sources, the roll clock and a splice pitch shifter. Build uses all of them today; the suite's
//! plugins reuse them.
//!
//! Everything here is sample-rate independent and safe on the audio thread (the pitch shifter
//! sizes its delay line in `prepare`, nothing allocates while processing).

pub mod delayline;
pub mod fdn;
pub mod noise;
pub mod pitch;
pub mod pitchshift;
pub mod roll;
pub mod svf;
pub mod sweep;
