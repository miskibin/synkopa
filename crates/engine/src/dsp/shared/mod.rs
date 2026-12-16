//! Sound code shared by StinStudio's own devices, so one engine serves every device that needs
//! it and they all sound and behave alike: the state-variable filter, the sweep filter, noise
//! sources, the roll clock and a splice pitch shifter. Build uses all of them today; the suite's
//! plugins reuse them.
//! sources and the roll clock (Build uses all four), and Lens's meter helpers and spectrum frames,
//! which the suite's other analysers reuse.
//!
//! Everything here is sample-rate independent and safe on the audio thread (the pitch shifter
//! sizes its delay line in `prepare`, nothing allocates while processing).

pub mod meters;
pub mod noise;
pub mod pitch;
pub mod roll;
pub mod spectrum;
pub mod svf;
pub mod sweep;
