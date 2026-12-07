use super::*;
use crate::engine::tempo::TempoMap;

/// Immutable source and timeline used by the worker. Holding the source Arcs also detects a relink.
pub struct VariationInput {
    clip: Clip,
    comp: Comp,
    audio: HashMap<Id, Arc<Audio>>,
    tempo: TempoMap,
    project_epoch: u64,
    from: f64,
    to: f64,
    context_start: f64,
    pub mask: [f64; 2],
    pub duration: f64,
}

impl VariationInput {
    pub fn write_context(&self, path: &Path) -> Result<(), EngineError> {
        let frames = (self.duration * 48000.0).round() as usize;
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        let rt = crate::comp::build(&self.comp, &self.tempo, None, &self.audio);
        rt.render_add(self.context_start, self.clip.start - self.clip.offset, 48000.0, &mut l, &mut r, &self.tempo);
        let data = l.into_iter().zip(r).flat_map(|(l, r)| [l, r]).collect::<Vec<_>>();
        write_wav(path, &data, 48000)?;
        Ok(())
    }
}

fn has_clip_automation(p: &Project, id: Id) -> bool {
    p.automations.iter().any(|a| matches!(a.target, AutoTarget::ClipGain { id: k } | AutoTarget::ClipPan { id: k } if k == id))
}

impl Engine {
    pub fn variation_input(&self, id: Id, from: f64, to: f64, if_revision: Option<u64>) -> Result<VariationInput, EngineError> {
        let err = |s: &str| EngineError::Msg(s.into());
        let c = self.core.lock();
        if let Some(r) = if_revision {
            if r != c.revision {
                return Err(err(&format!("{ERR_REVISION_CONFLICT} project is at revision {}, not {r}", c.revision)));
            }
        }
        let clip = c.project.clips.iter().find(|x| x.id == id).cloned().ok_or(err("Clip no longer exists."))?;
        if !from.is_finite() || !to.is_finite() || from < clip.start || to > clip.start + clip.len + 1e-8 || from >= to {
            return Err(err("Select a range inside the clip."));
        }
        let tempo = c.project.tempo_map();
        let (a, b) = (tempo.seconds_at(from), tempo.seconds_at(to));
        if !(0.1..=60.0).contains(&(b - a)) {
            return Err(err("Select between 0.1 and 60 seconds inside the clip."));
        }
        let comp = match clip.kind {
            ClipKind::Comp => c.project.comp(clip.source).cloned().ok_or(err("Missing comp."))?,
            ClipKind::Audio => {
                if clip.follow_tempo
                    || clip.stretch != 1.0
                    || clip.pitch != 0.0
                    || clip.warp_active()
                    || clip.tune.as_ref().is_some_and(|t| t.is_active())
                    || clip.norm
                    || clip.rev
                    || clip.polarity
                    || clip.swap_stereo
                {
                    return Err(err("Export this processed clip in place before generating a variation."));
                }
                if has_clip_automation(&c.project, id) {
                    return Err(err("Export this automated clip in place before generating a variation."));
                }
                let end = clip.offset + clip.len;
                Comp {
                    id: 0,
                    name: clip_name(&c.project, &clip),
                    takes: vec![Take {
                        id: 0,
                        name: "Original".into(),
                        source: clip.source,
                        start: 0.0,
                        len: end,
                        offset: 0.0,
                        color: None,
                    }],
                    regions: vec![CompRegion { take: 0, from: 0.0, to: end, xfade: Some(0.0) }],
                    xfade: DEFAULT_XFADE,
                }
            }
            _ => return Err(err("Select an audio or comp clip.")),
        };
        let audio = comp_audio(&c.sources, std::slice::from_ref(&comp));
        if comp.takes.iter().any(|t| !audio.contains_key(&t.source)) {
            return Err(err("Relink the missing takes before generating."));
        }
        let context_start = (a - 6.0).max(tempo.seconds_at(clip.start));
        let end = (b + 6.0).min(tempo.seconds_at(clip.start + clip.len));
        Ok(VariationInput {
            clip,
            comp,
            audio,
            tempo,
            project_epoch: c.replaced_at,
            from,
            to,
            context_start,
            mask: [a - context_start, b - context_start],
            duration: end - context_start,
        })
    }

