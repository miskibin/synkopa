//! The engine tests that depend on how long something takes: a limit in milliseconds, or an edit that
//! has to land while a render runs. They are a program of their own so the
//! rendering tests in `all.rs` do not compete with them for the processor.
//!
//! Run one file: `cargo test -p wave-engine --test timing midi_out::`

mod comping;
mod fx_add_speed;
mod midi_input;
mod midi_out;
mod slow_work;
