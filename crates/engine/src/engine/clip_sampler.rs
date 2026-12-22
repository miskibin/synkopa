//! What a sampler channel made from an audio clip plays: exactly the part of the recording the
//! clip plays, at the clip's pitch and speed (FL Studio's audio clip channel, Ableton's
//! "Simpler from clip").
//!
//! A plain clip (or one stretched turntable-style, which is a pitch change) keeps pointing at its
//! file: the sampler's region is the clip's part of it, its pitch the turntable's, so the region
//! can still be widened in the sample editor. A clip with a pitch-keeping stretch, warp markers,
//! a transposition, pitch edits or fades longer than the sampler's has its part rendered (fades
//! included) into a new file of the project's media, which the sampler plays whole.
//!
//! The clip's gain and pan become the channel's volume and pan (a gain past the channel fader's
//! +6 dB has the rest rendered into the file).
//!
//! [`Engine::clip_sample`] only prepares the sound: the channel itself is added by the edit that
//! follows (the UI's, with its rack group and mixer routing; or the CLI's), and a rendered file
//! joins that edit's undo step, as an imported sample does.

use std::sync::Arc;

use serde::Serialize;

use super::project_files::sanitize;
use super::{Dirty, Engine, EngineError};
use crate::model::*;
use crate::sources::{render_stretch, Audio};

/// What a sampler channel made from a clip plays (see [`Engine::clip_sample`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSample {
    /// The source the sampler plays: the clip's own, or the new render.
    pub source_id: Id,
    pub sampler: SamplerState,
    /// The key at which it sounds at its own pitch: the clip's root.
    pub root: u8,
    /// "<sample> (clip)".
    pub name: String,
    pub color: String,
    /// The clip's part was rendered into a new file (it is stretched, warped, pitched, has long
    /// fades or more gain than the channel fader reaches).
    pub rendered: bool,
    /// The channel's volume (fader position) and pan: the clip's gain and pan.
    pub vol: f32,
    pub pan: f32,
}

