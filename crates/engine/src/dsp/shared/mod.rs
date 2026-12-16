//! Sound code shared by StinStudio's own devices, so one engine serves every device that needs
//! it and they all sound and behave alike: the state-variable filter, the sweep filter, noise
//! sources and the roll clock. Build uses all four today; the suite's plugins reuse them.
//!
//! Everything here is allocation-free, sample-rate independent and safe on the audio thread.

pub mod noise;
pub mod roll;
pub mod svf;
pub mod sweep;
