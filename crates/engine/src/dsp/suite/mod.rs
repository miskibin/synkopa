//! StinStudio's own plugin suite (the design is the project's `stinstudio-suite/plan.md`).
//!
//! Each plugin is a self-contained device in its own folder, with its own parameter table,
//! factory presets and tests, built on the sound code in [`super::shared`] so the suite sounds
//! and behaves alike. Nothing here is registered with the catalog, the device list or the UI
//! yet: each plugin's module docs list what plugging it in needs.
//!
//! Common rules, enforced by [`kit`] and the tests in [`testkit`]:
//! - Parameters live in a plugin's own table ([`kit::ParamDef`] rows, any length), not in the
//!   48-slot [`crate::processor::ParamBlock`]: a whole set arrives as a boxed array through
//!   [`crate::processor::Processor::swap_data`] (move only on the audio thread), one value
//!   through `set_plugin_param` (the row index, normalized 0..1).
//! - The audio callback never allocates, locks or panics; state is flushed of denormals; every
//!   continuous parameter is smoothed; results do not depend on the block size; every output
//!   passes the [`kit::Guard`] (non-finite samples mute the block and reset the device, and a
//!   ceiling stops runaway levels).

pub mod kit;
#[cfg(test)]
pub mod testkit;

pub mod expanse;
pub mod forge;
pub mod lens;
pub mod vertex;