impl Engine {
    /// The sampler settings (and, when the sampler cannot reproduce the clip, a new source with
    /// the clip's part rendered) for a sampler channel that plays exactly what audio clip
    /// `clip_id` plays. A new source is not an undo step of its own: the edit that follows (the
    /// channel) is, and takes the source with it. See the module doc.
    pub fn clip_sample(&self, clip_id: Id) -> Result<ClipSample, EngineError> {
        let err = |m: &str| EngineError::Msg(m.into());
        // a stretch render can take seconds: it is made outside the lock, like an offline bounce
        let render = loop {
            let mut c = self.core.lock();
            let clip = c.project.clips.iter().find(|x| x.id == clip_id).cloned().ok_or(err("no such clip"))?;
            if clip.kind != ClipKind::Audio {
                return Err(err("only an audio clip can become a sampler channel"));
            }
            if !needs_render(&clip) {
                break None;
            }
            let bpm = c.project.bpm;
            match c.sources.stretch_request(&clip, false, bpm).ok_or(err("the clip's audio is not loaded"))? {
                Ok((audio, rate)) => break Some((clip, audio, rate)),
                Err(job) => {
                    let path = c.project.sources.iter().find(|s| s.id == clip.source).map(|s| s.path.clone());
                    drop(c);
                    let r = render_stretch(&job);
                    let mut c = self.core.lock();
                    // another project may have opened meanwhile: its source of the same id is
                    // another file, which must not get this render
                    if c.project.sources.iter().find(|s| s.id == clip.source).map(|s| s.path.clone()) != path {
                        return Err(err("the project changed while the clip was rendered; try again"));
                    }
                    c.sources.put_stretch(job.key, r);
                }
            }
        };
        let mut c = self.core.lock();
        let clip = c.project.clips.iter().find(|x| x.id == clip_id).cloned().ok_or(err("the clip was deleted"))?;
        let src = c.project.sources.iter().find(|s| s.id == clip.source).cloned().ok_or(err("the clip's source is missing"))?;
        let tempo = c.project.tempo_map();
        // clip seconds from the source origin (`start - offset`, as the mixer reads it) to the clip's edges
        let origin = clip.start - clip.offset;
        let (t0, t1) = (tempo.seconds_between(origin, clip.start), tempo.seconds_between(origin, clip.start + clip.len));
        let name = clip_name(&src.name);
        let (vol, excess) = clip_level(clip.gain);
        let pan = if clip.pan.is_finite() { clip.pan.clamp(-1.0, 1.0) } else { 0.0 };
        // polarity and the stereo swap are mixed in, not rendered: the sampler carries them in both cases
        let mut sampler = SamplerState { polarity: clip.polarity, swap_stereo: clip.swap_stereo, ..Default::default() };
        let Some((rclip, audio, rate)) = render else {
            let audio = c.sources.variant(src.id, false, false).ok_or(err("the clip's audio is not loaded"))?;
            let rate = clip.rendered_rate();
            let frames = audio.frames.max(1) as f64;
            let sr = f64::from(audio.sr);
            let (a, b) = ((t0 * rate * sr / frames).clamp(0.0, 1.0), (t1 * rate * sr / frames).clamp(0.0, 1.0));
            // a reversed clip reads the reversed file: its part of the file is the mirror image
            let (a, b) = if clip.rev { (1.0 - b, 1.0 - a) } else { (a, b) };
            if b - a < f64::from(SamplerState::MIN_SPAN) {
                return Err(err("the clip plays too little of its file for a sampler"));
            }
            sampler.start = a as f32;
            sampler.end = b as f32;
            sampler.reverse = clip.rev;
            sampler.norm = clip.norm;
            // a turntable stretch plays slower and lower: in the sampler that is a pitch change
            let (semi, fine) = split_semis(12.0 * rate.log2());
            sampler.semi = semi;
            sampler.fine = fine;
            // fades: clip seconds; the sampler's are source milliseconds (`needs_render` sent longer ones to a render)
            sampler.fade_in_ms = (f64::from(clip.fade_in) * rate * 1000.0) as f32;
            sampler.fade_out_ms = (f64::from(clip.fade_out) * rate * 1000.0) as f32;
            sampler.check().map_err(EngineError::Msg)?;
            return Ok(ClipSample { source_id: src.id, sampler, root: clip.root, name, color: src.color, rendered: false, vol, pan });
        };
        if rclip != clip {
            return Err(err("the clip changed while it was rendered; try again"));
        }
        drop(c);
        let sr = f64::from(audio.sr);
        let mut data: Vec<f32> = if (rate - 1.0).abs() < 1e-9 {
            let f0 = ((t0 * sr).round().max(0.0) as usize).min(audio.frames);
            let f1 = ((t1 * sr).round().max(0.0) as usize).min(audio.frames);
            audio.content()[f0 * 2..f1.max(f0) * 2].to_vec()
        } else {
            // a failed stretch plays resampled: the part read at that rate, as it sounds
            let n = ((t1 - t0) * sr).round().max(0.0) as usize;
            (0..n)
                .flat_map(|k| {
                    let (l, r) = audio.sample((t0 + k as f64 / sr) * rate * sr);
                    [l, r]
                })
                .collect()
        };
        if data.len() < 32 {
            return Err(err("the clip plays too little of its file for a sampler"));
        }
        // the clip's fades, as it plays them (linear, in clip seconds), go into the file, and
        // the gain the channel fader cannot reach
        let n = data.len() / 2;
        let (fi, fo) = ((f64::from(clip.fade_in) * sr) as usize, (f64::from(clip.fade_out) * sr) as usize);
        for k in 0..n {
            let mut g = excess;
            if k < fi {
                g *= k as f32 / fi as f32;
            }
            if n - k <= fo {
                g *= (n - k - 1) as f32 / fo as f32;
            }
            data[2 * k] *= g;
            data[2 * k + 1] *= g;
        }
        let part = Audio::from_stereo(data, audio.sr, 2);
        let file = self.write_side_file(part.content(), part.sr)?;
        let mut c = self.core.lock();
        let same_source = c.project.sources.iter().any(|s| *s == src);
        if !same_source || c.project.tempo_map() != tempo || !c.project.clips.contains(&clip) {
            return Err(err("the clip changed while it was rendered; try again"));
        }
        let path = file.land(&sanitize(&name)).map_err(EngineError::Msg)?;
        let before = c.project.clone();
        let id = c.project.alloc_id();
        c.project.sources.push(Source {
            id,
            name: name.clone(),
            color: src.color.clone(),
            path: path.display().to_string(),
            dur: part.seconds(),
            sr: part.sr,
            ch: 2,
            peak_db: crate::dsp::gain_to_db(part.peak()),
        });
        c.sources.insert(id, Arc::new(part));
        // not a step of its own: the channel added next is, and takes the source with it (as an import for an edit)
        c.redo.clear();
        c.revision += 1;
        let base = match c.import_base.take() {
            Some((r, b)) if r + 1 == c.revision => b,
            _ => before,
        };
        c.import_base = Some((c.revision, base));
        self.sync(&mut c, Dirty { timeline: true, ..Default::default() });
        self.changed(c);
        Ok(ClipSample { source_id: id, sampler, root: clip.root, name, color: src.color, rendered: true, vol, pan })
    }
}

/// Whether the sampler cannot play the clip from its file: a render (pitch-keeping stretch, warp,
/// transposition, pitch edits), fades longer than the sampler's, or more gain than the channel
/// fader reaches.
fn needs_render(c: &Clip) -> bool {
    let rate = c.rendered_rate();
    let long = |s: f32| f64::from(s) * rate * 1000.0 > f64::from(SamplerState::FADE_MS.1);
    c.needs_stretch()
        || c.tune.as_ref().is_some_and(|t| t.is_active())
        || long(c.fade_in)
        || long(c.fade_out)
        || clip_level(c.gain).1 != 1.0
}

/// The channel fader position playing at clip gain `db`, and the linear gain beyond the fader's
/// top (+6 dB) that a render has to carry (1 when the fader reaches it).
fn clip_level(db: f32) -> (f32, f32) {
    if !db.is_finite() {
        return (fader_pos(1.0), 1.0);
    }
    let top = crate::dsp::gain_to_db(fader_gain(1.0));
    let on_fader = db.min(top);
    let excess = if db > top { 10f32.powf((db - top) / 20.0) } else { 1.0 };
    (fader_pos(10f32.powf(on_fader / 20.0)), excess)
}

/// The fader position (0..1) of linear gain `g` (the inverse of [`fader_gain`]).
fn fader_pos(g: f32) -> f32 {
    (g / 2.0).cbrt().clamp(0.0, 1.0)
}

/// The channel's name: the sample's, marked as a part of it.
fn clip_name(source: &str) -> String {
    format!("{source} (clip)")
}

/// Semitones as the sampler's whole semitones and cents (−100..100), within its ±24.
fn split_semis(s: f64) -> (i8, f32) {
    let s = s.clamp(f64::from(SamplerState::SEMI.0), f64::from(SamplerState::SEMI.1));
    let semi = s.round();
    (semi as i8, ((s - semi) * 100.0) as f32)
}