    /// The new take starts unused. Install the file, source, take and (for plain audio) comp in one undo step.
    pub fn place_variation(&self, input: VariationInput, file: &Path) -> Result<Id, EngineError> {
        let audio = Arc::new(Audio::load(file)?);
        if audio.sr != 48000 || audio.frames != ((input.mask[1] - input.mask[0]) * 48000.0).round() as usize {
            return Err(EngineError::Msg("Variation length does not match the selection.".into()));
        }
        let peak_db = crate::dsp::gain_to_db(audio.peak());
        let dir = audio_dir(&self.core.lock());
        std::fs::create_dir_all(&dir).map_err(|e| EngineError::Msg(e.to_string()))?;
        let tmp =
            tempfile::Builder::new().prefix("Variation-").suffix(".wav").tempfile_in(&dir).map_err(|e| EngineError::Msg(e.to_string()))?;
        std::fs::copy(file, tmp.path()).map_err(|e| EngineError::Msg(e.to_string()))?;
        // Let an unrelated fader drag finish its undo gesture before committing the take.
        let started = std::time::Instant::now();
        let mut c = loop {
            let c = self.core.lock();
            if c.gesture.is_none() || c.replaced_at != input.project_epoch {
                break c;
            }
            drop(c);
            if started.elapsed() > Duration::from_secs(60) {
                return Err(EngineError::Msg("Finish the current edit and try again.".into()));
            }
            thread::sleep(Duration::from_millis(40));
        };
        if c.replaced_at != input.project_epoch
            || audio_dir(&c) != dir
            || c.project.tempo_map() != input.tempo
            || c.project.clips.iter().find(|x| x.id == input.clip.id) != Some(&input.clip)
            || (input.clip.kind == ClipKind::Audio && has_clip_automation(&c.project, input.clip.id))
            || (input.clip.kind == ClipKind::Comp && c.project.comp(input.clip.source) != Some(&input.comp))
            || input.audio.iter().any(|(id, old)| c.sources.get(*id).is_none_or(|cur| !Arc::ptr_eq(old, cur)))
        {
            return Err(EngineError::Msg("The source clip or project changed during generation. Generate again.".into()));
        }
        let path = tmp.into_temp_path().keep().map_err(|e| EngineError::Msg(e.to_string()))?;
        let before = c.project.clone();
        let mut comp = input.comp;
        let fresh = input.clip.kind == ClipKind::Audio;
        if fresh {
            comp.id = c.project.alloc_id();
            comp.takes[0].id = c.project.alloc_id();
            comp.regions[0].take = comp.takes[0].id;
        }
        let source = c.project.alloc_id();
        let take = c.project.alloc_id();
        let name = format!("Variation {}", comp.takes.len());
        let track = &c.project.tracks[input.clip.track as usize];
        let color = track.color.clone();
        c.project.sources.push(Source {
            id: source,
            name: name.clone(),
            color,
            path: path.to_string_lossy().into_owned(),
            dur: audio.seconds(),
            sr: audio.sr,
            ch: audio.channels,
            peak_db,
        });
        c.sources.insert(source, audio);
        comp.takes.push(Take {
            id: take,
            name,
            source,
            start: input.clip.offset + input.from - input.clip.start,
            len: input.to - input.from,
            offset: 0.0,
            color: None,
        });
        if fresh {
            let clip = c.project.clips.iter_mut().find(|x| x.id == input.clip.id).unwrap();
            clip.kind = ClipKind::Comp;
            clip.source = comp.id;
            clip.follow_tempo = false;
            clip.resample = false;
            c.project.comps.push(comp);
        } else {
            let id = comp.id;
            *c.project.comps.iter_mut().find(|x| x.id == id).unwrap() = comp;
        }
        push_undo(&mut c, before, Some("Generate variation".into()));
        c.revision += 1;
        self.sync(&mut c, Dirty { timeline: true, ..Default::default() });
        self.changed(c);
        Ok(take)
    }
}
