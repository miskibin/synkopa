//! Recording takes: audio and MIDI finalisation, live MIDI routing, pattern takes.

use super::*;

use super::project_files::SideFile;

/// A take cut from the stream, on its way into the project.
pub(crate) struct CutTake<'a> {
    take: RecBuf,
    /// Latency-compensated: the frames of `take.data` before it are dropped.
    skip: usize,
    /// One per loop cycle.
    passes: Vec<CutPass>,
    tempo: super::tempo::TempoMap,
    /// The track has no name of its own: the recorded audio gives it one.
    classify: bool,
    dir: PathBuf,
    _landing: Landing<'a>,
}

/// One loop cycle of a take, in frames after `CutTake::skip`.
struct CutPass {
    start: f64,
    /// Its exact length (beats, frames), when it is a whole cycle.
    exact: Option<(f64, usize)>,
    from: usize,
    to: usize,
}

/// Counts a take in `Core::landing` until it is dropped, whatever ends it. Never drop it with the
/// core lock held.
struct Landing<'a>(&'a Engine);

impl Drop for Landing<'_> {
    fn drop(&mut self) {
        self.0.core.lock().landing -= 1;
        self.0.landed.notify_all();
    }
}

/// One pass whose file is written.
struct WrittenPass {
    start: f64,
    exact: Option<(f64, usize)>,
    /// Seconds of the pass, and of the lead-in its file has before it.
    secs: f64,
    lead: f64,
    file: SideFile,
    audio: Audio,
}

impl Engine {
    /// Finishes the running take. `Err`: at least one recorded pass could not be written to
    /// disk and is not in the project (passes that did write still landed, as one undo step).
    pub(crate) fn finish_take(&self) -> Result<(), EngineError> {
        let shared = self.shared();
        let mut c = self.core.lock();
        if let Some(t) = c.take.as_mut() {
            t.resolve(&shared);
        }
        let cut = self.cut_take(&mut c);
        drop(c);
        let written = self.land_take(cut);
        // a take another thread cut (the song's end, the length limit) is in the project too
        let mut c = self.lock_landed();
        if c.graph_deferred {
            self.sync(&mut c, Dirty { timeline: false, mixer: true, params: true });
        }
        written
    }

