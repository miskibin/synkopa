//! AI variations of a range of a clip (audio, comp or pattern): the clip is rendered alone
//! around the range, ACE-Step repaints the range, and the chosen take replaces that range
//! of the clip with a plain audio clip on the same track. Comps are not involved.
use super::render::{clip_sources, crop_clip, keep_keys};
use super::*;
use crate::engine::tempo::TempoMap;

/// Seconds of the clip rendered on each side of the range, so the model hears what it continues.
const CONTEXT_S: f64 = 6.0;
/// A short fade at each seam of the replacement, against a click where the new audio meets the old.
const SEAM_FADE_S: f32 = 0.003;

/// The clip's audio around the range, rendered once when the variation window first generates.
/// Holds the clip and tempo it was made for: a replace refuses if either changed since.
pub struct VariationInput {
    clip: Clip,
    tempo: TempoMap,
    project_epoch: u64,
    pub from: f64,
    pub to: f64,
    /// The insert the replacement clip plays into (`None`: the track's, like the original).
    insert: Option<Id>,
    /// Interleaved stereo at 48 kHz from the context's start.
    context: Vec<f32>,
    /// The range in seconds of `context`.
    pub mask: [f64; 2],
    pub duration: f64,
    pub name: String,
}

impl VariationInput {
    pub fn write_context(&self, path: &Path) -> Result<(), EngineError> {
        write_wav(path, &self.context, 48000)?;
        Ok(())
    }

    /// The range as the clip plays it now (what Replace swaps out), for A/B listening.
    pub fn original(&self) -> Vec<f32> {
        let b = ((self.mask[1] * 48000.0).round() as usize * 2).min(self.context.len());
        let a = ((self.mask[0] * 48000.0).round() as usize * 2).min(b);
        self.context[a..b].to_vec()
    }

    pub fn clip_id(&self) -> Id {
        self.clip.id
    }
}

impl Engine {
    /// Renders clip `id` alone over `from..to` beats plus up to [`CONTEXT_S`] on each side (inside
    /// the clip). When everything the clip plays goes into one mixer insert, the render is taken
    /// before that insert (its effects, fader and sends are not in it) and the replacement plays
    /// into the same insert again; a pattern spread over several inserts renders through them and
    /// its replacement plays straight into the master. Slow: call off the UI thread.
    pub fn variation_input(
        &self,
        id: Id,
        from: f64,
        to: f64,
        if_revision: Option<u64>,
        cancel: &AtomicBool,
    ) -> Result<VariationInput, EngineError> {
        let err = |s: &str| EngineError::Msg(s.into());
        let (clip, tempo, epoch, dests, own, name) = {
            let c = self.core.lock();
            if let Some(r) = if_revision {
                if r != c.revision {
                    return Err(err(&format!("{ERR_REVISION_CONFLICT} project is at revision {}, not {r}", c.revision)));
                }
            }
            let clip = c.project.clips.iter().find(|x| x.id == id).cloned().ok_or(err("Clip no longer exists."))?;
            if clip.kind == ClipKind::Auto {
                return Err(err("Select an audio, comp or pattern clip."));
            }
            if !from.is_finite() || !to.is_finite() || from < clip.start - 1e-8 || to > clip.start + clip.len + 1e-8 || from >= to {
                return Err(err("Select a range inside the clip."));
            }
            let dests = clip_sources(&c.project, &clip);
            let own = c.project.clip_insert(&clip);
            let name = clip_name(&c.project, &clip);
            (clip, c.project.tempo_map(), c.replaced_at, dests, own, name)
        };
        let (from, to) = (from.max(clip.start), to.min(clip.start + clip.len));
        let (a, b) = (tempo.seconds_at(from), tempo.seconds_at(to));
        if !(0.1..=60.0).contains(&(b - a)) {
            return Err(err("Select between 0.1 and 60 seconds inside the clip."));
        }
        let start_s = (a - CONTEXT_S).max(tempo.seconds_at(clip.start));
        let end_s = (b + CONTEXT_S).min(tempo.seconds_at(clip.start + clip.len));
        let (cfrom, cto) = (tempo.beat_at(start_s).max(clip.start), tempo.beat_at(end_s).min(clip.start + clip.len));
        // one destination: render before it, and the replacement goes back into it
        let dry = dests.len() <= 1;
        let insert = match dests.first() {
            Some(&d) if dry && d != own => Some(d),
            _ if dry => clip.insert,
            _ => Some(0),
        };
        let only: HashSet<Id> = [clip.id].into();
        let scope = |mut p: Project| {
            if dry {
                p.clips.retain(|x| x.id == clip.id || x.kind == ClipKind::Auto);
            } else {
                keep_keys(&mut p, &only);
            }
            for x in p.clips.iter_mut().filter(|x| x.id == clip.id) {
                x.muted = false;
                crop_clip(x, cfrom, cto);
            }
            for t in p.tracks.iter_mut() {
                t.solo = false;
                t.muted = false;
                if dry {
                    t.vol = crate::model::VOL_UNITY;
                }
            }
            for ch in p.channels.iter_mut() {
                ch.solo = false;
            }
            for m in p.inserts.iter_mut() {
                m.solo = false;
                if dry || m.id == 0 {
                    m.fx.clear();
                    m.vol = crate::model::VOL_UNITY;
                    m.pan = 0.0;
                    m.width = 1.0;
                    m.muted = false;
                    m.eq.on = false;
                }
                if dry && m.id != 0 {
                    m.sends.clear();
                    m.master = true;
                }
            }
            p
        };
        let mut context = self.render_scoped(&scope, cfrom, cto, RenderTail::Seconds(0.0), 48000, cancel, &mut |_| {}, None)?.0;
        let frames = ((end_s - start_s) * 48000.0).round() as usize;
        context.resize(frames * 2, 0.0);
        if context.iter().all(|v| v.abs() < 1e-6) {
            return Err(err("This part of the clip is silent: there is nothing to vary."));
        }
        Ok(VariationInput {
            clip,
            tempo,
            project_epoch: epoch,
            from,
            to,
            insert,
            context,
            mask: [a - start_s, b - start_s],
            duration: end_s - start_s,
            name,
        })
    }

