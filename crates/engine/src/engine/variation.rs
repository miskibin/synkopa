//! Melody layers for a Playlist clip. Plan, audition and commit use the same
//! deterministic note builder. All times are relative to the focused clip.
use super::*;
use crate::harmonize::MelodyNote;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum VariationKind {
    Answer,
    Shadow,
    Arpeggio,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum VariationMode {
    Plan,
    Original,
    Preview,
    Apply,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variation {
    pub clip_id: Id,
    pub source_channel: Option<Id>,
    pub target: Option<Id>,
    pub kind: VariationKind,
    pub octave: i32,
    pub mode: VariationMode,
    pub revision: u64,
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum VariationResult {
    Plan { notes: Vec<Note>, motif: Vec<Note>, context: bool },
    Preview { seconds: f64 },
    Applied { clip_id: Id, pattern_id: Id, channel_id: Id, revision: u64 },
}

#[derive(Default, Clone)]
struct Cell {
    weights: [f64; 12],
    top: Option<(u8, f64)>,
    attack: bool,
}

fn grid(notes: &[MelodyNote], beats: f64) -> Vec<Cell> {
    let count = (beats * 2.).ceil() as usize;
    let mut cells = vec![Cell::default(); count];
    for note in notes {
        let end = note.start + note.len;
        for (i, c) in cells.iter_mut().enumerate().take((end * 2.).ceil() as usize).skip((note.start * 2.) as usize) {
            let at = i as f64 / 2.;
            let duration = (end.min(at + 0.5) - note.start.max(at)).max(0.);
            let weight = duration * note.vel;
            c.attack |= note.start >= at && note.start < at + 0.5;
            c.weights[note.key as usize % 12] += weight;
            if c.top.is_none_or(|(k, w)| weight > w || (weight == w && note.key > k)) {
                c.top = Some((note.key, weight));
            }
        }
    }
    cells
}

fn strongest(weights: &[f64; 12]) -> Vec<u8> {
    let mut order: Vec<u8> = (0..12).collect();
    order.sort_by(|&a, &b| weights[b as usize].total_cmp(&weights[a as usize]));
    let threshold = (weights[order[0] as usize] * 0.26).max(0.012);
    order.retain(|&k| weights[k as usize] >= threshold);
    order.truncate(4);
    order
}

// Pick a nearby sounding chord tone. A lone bass note is not enough
// information to override a motif's pitch.
fn fit(key: u8, harmony: &[u8]) -> u8 {
    if harmony.len() < 2 {
        return key;
    }
    (key.saturating_sub(5)..=key.saturating_add(5)).filter(|n| harmony.contains(&(n % 12))).min_by_key(|n| n.abs_diff(key)).unwrap_or(key)
}

/// Measure the displayed clip, not just its loudest pitch class. Sustained bass
/// can hide fresh piano attacks in chroma. Leave those cells to the original.
struct AudioPhrase {
    rests: Vec<bool>,
    starts: Vec<(usize, usize, f32)>,
}
impl AudioPhrase {
    fn measure(c: &Clip, bpm: f64, audio: &Audio) -> Self {
        let dur = audio.seconds();
        let sr = f64::from(audio.sr);
        let frame = |beat: f64| {
            let at = (beat.min(c.len) + c.offset) * 60. / bpm;
            (c.warped_from(at, dur).clamp(0., dur) * sr).round() as usize
        };
        let bin = (audio.sr as usize / 100).max(1);
        let peak = |a: usize, b: usize| {
            let read = |f: usize| if c.rev { audio.frames.saturating_sub(f) } else { f };
            let (a, b) = (read(a), read(b));
            audio.peaks.get(2 * (a.min(b) / bin)..2 * a.max(b).div_ceil(bin)).unwrap_or_default().iter().fold(0f32, |v, x| v.max(x.abs()))
        };
        let starts: Vec<_> = (0..(c.len * 2.).ceil() as usize)
            .map(|i| {
                let beat = i as f64 / 2.;
                let a = frame(beat);
                (a, frame(beat + 0.5), peak(a, frame(beat + 0.43)))
            })
            .collect();
        let max = starts.iter().fold(0f32, |v, x| v.max(x.2));
        let rests = starts.iter().enumerate().map(|(i, &(_, _, p))| i > 0 && p < max * 0.40 && p <= starts[i - 1].2 * 1.25).collect();
        Self { rests, starts }
    }

    /// Reuse an exposed note from the loop as a pitched sampler. Reject
    /// mixtures rather than transposing the backing along with the note.
    fn sampler(&self, c: &Clip, audio: &Audio, id: Id, color: &str) -> Option<Channel> {
        if c.rev || c.tune.is_some() {
            return None;
        }
        let sr = audio.sr as usize;
        let size = (sr / 6).next_power_of_two().clamp(2048, 32768) * 2;
        let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let mut input = fft.make_input_vec();
        let mut out = fft.make_output_vec();
        let mut best = None;
        let mut confidence = 0.82;
        for (i, &(start, end, level)) in self.starts.iter().enumerate() {
            if self.rests[i] || level < 0.0001 || (i > 0 && level < self.starts[i - 1].2 * 1.4) {
                continue;
            }
            let n = (end - start).min(sr * 15 / 100).min(size);
            if n < sr / 10 || n as f32 / (audio.frames as f32) < SamplerState::MIN_SPAN {
                continue;
            }
            input.fill(0.);
            let pcm = audio.content().get(start * 2..(start + n) * 2)?;
            for (j, frame) in pcm.as_chunks::<2>().0.iter().enumerate() {
                let window = (std::f32::consts::PI * j as f32 / n as f32).sin();
                input[j] = (frame[0] + frame[1]) * window * window;
            }
            fft.process(&mut input, &mut out).ok()?;
            let power = |j: usize| out[j].norm_sqr();
            let k = (1..out.len() - 1).max_by(|&a, &b| power(a).total_cmp(&power(b)))?;
            let hz = k as f32 * sr as f32 / size as f32;
            if !(140.0..=1700.0).contains(&hz) {
                continue;
            }
            let radius = (2 * size).div_ceil(n);
            let total = out.iter().map(|v| v.norm_sqr()).sum::<f32>();
            let share = (k.saturating_sub(radius)..=(k + radius).min(out.len() - 1)).map(power).sum::<f32>() / total.max(1e-10);
            if share > confidence {
                confidence = share;
                let midi = crate::pitch::hz_to_midi(hz);
                let mut ch = Channel::sampler(id, "Loop tone", color, c.source);
                ch.root = midi.round() as u8;
                if let ChannelSrc::Sample { sampler, .. } = &mut ch.src {
                    sampler.start = start as f32 / audio.frames as f32;
                    sampler.end = (start + n) as f32 / audio.frames as f32;
                    sampler.fine = (midi.round() - midi) * 100.;
                    sampler.fade_in_ms = 3.;
                    sampler.fade_out_ms = 105.;
                    sampler.check().ok()?;
                }
                best = Some(ch);
            }
        }
        best
    }
}

fn compose(
    lead: &[MelodyNote],
    backing: &[MelodyNote],
    beats: f64,
    channel: Id,
    settings: &Variation,
    audio: bool,
    phrase: Option<&AudioPhrase>,
) -> (Vec<Note>, Vec<Note>) {
    let voice = grid(lead, beats);
    let bed = grid(backing, beats);
    let is_rest = |i: usize| phrase.map_or_else(|| voice[i].top.is_none(), |p| p.rests[i]);
    let mut motif = Vec::new();
    let mut notes = Vec::new();
    let mut history = Vec::new();
    let mut space = 0;
    let mut last = None;
    let mut arp: usize = 0;
    for (i, c) in voice.iter().enumerate() {
        let at = i as f64 * 0.5;
        let remaining = ((beats - at) * 4.) as f32;
        if remaining < 0.25 {
            break;
        }
        let key = c.top.map(|(k, _)| k);
        let fresh = key.is_some() && (key != last || (!audio && c.attack));
        let chord = strongest(&bed[i].weights);
        let mut play = |pitch: u8, duration: f32, velocity: f32| {
            let mut k = i32::from(pitch);
            while k < 55 {
                k += 12;
            }
            while k > 78 {
                k -= 12;
            }
            k += settings.octave * 12;
            let mut n = Note::new(channel, i as f32 * 2., duration.min(remaining), Some(k as u8));
            n.v = velocity;
            notes.push(n);
        };
        if let Some(k) = key {
            motif.push(Note::new(0, i as f32 * 2., 2f32.min(remaining), Some(k)));
            if fresh && !(phrase.is_some() && is_rest(i)) {
                history.push(k);
            }
        }
        match settings.kind {
            VariationKind::Answer => {
                // Leave the first eighth of a rest empty when there's room.
                if !is_rest(i) {
                    space = 0;
                } else if !history.is_empty() {
                    let room = i + 1 < voice.len() && is_rest(i + 1);
                    // One soft pickup or a two-note reply, resolving to the last pitch.
                    let short_pair = audio && space == 0 && room && (i + 2 == voice.len() || !is_rest(i + 2));
                    if short_pair || (space == 0 && !room && !audio) || space == 1 || space == 2 {
                        let resolve = space == 2 || !room;
                        let j = history.len().saturating_sub(if resolve { 1 } else { 2 });
                        let pitch = fit(history[j], &chord);
                        if space != 2 || (j > 0 && history[j] != history[j - 1]) {
                            play(pitch, if room && resolve { 2.7 } else { 1.55 }, if resolve { 0.59 } else { 0.71 });
                        }
                    }
                    space += 1;
                }
            }
            VariationKind::Shadow => {
                if let Some(k) = key.filter(|_| fresh) {
                    let len = if voice.get(i + 1).is_some_and(|next| next.top.map(|t| t.0) == key) { 3.3 } else { 1.6 };
                    play(fit(k, &chord), len, if i % 2 == 0 { 0.60 } else { 0.48 });
                }
            }
            VariationKind::Arpeggio => {
                // Use the nearby harmony, falling back to the motif for a solo loop.
                let mut weights = bed[i].weights;
                if chord.len() < 2 {
                    let start = i / 4 * 4;
                    for cell in &voice[start..(start + 4).min(voice.len())] {
                        for (v, w) in weights.iter_mut().zip(cell.weights) {
                            *v += w;
                        }
                    }
                }
                let mut pool = strongest(&weights);
                if !pool.is_empty() {
                    pool.sort_by_key(|pc| (pc + 5) % 12);
                    let n = pool.len();
                    let index = if n == 2 { arp % 2 } else { [0, 1, n - 1, 1][arp % 4].min(n - 1) };
                    let k = 55 + (pool[index] + 5) % 12;
                    if n > 1 || arp.is_multiple_of(2) {
                        play(k, 1.66, [0.72, 0.49, 0.61, 0.46][arp % 4]);
                    }
                    arp += 1;
                }
            }
        }
        last = key;
    }
    for i in 1..notes.len() {
        let gap = notes[i].step - notes[i - 1].step;
        notes[i - 1].len = notes[i - 1].len.min(gap - 0.1);
    }
    (notes, motif)
}

impl Engine {
    pub fn smart_variation(&self, a: &Variation, cancel: &AtomicBool) -> Result<VariationResult, EngineError> {
        let err = |s: &str| EngineError::Msg(s.into());
        let check = || {
            if cancel.load(Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if self.revision() != a.revision {
                return Err(err("Project changed. Reopen Smart Variations."));
            }
            Ok(())
        };
        check()?;
        let mut p = self.project();
        let c = p
            .clips
            .iter()
            .find(|c| c.id == a.clip_id && !c.muted && matches!(c.kind, ClipKind::Pat | ClipKind::Audio))
            .cloned()
            .ok_or_else(|| err("Select an audible pattern or audio clip"))?;
        let from = c.start;
        let to = from + c.len;
        if !(1.0..=32.000001).contains(&c.len)
            || !(-1..=1).contains(&a.octave)
            || p.tempo_map().seconds_at(to) - p.tempo_map().seconds_at(from) > 120.
        {
            return Err(err("Choose 1–32 beats (up to two minutes) and an octave from -1 to +1"));
        }
        let mut edits = Vec::new();
        let mut pattern_id = 0;
        let mut channel_id = 0;
        let mut clip_id = 0;
        let name = match a.kind {
            VariationKind::Answer => "Answer",
            VariationKind::Shadow => "Shadow",
            VariationKind::Arpeggio => "Arpeggio",
        };
        let color = "#55cbb2";
        if a.mode != VariationMode::Original {
            let (lead, backing) = self.song_parts(&p, from, to, Some((c.id, a.source_channel)));
            check()?;
            if lead.is_empty() {
                return Err(err("No clear pitches in this clip. Choose a melody or a harmonic loop."));
            }
            let recording = if c.kind == ClipKind::Audio && a.kind == VariationKind::Answer {
                Some(self.core.lock().sources.get(c.source).cloned().ok_or_else(|| err("Missing loop audio"))?)
            } else {
                None
            };
            let phrase = recording.as_ref().map(|audio| AudioPhrase::measure(&c, p.bpm, audio));
            channel_id = if let Some(id) = a.target {
                if !p.channels.iter().any(|v| {
                    v.id == id
                        && !v.mute
                        && !v.frozen
                        && v.midi_out.is_none()
                        && (!p.channel_solo_active() || v.solo)
                        && !matches!(v.src, ChannelSrc::Sample { .. })
                }) {
                    return Err(err("Choose an audible instrument channel"));
                }
                id
            } else {
                let id = p.alloc_id();
                let mut ch = if let (Some(timing), Some(audio)) = (&phrase, &recording) {
                    timing.sampler(&c, audio, id, color).ok_or_else(|| err("No isolated note to sample. Choose a project instrument."))?
                } else {
                    let synth = crate::poly::preset_state("Velvet Rhodes").ok_or_else(|| err("Missing Velvet Rhodes preset"))?;
                    Channel::new(id, "Velvet Rhodes", color, ChannelSrc::Synth { synth })
                };
                ch.solo = p.channel_solo_active();
                ch.vol = if phrase.is_some() { 0.70 } else { 0.67 };
                edits.push(Op::PutChannel { channel: ch, index: None });
                id
            };
            let (notes, motif) = compose(&lead, &backing, c.len, channel_id, a, c.kind == ClipKind::Audio, phrase.as_ref());
            if notes.is_empty() {
                return Err(err("No space for a reply. Try Shadow or Arpeggio."));
            }
            if a.mode == VariationMode::Plan {
                return Ok(VariationResult::Plan { notes, motif, context: !backing.is_empty() });
            }
            let track = p.tracks.len() as u32;
            let mut lane = Track::new(p.alloc_id(), name, color, 0);
            lane.solo = p.tracks.iter().any(|t| t.solo);
            let (pattern, clip) = pattern_layer(&mut p, track, from, c.len, name, color, notes);
            pattern_id = pattern.id;
            clip_id = clip.id;
            edits.extend([Op::PutPattern { pattern }, Op::PutTrack { track: lane }, Op::PutClips { clips: vec![clip] }]);
        }
        check()?;
        if a.mode == VariationMode::Apply {
            let revision = self.apply_labeled(&edits, false, Some(a.revision), Some("Smart Variation"))?;
            return Ok(VariationResult::Applied { clip_id, pattern_id, channel_id, revision });
        }
        self.snapshot_plugin_states(&mut p);
        ops::apply_all(&mut p, &edits).map_err(|e| EngineError::Msg(e.to_string()))?;
        p.loop_range = None;
        let (pcm, _) =
            self.render_projection(|_| Ok((p, None)), from, to, RenderTail::Seconds(0.15), 48000, cancel, &mut |_| {}, None, true, None)?;
        check()?;
        let audio = Arc::new(Audio::from_stereo(pcm, 48000, 2));
        let seconds = audio.seconds();
        self.preview_audio(audio, 0., 1.)?;
        Ok(VariationResult::Preview { seconds })
    }
}

/// A fresh note layer, shared by editable variations and offline drum projections.
pub(super) fn pattern_layer(
    p: &mut Project,
    track: u32,
    from: f64,
    beats: f64,
    name: &str,
    color: &str,
    notes: Vec<Note>,
) -> (Pattern, Clip) {
    let bar = p.sig_map().bar_beats_at(from);
    let len = (beats / bar - 1e-6).ceil().max(1.) * bar;
    let pattern_id = p.alloc_id();
    let pattern = Pattern {
        id: pattern_id,
        name: name.into(),
        color: color.into(),
        bar,
        len,
        min_len: len,
        notes,
        swing: 0.,
        channel_loops: Default::default(),
        channel_rates: Default::default(),
        channel_loop_modes: Default::default(),
    };
    let clip_id = p.alloc_id();
    let clip = Clip {
        id: clip_id,
        track,
        start: from,
        len: beats,
        offset: 0.,
        kind: ClipKind::Pat,
        source: pattern_id,
        muted: false,
        gain: 0.,
        fade_in: 0.,
        fade_out: 0.,
        pan: 0.,
        norm: false,
        rev: false,
        tune: None,
        stretch: 1.,
        resample: false,
        follow_tempo: false,
        pitch: 0.,
        insert: None,
        root: CLIP_ROOT,
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        group: None,
    };
    (pattern, clip)
}
