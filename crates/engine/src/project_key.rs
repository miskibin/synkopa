//! The song's key as the project sounds now: the notes its pitched channels play in the
//! patterns on the Playlist, together with what its audio clips sound like.
//!
//! The project key is the musician's choice (the toolbar's key badge); this module only
//! *suggests* one. The suggestion stands when the material is enough to tell (a melody or
//! chords, not a drum beat) and the key it finds fits the music clearly better than the key
//! that is set — so a song written in C major is not pestered with "A minor" (the same notes)
//! unless the music really leans there. The badge shows an update mark while a suggestion
//! stands; nothing changes until the user takes it.

use serde::Serialize;

use crate::model::{ChannelSrc, ClipKind, FxKind, Id, Project};
use crate::music::{self, KeyEstimate};

/// Fewer pitched notes than this, over fewer pitch classes, says too little about a key.
const MIN_NOTES: usize = 8;
const MIN_PITCH_CLASSES: usize = 4;
/// The detection's own confidence below this is not offered.
const MIN_CONFIDENCE: f32 = 0.3;
/// How much better (profile correlation, −1..1) the found key must fit than the set one.
const MARGIN: f32 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyName {
    pub root: u8,
    pub minor: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectKey {
    /// The best key for the material, when there is material.
    pub key: Option<KeyEstimate>,
    /// The key worth suggesting instead of the current one (`None`: keep what is set).
    pub suggestion: Option<KeyName>,
    /// The key in use now: the project's, else a Pitch Correct's (as the badge shows it).
    pub current: Option<KeyName>,
    /// Pitched notes counted (each note once, however often its pattern plays).
    pub notes: usize,
    /// Audio clips listened to.
    pub audio_clips: usize,
}

/// Mode of a scale id (`pitch::scale_mask`): 1/3 major, 2/4 minor, 0 chromatic has none.
fn mode_of(scale: u32) -> Option<bool> {
    match scale {
        1 | 3 => Some(false),
        2 | 4 => Some(true),
        _ => None,
    }
}

/// The key in use: the project's, else the first Pitch Correct with a scale (its detected key).
fn current_key(p: &Project) -> Option<(u8, Option<bool>)> {
    if let Some(k) = p.key {
        return Some((k % 12, mode_of(p.scale)));
    }
    p.inserts.iter().flat_map(|i| i.fx.iter()).find(|f| f.kind == FxKind::Tune && f.params.get("scale").copied().unwrap_or(0.0) > 0.0).map(
        |f| {
            let k = f.params.get("key").copied().unwrap_or(0.0).round() as i64;
            (k.rem_euclid(12) as u8, mode_of(f.params.get("scale").copied().unwrap_or(1.0) as u32))
        },
    )
}

/// The sounding pitch class of a note on a channel, when the channel plays pitches: synths,
/// instruments and plugins play the key; a sampler only when its sample is a pitched one of
/// the standard library (its own note is known); drum and unknown samples say nothing.
fn pitch_class(p: &Project, ch: &crate::model::Channel, key: u8) -> Option<u8> {
    match &ch.src {
        ChannelSrc::Sample { source, sampler, slices } => {
            if !slices.is_empty() {
                return None;
            }
            let src = p.sources.iter().find(|s| s.id == *source)?;
            let f = crate::factory::embedded(&src.path).filter(|f| f.pitched)?;
            Some(((f.root as i32 + key as i32 - ch.root as i32 + sampler.semi as i32).rem_euclid(12)) as u8)
        }
        _ => Some(key % 12),
    }
}

/// Pitch-class weights of the notes the song plays: each pattern on an audible track, its notes
/// weighted by length × velocity × how many times the clip plays the pattern. With nothing on
/// the Playlist yet, every pattern counts once (the song is still being written in the Rack).
/// Returns (weights, pitched notes, distinct pitch classes).
pub fn note_chroma(p: &Project) -> ([f32; 12], usize, usize) {
    let any_solo = p.tracks.iter().any(|t| t.solo);
    let mut plays: Vec<(Id, f64)> = vec![];
    for c in p.clips.iter().filter(|c| c.kind == ClipKind::Pat && !c.muted) {
        let Some(tr) = p.tracks.get(c.track as usize) else { continue };
        if !p.track_audible_with(tr, any_solo) {
            continue;
        }
        let Some(pat) = p.patterns.iter().find(|x| x.id == c.source) else { continue };
        let times = (c.len / pat.len.max(0.25)).max(0.25);
        match plays.iter_mut().find(|(id, _)| *id == pat.id) {
            Some(x) => x.1 += times,
            None => plays.push((pat.id, times)),
        }
    }
    if plays.is_empty() {
        plays = p.patterns.iter().map(|x| (x.id, 1.0)).collect();
    }
    let mut w = [0f32; 12];
    let mut notes = 0;
    for (pid, times) in plays {
        let Some(pat) = p.patterns.iter().find(|x| x.id == pid) else { continue };
        for n in &pat.notes {
            let Some(ch) = p.channels.iter().find(|c| c.id == n.ch) else { continue };
            if ch.mute {
                continue;
            }
            let Some(pc) = pitch_class(p, ch, n.p.unwrap_or(ch.root)) else { continue };
            let beats = (n.len as f64 / 4.0).clamp(0.25, 8.0);
            w[pc as usize] += (beats * times) as f32 * n.v.max(0.05);
            notes += 1;
        }
    }
    let classes = w.iter().filter(|v| **v > 0.0).count();
    (w, notes, classes)
}

/// Combines the notes' weights with the audio's chroma (`audio`: summed chroma frames and how
/// many there were) and decides whether to suggest a key over the current one.
pub fn decide(p: &Project, notes: ([f32; 12], usize, usize), audio: ([f32; 12], usize, usize), tuning: f32) -> ProjectKey {
    let (nw, n_notes, classes) = notes;
    let (aw, frames, audio_clips) = audio;
    let enough_notes = n_notes >= MIN_NOTES && classes >= MIN_PITCH_CLASSES;
    let enough_audio = frames >= 20;
    let current = current_key(p);
    let current_name = current.and_then(|(root, minor)| minor.map(|minor| KeyName { root, minor }));
    let none = ProjectKey { key: None, suggestion: None, current: current_name, notes: n_notes, audio_clips };
    if !enough_notes && !enough_audio {
        return none;
    }
    // each kind of material counts as much as the other, whatever its scale
    let mut chroma = [0f32; 12];
    let norm = |x: &[f32; 12]| x.iter().sum::<f32>().max(1e-9);
    let (ns, as_) = (norm(&nw), norm(&aw));
    for k in 0..12 {
        if enough_notes {
            chroma[k] += nw[k] / ns;
        }
        if enough_audio {
            chroma[k] += aw[k] / as_;
        }
    }
    let Some(est) = music::estimate_key(&chroma, tuning) else { return none };
    let best = KeyName { root: est.root, minor: est.minor };
    let suggestion = if est.confidence < MIN_CONFIDENCE {
        None
    } else {
        match current {
            None => Some(best),
            Some((root, mode)) => {
                let same = root == best.root && mode.is_none_or(|m| m == best.minor);
                // the set key's own fit (a chromatic scale is judged as major and minor, the better)
                let fit = match mode {
                    Some(m) => music::key_score(&chroma, root, m),
                    None => music::key_score(&chroma, root, false).max(music::key_score(&chroma, root, true)),
                };
                let best_fit = music::key_score(&chroma, best.root, best.minor);
                (!same && best_fit - fit >= MARGIN).then_some(best)
            }
        }
    };
    ProjectKey { key: Some(est), suggestion, current: current_name, notes: n_notes, audio_clips }
}

#[cfg(test)]
#[path = "project_key_tests.rs"]
mod tests;
