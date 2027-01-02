//! *Make unique as sample*: an audio clip gets a file of its own that holds only the part of the
//! recording it plays. Other clips, the recording and the clip's track stay as they are.
//!
//! The new file is the recording's own samples: its sample rate, mono or stereo as it was, 32-bit
//! float (what the engine decoded, so nothing is rounded), never resampled, stretched, faded or
//! played through the mixer. What shapes the clip stays a setting of the clip:
//!
//! - stretch, resample, transposition, gain, pan, polarity, stereo swap, insert, root: untouched;
//! - reverse stays on: the file is the recording forwards;
//! - warp markers and pitch edits are placed on the file, so they move with its start;
//! - fades stay, and an edge that cut into the recording keeps its [`DECLICK_S`] fade: at the
//!   edge of a file the timeline would no longer add one;
//! - normalize measures the whole file. It stays on when the recording's loudest sample is in the
//!   clip (the gain is then the same), and is written into the file and switched off otherwise.
//!
//! Keep the cubic taps, extra context for stretch analysis, and complete crossing drift notes and pencil segments.

use std::sync::Arc;

use super::project_files::{audio_dir, sanitize, SideFile};
use super::{push_undo, unique_base, Dirty, Engine, EngineError, DECLICK_S};
use crate::model::*;
use crate::sources::{norm_gain, Audio};

/// The clip's cut in a source: the frames to copy, and the clip set up to play the copy.
struct Cut {
    frames: std::ops::Range<usize>,
    clip: Clip,
}

impl Engine {
    /// Writes the part of its source that audio clip `clip_id` plays into a new file in the
    /// project's audio folder and points the clip at it (one undo step). Returns the new source's
    /// id. Like [`Engine::trim_clip`], the copy and the write run without the engine lock, and the
    /// edit is refused if the clip, the tempo or its audio changed meanwhile; a refused or failed
    /// edit changes nothing and leaves no file.
    pub fn make_unique_sample(&self, clip_id: Id) -> Result<Id, EngineError> {
        self.make_unique_sample_at(clip_id, None)
    }

    pub fn make_unique_sample_at(&self, clip_id: Id, if_revision: Option<u64>) -> Result<Id, EngineError> {
        let check = |revision: u64| {
            if let Some(r) = if_revision.filter(|r| *r != revision) {
                return Err(EngineError::Msg(format!(
                    "{} project is at revision {revision}, not {r}",
                    crate::errors::ERR_REVISION_CONFLICT
                )));
            }
            Ok(())
        };
        let err = |m: &str| EngineError::Msg(m.into());
        // Changing one source breaks the seam and would add a de-click fade to both sides.
        let check_join = |c: &super::Core| {
            if super::graph::audio_joins(&c.project, &c.audition).contains_key(&clip_id) {
                return Err(err("this clip has a continuous join; move it away from its neighbour before making a sample"));
            }
            Ok(())
        };
        let (clip, old, audio, tempo, dir) = {
            let c = self.core.lock();
            check(c.revision)?;
            let clip = c.project.clips.iter().find(|x| x.id == clip_id).cloned().ok_or(err("no such clip"))?;
            if clip.kind != ClipKind::Audio {
                return Err(err("only an audio clip can be made unique as a sample"));
            }
            check_join(&c)?;
            let old = c.project.sources.iter().find(|s| s.id == clip.source).cloned().ok_or(err("the clip's source is missing"))?;
            let audio = c.sources.get(old.id).cloned().ok_or(err("the clip's audio file is missing"))?;
            (clip, old, audio, c.project.tempo_map(), audio_dir(&c))
        };
        let Cut { frames, clip: mut cut } = cut_clip(&clip, &audio, &tempo).ok_or(err("the clip plays no part of its file"))?;
        let mut data = audio.content()[frames.start * 2..frames.end * 2].to_vec();
        if clip.norm {
            let (whole, part) = (audio.peak(), data.iter().fold(0f32, |a, b| a.max(b.abs())));
            if part != whole {
                let g = norm_gain(whole);
                data.iter_mut().for_each(|x| *x *= g);
                cut.norm = false;
            }
        }
        let file = SideFile::write_as(&dir, &data, audio.sr, audio.channels)?;
        let new = Audio::from_stereo(data, audio.sr, audio.channels);

        let mut c = self.core.lock();
        check(c.revision)?;
        check_join(&c)?;
        let same_audio = c.sources.get(old.id).is_some_and(|a| Arc::ptr_eq(a, &audio));
        if !same_audio || !c.project.clips.contains(&clip) || c.project.tempo_map() != tempo {
            return Err(err("the clip changed while its sample was written; try again"));
        }
        // "Guitar", "Guitar #2", … like Make unique
        let base = unique_base(&old.name).to_string();
        let (k, name) = (2..).map(|k| (k, format!("{base} #{k}"))).find(|(_, n)| !c.project.sources.iter().any(|s| &s.name == n)).unwrap();
        let path = file.land(&sanitize(&format!("{base} {k}")))?;
        let before = c.project.clone();
        let id = c.project.alloc_id();
        c.project.sources.push(Source {
            id,
            name,
            path: path.display().to_string(),
            dur: new.seconds(),
            sr: new.sr,
            ch: new.channels,
            peak_db: crate::dsp::gain_to_db(new.peak()),
            ..old
        });
        c.sources.insert(id, Arc::new(new));
        cut.source = id;
        if let Some(x) = c.project.clips.iter_mut().find(|x| x.id == clip_id) {
            *x = cut;
        }
        push_undo(&mut c, before, Some("Make unique as sample".into()));
        c.revision += 1;
        self.sync(&mut c, Dirty { timeline: true, ..Default::default() });
        self.changed(c);
        Ok(id)
    }
}