    /// Replaces `input`'s range of its clip with the audio in `file` (the range's exact length at
    /// 48 kHz): the clip is cut at the range's edges, the part inside goes and a new audio clip
    /// plays the file there, on the same track and into the same insert. One undo step.
    pub fn replace_with_variation(&self, input: &VariationInput, file: &Path) -> Result<Id, EngineError> {
        let err = |s: &str| EngineError::Msg(s.into());
        let audio = Audio::load(file).map_err(EngineError::Msg)?;
        let want = ((input.mask[1] - input.mask[0]) * 48000.0).round() as usize;
        if audio.sr != 48000 || audio.frames.abs_diff(want) > 1 {
            return Err(err("Variation length does not match the selection."));
        }
        let mut c = self.core.lock();
        if c.replaced_at != input.project_epoch
            || c.project.tempo_map() != input.tempo
            || c.project.clips.iter().find(|x| x.id == input.clip.id) != Some(&input.clip)
        {
            return Err(err("The clip changed since the variation was made. Generate again."));
        }
        let name = format!("{} variation", input.name);
        let path = fresh_path(&audio_dir(&c), &sanitize(&name));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| EngineError::Msg(e.to_string()))?;
        }
        std::fs::copy(file, &path).map_err(|e| EngineError::Msg(e.to_string()))?;
        let before = c.project.clone();
        let color = clip_color(&c.project, &input.clip);
        let source = c.project.alloc_id();
        c.project.sources.push(Source {
            id: source,
            name,
            color,
            path: path.display().to_string(),
            dur: audio.seconds(),
            sr: audio.sr,
            ch: audio.channels,
            peak_db: crate::dsp::gain_to_db(audio.peak()),
        });
        c.sources.insert(source, Arc::new(audio));
        let (from, to) = (input.from, input.to);
        let orig = &input.clip;
        let (start, end) = (orig.start, orig.start + orig.len);
        let mut parts = vec![];
        if start < from - 1e-6 {
            let mut x = orig.clone();
            crop_clip(&mut x, start, from);
            x.fade_out = SEAM_FADE_S;
            parts.push(x);
        }
        if end > to + 1e-6 {
            let mut x = orig.clone();
            crop_clip(&mut x, to, end);
            x.fade_in = SEAM_FADE_S;
            parts.push(x);
        }
        // the first part left keeps the original's id (and so its clip automation)
        c.project.clips.retain(|x| x.id != orig.id);
        for (i, mut x) in parts.into_iter().enumerate() {
            if i > 0 {
                x.id = c.project.alloc_id();
            }
            c.project.clips.push(x);
        }
        let id = c.project.alloc_id();
        c.project.clips.push(Clip {
            id,
            track: orig.track,
            start: from,
            len: to - from,
            offset: 0.0,
            kind: ClipKind::Audio,
            source,
            muted: orig.muted,
            gain: 0.0,
            fade_in: if from > start + 1e-6 { SEAM_FADE_S } else { 0.0 },
            fade_out: if to < end - 1e-6 { SEAM_FADE_S } else { 0.0 },
            pan: 0.0,
            norm: false,
            rev: false,
            tune: None,
            stretch: 1.0,
            resample: false,
            follow_tempo: false,
            pitch: 0.0,
            insert: input.insert,
            root: crate::model::CLIP_ROOT,
            warp: Vec::new(),
            polarity: false,
            swap_stereo: false,
        });
        push_undo(&mut c, before, Some("Replace with variation".into()));
        c.revision += 1;
        self.sync(&mut c, Dirty { timeline: true, ..Default::default() });
        self.changed(c);
        Ok(id)
    }
}