    /// The core lock, once no take is on its way into the project: what saves, exports or replaces
    /// the project must not miss it.
    pub(crate) fn lock_landed(&self) -> parking_lot::MutexGuard<'_, Core> {
        let mut c = self.core.lock();
        while c.landing > 0 {
            self.landed.wait(&mut c);
        }
        c
    }

    /// Takes the running take off the stream. The slow part, writing its files, is
    /// [`Self::land_take`]'s, to be called without the lock.
    pub(crate) fn cut_take(&self, c: &mut Core) -> Option<CutTake<'_>> {
        let mut take = c.take.take()?;
        // whatever is still in the ring belongs to this recording
        if let Some(w) = c.wires.as_mut() {
            while let Ok(x) = w.record.pop() {
                take.push(x);
            }
        }
        if take.start.is_nan() {
            return None; // punched in, but the audio thread never started capturing
        }
        {
            let end = self.shared().beat();
            let mut t = self.midi_take.lock();
            if t.rec.as_ref().is_some_and(|(r, ..)| r.played(end)) {
                return None; // the armed track was played on a MIDI keyboard: this is a MIDI take
            }
            // an audio take: keys only held since before it are not a second, MIDI take
            if t.pat.is_none() {
                t.rec = None;
            }
        }
        // one beat's worth of seconds and every beat conversion below go through the map
        // (anchored where the take plays), not the base tempo
        let tempo = c.project.tempo_map();
        let spb = 60.0 / tempo.bpm_at(take.start.max(0.0));
        let sr = take.sr as f64;
        // Latency compensation: input captured at frame `j` was sung to what was heard
        // `skip` frames earlier. Dropping the first `skip` frames moves the whole take
        // earlier; pass marks (written when the audio thread wrapped) then land exactly
        // on the loop start of what was heard, so they stay where they are.
        let skip = take.skip.min(take.frames());
        let total = take.data.len() / 2 - skip;
        // one pass per loop cycle; a last pass cut off within a beat of the wrap is not a take
        let mut bounds = vec![0];
        bounds.extend(take.marks.iter().copied().take_while(|&m| m <= total));
        let complete = bounds.len() - 1;
        if bounds.last() != Some(&total) {
            bounds.push(total);
        }
        let mut passes = vec![];
        for k in 0..bounds.len() - 1 {
            let (f0, f1) = (bounds[k], bounds[k + 1]);
            let secs = f1.saturating_sub(f0) as f64 / sr;
            let cut_short = k > 0 && k >= complete;
            if secs < if cut_short { spb } else { 0.05 } {
                continue;
            }
            let start = if k == 0 { take.start } else { take.lap.map(|l| l.0).unwrap_or(take.start) };
            let full_len = take.lap.filter(|_| k < complete).map(|(_, end)| end - start);
            // Each loop boundary is rounded to a device frame. Normalize that rounding only;
            // a tempo or range edit during recording can change the actual pass length.
            let exact = full_len
                .map(|beats| {
                    let from = if k == 0 { take.start } else { take.lap.map(|l| l.0).unwrap_or(take.start) };
                    (beats, (tempo.seconds_between(from.max(0.0), from.max(0.0) + beats) * sr).round() as usize)
                })
                .filter(|(_, frames)| *frames > 0 && frames.abs_diff(f1 - f0) <= 1);
            passes.push(CutPass { start, exact, from: f0, to: f1 });
        }
        if passes.is_empty() {
            return None;
        }
        let classify =
            c.project.tracks.iter().find(|t| t.id == take.track).is_none_or(|t| crate::take_kind::is_default_track_name(&t.name));
        let dir = audio_dir(c);
        c.landing += 1;
        Some(CutTake { take, skip, passes, tempo, classify, dir, _landing: Landing(self) })
    }

    /// Writes a cut take's files, then puts it into the project as one undo step. Only that last
    /// part holds the engine lock.
    pub(crate) fn land_take(&self, cut: Option<CutTake<'_>>) -> Result<(), EngineError> {
        let Some(cut) = cut else { return Ok(()) };
        let take = &cut.take;
        let sr = f64::from(take.sr);
        let data = &take.data[cut.skip * 2..];
        let total = data.len() / 2;
        // A loop recording is one continuous performance cut at the wraps. Each pass's file
        // keeps up to a handle of it on both sides (the end of the pass before, the start
        // of the next, what came in after the last wrap until Stop); the take plays only its
        // pass (`offset` skips the lead-in). A note held over the loop end, a crossfade at a
        // comp boundary and a take slipped to fix its timing then read what was really
        // recorded there instead of silence.
        let handle = if take.lap.is_some() { (TAKE_HANDLE_SECONDS * sr).round() as usize } else { 0 };
        let mut role: Option<crate::take_kind::TakeRole> = None;
        let mut written = vec![];
        let mut failures = vec![];
        for &CutPass { start, exact, from: f0, to: f1 } in &cut.passes {
            let (a, b) = (f0.saturating_sub(handle), (f1 + handle).min(total));
            let mut data = data[a * 2..b * 2].to_vec();
            if let Some((_, frames)) = exact {
                let want = (f0 - a + frames) * 2;
                if data.len() < want {
                    data.resize(want, 0.0);
                }
            }
            if cut.classify && role.is_none() {
                role = Some(crate::take_kind::classify_take(&data, take.sr));
            }
            match SideFile::write(&cut.dir, &data, take.sr) {
                Ok(file) => written.push(WrittenPass {
                    start,
                    exact,
                    secs: (f1 - f0) as f64 / sr,
                    lead: (f0 - a) as f64 / sr,
                    file,
                    audio: Audio::from_stereo(data, take.sr, 1),
                }),
                // a pass whose file did not land is not published either: a source that
                // points at a missing file would only be discovered at the next save or
                // reopen, while it plays from memory until then. Passes that did land stay.
                Err(e) => failures.push(format!("{} ({e})", cut.dir.display())),
            }
        }

        let mut c = self.core.lock();
        // the song may have been edited while the files were written: everything below is
        // worked out on the project as it is now
        let tempo = c.project.tempo_map();
        let same_tempo = tempo == cut.tempo;
        let before = c.project.clone();
        let track = rec_track_index(&mut c.project, take.track);
        // the take's name and colour: the track's own, or what was recorded (Vocal vs Instrument)
        // on a track that has none
        let mut take_name_prefix = String::from("Take");
        let mut color = String::from("#e05a8a");
        let mut track_look: Option<(String, &'static str)> = None;
        let tr = &c.project.tracks[track];
        if !crate::take_kind::is_default_track_name(&tr.name) {
            take_name_prefix = format!("{} – Take", tr.name.trim());
            color = tr.color.clone();
        } else if let Some(role) = role {
            take_name_prefix = role.take_prefix().into();
            let used: Vec<&str> = c.project.tracks.iter().map(|t| t.color.as_str()).collect();
            color = crate::take_kind::next_palette_color(role.palette(), &used).to_string();
            let base = role.track_base_name();
            let taken = |name: &str| c.project.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(name));
            let name = if taken(base) {
                (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
            } else {
                base.to_string()
            };
            track_look = Some((name, role.icon()));
        }
        let mut landed = vec![];
        for p in written {
            let id = c.project.alloc_id();
            let n = c.project.sources.iter().filter(|s| s.name.starts_with(&take_name_prefix)).count() + 1;
            let name = format!("{take_name_prefix} {n}");
            let path = match p.file.land(&sanitize(&format!("{name} {id}"))) {
                Ok(path) => path,
                Err(e) => {
                    failures.push(e);
                    continue;
                }
            };
            c.project.sources.push(Source {
                id,
                name,
                color: color.clone(),
                path: path.display().to_string(),
                dur: p.audio.seconds(),
                sr: take.sr,
                ch: 1,
                peak_db: crate::dsp::gain_to_db(p.audio.peak()),
            });
            c.sources.insert(id, Arc::new(p.audio));
            // the take's length in beats: its seconds laid on the map from where it plays
            let from = p.start.max(0.0);
            let beats = p
                .exact
                .filter(|_| same_tempo)
                .map_or(tempo.beat_at(tempo.seconds_at(from) + p.secs) - from, |(beats, _)| beats)
                .min(TOTAL_BEATS - p.start);
            landed.push((id, p.start, beats, p.lead * tempo.bpm_at(from) / 60.0));
        }
        for f in &failures {
            log::error!("could not write a recording: {f}");
        }
        if landed.is_empty() {
            // the track brought back for the take goes again; nothing landed, so there is no
            // undo step for a recording that never made it to disk
            c.project.tracks = before.tracks;
            return Err(EngineError::Msg(format!("could not write the recording: {}", failures.join("; "))));
        }
        if let Some((name, icon)) = track_look {
            let tr = &mut c.project.tracks[track];
            tr.name = name;
            tr.color = color;
            if tr.icon.is_none() {
                tr.icon = Some(icon.into());
            }
        }
        crate::comp::land_takes(&mut c.project, track as u32, &landed);
        let brought_back = c.project.tracks.len() != before.tracks.len();
        push_undo(&mut c, before, Some("Record take".into()));
        c.revision += 1;
        self.sync(&mut c, Dirty { timeline: true, mixer: brought_back, params: brought_back });
        if failures.is_empty() {
            return Ok(());
        }
        Err(EngineError::Msg(format!(
            "could not write {} of {} recording pass(es): {}; the rest is in the project",
            failures.len(),
            failures.len() + landed.len(),
            failures.join("; ")
        )))
    }

    // ------------------------------------------------------------ live MIDI

    /// Sets what the MIDI keyboard plays. `target`: the channel (instrument) to play, `None` =
    /// the first pitched channel. `live`: a device is connected; without one nothing is
    /// recorded and playing stops. Anything still sounding is released when this changes.
    pub fn midi_configure(&self, target: Option<Id>, live: bool) {
        let mut c = self.core.lock();
        let changed = c.midi.target != target || c.midi.live != live;
        c.midi.target = target;
        c.midi.live = live;
        if changed {
            self.midi_panic(); // while the keys still go to the old channel
        }
        self.refresh_midi(&c);
        self.midi_fast.live.store(live, Release);
    }

    /// The channel the keyboard plays right now (the chosen one, else the first pitched
    /// channel, else the first channel).
    pub fn midi_target(&self) -> Option<Id> {
        midi_channel(&self.core.lock())
    }

    /// The string (1 = the highest) guitar channel `chan` plays the next key on, as pointed at on its fretboard.
    pub fn point_at_string(&self, chan: Id, string: u8) {
        self.midi_fast.send(Cmd::GuitarString { chan, string });
    }

    /// A note from the computer keyboard used as a piano (FL "typing keyboard"): plays `chan`
    /// like a MIDI key, through the same lock-free ring, whether or not a MIDI device is connected.
    pub fn typing_note(&self, chan: Id, key: u8, vel: f32, on: bool) {
        let ins = match self.midi_fast.ins.load(Relaxed) {
            usize::MAX => None,
            i => Some(i),
        };
        let vel = if on { vel.clamp(0.0, 1.0) } else { 0.0 };
        let key = key.min(127);
        self.midi_fast.send(Cmd::MidiNote { chan, key, vel, on, ins: if on { ins } else { None } });
        // while a take records notes, the computer keyboard plays into it like a MIDI keyboard
        let (clock, now) = self.shared().key_clock(); // as in `midi_event`
        let mut t = self.midi_take.lock();
        let beat = t.beat(&clock, now);
        let vel = (vel * 127.0).round() as u8;
        if on {
            t.held.note_on(key, vel, Some(chan));
        } else {
            t.held.note_off(key, Some(chan));
        }
        if let Some((r, _, _)) = t.rec.as_mut() {
            if on {
                r.note_on_ch(beat, key, vel, Some(chan));
            } else {
                r.note_off_ch(beat, key, Some(chan));
            }
        }
    }

    /// Releases every sounding keyboard note (device unplugged, or the keys move to another
    /// channel: call it before they do). Each key goes up on the channel it plays, so an
    /// external instrument a channel is routed to hears it too.
    pub fn midi_panic(&self) {
        let keys: Vec<_> = {
            let mut t = self.midi_take.lock();
            let keys = t.held.keys().collect();
            t.held.clear();
            keys
        };
        let own = self.midi_fast.chan.load(Relaxed);
        for (key, ch) in keys {
            let chan = ch.unwrap_or(own);
            self.midi_fast.send(Cmd::MidiNote { chan, key, vel: 0.0, on: false, ins: None });
        }
        self.midi_fast.send(Cmd::MidiOff);
    }

    /// Publishes the channel and insert the keyboard plays for the lock-free event path.
    pub(crate) fn refresh_midi(&self, c: &Core) {
        // a sound being tried in Nebula takes the keys; what records is still the channel's
        let chan = if c.sound_keys.is_some() { Some(sound_audition::KEYS_CHAN) } else { midi_channel(c) };
        self.midi_fast.chan.store(chan.unwrap_or(u64::MAX), Relaxed);
        self.midi_fast.ins.store(armed_insert(c).unwrap_or(usize::MAX), Relaxed);
    }

    /// One decoded message from the keyboard. Plays through the audio thread's MIDI ring
    /// (no allocation there) and, while a take is armed, goes into the recorder at the
    /// playhead. Cheap and never waits for the core lock (the project being edited, saved
    /// or rebuilt); safe to call from the MIDI input thread.
    pub fn midi_event(&self, m: MidiMsg) {
        let mf = &self.midi_fast;
        if !mf.live.load(Acquire) {
            return;
        }
        let chan = match mf.chan.load(Relaxed) {
            u64::MAX => None,
            id => Some(id),
        };
        let ins = match mf.ins.load(Relaxed) {
            usize::MAX => None,
            i => Some(i),
        };
        // one snapshot of the audio thread's position for the whole event: beats and the loop
        // generation answer for the same instant, so a recorder just armed (the audio thread
        // still plays the previous loop) timestamps nothing on the wrong loop
        let (clock, now) = self.shared().key_clock();
        match m {
            MidiMsg::NoteOn { key, vel, .. } => {
                let Some(chan) = chan else { return };
                mf.send(Cmd::MidiNote { chan, key, vel: MidiMsg::vel_gain(vel), on: true, ins });
                let mut t = self.midi_take.lock();
                let beat = t.beat(&clock, now);
                t.held.note_on(key, vel, None);
                if let Some((r, _, _)) = t.rec.as_mut() {
                    r.note_on(beat, key, vel);
                }
            }
            MidiMsg::NoteOff { key, .. } => {
                let Some(chan) = chan else { return };
                mf.send(Cmd::MidiNote { chan, key, vel: 0.0, on: false, ins: None });
                let mut t = self.midi_take.lock();
                let beat = t.beat(&clock, now);
                t.held.note_off(key, None);
                if let Some((r, _, _)) = t.rec.as_mut() {
                    r.note_off(beat, key);
                }
            }
            MidiMsg::Sustain { down, .. } => {
                mf.send(Cmd::MidiSustain(down));
                let mut t = self.midi_take.lock();
                let beat = t.beat(&clock, now);
                t.held.sustain(down);
                if let Some((r, _, _)) = t.rec.as_mut() {
                    r.sustain(beat, down);
                }
            }
            MidiMsg::PitchBend { value, .. } => mf.send(Cmd::MidiBend(MidiMsg::bend_semitones(value))),
            MidiMsg::ModWheel { value, .. } => mf.send(Cmd::MidiMod(value as f32 / 127.0)),
            MidiMsg::AllNotesOff { .. } => self.midi_panic(),
            MidiMsg::Controller { ch, cc, value } => mf.send(Cmd::MidiCc { ch, cc, val: value }),
        }
    }

    /// Arms a learned binding's pickup anchor: the parameter's normalized value read by the
    /// UI when the binding was learned (the audio thread never inverts a parameter law to
    /// get it). A binding is INERT until its anchor arrives — it engages no controller move
    /// — and takes over from that value at its first CC event. `since_revision` is the
    /// revision the caller read the value at: the anchor is dropped when a project was
    /// opened or created after it (the new project's own load path arms its bindings); an
    /// ordinary edit in between does not drop it, since every edit moves the revision and
    /// only a replacement makes the value foreign. Not for the MIDI input thread: it takes
    /// the core lock.
    pub fn cc_learn_arm(&self, cc: u8, channel: Option<u8>, anchor: f32, since_revision: Option<u64>) {
        // clamp passes NaN through: a non-finite anchor reads as "no anchor" (the binding
        // stays inert); a CC beyond 127 cannot come from a device, and the op refuses it
        if cc > 127 || !anchor.is_finite() {
            return;
        }
        // the check and the send share one hold of the lock, and the arm rides the COMMAND
        // ring — the audio thread drains it before the MIDI ring, so an arm queued there
        // could be processed after a project switch that began later and land in the new
        // project. Here it keeps its place: before the switch (and cleared by it) or after
        let mut c = self.core.lock();
        if read_before_replacement(&c, since_revision) {
            return;
        }
        // an anchor is the position of ONE binding: with no active binding on this key there
        // is nothing to arm (a learn whose op was refused, a binding removed meanwhile), and
        // what is remembered is the binding it answers for — a stream rebuilt after the key
        // was re-learned must not be handed this anchor for the new binding. The active
        // binding: a project's map shadows the global one on the same key (the anchor arms
        // the winner, a shadowed global twin must not steal it back)
        let Some(slot) = super::midi_cc::slot_of_key(&c, (channel, cc)) else { return };
        let Some(s) = c.cc_slots[slot].clone() else { return };
        let m = s.link;
        let value = anchor.clamp(0.0, 1.0);
        c.cc_anchors[slot] = Some(CcAnchor { global: s.global, id: m.id, target: m.target, min: m.min, max: m.max, value });
        send(&mut c, Cmd::CcArm { slot, anchor: value });
    }

    /// PAT mode with Record on and Notes ticked: what the keyboard plays over the pattern loop
    /// goes into that pattern (on the channel the keyboard plays), added to what it holds.
    /// Without a loop range the pattern plays on past its end while the take runs, so the
    /// take extends it (FL's pattern recording); with one, the passes overdub that range.
    /// `Some(grow)` when a take began (the caller tells the audio thread whether to grow).
    pub(crate) fn begin_pat_take(&self, c: &mut Core, start: PatStart) -> Option<bool> {
        let (id, range) = c.pat_loop?;
        if !(c.transport.rec && c.transport.rec_notes) {
            return None;
        }
        let len = c.project.patterns.iter().find(|p| p.id == id).map(|p| p.len)?;
        let ch = midi_channel(c)?;
        let grow = range.is_none();
        let (la, lb) = crate::rt::loop_span(range, len);
        let la = if grow { 0.0 } else { la };
        let mut t = self.midi_take.lock();
        if t.rec.is_some() {
            return None;
        }
        t.serial = t.serial.wrapping_add(1);
        t.sent = 0;
        let end = if grow { crate::model::TOTAL_BEATS } else { lb };
        let within = |b: f64| if (la..end).contains(&b) { b } else { la };
        let mut laps = 0.0;
        let (rec, at) = match start {
            PatStart::From(b) => (MidiRecorder::new(within(b)).hold(&t.held), within(b)),
            // the jump cut what the keys sounded: only what is struck from here on is played
            PatStart::Jump(b) => (MidiRecorder::new(within(b)), within(b)),
            PatStart::Playing => {
                let at = within(self.shared().pat_beat());
                let (clock, now) = self.shared().key_clock();
                let heard = at - clock.pat_behind(now);
                // just after a wrap the pass before it is still heard: the take begins in that one
                if heard < la && !grow {
                    laps = lb - la;
                }
                let from = if grow { la.min(heard) } else { la };
                (MidiRecorder::joining(from, heard + laps).hold(&t.held), at)
            }
        };
        t.rec = Some((rec, None, ch));
        t.pat = Some(PatLoopRec { id, la, span: lb - la, at, grow, prev: at, laps, gen: c.pat_gen });
        Some(grow)
    }

    /// Ends a take over the pattern loop: the notes played join the pattern (one undo step;
    /// its length is fitted to whole bars over them, so a take that extended the pattern
    /// leaves it as long as what was played). False when no such take runs.
    pub(crate) fn finish_pat_take(&self, c: &mut Core) -> bool {
        let shared = self.shared();
        // the playhead counts as this loop's end only while the audio thread plays it
        let (gen, pb, count) = (shared.pat_gen(), shared.pat_beat(), shared.pat_count());
        let (clock, now) = shared.key_clock();
        let (rec, ch, mut pl) = {
            let mut t = self.midi_take.lock();
            let Some(pl) = t.pat.take() else { return false };
            t.sent = 0;
            let Some((rec, _, ch)) = t.rec.take() else { return true };
            (rec, ch, pl)
        };
        let end = match pl.gen == gen {
            true if count > 0.0 => pl.at - count, // stopped in the count-in
            // what was heard then, as for the keys
            true => pl.unwrap(pb) - if pb < 0.0 { 0.0 } else { clock.pat_behind(now) },
            false => pl.peek(-1.0),
        };
        let played = rec.finish(end);
        self.land_pat_take(c, played, &pl, ch);
        // a growing loop plays on: it wraps at the pattern's end again from here. Sent after
        // the landed pattern's timeline (same ring), so the audio thread never wraps against
        // the old length; with the controller's generation, so a PatPlay/PatRange still
        // queued keeps its own
        if pl.grow && c.pat_loop.is_some() {
            let gen = c.pat_gen;
            send(c, Cmd::PatGrow(false, gen));
        }
        true
    }

    /// Follows the pattern loop's passes from the playhead (each housekeeping tick), so a key
    /// held across a wrap, and the take's end, count the passes even while no key moves.
    pub(crate) fn track_pat_take(&self) {
        let shared = self.shared();
        let (gen, pb) = (shared.pat_gen(), shared.pat_beat());
        let mut t = self.midi_take.lock();
        if let Some(p) = t.pat.as_mut().filter(|p| p.gen == gen && !p.grow) {
            p.unwrap(pb);
        }
    }

    /// Adds a finished pattern take's notes to its pattern as one undo step (nothing played,
    /// or the pattern gone: nothing).
    fn land_pat_take(&self, c: &mut Core, played: Vec<midi::RecNote>, pl: &PatLoopRec, ch: Id) {
        let Some(pat) = c.project.patterns.iter().find(|p| p.id == pl.id) else { return };
        let notes = pat_take_notes(played, pl, ch, c.transport.rec_quantize, &pat.loops_16ths());
        if notes.is_empty() {
            return;
        }
        let mut pat = pat.clone();
        pat.notes.extend(notes);
        let before = c.project.clone();
        match ops::apply_all(&mut c.project, &[Op::PutPattern { pattern: pat }]) {
            Ok(d) => {
                push_undo(c, before, Some("Record notes".into()));
                c.revision += 1;
                self.sync(c, d);
            }
            Err(e) => log::error!("could not add the recorded notes to the pattern: {e}"),
        }
    }

    /// The pattern take's notes as the pattern will hold them, for the live view (the
    /// telemetry frame carries them): the finished ones not handed out yet (from index
    /// `offset` of the take) and the held ones, each as long as it has been held so far.
    /// `None` while no pattern take runs.
    pub fn pat_rec_frame(&self) -> Option<crate::telemetry::PatRecFrame> {
        let c = self.core.lock();
        self.pat_rec_frame_in(&c)
    }

    pub(crate) fn pat_rec_frame_in(&self, c: &Core) -> Option<crate::telemetry::PatRecFrame> {
        let shared = self.shared();
        let (gen, pb) = (shared.pat_gen(), shared.pat_beat());
        let mut t = self.midi_take.lock();
        let t = &mut *t;
        // where the take is now, its passes counted (a key held across a wrap keeps growing);
        // the playhead of another loop (this one not live yet) says nothing about this take
        let now = {
            let pl = t.pat.as_mut()?;
            if pl.gen == gen {
                let (clock, now) = shared.key_clock();
                pl.unwrap(pb) - if pb < 0.0 { 0.0 } else { clock.pat_behind(now) }
            } else {
                pl.peek(-1.0)
            }
        };
        let (pl, (rec, _, ch)) = (t.pat.as_ref()?, t.rec.as_ref()?);
        let loops = &c.project.patterns.iter().find(|p| p.id == pl.id)?.loops_16ths();
        let done = rec.done();
        let offset = t.sent.min(done.len());
        let fresh = pat_take_notes(done[offset..].to_vec(), pl, *ch, c.transport.rec_quantize, loops);
        let held = pat_take_notes(rec.held(now).collect(), pl, *ch, c.transport.rec_quantize, loops);
        t.sent = done.len();
        Some(crate::telemetry::PatRecFrame { pattern: pl.id, serial: t.serial, offset: offset as u32, done: fresh, held })
    }

    /// Starts collecting keyboard notes for a take on armed track `track` from beat `from`.
    pub(crate) fn begin_midi_take(&self, c: &mut Core, track: Id, from: f64) {
        let mut t = self.midi_take.lock();
        if !c.transport.rec_notes {
            return;
        }
        if let Some(ch) = midi_channel(c) {
            t.rec = Some((MidiRecorder::new(from).hold(&t.held), Some(track), ch));
        }
    }

    /// Ends the MIDI take at the playhead: the played notes become a pattern and a pattern
    /// clip on the armed track (one undo step). Nothing played = nothing added.
    pub(crate) fn finish_midi_take(&self) {
        // a key still down is let go at the beat heard now, as one released by hand would be
        let (clock, now) = self.shared().key_clock();
        let (at, heard) = (self.shared().beat(), clock.song_heard(now));
        let end = if heard > at { at } else { heard };
        let mut c = self.core.lock();
        if self.finish_pat_take(&mut c) {
            return;
        }
        let Some((rec, Some(track), ch)) = ({
            let mut t = self.midi_take.lock();
            t.rec.take()
        }) else {
            return;
        };
        let mut notes = rec.finish(end);
        midi::quantize(&mut notes, c.transport.rec_quantize);
        let Some(laid) = midi::layout(&notes, ch, &c.project.sig_map()) else { return };
        let color = c.project.channel(ch).map(|x| x.color.clone()).unwrap_or_else(|| "#69c3d6".into());
        let n = c.project.patterns.iter().filter(|p| p.name.starts_with("MIDI take")).count() + 1;
        let pid = c.project.alloc_id();
        let cid = c.project.alloc_id();
        let pattern = Pattern {
            id: pid,
            name: format!("MIDI take {n}"),
            color,
            len: laid.len,
            min_len: laid.bar, // derived from the notes: deleting the last ones shrinks the pattern again
            bar: laid.bar,
            notes: laid.notes,
            swing: 0.0,
            channel_loops: std::collections::BTreeMap::new(),
            channel_rates: std::collections::BTreeMap::new(),
            channel_loop_modes: std::collections::BTreeMap::new(),
        };
        let mut ops = vec![];
        let track = match c.project.tracks.iter().position(|t| t.id == track) {
            Some(i) => i,
            None => {
                // removed (or undone) while the take ran: it comes back with the notes, one step
                ops.push(Op::PutTrack { track: Track::new(track, format!("Track {}", c.project.tracks.len() + 1), "#8b93a1", 0) });
                c.project.tracks.len()
            }
        } as u32;
        let clip = Clip {
            id: cid,
            track,
            start: laid.start,
            len: laid.len,
            offset: 0.0,
            kind: ClipKind::Pat,
            source: pid,
            muted: false,
            gain: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            pan: 0.0,
            norm: false,
            rev: false,
            tune: None,
            stretch: 1.0,
            resample: false,
            follow_tempo: false,
            pitch: 0.0,
            insert: None,
            root: crate::model::CLIP_ROOT,
            warp: Vec::new(),
            polarity: false,
            swap_stereo: false,
            group: None,
        };
        ops.extend([Op::PutPattern { pattern }, Op::PutClips { clips: vec![clip] }]);
        if let Err(e) = self.apply_locked(c, &ops, false, None, None, Default::default()) {
            log::error!("could not place the MIDI take: {e}");
        }
    }
}

