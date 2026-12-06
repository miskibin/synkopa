use std::sync::Arc;

use serde::Serialize;

use crate::sources::Audio;

/// Harmonix classifier order, excluding the start and end labels.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionLabel {
    Intro,
    Outro,
    Break,
    Bridge,
    Inst,
    Solo,
    Verse,
    Chorus,
}

impl SectionLabel {
    pub fn title(self) -> &'static str {
        match self {
            Self::Intro => "Intro",
            Self::Outro => "Outro",
            Self::Break => "Break",
            Self::Bridge => "Bridge",
            Self::Inst => "Inst",
            Self::Solo => "Solo",
            Self::Verse => "Verse",
            Self::Chorus => "Chorus",
        }
    }
}

/// One section with a mean frame-label probability in 0..1.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub label: SectionLabel,
    pub confidence: f32,
}

/// Structure on the clip's timeline, in project beats.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Structure {
    pub model: String,
    pub downbeats: Vec<f64>,
    pub sections: Vec<Section>,
}

/// Full-source mono HTDemucs output at 44.1 kHz, in all-in-one input order.
pub type StructureStems = [Vec<f32>; 4];

/// Predictions in source seconds, independently of clip placement and warp.
pub struct SourceStructure {
    pub downbeats: Vec<f64>,
    pub sections: Vec<Section>,
}

/// Return false to cancel the analysis.
pub type Progress<'a> = dyn Fn(&'static str, f64) -> bool + 'a;

pub fn report(progress: &Progress<'_>, stage: &'static str, fraction: f64) -> Result<(), String> {
    if progress(stage, fraction) {
        Ok(())
    } else {
        Err(crate::errors::ERR_CANCELLED.into())
    }
}

/// Both calls run off the audio thread and outside the project lock.
pub trait StructureModel: Send + Sync {
    fn name(&self) -> &'static str;
    fn separate(&self, audio: &Audio, progress: &Progress<'_>) -> Result<Arc<StructureStems>, String>;
    fn analyze(&self, stems: &StructureStems, progress: &Progress<'_>) -> Result<SourceStructure, String>;
}