/// Which frames of `audio` (its source, forwards) `clip` plays, and the clip that plays a file of
/// just those frames the same way. `None` when it plays (almost) nothing of it.
fn cut_clip(clip: &Clip, audio: &Audio, tempo: &super::tempo::TempoMap) -> Option<Cut> {
    let (sr, n, dur) = (f64::from(audio.sr), audio.frames, audio.seconds());
    // clip seconds from the source's origin to the clip's edges, as the mixer counts them
    let at = |beat: f64| tempo.seconds_at(beat) - tempo.seconds_at(clip.start - clip.offset);
    let (t0, t1) = (at(clip.start), at(clip.start + clip.len));
    // clip seconds <-> seconds of the (possibly reversed) recording
    let warped = clip.warp_active();
    let from_clip = |t: f64| if warped { clip.warped_from(t, dur) } else { t / clip.stretch };
    let to_clip = |s: f64| if warped { clip.warped_to(s, dur) } else { s * clip.stretch };
    let frame = |t: f64| (from_clip(t) * sr).clamp(0.0, n as f64);
    let (a, b) = (frame(t0), frame(t1));
    if b - a < 16.0 {
        return None;
    }
    let mut f0 = (a.floor() as usize).saturating_sub(wave_audio_file::PAD_LEAD);
    let mut f1 = (b.ceil() as usize + wave_audio_file::PAD_TRAIL).min(n);
    // Stretch analysis reads a 120 ms window. Keep source context on both sides.
    if clip.needs_stretch() {
        let guard = (0.12 * sr).ceil() as usize;
        f0 = f0.saturating_sub(guard);
        f1 = (f1 + guard).min(n);
    }
    if let Some(tune) = &clip.tune {
        // Drift targets use the median of the whole note. Pencil values interpolate between neighbours.
        let mut retain = |start: f64, end: f64| {
            if start * sr < b && end * sr > a {
                f0 = f0.min((start * sr).floor() as usize);
                f1 = f1.max(((end * sr).ceil() as usize).min(n));
            }
        };
        for note in &tune.notes {
            if note.drift > 0.0 {
                retain(note.start, note.end);
            }
        }
        for pair in tune.pencil.windows(2) {
            if pair[1][0] - pair[0][0] <= 0.03 {
                retain(f64::from(pair[0][0]), f64::from(pair[1][0]));
            }
        }
    }
    // a marker right at the cut keeps the distance to the file's ends a warp map needs
    let near = |from: f64, to: f64| to > from && to - from < WARP_SPACING - 1e-9;
    while let Some(w) = clip.warp.iter().find(|w| f0 > 0 && near(f0 as f64 / sr, w.at)) {
        f0 = ((w.at - WARP_SPACING) * sr).max(0.0) as usize;
    }
    while let Some(w) = clip.warp.iter().find(|w| f1 < n && near(w.at, f1 as f64 / sr)) {
        f1 = (((w.at + WARP_SPACING) * sr).ceil() as usize).min(n);
    }
    let (s0, s1) = (f0 as f64 / sr, f1 as f64 / sr);
    let (c0, c1) = (to_clip(s0), to_clip(s1));

    let mut out = clip.clone();
    out.offset = clip.start - tempo.beat_at(tempo.seconds_at(clip.start) - (t0 - c0));
    if warped {
        out.warp.retain(|w| w.at - s0 > WARP_SPACING - 1e-9 && s1 - w.at > WARP_SPACING - 1e-9);
        for w in &mut out.warp {
            *w = WarpPoint { at: w.at - s0, to: w.to - c0 };
        }
        // the map ends at the file's end at the plain stretch: that of this part as a whole
        let s = ((c1 - c0) / (s1 - s0)).clamp(STRETCH_MIN, STRETCH_MAX);
        out.stretch = if (s - 1.0).abs() < 1e-9 { 1.0 } else { s };
    }
    out.tune = clip.tune.as_ref().map(|t| cut_tune(t, s0, s1)).filter(ClipTune::is_active);
    // an edge inside the recording plays a short fade the timeline adds (`exposed_ends`, which
    // counts in seconds of what is read); at the edge of the new file it has to be the clip's own
    let (rate, margin) = (clip.rendered_rate(), 0.001);
    if t0 * rate > margin {
        out.fade_in = clip.fade_in.max(DECLICK_S);
    }
    if t1 * rate < to_clip(dur) * rate - margin {
        out.fade_out = clip.fade_out.max(DECLICK_S);
    }
    Some(Cut { frames: if clip.rev { n - f1..n - f0 } else { f0..f1 }, clip: out })
}

/// Pitch edits of the part `s0..s1` seconds of a recording, in that part's own time.
fn cut_tune(tune: &ClipTune, s0: f64, s1: f64) -> ClipTune {
    let len = s1 - s0;
    let inside = |a: f64, b: f64| (a < s1 && b > s0).then(|| ((a - s0).max(0.0), (b - s0).min(len)));
    let mut t = tune.clone();
    t.notes = tune.notes.iter().filter_map(|n| inside(n.start, n.end).map(|(start, end)| NoteEdit { start, end, ..*n })).collect();
    t.pencil = tune.pencil.iter().filter(|p| (s0..=s1).contains(&f64::from(p[0]))).map(|p| [(f64::from(p[0]) - s0) as f32, p[1]]).collect();
    if let Some(m) = t.reference.as_mut().and_then(|r| r.melody.as_mut()) {
        m.notes = m.notes.iter().filter_map(|n| inside(n.start, n.end).map(|(start, end)| MelodyNote { start, end, ..*n })).collect();
        m.span = m.span.map(|[a, b]| [(a - s0).clamp(0.0, len), (b - s0).clamp(0.0, len)]);
    }
    t
}