/// Where a pattern take starts.
pub(crate) enum PatStart {
    /// The loop starts from silence at this beat.
    From(f64),
    /// The loop that plays jumps to this beat (a click on the ruler).
    Jump(f64),
    /// The loop plays on: from where it is.
    Playing,
}

/// Where the track a take was recorded on is now. One removed (or undone) while the take ran
/// comes back at the bottom under its id: what was played is never dropped or put on another track.
fn rec_track_index(p: &mut Project, id: Id) -> usize {
    if let Some(i) = p.tracks.iter().position(|t| t.id == id) {
        return i;
    }
    let n = p.tracks.len();
    p.tracks.push(Track::new(id, format!("Track {}", n + 1), "#8b93a1", 0));
    n
}

/// True when the caller read its value before the last project replacement: what it computed
/// belongs to a project that is gone (see [`Core::replaced_at`]).
fn read_before_replacement(c: &Core, since_revision: Option<u64>) -> bool {
    since_revision.is_some_and(|rev| rev < c.replaced_at)
}

/// Notes played over a pattern loop (beats counted on from its first pass), as they land in the
/// pattern: input-quantized in pattern beats, folded back into the loop range (a take that
/// extended the pattern keeps them where they were played), and into their channel's loop cell.
fn pat_take_notes(
    mut played: Vec<midi::RecNote>,
    pl: &PatLoopRec,
    ch: Id,
    grid: f64,
    loops: &std::collections::BTreeMap<Id, f64>,
) -> Vec<Note> {
    if pl.grow {
        // heard at the end of the pass that played when the take began (see `begin_pat_take`)
        for n in played.iter_mut().filter(|n| n.start < pl.la && pl.span > 0.0) {
            let on = ((pl.la - n.start) / pl.span).ceil() * pl.span;
            n.start += on;
            n.end += on;
        }
        midi::quantize(&mut played, grid);
        return clamp_loops(midi::place(&played, ch), loops);
    }
    // quantize in pattern beats: unwrapped beats are off the grid after the first pass
    // whenever the loop is not a whole number of grid steps
    if pl.span > 0.0 {
        for n in &mut played {
            let at = pl.la + (n.start - pl.la).rem_euclid(pl.span);
            n.end += at - n.start;
            n.start = at;
        }
    }
    midi::quantize(&mut played, grid);
    clamp_loops(midi::fold_loop(&played, ch, pl.la, pl.span), loops)
}

/// A channel whose loop is set folds what was played into its cell, so the take joins the
/// loop it was heard with instead of writing notes past it (which would not play).
/// `loops`: each looped channel's loop in 16ths ([`Pattern::loops_16ths`]).
fn clamp_loops(mut notes: Vec<Note>, loops: &std::collections::BTreeMap<Id, f64>) -> Vec<Note> {
    if !loops.is_empty() {
        for n in notes.iter_mut() {
            if let Some(&l) = loops.get(&n.ch) {
                if l > 0.0 {
                    n.step = (f64::from(n.step).rem_euclid(l) * 1e4).round() as f32 / 1e4;
                }
            }
        }
    }
    notes
}
