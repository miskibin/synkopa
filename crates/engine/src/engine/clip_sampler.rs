//! A sampler channel made from an audio clip: it plays exactly the part of the recording the
//! clip plays, at the clip's pitch and speed (FL Studio's audio clip channel, Ableton's
//! "Simpler from clip"). One undo step.
//!
//! A plain clip (or one stretched turntable-style, which is a pitch change) keeps pointing at its
//! file: the sampler's region is the clip's part of it, its pitch the turntable's, so the region
//! can still be widened in the sample editor. A clip with a pitch-keeping stretch, warp markers,
//! a transposition or pitch edits plays a render nobody else has: that part is rendered into a
//! new file of the project's media and the sampler plays all of it.

use std::sync::Arc;

use serde::Serialize;

use super::project_files::{audio_dir, fresh_path, sanitize};
use super::{push_undo, Dirty, Engine, EngineError};
use crate::model::*;
use crate::sources::{render_stretch, write_wav, Audio};

/// What [`Engine::sampler_from_clip`] made.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSampler {
    pub channel_id: Id,
    /// The source the sampler plays: the clip's own, or the new render.
    pub source_id: Id,
    /// The clip's part was rendered into a new file (it is stretched, warped or pitched).
    pub rendered: bool,
}

impl Engine {
    /// Adds a sampler channel at `index` of the rack (default: the end) playing what audio clip
    /// `clip_id` plays. See the module doc.
    pub fn sampler_from_clip(&self, clip_id: Id, index: Option<usize>) -> Result<ClipSampler, EngineError> {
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
                    drop(c);
                    let r = render_stretch(&job);
                    self.core.lock().sources.put_stretch(job.key, r);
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
        let before = c.project.clone();
        let mut sampler = SamplerState::default();
        let (source_id, rendered) = match render {
            None => {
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
                // fades: clip seconds; the sampler's are source milliseconds
                sampler.fade_in_ms = ((f64::from(clip.fade_in) * rate * 1000.0) as f32).clamp(0.0, SamplerState::FADE_MS.1);
                sampler.fade_out_ms = ((f64::from(clip.fade_out) * rate * 1000.0) as f32).clamp(0.0, SamplerState::FADE_MS.1);
                (src.id, false)
            }
            Some((rclip, audio, rate)) => {
                if rclip.source != clip.source || rclip.stretch != clip.stretch || rclip.pitch != clip.pitch || rclip.warp != clip.warp {
                    return Err(err("the clip changed while it was rendered; try again"));
                }
                let sr = f64::from(audio.sr);
                let data: Vec<f32> = if (rate - 1.0).abs() < 1e-9 {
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
                let part = Audio::from_stereo(data, audio.sr, 2);
                let path = fresh_path(&audio_dir(&c), &sanitize(&name));
                write_wav(&path, part.content(), part.sr).map_err(EngineError::Msg)?;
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
                sampler.fade_in_ms = (clip.fade_in * 1000.0).clamp(0.0, SamplerState::FADE_MS.1);
                sampler.fade_out_ms = (clip.fade_out * 1000.0).clamp(0.0, SamplerState::FADE_MS.1);
                (id, true)
            }
        };
        sampler.check().map_err(EngineError::Msg)?;
        let id = c.project.alloc_id();
        let mut ch = Channel::sampler(id, &name, &src.color, source_id);
        ch.root = clip.root;
        if let ChannelSrc::Sample { sampler: s, .. } = &mut ch.src {
            *s = sampler;
        }
        let at = index.unwrap_or(c.project.channels.len()).min(c.project.channels.len());
        c.project.channels.insert(at, ch);
        push_undo(&mut c, before, Some("Sampler from clip".into()));
        c.revision += 1;
        self.sync(&mut c, Dirty { timeline: true, mixer: true, ..Default::default() });
        self.changed(c);
        Ok(ClipSampler { channel_id: id, source_id, rendered })
    }
}

/// Whether the clip plays a render (pitch-keeping stretch, warp, transposition, pitch edits)
/// rather than its file read at some rate.
fn needs_render(c: &Clip) -> bool {
    c.needs_stretch() || c.tune.as_ref().is_some_and(|t| t.is_active())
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
