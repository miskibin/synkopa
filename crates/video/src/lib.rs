//! `wave-video`: the visualizer video export's pure core. Per-video-frame audio analysis
//! ([`analysis`]), frame rendering onto a `tiny-skia` canvas ([`render`]), and encoding through
//! an ffmpeg binary the caller resolves ([`ffmpeg`]). Nothing here touches the audio thread or
//! the project model, and every frame is a pure function of the mixdown, so exports are
//! deterministic and snapshot-testable.

pub mod analysis;
pub mod encode;
pub mod ffmpeg;
pub mod render;
pub mod shorts;
