//! Turns the project into the structures the audio thread runs: graph and timeline
//! builders, plugin/synth sync, and playback latency (PDC) math.

use super::*;

/// Puts the state a plugin reports into the project; an unchanged one stays the copy the undo
/// history already shares.
fn keep_state(slot: &mut Option<Arc<str>>, now: String) {
    if slot.as_deref() != Some(now.as_str()) {
        *slot = Some(now.into());
    }
}

/// The slots of `p` that hold a hosted plugin: effects, and channels with a plugin instrument.
fn plugin_slots(p: &Project) -> Vec<Id> {
    let fx = p.addressable_fx().filter(|at| at.fx.plugin.is_some()).map(|at| at.fx.id);
    fx.chain(p.channels.iter().filter(|ch| ch.plugin().is_some()).map(|ch| ch.id)).collect()
}

pub(crate) fn same_project(c: &Core, epoch: u64) -> Result<(), EngineError> {
    if c.replaced_at == epoch {
        return Ok(());
    }
    Err(EngineError::Msg("another project was opened meanwhile".into()))
}

/// Plugin states read without the engine lock, each with the instance it came from.
#[derive(Default)]
pub(crate) struct PluginStates(HashMap<Id, (Option<u64>, String)>);

impl Engine {
    /// Drops every plugin-instrument instance (the next sync makes new ones from the saved
    /// states). The audio thread's are removed by command (a rebuilt stream has none).
    pub(crate) fn forget_plugs(&self, c: &mut Core) {
        c.plugin_gen += 1; // every hosted instance goes away; in-flight latency reports are stale
        for id in c.plugs.drain().map(|(id, _)| id).collect::<Vec<_>>() {
            self.factory.release(id);
            c.fx_errors.remove(&id);
            send(c, Cmd::PlugRemove(id));
        }
    }

    /// Reads what every hosted plugin of the project holds now. A plugin may take long to answer
    /// (one in a process of its own up to half a minute), so call it without the engine lock, then
    /// put the result into the project with [`Self::keep_plugin_states`].
    pub(crate) fn read_plugin_states(&self) -> PluginStates {
        let slots = plugin_slots(&self.core.lock().project);
        self.read_states_of(slots)
    }

    /// The core lock with the states of `epoch`'s project ([`Core::replaced_at`]) in it. An error
    /// when another project was opened while the plugins answered: what the caller was asked to
    /// write or render is gone.
    pub(crate) fn lock_with_plugin_states(&self, epoch: u64) -> Result<parking_lot::MutexGuard<'_, Core>, EngineError> {
        let states = self.read_plugin_states();
        let mut c = self.lock_landed();
        same_project(&c, epoch)?;
        self.keep_plugin_states(&mut c.project, states);
        Ok(c)
    }

    pub(crate) fn read_states_of(&self, slots: Vec<Id>) -> PluginStates {
        let read = |id| {
            let instance = self.factory.instance(id);
            Some((id, (instance, self.factory.state(id)?)))
        };
        PluginStates(slots.into_iter().filter_map(read).collect())
    }

    /// Puts states read earlier into `project`. A slot whose plugin was replaced or loaded again
    /// since keeps what it has: that is what its present instance started from.
    pub(crate) fn keep_plugin_states(&self, project: &mut Project, states: PluginStates) {
        let mut states = states.0;
        states.retain(|id, (instance, _)| self.factory.instance(*id) == *instance);
        if states.is_empty() {
            return;
        }
        // a hosted effect inside a Patcher (#679) keeps its state the same way
        project.for_each_addressable_mut(|at| {
            if let Some(pl) = at.fx.plugin.as_mut() {
                if let Some((_, st)) = states.remove(&at.fx.id) {
                    keep_state(&mut pl.state, st);
                }
            }
        });
        for ch in project.channels.iter_mut() {
            if let ChannelSrc::Plugin { plugin } = &mut ch.src {
                if let Some((_, st)) = states.remove(&ch.id) {
                    keep_state(&mut plugin.state, st);
                }
            }
        }
    }

    /// Both steps for a copy of the project. Never call it with the engine lock held.
    pub(crate) fn snapshot_plugin_states(&self, project: &mut Project) {
        let states = self.read_states_of(plugin_slots(project));
        self.keep_plugin_states(project, states);
    }

    /// Pushes the project to the audio thread, with the sound the MIDI keyboard tries in Nebula
    /// (`Core::sound_keys`) as one more channel. That channel exists only in here, under the
    /// lock: the project, its history and its files never hold it.
    pub(crate) fn sync(&self, c: &mut Core, d: Dirty) {
        let Some(k) = c.sound_keys.clone() else { return self.sync_project(c, d) };
        c.project.channels.push(k.channel);
        let lent = k.bank.filter(|(id, _)| !c.keys.contains_key(id)).map(|(id, bank)| {
            c.keys.insert(id.clone(), bank);
            id
        });
        self.sync_project(c, d);
        if let Some(id) = lent {
            c.keys.remove(&id);
        }
        c.project.channels.pop();
    }

    fn sync_project(&self, c: &mut Core, mut d: Dirty) {
        if d.timeline {
            // Evict before building the timeline and before the app checks has_keys_bank
            // to schedule a background reload. Source ids can survive relinks and project swaps.
            c.layer_audio.retain(|key, (id, built)| {
                let source = c.sources.get(*id);
                let fresh = source.is_some_and(|a| Arc::as_ptr(a) == built.as_ptr());
                if !fresh {
                    c.keys.remove(key);
                }
                fresh
            });
            // the bindings may have changed. An anchor is the position of ONE binding: one
            // whose binding is gone or changed (removed, re-learned, undone away) is forgotten
            // here, at every project change, so neither a rebuilt stream nor a later undo can
            // hand it to whatever rides the CC then
            super::midi_cc::assign_slots(c);
            for slot in 0..c.cc_anchors.len() {
                if let Some(a) = c.cc_anchors[slot].clone() {
                    if !a.still_bound(c, slot) {
                        c.cc_anchors[slot] = None;
                    }
                }
            }
        }
        self.refresh_midi(c);
        if d.mixer {
            refresh_patch_errors(c);
        }
        let Some(w) = c.wires.as_ref() else { return };
        let (sr, max_block) = (w.sr, w.max_block);
        // a graph or mix the full queue dropped last time goes out again with this sync
        d.mixer |= std::mem::take(&mut c.graph_retry);
        d.params |= std::mem::take(&mut c.mix_retry);
        // synth & resonator instances first, so a new timeline never plays a channel without one
        sync_synths(c, sr);
        sync_insts(c, sr);
        // a timeline the full queue dropped last time goes out again with this sync
        let retry_timeline = std::mem::take(&mut c.timeline_retry);
        let routes_held = sync_resonators(c, sr, max_block, d.timeline || retry_timeline);
        sync_plugs(c, sr, max_block, &*self.factory);
        // what watched effects reported since the last sync: an automated look-ahead or
        // quality switch that crossed a latency class step (see `write_target`). Only a
        // mixer-bound sync consumes the ring — a report arriving with nothing else to do
        // stays there for the housekeeping poll, which rebuilds on it.
        if d.mixer {
            drain_lat_reports(c);
        }
        // an override only lives while something drives the parameter — pruning here, not
        // only at a rebuild, keeps the playback latency (the mixer's PDC readout) honest
        // right after the automation went away (a clip deleted or muted, a lane removed, a
        // binding unlearned). A prune is a latency change, not just bookkeeping: the
        // running graph must follow (and a running take must hold it back), so it counts
        // as a mixer change.
        if d.mixer || d.timeline {
            let driven = latency_driven(&c.project, &c.global_cc_maps, &c.auto_overrides);
            let mut pruned = false;
            c.builtin_lat.retain(|id, _| {
                let keep = driven.contains(id);
                pruned |= !keep;
                keep
            });
            d.mixer |= pruned;
        }
        // a take's alignment assumes the latency at its start: hold latency changes back
        let defer =
            d.mixer && c.take.as_ref().is_some_and(|t| t.pdc != playback_latency_with(&c.project, sr, &c.plugin_lat, &c.builtin_lat));
        c.graph_deferred |= defer;
        if d.mixer && !defer {
            c.graph_deferred = false;
            // the rebuild can replace hosted instances: a latency report that was being
            // collected while this runs belongs to the old instances (refresh_plugin_latency)
            c.plugin_gen += 1;
            // by id and kind: an id whose kind changed is a different effect, whose processor
            // must be rebuilt, not carried (the builder only skips ids it holds as live)
            let now: HashMap<Id, FxKind> = c.project.addressable_fx().map(|at| (at.fx.id, at.fx.kind)).collect();
            let stale: Vec<Id> = c.live_fx.iter().filter_map(|(id, k)| (now.get(id) != Some(k)).then_some(*id)).collect();
            for gone in stale {
                self.factory.release(gone);
                c.fx_errors.remove(&gone);
            }
            let mut errs = std::mem::take(&mut c.fx_errors);
            let mut hosted = std::mem::take(&mut c.plugin_lat);
            let mut side = std::mem::take(&mut c.plugin_side);
            let mut graph =
                build_graph(&c.project, &c.live_fx, sr, max_block, &*self.factory, true, &mut errs, &mut hosted, &mut side, &c.builtin_lat);
            graph.monitor_track = monitor_of(c);
            for_each_slot(&mut graph, |s| s.fresh = c.replace_fx.contains(&s.id));
            c.fx_errors = errs;
            c.plugin_lat = hosted;
            c.plugin_side = side;
            let pdc = graph.latency_frames();
            let mut fx_latency_ms = HashMap::new();
            let (mut live, mut fresh) = (HashMap::new(), HashSet::new());
            visit_slots(&mut graph, |s, active| {
                live.insert(s.id, s.kind);
                let frames = s.latency_frames();
                if active && frames > 0 {
                    fx_latency_ms.insert(s.id, frames as f32 * 1000.0 / sr);
                }
                // fresh processors got their maps in `build_graph`; carried ones keep what they had
                if s.proc.is_some() && s.kind != FxKind::Patcher {
                    fresh.insert(s.id);
                }
            });
            // what the audio thread holds moves only once it has the graph: a full queue leaves
            // the caches behind, so the next sync (housekeeping, see `graph_retry`) rebuilds
            // the same graph and sends it again
            if send(c, Cmd::Graph(Box::new(graph))) {
                if let Some(w) = c.wires.as_mut() {
                    w.pdc = pdc;
                    w.fx_latency_ms = fx_latency_ms;
                }
                c.replace_fx.clear();
                c.live_fx = live;
                c.sent_params = c.project.addressable_fx().map(|at| (at.fx.id, fx_send(at.fx, &c.project, &*self.factory))).collect();
                c.sent_levels = patch_levels(&c.project);
                c.sent_maps.retain(|id, _| now.contains_key(id) && !fresh.contains(id));
                for f in c.project.addressable_fx().map(|at| at.fx) {
                    if let (true, Some(m)) = (fresh.contains(&f.id), f.maps.as_ref()) {
                        c.sent_maps.insert(f.id, m.clone());
                    }
                }
            } else {
                c.graph_retry = true;
            }
        } else if d.params || defer {
            send_mix(c, &*self.factory);
        }
        if d.mixer || d.params || defer {
            let changed: Vec<(Id, crate::model::WarpMaps)> = c
                .project
                .addressable_fx()
                .filter_map(|at| at.fx.maps.as_ref().map(|m| (at.fx.id, m)))
                .filter(|(id, m)| c.sent_maps.get(id) != Some(*m))
                .map(|(id, m)| (id, m.clone()))
                .collect();
            for (id, m) in changed {
                if send(c, Cmd::FxData { fx: id, data: Box::new(m.clone()) }) {
                    c.sent_maps.insert(id, m);
                } else {
                    c.mix_retry = true;
                }
            }
            // a cable's level or mute glides on the running graph, without a rebuild
            let levels = patch_levels(&c.project);
            for (id, lv) in levels {
                if c.sent_levels.get(&id) == Some(&lv) {
                    continue;
                }
                if send(c, Cmd::FxData { fx: id, data: Box::new(crate::rt::patcher::Levels(lv.clone())) }) {
                    c.sent_levels.insert(id, lv);
                } else {
                    c.mix_retry = true;
                }
            }
        }
        // A mixer rebuild can shift insert indices without changing the song timeline.
        // Refresh MIDI addresses with that graph before a held controller writes again.
        if d.timeline || retry_timeline || (d.mixer && !defer && (!c.project.cc_maps.is_empty() || !c.global_cc_maps.is_empty())) {
            let gesture_open = c.gesture.is_some();
            let audition = live_audition(c);
            let Core { project, sources, keys, auto_overrides, .. } = c;
            let stale = gesture_open;
            let mut takes = comp_audio(sources, &project.comps);
            takes.extend(sample_audio(sources, &project.channels));
            let bpm = project.bpm;
            let stretched = sampler_stretches(sources, &project.channels, bpm, stale);
            let active_maps = super::midi_cc::slot_maps(&c.cc_slots, &c.cc_fresh);
            if !stale {
                sources.prepare_tuned(project.clips.iter().filter(|c| !c.muted && (c.track as usize) < project.tracks.len()), bpm);
            }
            let mut tl = build_timeline(
                project,
                &active_maps,
                c.selected_channel,
                &mut |clip| sources.clip_play(clip, stale, bpm),
                &takes,
                &audition,
                keys,
                &*auto_overrides,
                &stretched,
                &*self.factory,
            );
            sources.prune_last_renders(&project.clips);
            mark_swaps(&mut tl, &c.project, &mut c.sent_clip_audio);
            // a dropped timeline is rebuilt at the next sync: the Resonator routes (and anything
            // else sent with it) never run against an older song for longer than that
            // held back with the Resonator routes its notes need: the two go out together
            let sent = !routes_held && c.wires.as_mut().is_some_and(|w| w.cmds.push(Cmd::Timeline(Box::new(tl))).is_ok());
            if sent {
                // the audio thread resets the handed-over slots with this timeline
                c.cc_fresh.fill(false);
            }
            if !sent {
                log::warn!("audio command queue full; the timeline will be sent again on the next sync");
                c.timeline_retry = true;
            }
        }
        // after the timeline: a binding that is gone from it no longer writes, and only
        // then may its target be put back to the project value (the controller wrote it)
        if d.timeline && super::midi_cc::resend_unbound(c) {
            send_mix(c, &*self.factory);
        }
        if d.timeline || d.mixer || d.params {
            super::midi_cc::sync_manual_values(c);
        }
    }

    /// Follows the latency the running effects report: hosted plugins are asked again (the
    /// factory without the engine lock: it may wait for the UI thread), and built-in
    /// effects with automated look-aheads have their class-step crossings drained
    /// ([`drain_lat_reports`]). When anything changed, the mixer graph is rebuilt (running
    /// instances are kept) so the compensation follows. Returns whether anything changed.
    pub fn refresh_plugin_latency(&self) -> bool {
        let (ids, gen, mut changed): (Vec<Id>, u64, bool) = {
            let mut c = self.core.lock();
            if c.wires.is_none() {
                return false;
            }
            let changed = drain_lat_reports(&mut c);
            (c.plugin_lat.keys().copied().collect(), c.plugin_gen, changed)
        };
        if !ids.is_empty() {
            let now: Vec<(Id, usize)> = ids.into_iter().filter_map(|id| self.factory.latency(id).map(|l| (id, l))).collect();
            let mut c = self.core.lock();
            // the query ran without the lock: if the instances were replaced meanwhile, the
            // reports answer for the old ones — drop the whole batch, the next poll re-asks
            if c.plugin_gen == gen {
                for (id, l) in now {
                    if let Some(old) = c.plugin_lat.get_mut(&id) {
                        if *old != l {
                            log::info!("effect {id}: plugin latency {old} -> {l} samples; re-planning delay compensation");
                            *old = l;
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            let mut c = self.core.lock();
            self.sync(&mut c, Dirty { mixer: true, ..Default::default() });
            // the state holds the running take's latency while the rebuild is deferred
            // (`graph_deferred`), so announcing the change stays truthful mid-take
            self.changed(c);
        }
        changed
    }

    /// Tries every hosted plugin that did not load once more (an effect or a plugin
    /// instrument with an `fx_errors` entry): after the user chose to load one that Synkopa's
    /// safety check refused, or installed what was missing. Running instances are kept.
    pub fn retry_plugins(&self) {
        let mut c = self.core.lock();
        let failed: Vec<Id> = c.fx_errors.keys().copied().collect();
        if failed.is_empty() {
            return;
        }
        for id in failed {
            // an instrument channel is made again by `sync_plugs`; an effect by the graph build,
            // which makes only the slots it does not already hold (a failed one is held empty)
            c.plugs.remove(&id);
            c.plugin_lat.remove(&id);
            c.live_fx.remove(&id);
        }
        self.sync(&mut c, Dirty { mixer: true, ..Default::default() });
        self.changed(c);
    }

    /// Takes the factory's newly stopped plugins into `fx_errors` (their slots play silence
    /// meanwhile). Returns whether anything was reported.
    pub fn poll_plugin_failures(&self) -> bool {
        // under the lock a reload takes: a stop sampled here belongs to the instance the slot
        // still has, never to an old one a reload replaced in between
        let mut c = self.core.lock();
        let failed = self.factory.failures();
        if failed.is_empty() {
            return false;
        }
        let mut any = false;
        for (id, why) in failed {
            let present = c.project.locate_fx(id).is_some() || c.project.channel(id).is_some();
            if present && c.fx_errors.get(&id) != Some(&why) {
                c.fx_errors.insert(id, why);
                any = true;
            }
        }
        if any {
            self.changed(c);
        }
        any
    }

    /// Makes one hosted plugin (an effect, or a plugin instrument's channel) or one Community
    /// effect (after its guest code faulted) again from its
    /// most recent state (read from the running instance when it still answers, else the last
    /// one read): after its process crashed, or to apply a new hosting choice. Everything
    /// else keeps running; the slot's id, routing and automation stay. `Err` with the slot's
    /// error when the new instance does not start (the slot is silent then).
    pub fn reload_plugin(&self, id: Id) -> Result<(), String> {
        // the state is read without the lock (a separate process may take a while to answer):
        // a project opened meanwhile may reuse the id, and must not get this one's state; a
        // reload that finished meanwhile replaced the instance this state came from
        let (epoch, reloads) = {
            let c = self.core.lock();
            (c.replaced_at, c.reloads.get(&id).copied())
        };
        let last = self.factory.state(id).or_else(|| self.factory.last_state(id));
        let mut c = self.core.lock();
        if c.replaced_at != epoch {
            return Err("another project was opened while the plugin was being reloaded".into());
        }
        if c.reloads.get(&id).copied() != reloads {
            return Err("the plugin was reloaded again meanwhile; try again".into());
        }
        let project = &mut c.project;
        // a Community effect has no saved state of its own: a reload is a fresh instance with
        // the slot's parameters (after its guest code faulted)
        let community = project.locate_fx(id).is_some_and(|at| at.fx.kind == FxKind::Community);
        if !community {
            let plugin = match project.locate_fx_mut(id) {
                Some(at) => at.fx.plugin.as_mut(),
                None => project.channels.iter_mut().find(|ch| ch.id == id).and_then(|ch| match &mut ch.src {
                    ChannelSrc::Plugin { plugin } => Some(plugin),
                    _ => None,
                }),
            };
            let Some(plugin) = plugin else {
                return Err(format!("{id} is not a hosted plugin or Community effect"));
            };
            if let Some(st) = last {
                keep_state(&mut plugin.state, st);
            }
        }
        *c.reloads.entry(id).or_default() += 1;
        c.plugin_gen += 1;
        // the old instance goes whether or not the new one starts: a replacement that fails
        // leaves the slot silent with its error, not the old instance playing on
        self.factory.release(id);
        if c.plugs.remove(&id).is_some() {
            send(&mut c, Cmd::PlugRemove(id));
        }
        if c.live_fx.remove(&id).is_some() {
            c.replace_fx.insert(id);
        }
        c.fx_errors.remove(&id);
        self.sync(&mut c, Dirty { mixer: true, ..Default::default() });
        let failed = c.fx_errors.get(&id).cloned();
        self.changed(c);
        failed.map_or(Ok(()), Err)
    }

    /// Frames between the timeline and the speakers inside the mixer of the running audio
    /// half, hosted plugins included (`playback_latency` counts built-in effects only).
    pub fn playback_latency(&self) -> usize {
        let c = self.core.lock();
        c.wires.as_ref().map_or_else(|| playback_latency_with(&c.project, 48_000.0, &c.plugin_lat, &c.builtin_lat), |w| w.pdc)
    }
}

/// Loaded audio of every take source of `comps`.
pub(crate) fn comp_audio(store: &SourceStore, comps: &[Comp]) -> HashMap<Id, Arc<Audio>> {
    comps.iter().flat_map(|cp| cp.takes.iter()).filter_map(|t| store.get(t.source).map(|a| (t.source, a.clone()))).collect()
}

/// Sampler channels' pitch-keeping fit-to-tempo stretches (channel id → the stretched part and
/// its stretch ratio), see [`SourceStore::sampler_stretch_request`].
pub(crate) type SmpStretches = HashMap<Id, (Arc<Audio>, f64)>;

/// The sampler stretches that are rendered; the missing ones are queued for the background
/// renderer (the samplers play resampled until a rebuild after they are done) — unless
/// `stale` (a drag is in progress: they are queued when it ends).
pub(crate) fn sampler_stretches(store: &mut SourceStore, chans: &[Channel], bpm: f64, stale: bool) -> SmpStretches {
    chans
        .iter()
        .filter_map(|c| match &c.src {
            ChannelSrc::Sample { source, sampler, slices } if slices.is_empty() => {
                store.sampler_stretch(*source, sampler, bpm, !stale).map(|x| (c.id, x))
            }
            _ => None,
        })
        .collect()
}

/// Loaded audio of every sampler channel.
pub(crate) fn sample_audio(store: &SourceStore, chans: &[Channel]) -> HashMap<Id, Arc<Audio>> {
    chans
        .iter()
        .filter_map(|c| match c.src {
            ChannelSrc::Sample { source, .. } => store.get(source).map(|a| (source, a.clone())),
            ChannelSrc::Synth { .. }
            | ChannelSrc::Keys { .. }
            | ChannelSrc::MusicBox { .. }
            | ChannelSrc::Resonator { .. }
            | ChannelSrc::Piano { .. }
            | ChannelSrc::Choir { .. }
            | ChannelSrc::Guitar { .. }
            | ChannelSrc::Flute { .. }
            | ChannelSrc::Hybrid { .. }
            | ChannelSrc::Plugin { .. } => None,
        })
        .collect()
}

/// Auditions that still point at an existing take.
pub(crate) fn live_audition(c: &Core) -> HashMap<Id, Id> {
    c.audition.iter().filter(|(cp, t)| c.project.comp(**cp).is_some_and(|x| x.take(**t).is_some())).map(|(a, b)| (*a, *b)).collect()
}

fn fx_send(f: &Fx, p: &crate::model::Project, factory: &dyn PluginFactory) -> (Option<ParamBlock>, f32) {
    let pb = match f.kind {
        FxKind::Plugin => None,
        FxKind::Community => {
            f.community.as_ref().and_then(|c| factory.community_param_ids(c)).map(|ids| crate::catalog::param_block_community(f, &ids))
        }
        _ => Some(param_block_in(f, p.key, p.scale)),
    };
    (pb, f.mix.clamp(0.0, 1.0))
}

pub(crate) fn c_watch(w: &[Id]) -> Vec<Id> {
    w.to_vec()
}

/// Brings the audio thread's synth instances in line with the project's synth channels:
/// new channels get an instance (built here, off the audio thread), changed ones their new
/// patch, removed ones are dropped.
/// A Patcher whose graph breaks a rule (read from a file that way) keeps it and says why, on
/// its slot, with or without an audio device. The error goes once the graph is repaired or the
/// Patcher is gone.
fn refresh_patch_errors(c: &mut Core) {
    let now: Vec<(Id, Option<String>)> = c
        .project
        .chain_fx()
        .filter(|at| at.fx.kind == FxKind::Patcher)
        .map(|at| (at.fx.id, crate::patch::problem(&c.project, at.fx)))
        .collect();
    for id in std::mem::take(&mut c.patch_errors) {
        c.fx_errors.remove(&id);
    }
    for (id, why) in now {
        if let Some(why) = why {
            c.fx_errors.insert(id, format!("this Patcher's graph cannot be used: {why}. It passes the sound through until it is repaired"));
            c.patch_errors.insert(id);
        }
    }
}

/// The mixer's fast path: every insert's, track's and channel's level and pan, and the
/// effect parameters that changed since they were last sent.
fn send_mix(c: &mut Core, factory: &dyn PluginFactory) {
    let mut m = mix_state(&c.project);
    m.monitor_track = monitor_of(c);
    // a dropped level or parameter is sent again by the next sync (`mix_retry`): the cache of
    // sent parameters moves only for what the audio thread got
    let mut sent = send(c, Cmd::Mix(Box::new(m)));
    let changed: Vec<(Id, (Option<ParamBlock>, f32))> = c
        .project
        .addressable_fx()
        .map(|at| (at.fx.id, fx_send(at.fx, &c.project, factory)))
        .filter(|(id, pb)| c.sent_params.get(id) != Some(pb))
        .collect();
    for (id, (params, mix)) in changed {
        if send(c, Cmd::Params { fx: id, params, mix }) {
            c.sent_params.insert(id, (params, mix));
        } else {
            sent = false;
        }
    }
    if !sent {
        c.mix_retry = true;
    }
}

fn sync_synths(c: &mut Core, sr: f32) {
    let want: Vec<(Id, crate::poly::Patch)> = c
        .project
        .channels
        .iter()
        .filter_map(|ch| match &ch.src {
            ChannelSrc::Synth { synth } => Some((ch.id, crate::poly::params::resolve(synth))),
            ChannelSrc::Hybrid { hybrid } => Some((ch.id, crate::poly::params::resolve_hybrid(hybrid))),
            _ => None,
        })
        .collect();
    let gone: Vec<Id> = c.synths.keys().filter(|id| !want.iter().any(|(w, _)| w == *id)).copied().collect();
    for id in gone {
        c.synths.remove(&id);
        send(c, Cmd::SynthRemove(id));
    }
    for (id, patch) in want {
        match c.synths.get(&id) {
            None => {
                c.synths.insert(id, patch);
                send(c, Cmd::SynthAdd(Box::new(crate::poly::SynthInst::new(id, patch, sr))));
            }
            Some(old) if *old != patch => {
                c.synths.insert(id, patch);
                send(c, Cmd::SynthPatch { chan: id, patch: Box::new(patch) });
            }
            _ => {}
        }
    }
}

/// One instrument per piano, choir, guitar and flute channel, its knobs, and the hall it stands in: that takes a
/// moment to work out (as the choir's voices do), so a thread does and the next housekeeping sends it.
fn sync_insts(c: &mut Core, sr: f32) {
    use crate::{choir, flute, guitar, piano, piano::hall};
    c.inst_retry = false;
    let Core { wires, project, pianos, choirs, guitars, flutes, inst_retry, .. } = c;
    let Some(w) = wires.as_mut() else { return };
    let mut push = |cmd: Cmd| w.cmds.push(cmd).is_ok();
    let piano_of = |ch: &Channel| match &ch.src {
        ChannelSrc::Piano { piano } => Some((piano.values(), Some(piano::params::resolve(&piano.values()).room))),
        _ => None,
    };
    let flute_of = |ch: &Channel| match &ch.src {
        ChannelSrc::Flute { flute } => Some((flute.values(), Some(flute::ROOM))),
        _ => None,
    };
    let choir_of = |ch: &Channel| match &ch.src {
        ChannelSrc::Choir { choir } => Some((choir.values(), Some(choir::params::resolve(&choir.values()).room))),
        _ => None,
    };
    let guitar_of = |ch: &Channel| match &ch.src {
        ChannelSrc::Guitar { guitar } => Some((guitar.values(), None)),
        _ => None,
    };
    *inst_retry |= sync_kind(project, pianos, sr, piano::bank::MAX_PIANOS, piano_of, |x| {
        push(match x {
            Send::Add(chan, knobs, ir) => Cmd::PianoAdd(Box::new(piano::PianoInst::from_knobs(chan, &knobs, sr, ir))),
            Send::Knobs(chan, knobs) => Cmd::PianoKnobs { chan, knobs },
            Send::Room(chan, ir) => Cmd::PianoRoom { chan, ir },
            Send::Remove(chan) => Cmd::PianoRemove(chan),
        })
    });
    *inst_retry |= sync_kind(project, flutes, sr, flute::bank::MAX_FLUTES, flute_of, |x| {
        push(match x {
            Send::Add(chan, knobs, ir) => Cmd::FluteAdd(Box::new(flute::FluteInst::from_knobs(chan, &knobs, sr, ir))),
            Send::Knobs(chan, knobs) => Cmd::FluteKnobs { chan, knobs },
            Send::Room(chan, ir) => Cmd::FluteRoom { chan, ir },
            Send::Remove(chan) => Cmd::FluteRemove(chan),
        })
    });
    *inst_retry |= sync_kind(project, choirs, sr, choir::bank::MAX_CHOIRS, choir_of, |x| {
        push(match x {
            Send::Add(chan, knobs, ir) => match choir::table::ready(sr) {
                Some(shapes) => Cmd::ChoirAdd(Box::new(choir::ChoirInst::from_knobs(chan, &knobs, shapes, ir))),
                None => return false,
            },
            Send::Knobs(chan, knobs) => Cmd::ChoirKnobs { chan, knobs },
            Send::Room(chan, ir) => Cmd::ChoirRoom { chan, ir },
            Send::Remove(chan) => Cmd::ChoirRemove(chan),
        })
    });
    *inst_retry |= sync_kind(project, guitars, sr, guitar::bank::MAX_GUITARS, guitar_of, |x| {
        push(match x {
            Send::Add(chan, knobs, _) => Cmd::GuitarAdd(Box::new(guitar::GuitarInst::from_knobs(chan, &knobs, sr))),
            Send::Knobs(chan, knobs) => Cmd::GuitarKnobs { chan, knobs },
            // its room is its own
            Send::Room(..) => return true,
            Send::Remove(chan) => Cmd::GuitarRemove(chan),
        })
    });

    enum Send<const N: usize> {
        Add(Id, [f32; N], Arc<hall::Ir>),
        Knobs(Id, [f32; N]),
        Room(Id, Arc<hall::Ir>),
        Remove(Id),
    }

    /// `of`: a channel's knobs, and the hall it stands in if any, when it is of this kind; `send`: false when it has to wait.
    /// Returns whether anything does.
    fn sync_kind<const N: usize>(
        project: &Project,
        sent: &mut HashMap<Id, ([f32; N], (u32, u16))>,
        sr: f32,
        max: usize,
        of: impl Fn(&Channel) -> Option<([f32; N], Option<f32>)>,
        mut send: impl FnMut(Send<N>) -> bool,
    ) -> bool {
        let mut retry = false;
        sent.retain(|id, _| {
            let gone = project.channel(*id).and_then(&of).is_none() && send(Send::Remove(*id));
            !gone
        });
        for ch in &project.channels {
            let Some((knobs, room)) = of(ch) else { continue };
            let key = room.map_or((0, 0), |r| hall::key(sr, r));
            let ready = || room.and_then(|r| hall::ready(sr, r));
            let have = sent.get(&ch.id).copied();
            let mut now = have;
            if have.is_none() && sent.len() >= max {
                continue;
            }
            if have.is_none() {
                let ir = ready();
                let at = ir.as_ref().map_or((0, 0), |_| key);
                now = send(Send::Add(ch.id, knobs, ir.unwrap_or_else(hall::Ir::none))).then_some((knobs, at));
            } else if have.is_some_and(|h| h.0 != knobs) && send(Send::Knobs(ch.id, knobs)) {
                now = have.map(|h| (knobs, h.1));
            }
            if let Some(n) = now.as_mut().filter(|n| n.1 != key) {
                if let Some(ir) = ready() {
                    if send(Send::Room(ch.id, ir)) {
                        n.1 = key;
                    }
                }
            }
            retry |= now != Some((knobs, key));
            if let Some(n) = now {
                sent.insert(ch.id, n);
            }
        }
        retry | sent.keys().any(|id| project.channel(*id).and_then(&of).is_none())
    }
}

/// Brings the audio thread's Resonator routes and live parameters in line with the project.
/// `timeline`: a timeline goes out with this sync. Whatever the full command queue turned away
/// is retried (`Core::res_retry`, see `Engine::housekeeping`). Returns whether new routes are
/// still held back: the timeline that uses them must wait for them.
fn sync_resonators(c: &mut Core, sr: f32, max_block: usize, timeline: bool) -> bool {
    let mut failed = false;
    let routes = resonator_routes(&c.project);
    if routes != c.resonator_routes {
        let fx = make_resonator_fx(&routes, &c.resonator_routes, sr, max_block);
        if let Some(w) = c.wires.as_mut() {
            // the routes and the timeline whose notes use them go together: with a timeline to
            // send, the routes go only when both fit (else both wait for the next sync)
            let room = if timeline { 2 } else { 1 };
            if w.cmds.slots() >= room && w.cmds.push(Cmd::ResFx(fx)).is_ok() {
                c.resonator_routes = routes;
            } else {
                log::warn!("audio command queue full; Resonator routes will retry on the next sync");
                failed = true;
            }
        }
    }
    let routes_held = failed;

    c.resonators.retain(|id, _| c.project.channel(*id).is_some_and(|ch| matches!(ch.src, ChannelSrc::Resonator { .. })));
    for i in 0..c.project.channels.len() {
        let ch = &c.project.channels[i];
        let ChannelSrc::Resonator { resonator } = &ch.src else { continue };
        let (chan, params) = (ch.id, resonator.to_params());
        match c.resonators.get(&chan) {
            // a new channel gets its parameters with the timeline (`ChanRt::res`)
            None => {
                c.resonators.insert(chan, params);
            }
            Some(old) if *old != params => {
                // the cache moves only once the audio thread has the values: a full queue leaves
                // it behind, and the next sync sends them again
                let sent = c.wires.as_mut().is_some_and(|w| w.cmds.push(Cmd::ResParams { chan, params }).is_ok());
                if sent {
                    c.resonators.insert(chan, params);
                } else {
                    log::warn!("audio command queue full; Resonator parameters will retry on the next sync");
                    failed = true;
                }
            }
            Some(_) => {}
        }
    }
    c.res_retry = failed;
    routes_held
}

/// All destinations a Resonator or Keys channel can reach. Song notes of an unrouted channel follow their clip's
/// track. Its pattern playback and live auditions go straight to an insert (see `Rt`) through
/// one shared audition route ([`crate::resonator::AUDITION`]).
pub(super) fn resonator_routes(p: &Project) -> Vec<crate::resonator::FxRoute> {
    use crate::{resonator::FxRoute, synth::Dest};
    use std::collections::BTreeSet;

    let ins_by_id: HashMap<_, _> = p.inserts.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
    let buses: HashMap<_, _> = p
        .channels
        .iter()
        .filter_map(|ch| {
            let instrument = match &ch.src {
                ChannelSrc::Resonator { .. } => None,
                ChannelSrc::Keys { keys } => Some(crate::keys::instrument(&keys.instrument)?.id),
                _ => return None,
            };
            Some((ch.id, (ch.insert.and_then(|id| ins_by_id.get(&id).copied()), instrument)))
        })
        .collect();
    if buses.is_empty() {
        return Vec::new();
    }

    let mut routes = BTreeSet::new();
    for (&chan, &(insert, instrument)) in &buses {
        match insert {
            Some(i) => routes.insert(FxRoute { chan, instrument, dest: Dest::Insert(i), bus_id: p.inserts[i].id }),
            // live and pattern-mode notes of an unrouted channel can go to any insert (the
            // master, the armed track's, the home of the pattern being edited): one effect
            // follows them, so the memory stays one reverb per channel whatever the project holds
            None => routes.insert(FxRoute { instrument, ..FxRoute::audition(chan) }),
        };
    }

    let mut tracks_by_pattern: HashMap<Id, BTreeSet<usize>> = HashMap::new();
    for c in p.clips.iter().filter(|c| c.kind == ClipKind::Pat && (c.track as usize) < p.tracks.len()) {
        tracks_by_pattern.entry(c.source).or_default().insert(c.track as usize);
    }
    for pat in &p.patterns {
        let Some(tracks) = tracks_by_pattern.get(&pat.id) else { continue };
        let chans: BTreeSet<_> = pat
            .notes
            .iter()
            .filter_map(|n| match buses.get(&n.ch) {
                Some((None, instrument)) => Some((n.ch, *instrument)),
                _ => None,
            })
            .collect();
        for (chan, instrument) in chans {
            for &i in tracks {
                routes.insert(FxRoute { chan, instrument, dest: Dest::Track(i), bus_id: p.tracks[i].id });
            }
        }
    }
    routes.into_iter().collect()
}

pub(super) fn make_resonator_fx(
    routes: &[crate::resonator::FxRoute],
    old: &[crate::resonator::FxRoute],
    sr: f32,
    block: usize,
) -> Vec<crate::resonator::FxSlot> {
    // a route the audio thread already runs keeps its effect (and tail) there, matched by bus
    // id: an edit that only moved its track or insert to another index allocates nothing
    routes
        .iter()
        .map(|&route| crate::resonator::FxSlot {
            route,
            effect: (!old.iter().any(|o| o.same_bus(&route))).then(|| {
                Box::new(if route.instrument.is_some() {
                    crate::resonator::ChannelFx::for_keys(sr, block)
                } else {
                    crate::resonator::ChannelFx::new(sr, block)
                })
            }),
            out: route.dest,
        })
        .collect()
}

/// Brings the audio thread's plugin instruments in line with the project's plugin channels:
/// a new channel (or one whose plugin changed) gets an instance made here, off the audio
/// thread, from its saved state; a removed one is released. A plugin that does not load
/// leaves its channel silent with an `fx_errors` entry under the channel id; the channel and
/// its saved state stay in the project.
fn sync_plugs(c: &mut Core, sr: f32, max_block: usize, factory: &dyn PluginFactory) {
    let gone: Vec<Id> = c
        .plugs
        .iter()
        // a frozen channel's instrument is unloaded: no CPU, no memory until it is unfrozen
        .filter(|(id, had)| !c.project.channel(**id).filter(|ch| !ch.frozen).and_then(Channel::plugin).is_some_and(|p| p.same_class(had)))
        .map(|(id, _)| *id)
        .collect();
    for id in gone {
        c.plugs.remove(&id);
        c.fx_errors.remove(&id);
        factory.release(id);
        send(c, Cmd::PlugRemove(id));
    }
    let want: Vec<(Id, PluginRef)> = c
        .project
        .channels
        .iter()
        .filter(|ch| !ch.frozen)
        .filter_map(|ch| ch.plugin().filter(|_| !c.plugs.contains_key(&ch.id)).map(|p| (ch.id, p.clone())))
        .collect();
    for (id, plugin) in want {
        match factory.create_instrument(id, &plugin, sr, max_block, true) {
            Ok(inst) => {
                c.fx_errors.remove(&id);
                if c.project.channel(id).is_some_and(|ch| ch.func.layer.is_some()) {
                    c.plugin_lat.insert(id, inst.latency_samples());
                }
                send(c, Cmd::PlugAdd(Box::new(crate::plug::PlugInst::new(id, inst, max_block))));
            }
            Err(e) => {
                log::warn!("plugin instrument '{}' did not load: {e}", plugin.name);
                c.fx_errors.insert(id, e);
            }
        }
        c.plugs.insert(id, plugin);
    }
}

fn audible_tracks(p: &Project) -> Vec<(f32, bool)> {
    let any_solo = p.tracks.iter().any(|t| t.solo);
    p.tracks.iter().map(|t| (fader_gain(t.vol), p.track_audible_with(t, any_solo))).collect()
}

fn audible_inserts(p: &Project) -> Vec<(Id, f32, f32, f32, Heard, crate::model::StripEq)> {
    // solo follows the routing: a soloed bus keeps what feeds it, a soloed source its way out
    let heard =
        crate::routing::audible(p).into_iter().zip(crate::routing::audible_in(p, true)).map(|(song, pattern)| Heard { song, pattern });
    p.inserts
        .iter()
        .zip(heard)
        .map(|(m, heard)| {
            (m.id, fader_gain(m.vol), m.pan.clamp(-1.0, 1.0), if m.width.is_finite() { m.width.clamp(0.0, 2.0) } else { 1.0 }, heard, m.eq)
        })
        .collect()
}

/// Frames between the timeline and the speakers inside the mixer: the slowest path through the
/// inserts to the master (plugin delay compensation lines every path up with it, see
/// `crate::routing::latency`) plus the master chain.
/// Built-in effects only: hosted plugins count as 0 here (see [`Engine::playback_latency`]).
pub fn playback_latency(p: &Project, sr: f32) -> usize {
    playback_latency_with(p, sr, &HashMap::new(), &HashMap::new())
}

/// [`playback_latency`] with the latency each hosted plugin reports (`hosted`, by effect id)
/// and the classes the audio thread reported for automated built-in effects (`builtin`).
pub(crate) fn playback_latency_with(p: &Project, sr: f32, hosted: &HashMap<Id, usize>, builtin: &HashMap<Id, usize>) -> usize {
    let lat = strip_latencies(p, sr, hosted, builtin);
    let routes = crate::routing::latency(p, &crate::routing::order(p), &lat);
    lat.first().copied().unwrap_or(0) + routes.at_master
}

/// How far each insert's meter runs ahead of the mixer's output, frames, by insert index: a meter
/// reads the insert after its chain and fader, before the delay-compensation line that holds it
/// back for slower parallel paths and before the master chain. The master's own lead is 0.
/// `hosted` and `builtin` as in [`playback_latency_with`].
pub(crate) fn meter_leads(p: &Project, sr: f32, hosted: &HashMap<Id, usize>, builtin: &HashMap<Id, usize>) -> Vec<usize> {
    let lat = strip_latencies(p, sr, hosted, builtin);
    let routes = crate::routing::latency(p, &crate::routing::order(p), &lat);
    let total = lat.first().copied().unwrap_or(0) + routes.at_master;
    (0..p.inserts.len()).map(|k| if k == 0 { 0 } else { total.saturating_sub(routes.input[k] + lat[k]) }).collect()
}

/// The delay one effect adds: `catalog::latency` for built-in effects — or the class the
/// audio thread reported (`builtin`), for ones whose latency-affecting parameters something
/// automated — and the reported value for hosted plugins (0 when bypassed or not loaded).
pub(crate) fn fx_latency(f: &crate::model::Fx, p: &Project, sr: f32, hosted: &HashMap<Id, usize>, builtin: &HashMap<Id, usize>) -> usize {
    match f.kind {
        FxKind::Plugin | FxKind::Community if f.bypass => 0,
        FxKind::Plugin | FxKind::Community => hosted.get(&f.id).copied().unwrap_or(0),
        FxKind::Patcher => crate::patch::latency(p, f, sr, |m| fx_latency(m, p, sr, hosted, builtin)).unwrap_or(0),
        _ if f.bypass => 0,
        _ => builtin.get(&f.id).copied().unwrap_or_else(|| crate::catalog::latency(f, sr)),
    }
}

/// Takes what watched effects reported since the last sync: a built-in effect whose
/// automated latency parameter crossed a class step (`write_target`), as `(effect id,
/// latency class)`. False when nothing was reported.
pub(crate) fn drain_lat_reports(c: &mut Core) -> bool {
    let Some(w) = c.wires.as_mut() else { return false };
    let mut changed = false;
    while let Ok((id, lat)) = w.lat_reports.pop() {
        let lat = lat as usize;
        changed |= c.builtin_lat.get(&id) != Some(&lat);
        c.builtin_lat.insert(id, lat);
    }
    changed
}

/// The built-in effects whose latency-affecting parameters something live drives: an
/// unmuted automation clip of one, or an enabled MIDI CC binding onto one. Only these may
/// carry an audio-thread-reported latency class ([`Core::builtin_lat`]); everything else
/// answers the project's exact values, and a rebuild re-sends those to the running
/// instances, so the two sides agree. Only bounded-step parameters qualify
/// ([`catalog::latency_automatable`] — the engine rejects the others at creation too). An
/// overridden automation drives nothing while it lasts (the timeline drops it, the manual
/// value stands), so `overridden` names the ids to skip.
pub(crate) fn latency_driven(p: &Project, global_maps: &[MidiMap], overridden: &HashSet<Id>) -> HashSet<Id> {
    let mut driven = HashSet::new();
    let mut check = |target: &AutoTarget| {
        if let AutoTarget::Fx { fx_id, param } = target {
            if let Some((_, f)) = p.find_fx(*fx_id) {
                if crate::catalog::latency_automatable(f.kind, param) {
                    driven.insert(*fx_id);
                }
            }
        }
    };
    let mut live = HashSet::new();
    for cl in &p.clips {
        if cl.kind == ClipKind::Auto && !cl.muted {
            live.insert(cl.source);
        }
    }
    for a in &p.automations {
        if live.contains(&a.id) && !overridden.contains(&a.id) {
            check(&a.target);
        }
    }
    for m in p.cc_maps.iter().chain(global_maps) {
        if m.enabled {
            check(&m.target);
        }
    }
    driven
}

/// Delaying effects (hosted reports, built-in look-aheads, and live modules inside active
/// Patchers): fx id → ms. Effects that delay nothing are omitted. `hosted` and `builtin`
/// as in [`fx_latency`].
pub(crate) fn fx_latency_ms_map(p: &Project, sr: f32, hosted: &HashMap<Id, usize>, builtin: &HashMap<Id, usize>) -> HashMap<Id, f32> {
    let mut m: HashMap<Id, f32> = HashMap::new();
    for ins in &p.inserts {
        for f in &ins.fx {
            let lat = fx_latency(f, p, sr, hosted, builtin);
            if lat > 0 {
                m.insert(f.id, lat as f32 * 1000.0 / sr);
            }
            if f.kind == FxKind::Patcher && !f.bypass {
                if let Some(g) = crate::patch::runnable(p, f) {
                    let plan = crate::patch::plan(g, |mod_fx| fx_latency(mod_fx, p, sr, hosted, builtin));
                    if plan.delay_total() <= crate::patch::budget(sr) {
                        for &i in &plan.order {
                            let mf = &g.modules[i].fx;
                            let mlat = fx_latency(mf, p, sr, hosted, builtin);
                            if mlat > 0 {
                                m.insert(mf.id, mlat as f32 * 1000.0 / sr);
                            }
                        }
                    }
                }
            }
        }
    }
    m
}

fn monitor_track(p: &Project) -> Option<usize> {
    p.tracks.iter().position(|t| t.arm)
}

/// The track the live input is monitored through: the armed one, else the one being recorded
/// on. `None`: the input is heard dry on the master.
pub(crate) fn monitor_of(c: &Core) -> Option<usize> {
    monitor_track(&c.project).or_else(|| c.take.as_ref().and_then(|t| c.project.tracks.iter().position(|x| x.id == t.track)))
}

pub(crate) fn mix_state(p: &Project) -> MixState {
    let sends = p
        .inserts
        .iter()
        .flat_map(|m| {
            m.sends.iter().map(move |s| (m.id, s.to, if s.gain.is_finite() { s.gain.clamp(0.0, crate::routing::SEND_MAX) } else { 1.0 }))
        })
        .collect();
    MixState { inserts: audible_inserts(p), sends, tracks: audible_tracks(p), monitor_track: monitor_track(p), chans: audible_channels(p) }
}

/// (gain, pan, audible) of every channel, in project order. Solo works like the mixer's:
/// with any channel soloed, only soloed channels play.
fn audible_channels(p: &Project) -> Vec<(f32, f32, Heard)> {
    let any_solo = Heard { song: p.channel_solo_active(), pattern: p.channel_solo_active_in(true) };
    let on = |c: &Channel, any_solo: bool| !c.mute && (!any_solo || c.solo || c.id == super::sound_audition::KEYS_CHAN);
    p.channels
        .iter()
        .map(|c| {
            let root = patch_parent(p, c).map(|i| &p.channels[i]).unwrap_or(c);
            let heard = Heard { song: !c.mute && on(root, any_solo.song), pattern: !c.mute && on(root, any_solo.pattern) };
            (c.gain(), c.pan.clamp(-1.0, 1.0), heard)
        })
        .collect()
}

#[test]
fn instrument_track_solo_preserves_other_channels_on_a_soloed_lane() {
    let mut p = crate::demo::routed_project();
    let mut track = p.tracks[0].clone();
    p.channels[0].insert = Some(track.insert);
    p.channels[1].insert = Some(p.tracks[1].insert);
    track.instrument_channel = Some(p.channels[0].id);
    track.solo = true;
    crate::ops::apply_all(&mut p, &[crate::ops::Op::PutTrack { track }]).unwrap();
    assert!(p.channels[0].solo && p.inserts[1].solo);
    let mix = mix_state(&p);
    assert!(mix.tracks[0].1 && !mix.tracks[1].1);
    // A clip may play both the linked kick and a clap on its own insert.
    assert!(mix.chans[0].2.song && mix.chans[1].2.song);
    assert!(mix.inserts[1].4.song && mix.inserts[2].4.song);
    // The pattern played by itself has no lanes: there the linked solo filters the Rack.
    assert!(mix.chans[0].2.pattern && !mix.chans[1].2.pattern);
    assert!(mix.inserts[1].4.pattern && !mix.inserts[2].4.pattern);
    p.tracks[1].solo = true;
    let mix = mix_state(&p);
    assert!(mix.tracks[1].1 && mix.chans[1].2.song && mix.inserts[2].4.song);
    p.channels[1].mute = true;
    p.inserts[2].muted = true;
    let mix = mix_state(&p);
    assert!(!mix.chans[1].2.song && !mix.inserts[2].4.song);
}

fn patch_parent(p: &Project, c: &Channel) -> Option<usize> {
    let owner = c.func.patch_owner?;
    let input = c.func.layer?.input;
    if input == c.id {
        return None;
    }
    p.channels.iter().position(|x| x.id == input && x.func.patch_owner == Some(owner) && x.func.layer.is_some_and(|z| z.input == input))
}

/// Hosted layers have a dedicated source strip sending to the common patch bus.
/// Counting the delay there lets the mixer's existing send compensation line up
/// every path, including built-ins playing directly into the bus.
fn strip_latencies(p: &Project, sr: f32, hosted: &HashMap<Id, usize>, builtin: &HashMap<Id, usize>) -> Vec<usize> {
    let mut lat: Vec<usize> = p.inserts.iter().map(|m| m.fx.iter().map(|f| fx_latency(f, p, sr, hosted, builtin)).sum()).collect();
    for c in p.channels.iter().filter(|c| !c.frozen && c.plugin().is_some()) {
        let (Some(z), Some(id), Some(&delay)) = (c.func.layer, c.insert, hosted.get(&c.id)) else { continue };
        if id != 0 && id != z.bus {
            if let Some(i) =
                p.inserts.iter().position(|m| m.id == id && ((z.bus == 0 && m.master) || m.sends.iter().any(|s| s.to == z.bus)))
            {
                lat[i] += delay.min((sr * 10.0) as usize);
            }
        }
    }
    lat
}

/// The earliest clip of each pattern decides where its live auditions go.
fn first_pattern_tracks(p: &Project) -> HashMap<Id, (f64, u32)> {
    let mut first = HashMap::new();
    for c in p.clips.iter().filter(|c| c.kind == ClipKind::Pat) {
        let e = first.entry(c.source).or_insert((c.start, c.track));
        if c.start < e.0 {
            *e = (c.start, c.track);
        }
    }
    first
}

/// The channel table and the patterns for the audio thread. Swing is applied here (when
/// the timeline is built, i.e. at schedule time, never written into the notes); notes of
/// unknown channels and notes past the pattern end are left out.
fn build_patterns(
    p: &Project,
    audio: &HashMap<Id, Arc<Audio>>,
    keys: &HashMap<String, Arc<crate::keys::KeysBank>>,
    stretched: &SmpStretches,
) -> (Vec<ChanRt>, Vec<PatRt>) {
    let ins_idx = |id: Id| p.inserts.iter().position(|m| m.id == id);
    let track_ins = |track: u32| p.tracks.get(track as usize).and_then(|t| ins_idx(t.insert));
    let first = first_pattern_tracks(p);
    let pat_home = |pid: Id| first.get(&pid).and_then(|&(_, t)| track_ins(t));
    let gains = audible_channels(p);
    let mut chans: Vec<ChanRt> = p
        .channels
        .iter()
        .zip(gains)
        .map(|(c, (gain, pan, audible))| {
            let insert = c.insert.and_then(ins_idx);
            let heard = p.patterns.iter().filter(|pt| pt.notes.iter().any(|n| n.ch == c.id)).find_map(|pt| pat_home(pt.id));
            // a sampler fitted to the tempo at its own pitch plays its stretched part once it is rendered
            let stretch = stretched.get(&c.id).filter(|_| matches!(&c.src, ChannelSrc::Sample { slices, .. } if slices.is_empty()));
            let (kind, sample) = match c.src {
                ChannelSrc::Sample { source, .. } => {
                    (crate::synth::VoiceKind::Sample, stretch.map(|s| s.0.clone()).or_else(|| audio.get(&source).cloned()))
                }
                ChannelSrc::Synth { .. } => (crate::synth::VoiceKind::Synth, None),
                ChannelSrc::Keys { .. } => (crate::synth::VoiceKind::Keys, None),
                ChannelSrc::MusicBox { .. } => (crate::synth::VoiceKind::MusicBox, None),
                ChannelSrc::Resonator { .. } => (crate::synth::VoiceKind::Resonator, None),
                ChannelSrc::Piano { .. } => (crate::synth::VoiceKind::Piano, None),
                ChannelSrc::Choir { .. } => (crate::synth::VoiceKind::Choir, None),
                ChannelSrc::Guitar { .. } => (crate::synth::VoiceKind::Guitar, None),
                ChannelSrc::Flute { .. } => (crate::synth::VoiceKind::Flute, None),
                // a Hybrid is a synth instance that also reads its instrument's recordings
                ChannelSrc::Hybrid { .. } => (crate::synth::VoiceKind::Synth, None),
                ChannelSrc::Plugin { .. } => (crate::synth::VoiceKind::Plugin, None),
            };
            let ks = match &c.src {
                ChannelSrc::Keys { keys: k } => Some(k),
                _ => None,
            };
            // a negative release = each region's own
            let (keys_release, keys_dynamics) =
                ks.map(|k| (k.release.map_or(-1.0, |ms| ms / 1000.0), k.dynamics / 100.0)).unwrap_or((-1.0, 1.0));
            let kd = crate::model::KeysState::default();
            let kk = ks.unwrap_or(&kd);
            let keys_knobs = crate::rt::KeysKnobs::from_state(kk);
            let mb = match &c.src {
                ChannelSrc::MusicBox { music_box } => crate::musicbox::Params {
                    ring: (music_box.ring - crate::musicbox::RING.0) / (crate::musicbox::RING.1 - crate::musicbox::RING.0),
                    brightness: (music_box.brightness - crate::musicbox::BRIGHTNESS.0)
                        / (crate::musicbox::BRIGHTNESS.1 - crate::musicbox::BRIGHTNESS.0),
                    body: (music_box.body - crate::musicbox::BODY.0) / (crate::musicbox::BODY.1 - crate::musicbox::BODY.0),
                    mechanical: (music_box.mechanical - crate::musicbox::MECHANICAL.0)
                        / (crate::musicbox::MECHANICAL.1 - crate::musicbox::MECHANICAL.0),
                    spread: (music_box.spread - crate::musicbox::SPREAD.0) / (crate::musicbox::SPREAD.1 - crate::musicbox::SPREAD.0),
                    release: music_box.release / 1000.0,
                },
                _ => crate::musicbox::Params::default(),
            };
            let res = match &c.src {
                ChannelSrc::Resonator { resonator } => resonator.to_params(),
                _ => crate::resonator::Params::default(),
            };
            let (smp, slices) = match &c.src {
                ChannelSrc::Sample { source, sampler, slices } => (
                    {
                        let smp = SmpRt::new(sampler, p.sources.iter().find(|s| s.id == *source).map(|s| s.peak_db));
                        match stretch {
                            Some(&(_, ratio)) => smp.stretched(ratio),
                            None => smp,
                        }
                    },
                    if slices.is_empty() { None } else { Some(Arc::<[f32]>::from(slices.as_slice())) },
                ),
                _ => (SmpRt::default(), None),
            };
            ChanRt {
                patch_parent: patch_parent(p, c).map(|i| (i, gain, pan)),
                id: c.id,
                kind,
                sample,
                smp,
                slices,
                keys: match &c.src {
                    ChannelSrc::Hybrid { hybrid } => keys.get(&hybrid.layer_source()).cloned(),
                    _ => ks.and_then(|k| keys.get(&k.instrument).cloned()),
                },
                keys_sw: ks.and_then(|k| k.articulation),
                keys_auto: ks
                    .filter(|k| k.articulation.is_none())
                    .and_then(|k| crate::keys::instrument(&k.instrument))
                    .and_then(|i| i.auto),
                keys_release,
                keys_dynamics,
                keys_knobs,
                keys_strings: ks.and_then(|k| crate::keys::instrument(&k.instrument)).map_or(&[], |i| i.strings),
                keys_legato: ks.and_then(|k| crate::keys::instrument(&k.instrument)).and_then(|i| i.legato),
                keys_damping: ks.and_then(|k| crate::keys::instrument(&k.instrument)).and_then(|i| i.damping),
                mb_ring: mb.ring,
                mb_brightness: mb.brightness,
                mb_body: mb.body,
                mb_mechanical: mb.mechanical,
                mb_spread: mb.spread,
                mb_release: mb.release,
                res,
                root: c.root,
                gain,
                pan,
                gain0: gain,
                pan0: pan,
                on: audible.song,
                audible,
                insert,
                heard,
                midi_out: c.midi_out.as_ref().map(|o| o.chan),
                home: insert.or(heard).unwrap_or(0),
                func: c.func,
                frozen: c.frozen,
            }
        })
        .collect();
    crate::rt::settle_layers(&mut chans);
    // what the channels' functions need, once for every pattern (see `chanfunc`)
    let funcs: Vec<_> = p.channels.iter().map(|c| c.func).collect();
    let glides: Vec<bool> = chans.iter().map(|c| crate::chanfunc::can_glide(c.kind)).collect();
    let ids: Vec<Id> = p.channels.iter().map(|c| c.id).collect();
    let mut layers: HashMap<Id, Vec<_>> = HashMap::new();
    for (i, f) in funcs.iter().enumerate() {
        if let Some(cable) = f.layer {
            let out = layers.entry(cable.input).or_default();
            if out.len() < crate::model::NoteCable::MAX_LAYERS {
                out.push((i, cable));
            }
        }
    }
    let pats = p
        .patterns
        .iter()
        .map(|pt| {
            let end = (pt.len * 4.0) as f32;
            // the words, for every channel whose notes reach a choir that sings them
            let sings =
                |ch: Id| p.channels.iter().any(|c| c.id == ch && matches!(&c.src, ChannelSrc::Choir { choir } if choir.lyrics >= 0.5));
            let words = crate::choir::words::read(&pt.notes, |ch| {
                layers.get(&ch).map_or_else(|| sings(ch), |routes| routes.iter().any(|(i, _)| sings(ids[*i])))
            });
            let mut notes: Vec<NoteRt> = pt
                .notes
                .iter()
                .zip(words)
                // a muted note stays in the pattern but never sounds
                .filter(|(n, _)| n.step < end - 1e-4 && !n.muted)
                .filter_map(|(n, sung)| {
                    let ci = p.channels.iter().position(|c| c.id == n.ch)?;
                    Some(NoteRt {
                        beat: n.step as f64 / 4.0,
                        len: n.len as f64 / 4.0,
                        sampler_trigger: if chans[ci].kind == crate::synth::VoiceKind::Sample { n.trig } else { None },
                        chan: ci,
                        key: n.p.unwrap_or(p.channels[ci].root),
                        vel: n.v.clamp(0.0, 1.0),
                        pan: n.pan.clamp(-1.0, 1.0),
                        fine: if n.fine.is_finite() { n.fine.clamp(-1200.0, 1200.0) } else { 0.0 },
                        slide: n.slide,
                        origin: 0.0,
                        glide: 0.0,
                        string: n.string,
                        sung,
                    })
                })
                .collect();
            // Per-channel loops (FL Studio 20.1's channel looping): a looped channel's cell
            // repeats to fill the pattern, phase-anchored to the pattern start. The loops
            // were validated when the pattern was written (bounded note count), and swing is
            // applied to the absolute step below, so repeats rotate through the swing like
            // any other note on the grid.
            // `loops_16ths` leaves out a zero loop (ops validation refuses one, a hand-edited file
            // does not), which would divide by zero below and repeat to nowhere; a loop counts the
            // channel's own lane steps, so a triplet lane's loop is a fraction of 16ths
            for (ch, loop_steps) in pt.loops_16ths() {
                let Some(ci) = p.channels.iter().position(|c| c.id == ch) else { continue };
                // the cell is the steps below the loop. Anything the pattern still carries
                // from the loop step on (the UI and the CLI trim it, but a script or a
                // recording can write it) does not play: keeping it would double-trigger
                // with the repeat that lands on the same step. The repeats themselves stay
                // inside the pattern: the cycle re-anchors at every pattern pass, like the
                // ghosts the rack draws.
                notes.retain(|n| !(n.chan == ci && n.beat * 4.0 >= loop_steps - 1e-4));
                let cell: Vec<NoteRt> = notes.iter().filter(|n| n.chan == ci).cloned().collect();
                let reps = ((f64::from(end) / loop_steps).ceil() as u32).saturating_sub(1);
                for k in 1..=reps {
                    let shift = f64::from(k) * loop_steps / 4.0;
                    for nt in &cell {
                        let beat = nt.beat + shift;
                        if beat * 4.0 < f64::from(end) - 1e-4 {
                            notes.push(NoteRt { beat, ..nt.clone() });
                        }
                    }
                }
            }
            // Swing from each note's absolute step (base notes and loop repeats alike): the
            // pattern's plus the note's channel's own.
            for n in &mut notes {
                let step = (n.beat * 4.0) as f32;
                let swing = (pt.swing + p.channels[n.chan].func.swing).min(1.0);
                n.beat = (step + swing_offset(step, swing)) as f64 / 4.0;
            }
            // Fan out after repeating the input lane, before each destination's arp/echo.
            if !layers.is_empty() {
                let mut routed = Vec::with_capacity(notes.len());
                for note in notes {
                    let Some(routes) = layers.get(&ids[note.chan]) else {
                        routed.push(note);
                        continue;
                    };
                    if p.channels[note.chan].frozen {
                        continue;
                    }
                    for &(chan, cable) in routes {
                        if let Some(key) = cable.route(note.key, Some(note.vel)) {
                            let sampler_trigger = if chan == note.chan { note.sampler_trigger } else { None };
                            routed.push(NoteRt { chan, key, sampler_trigger, ..note.clone() });
                        }
                    }
                }
                notes = routed;
            }
            // only a choir with its Lyrics on sings the words, and rests with them
            notes.retain_mut(|n| {
                n.sung = n.sung.filter(|_| sings(ids[n.chan]));
                !n.sung.is_some_and(|s| s.rest)
            });
            // the channels' key ranges, arpeggios, echoes and mono (see `chanfunc`)
            let mut notes = crate::chanfunc::apply(notes, &funcs, &glides, &ids, pt.len);
            let tail = notes.iter().map(|n| n.beat - n.origin).fold(0.0, f64::max);
            // in time order: the audio thread resolves the slides of one block in this order, and
            // a later slide must build on an earlier one (stable, so notes at one time keep theirs)
            notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            crate::choir::words::join(&mut notes, 60.0 / p.bpm);
            let sings = notes.iter().any(|n| n.sung.is_some_and(|s| s.lead() > 0.0));
            PatRt { id: pt.id, len: pt.len, bar: pt.bar_beats(), notes, tail, home: pat_home(pt.id), sings }
        })
        .collect();
    (chans, pats)
}

/// Builds the mixer graph. Effects in `live` are left as `proc: None` so the audio
/// thread keeps the running instance; everything else is created and prepared here.
///
/// `hosted`: the latency of every hosted plugin by effect id. Read for the instances in
/// `live` (they keep running, and so keep the latency they had), written for the ones
/// created here (what the new processor reports), pruned of effects that are gone. Plugin
/// delay compensation uses it the way it uses `catalog::latency` for built-in effects.
///
/// `side`: the hosted plugin effects whose instance has a sidechain input
/// ([`Processor::has_sidechain_input`]), kept the same way as `hosted`.
///
/// `builtin`: the latency classes the audio thread reported for automated built-in effects
/// (`Core::builtin_lat`), used the way `hosted` is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_graph(
    p: &Project,
    live: &HashMap<Id, FxKind>,
    sr: f32,
    max_block: usize,
    factory: &dyn PluginFactory,
    live_instances: bool,
    errs: &mut HashMap<Id, String>,
    hosted: &mut HashMap<Id, usize>,
    side: &mut HashSet<Id>,
    builtin: &HashMap<Id, usize>,
) -> Graph {
    let ins_state = audible_inserts(p);
    // processors first: a hosted plugin's latency is only known once it exists
    let procs: Vec<Vec<Option<Box<dyn Processor>>>> = p
        .inserts
        .iter()
        .map(|m| m.fx.iter().map(|f| make_proc(f, p, live, sr, max_block, factory, live_instances, errs, hosted, side)).collect())
        .collect();
    hosted.retain(|id, _| {
        p.locate_fx(*id).is_some_and(|at| matches!(at.fx.kind, FxKind::Plugin | FxKind::Community))
            || p.channel(*id).is_some_and(|c| c.func.layer.is_some() && c.plugin().is_some() && !c.frozen)
    });
    if live_instances {
        for c in p.channels.iter().filter(|c| c.func.layer.is_some() && c.plugin().is_some() && !c.frozen) {
            hosted.entry(c.id).or_insert_with(|| factory.latency(c.id).unwrap_or_default());
        }
    }
    side.retain(|id| hosted.contains_key(id));
    let lat = strip_latencies(p, sr, hosted, builtin);
    let order = crate::routing::order(p);
    let routes = crate::routing::latency(p, &order, &lat);
    let fed: Vec<bool> = (0..p.inserts.len()).map(|k| order.sends.iter().any(|v| v.iter().any(|s| s.0 == k))).collect();
    let key_of = |t: usize, f: &crate::model::Fx| {
        let k = f.key.and_then(|id| p.inserts.iter().position(|x| x.id == id))?;
        order.keys.contains(&(k, t)).then_some(k)
    };
    let inserts = p
        .inserts
        .iter()
        .zip(ins_state)
        .zip(procs)
        .map(|((m, (id, gain, pan, width, heard, eq)), procs)| {
            let k = p.inserts.iter().position(|x| x.id == id).unwrap_or(0);
            let fx =
                m.fx.iter()
                    .zip(procs)
                    .map(|(f, proc)| {
                        let (params, _) = fx_send(f, p, factory);
                        // a built-in with latency-affecting parameters watches them: an
                        // automated look-ahead reports its class so the compensation follows
                        let watch =
                            (params.is_some() && !crate::catalog::latency_param_ids(f.kind).is_empty()).then_some(crate::rt::LatWatch(sr));
                        FxSlot::new(f.id, f.kind, f.bypass, f.mix.clamp(0.0, 1.0), proc, params, fx_latency(f, p, sr, hosted, builtin))
                            .with_lat_watch(watch)
                            .with_key(key_of(k, f))
                    })
                    .collect();
            let sends = order.sends[k].iter().zip(&routes.sends[k]).map(|(&(t, g), &d)| SendRt::new(t, p.inserts[t].id, g, d)).collect();
            let mut strip = InsertRt::new(id, gain, pan, width, heard, fx, max_block)
                .with_eq(eq)
                .with_delay(routes.master[k])
                .with_routing(order.level[k], k == 0 || m.master, sends, fed[k], routes.input[k], max_block);
            strip.patch_target = p.channels.iter().find_map(|ch| {
                let owner = ch.func.patch_owner?;
                let bus = ch.func.layer?.bus;
                (ch.insert == Some(id) && id != bus && p.insert(bus)?.fx.iter().any(|f| f.id == owner && f.kind == FxKind::Patcher))
                    .then_some((bus, owner))
            });
            strip
        })
        .collect();
    let track_state = audible_tracks(p);
    let tracks = p
        .tracks
        .iter()
        .zip(track_state)
        .map(|(t, (gain, on))| TrackRt { insert: p.inserts.iter().position(|m| m.id == t.insert).unwrap_or(0), gain, on })
        .collect();
    let sources: Vec<usize> = order.keys.iter().map(|e| e.0).collect();
    // a live Community effect's latency is its worker's head start: it passes in real time
    let realtime: Vec<usize> = p
        .inserts
        .iter()
        .map(|m| m.fx.iter().filter(|f| live_instances && f.kind == FxKind::Community).map(|f| fx_latency(f, p, sr, hosted, builtin)).sum())
        .collect();
    let realtime = crate::routing::latency(p, &order, &realtime).at_master + realtime.first().copied().unwrap_or(0);
    Graph::new(inserts, tracks, monitor_track(p), max_block)
        .with_latency(routes.at_master, lat.first().copied().unwrap_or(0))
        .with_realtime(realtime)
        .with_keys(&sources, max_block)
}

/// The processor for one effect (a slot, or a module inside a Patcher): `None` keeps the
/// running one with this id and kind, or marks a hosted effect that could not be loaded.
#[allow(clippy::too_many_arguments)]
fn make_proc(
    f: &crate::model::Fx,
    p: &Project,
    live: &HashMap<Id, FxKind>,
    sr: f32,
    max_block: usize,
    factory: &dyn PluginFactory,
    live_instances: bool,
    errs: &mut HashMap<Id, String>,
    hosted: &mut HashMap<Id, usize>,
    side: &mut HashSet<Id>,
) -> Option<Box<dyn Processor>> {
    // a Patcher always comes with its graph as built now; the audio thread hands its running
    // modules over (`PatcherRt::adopt`)
    if f.kind == FxKind::Patcher {
        return Some(Box::new(build_patcher(f, p, live, sr, max_block, factory, live_instances, errs, hosted, side)));
    }
    // live by id *and* kind: the audio thread carries the running processor
    // over only for the same kind (see `Rt::apply`), so a kind change must
    // build fresh here, or the slot would sit without a processor
    if live.get(&f.id) == Some(&f.kind) {
        None
    } else if f.kind == FxKind::Plugin {
        match factory.create(f.id, f.plugin.as_ref().unwrap(), sr, max_block, live_instances) {
            Ok(p) => {
                errs.remove(&f.id);
                hosted.insert(f.id, p.latency_samples());
                if p.has_sidechain_input() {
                    side.insert(f.id);
                } else {
                    side.remove(&f.id);
                }
                Some(p)
            }
            Err(e) => {
                errs.insert(f.id, e);
                hosted.remove(&f.id);
                side.remove(&f.id);
                None
            }
        }
    } else if f.kind == FxKind::Community {
        let comm = f.community.as_ref().unwrap();
        match factory.create_community(f.id, comm, sr, max_block, live_instances) {
            Ok(mut pr) => {
                errs.remove(&f.id);
                hosted.insert(f.id, pr.latency_samples());
                side.remove(&f.id);
                if let Some(ids) = factory.community_param_ids(comm) {
                    pr.set_params(&crate::catalog::param_block_community(f, &ids));
                }
                Some(pr)
            }
            Err(e) => {
                errs.insert(f.id, e.clone());
                hosted.remove(&f.id);
                side.remove(&f.id);
                if !live_instances && !f.bypass {
                    let diag = format!("Community effect slot {} (sha256 {}): {}", f.id, comm.sha256, e);
                    crate::processor::watch_offline_failure(move || Some(diag.clone()));
                }
                None
            }
        }
    } else {
        let mut pr = crate::dsp::create(f.kind).unwrap();
        pr.prepare(sr, max_block);
        pr.set_params(&param_block_in(f, p.key, p.scale));
        if let Some(m) = &f.maps {
            let _ = pr.swap_data(Box::new(m.clone()));
        }
        Some(pr)
    }
}

/// A Patcher's graph for the audio thread, laid out by `patch::plan`. A broken graph (kept from
/// a file and reported by `refresh_patch_errors`) or one past the delay budget passes the
/// sound through.
#[allow(clippy::too_many_arguments)]
fn build_patcher(
    f: &crate::model::Fx,
    p: &Project,
    live: &HashMap<Id, FxKind>,
    sr: f32,
    max_block: usize,
    factory: &dyn PluginFactory,
    live_instances: bool,
    errs: &mut HashMap<Id, String>,
    hosted: &mut HashMap<Id, usize>,
    side: &mut HashSet<Id>,
) -> crate::rt::patcher::PatcherRt {
    use crate::rt::patcher::{CableSpec, Dst, PatcherRt, Src};
    // a graph `problem` reports (a loop, an id another effect also has, ...) does not run
    let Some(g) = crate::patch::runnable(p, f) else {
        return PatcherRt::passthrough(sr, max_block);
    };
    // which modules run does not depend on latency; their processors come first, as a hosted
    // module's latency is only known once it exists
    let order = crate::patch::plan(g, |_| 0).order;
    let mut procs: HashMap<usize, Option<Box<dyn Processor>>> = HashMap::new();
    for &i in &order {
        let m = &g.modules[i].fx;
        procs.insert(i, make_proc(m, p, live, sr, max_block, factory, live_instances, errs, hosted, side));
    }
    // a module's latency parameters stay manual (`FxAt::latency_automatable`):
    // no reported class applies to them (their ids share the global id space)
    let no_builtin = HashMap::new();
    let plan = crate::patch::plan(g, |m| fx_latency(m, p, sr, hosted, &no_builtin));
    if plan.delay_total() > crate::patch::budget(sr) {
        errs.insert(
            f.id,
            format!(
                "this Patcher needs more than {} s of delay to line its branches up. It passes the sound through until a branch is shortened",
                crate::patch::PATCH_MAX_DELAY_S
            ),
        );
        return PatcherRt::passthrough(sr, max_block);
    }
    if errs.get(&f.id).is_some_and(|e| e.starts_with("this Patcher needs more than")) {
        errs.remove(&f.id);
    }
    let pos: HashMap<Id, usize> = plan.order.iter().enumerate().map(|(k, &i)| (g.modules[i].fx.id, k)).collect();
    let mods = plan
        .order
        .iter()
        .map(|&i| {
            let m = &g.modules[i].fx;
            let lat = fx_latency(m, p, sr, hosted, &no_builtin);
            let (params, _) = fx_send(m, p, factory);
            (FxSlot::new(m.id, m.kind, m.bypass, m.mix.clamp(0.0, 1.0), procs.remove(&i).flatten(), params, lat), lat)
        })
        .collect();
    let cables = g
        .cables
        .iter()
        .zip(&plan.delay)
        .filter_map(|(c, d)| {
            let delay = (*d)?;
            let from = match c.from {
                crate::model::PatchEnd::Instrument { id } => Src::Instrument(id),
                crate::model::PatchEnd::Module { id } => Src::Module(*pos.get(&id)?),
                _ => Src::Input,
            };
            let to = match c.to.module() {
                Some(id) => Dst::Module(*pos.get(&id)?),
                None => Dst::Output,
            };
            Some(CableSpec { id: c.id, from, to, ends: (c.from.module(), c.to.module()), gain: cable_level(c), delay })
        })
        .collect();
    PatcherRt::new(sr, max_block, mods, cables, plan.latency)
}

/// Every slot of `g` and every module running inside its Patchers.
pub(crate) fn for_each_slot(g: &mut crate::rt::Graph, mut f: impl FnMut(&mut FxSlot)) {
    visit_slots(g, |s, _| f(s));
}

// Keep processors inside bypassed Patchers alive without counting their latency.
fn visit_slots(g: &mut crate::rt::Graph, mut f: impl FnMut(&mut FxSlot, bool)) {
    for s in g.inserts.iter_mut().flat_map(|i| i.fx.iter_mut()) {
        if let Some(pt) = s.proc.as_mut().and_then(|p| p.as_patcher()) {
            let active = !s.bypass;
            pt.modules_mut().for_each(|m| f(m, active));
        }
        let active = !s.bypass;
        f(s, active);
    }
}

/// Per Patcher: every cable's level as the audio thread plays it.
fn patch_levels(p: &Project) -> HashMap<Id, Vec<(Id, f32)>> {
    p.chain_fx()
        .filter_map(|at| at.fx.patch.as_ref().map(|g| (at.fx.id, g.cables.iter().map(|c| (c.id, cable_level(c))).collect())))
        .collect()
}

/// A cable's level as the audio thread plays it: 0 when muted.
pub(crate) fn cable_level(c: &crate::model::Cable) -> f32 {
    if c.mute || !c.gain.is_finite() {
        0.0
    } else {
        c.gain.clamp(0.0, crate::model::PATCH_MAX_GAIN)
    }
}

/// `takes`: loaded audio by source id of every comp take and sampler channel.
/// What an audio clip plays and the rate it reads it at (`SourceStore::clip_play`).
type ClipAudioFn<'a> = dyn FnMut(&Clip) -> Option<(Arc<Audio>, f64)> + 'a;

/// Shortest fade at an exposed edge of an audio clip (Nota writes 4 ms at a split; FL Studio
/// declicks every audio clip edge): long enough that a cut through a waveform does not click,
/// short enough that a drum hit cut at its start keeps its attack.
pub const DECLICK_S: f32 = 0.004;

/// Gives every exposed edge of an audio clip at least a [`DECLICK_S`] fade, in the timeline
/// only (the project's fades are not changed). An edge is exposed when it cuts into the audio —
/// the clip starts more than 1 ms into the file or ends more than 1 ms before its end — and no clip carries
/// the audio on from there: the next clip on the track starting exactly at that edge, playing
/// the same source from the same origin at the same rate. So a split clip whose halves stay
/// side by side plays exactly as before the split, and a half moved away fades in and out.
fn declick_exposed_edges(p: &Project, clips: &mut [ClipRt], audition: &HashMap<Id, Id>) {
    let tempo = p.tempo_map();
    let joined = audio_joins(p, audition);
    for c in clips.iter_mut() {
        let a = match &c.src {
            ClipSrc::Audio(a) => a,
            ClipSrc::Comp(cp) => {
                let [s] = cp.segs.as_slice() else { continue };
                if !s.plays_original(c.offset, c.offset + c.end - c.start) {
                    continue;
                }
                &s.audio
            }
            _ => continue,
        };
        let (join_in, join_out) = joined.get(&c.id).copied().unwrap_or_default();
        let (expose_in, expose_out) = exposed_ends(&tempo, c.start, c.end, c.start - c.offset, c.rate, a);
        if expose_in && !join_in {
            c.fade_in = c.fade_in.max(DECLICK_S);
        }
        if expose_out && !join_out {
            c.fade_out = c.fade_out.max(DECLICK_S);
        }
    }
}

/// Whether a clip from beat `start` to `end` (source origin at beat `origin`, reading `rate`
/// source seconds per clip second of `a`) starts / ends inside its audio: more than 1 ms in
/// (a flattened comp keeps two guard frames past its clip; a trim that fine leaves nothing
/// audible to cut).
pub(crate) fn exposed_ends(tempo: &super::tempo::TempoMap, start: f64, end: f64, origin: f64, rate: f64, a: &Audio) -> (bool, bool) {
    let sr = f64::from(a.sr);
    let frame_at = |x: f64| tempo.seconds_between(origin, x) * rate * sr;
    let margin = 0.001 * sr;
    (frame_at(start) > margin, frame_at(end) < a.frames as f64 - margin)
}

/// Audio clip id → (another clip carries the audio into its start, another carries it on from
/// its end): the next clip on the track starts exactly at that edge, playing the same source
/// from the same origin, the same way (stretch, resample, pitch, reverse, warp, level and pan,
/// no pitch edits). Found by edge, so a clip overlapping the pair does not hide the join.
pub(crate) fn audio_joins(p: &Project, audition: &HashMap<Id, Id>) -> HashMap<Id, (bool, bool)> {
    const EPS: f64 = 1e-6;
    let continues = |a: &Clip, b: &Clip| {
        ((b.start - b.offset) - (a.start - a.offset)).abs() < EPS
            && a.stretch == b.stretch
            && a.resample == b.resample
            && a.pitch == b.pitch
            && a.rev == b.rev
            && a.norm == b.norm
            && a.polarity == b.polarity
            && a.swap_stereo == b.swap_stereo
            && a.gain == b.gain
            && a.pan == b.pan
            && a.warp == b.warp
            && a.tune.is_none()
            && b.tune.is_none()
    };
    // the playing audio clips of each (track, source), by start
    let mut groups: HashMap<(u32, Id, Id), Vec<&Clip>> = HashMap::new();
    for c in p.clips.iter().filter(|c| !c.muted) {
        let source = match c.kind {
            ClipKind::Audio => c.source,
            ClipKind::Comp => {
                let Some(cp) = p.comp(c.source) else { continue };
                if audition.contains_key(&cp.id) {
                    continue;
                }
                let [r] = cp.regions.as_slice() else { continue };
                let Some(t) = cp.take(r.take) else { continue };
                if r.from > c.offset
                    || r.to + EPS < c.offset + c.len
                    || r.xfade.unwrap_or(cp.xfade) != 0.0
                    || t.start != 0.0
                    || t.offset != 0.0
                    || t.len + EPS < c.offset + c.len
                {
                    continue;
                }
                t.source
            }
            _ => continue,
        };
        let Some(track) = p.tracks.get(c.track as usize) else { continue };
        groups.entry((c.track, source, c.insert.unwrap_or(track.insert))).or_default().push(c);
    }
    let mut out: HashMap<Id, (bool, bool)> = HashMap::new();
    for g in groups.values_mut() {
        g.sort_by(|a, b| a.start.total_cmp(&b.start));
        for a in g.iter() {
            let end = a.start + a.len;
            // the clips starting at `a`'s end (a binary search to the first at or after it)
            let first = g.partition_point(|b| b.start < end - EPS);
            for b in g[first..].iter().take_while(|b| b.start < end + EPS) {
                if b.id != a.id && continues(a, b) {
                    out.entry(a.id).or_default().1 = true;
                    out.entry(b.id).or_default().0 = true;
                }
            }
        }
    }
    out
}

/// Marks the audio clips of `tl` whose audio differs from what the previous live timeline
/// played (`sent`: clip id → audio, rate and the source it was made from, updated here): the
/// audio thread crossfades from the old to the new (`ClipRt::swap`), so a finished stretch or
/// warp render replaces the audio without a click. A changed polarity or stereo swap is such a
/// difference too: flipped at a block edge it would step by up to twice the signal. A clip whose source changed (Apply Vocal
/// Rider keeps the id but plays a new source) is not crossfaded: the old audio is other
/// material, and read at the clip's new mapping it would play the wrong moment of it.
pub(crate) fn mark_swaps(tl: &mut Timeline, p: &Project, sent: &mut HashMap<Id, SentClipAudio>) {
    let source_of: HashMap<Id, Id> = p.clips.iter().map(|c| (c.id, c.source)).collect();
    let mut now = HashMap::with_capacity(sent.len());
    for c in tl.clips.iter_mut() {
        let ClipSrc::Audio(a) = &c.src else { continue };
        let Some(&source) = source_of.get(&c.id) else { continue };
        if let Some((old, rate, was, invert, flip)) = sent.get(&c.id) {
            if *was == source && (!Arc::ptr_eq(old, a) || *rate != c.rate || *invert != c.invert || *flip != c.flip) {
                c.swap = Some(crate::rt::ClipSwap { audio: old.clone(), rate: *rate, invert: *invert, flip: *flip, done: 0 });
            }
        }
        now.insert(c.id, (a.clone(), c.rate, source, c.invert, c.flip));
    }
    *sent = now;
}

/// What the live timeline played for an audio clip: its audio, read rate and source id.
pub(crate) type SentClipAudio = (Arc<Audio>, f64, Id, bool, bool);

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_timeline(
    p: &Project,
    cc_maps: &[super::midi_cc::SlotMap],
    selected: Option<Id>,
    audio: &mut ClipAudioFn<'_>,
    takes: &HashMap<Id, Arc<Audio>>,
    audition: &HashMap<Id, Id>,
    keys: &HashMap<String, Arc<crate::keys::KeysBank>>,
    overrides: &HashSet<Id>,
    stretched: &SmpStretches,
    factory: &dyn PluginFactory,
) -> Timeline {
    // comps are resolved once each, shared by every clip that plays them; their xfade
    // seconds convert to comp beats through the map (anchored at the comp's own beat 0)
    let comps: HashMap<Id, Arc<crate::comp::CompRt>> =
        p.comps.iter().map(|cp| (cp.id, Arc::new(crate::comp::build(cp, &p.tempo_map(), audition.get(&cp.id).copied(), takes)))).collect();
    let (chans, pats) = build_patterns(p, takes, keys, stretched);
    // automation envelopes whose target still exists and that no manual tweak overrode
    // (clips referencing a skipped one drop out below: their `auto_idx` entry is missing)
    let mut autos = vec![];
    let mut auto_idx = HashMap::new();
    for a in &p.automations {
        if overrides.contains(&a.id) {
            continue;
        }
        if let Some(target) = resolve_target_with(p, &a.target, factory) {
            auto_idx.insert(a.id, autos.len());
            autos.push(AutoRt { target, env: a.clone() });
        }
    }
    let mut clips = vec![];
    for c in p.clips.iter().filter(|c| !c.muted) {
        if c.track as usize >= p.tracks.len() {
            continue;
        }
        let mut rate = 1.0;
        let src = match c.kind {
            ClipKind::Pat => match p.patterns.iter().position(|x| x.id == c.source) {
                Some(i) => ClipSrc::Pat(i),
                None => continue,
            },
            ClipKind::Auto => match auto_idx.get(&c.source) {
                Some(&i) => ClipSrc::Auto(i),
                None => continue,
            },
            ClipKind::Audio => match audio(c) {
                Some((a, r)) => {
                    rate = r;
                    ClipSrc::Audio(a)
                }
                None => continue,
            },
            ClipKind::Comp => match comps.get(&c.source) {
                Some(cp) => ClipSrc::Comp(cp.clone()),
                None => continue,
            },
        };
        clips.push(ClipRt {
            id: c.id,
            track: c.track as usize,
            start: c.start,
            end: c.start + c.len,
            offset: c.offset,
            rate,
            gain: c.gain,
            pan: c.pan,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            insert: if matches!(c.kind, ClipKind::Audio | ClipKind::Comp) {
                c.insert.and_then(|id| p.inserts.iter().position(|m| m.id == id))
            } else {
                None
            },
            src,
            gain0: c.gain,
            pan0: c.pan,
            invert: c.kind == ClipKind::Audio && c.polarity,
            flip: c.kind == ClipKind::Audio && c.swap_stereo,
            swap: None,
        });
    }
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    declick_exposed_edges(p, &mut clips, audition);
    // clip targets point at the sorted list (a muted clip is not in it: its automation rests)
    for a in autos.iter_mut() {
        if let TargetRt::ClipGain(k) | TargetRt::ClipPan(k) = &mut a.target {
            let id = *k as Id;
            *k = clips.iter().position(|c| c.id == id && matches!(c.src, ClipSrc::Audio(_))).unwrap_or(usize::MAX);
        }
    }
    // the clips of each automated target, by start (automations of the same target share one)
    let mut drives: Vec<Drive> = vec![];
    for (ci, c) in clips.iter().enumerate() {
        let ClipSrc::Auto(ai) = c.src else { continue };
        let target = autos[ai].target;
        match drives.iter_mut().find(|d| d.target == target) {
            Some(d) => d.clips.push(ci),
            None => drives.push(Drive { target, clips: vec![ci] }),
        }
    }
    // Keep an unresolved binding in the timeline so its pickup survives a target
    // disappearing temporarily (e.g. deleting a clip and undoing the deletion).
    let ccs = cc_maps
        .iter()
        .filter(|s| s.map.enabled && s.map.cc < 128)
        .map(|s| {
            let m = &s.map;
            let clip_index = |id| clips.iter().position(|c| c.id == id && matches!(c.src, ClipSrc::Audio(_)));
            // a global map's selected-channel target resolves against the selection of the
            // moment; the caller decided which maps are active (project over global)
            let target = match &m.target {
                AutoTarget::ClipGain { id } => clip_index(*id).map(TargetRt::ClipGain),
                AutoTarget::ClipPan { id } => clip_index(*id).map(TargetRt::ClipPan),
                t => super::midi_cc::resolve_scope_target(p, t, selected).and_then(|t| resolve_target_with(p, &t, factory)),
            };
            let drive = target.and_then(|t| drives.iter().position(|d| d.target == t));
            let tag = super::midi_cc::tag_of(m, selected, s.global);
            CcMapRt { binding: m.clone(), target, drive, tag, slot: s.slot, fresh: s.fresh }
        })
        .collect();
    Timeline {
        unfed: unfed_inserts(p),
        bpm: p.bpm,
        tempo: super::tempo::TempoMap::compile(&p.tempo_points, p.bpm),
        sig: p.sig_map(),
        clips,
        pats,
        chans,
        autos,
        drives,
        ccs,
        loop_range: p.loop_range.map(|l| (l.a, l.b)),
        song_end: p.song_end(),
    }
}

/// By insert index: whether nothing in the project can put sound into the insert — every
/// clip that plays through it is muted and every channel that could play into it is frozen
/// (*Consolidate track*). Conservative: any doubt (a send into it, an armed track, a channel
/// whose live notes could go anywhere) counts as fed. Such an insert parks even effects of
/// unknown tail once it has gone quiet (see `rt::UNFED_HOLD_S`), so a frozen track's hosted
/// effects stop costing CPU.
pub(crate) fn unfed_inserts(p: &Project) -> Vec<bool> {
    // only a freeze makes an insert unfed on purpose: without frozen channels nothing is parked,
    // and the common edit pays nothing for this pass
    if !p.channels.iter().any(|c| c.frozen) {
        return vec![false; p.inserts.len()];
    }
    let idx = |id: Id| p.inserts.iter().position(|m| m.id == id);
    // pattern id -> the channels its notes play (one pass over the notes, not one per clip)
    let mut chans_of: HashMap<Id, Vec<Id>> = HashMap::new();
    for pt in &p.patterns {
        let mut v: Vec<Id> = pt.notes.iter().map(|n| n.ch).collect();
        let inputs: HashSet<_> = v.iter().copied().collect();
        v.extend(p.channels.iter().filter(|c| c.func.layer.is_some_and(|z| inputs.contains(&z.input))).map(|c| c.id));
        v.sort_unstable();
        v.dedup();
        chans_of.insert(pt.id, v);
    }
    let channel = |id: Id| p.channels.iter().find(|c| c.id == id);
    let mut fed = vec![false; p.inserts.len()];
    let mut feed = |i: Option<usize>| {
        if let Some(i) = i {
            fed[i] = true;
        }
    };
    feed(Some(0));
    for m in &p.inserts {
        for s in &m.sends {
            feed(idx(s.to));
        }
    }
    for t in p.tracks.iter().filter(|t| t.arm) {
        feed(idx(t.insert));
    }
    // a sidechain is an input too: an effect listening to another insert (a hosted plugin may play
    // its side input with nothing on its main one) must not be parked while that key can sound
    for (i, m) in p.inserts.iter().enumerate() {
        if m.fx.iter().any(|f| f.key.is_some() && !f.bypass) {
            feed(Some(i));
        }
    }
    let track_ins = |track: u32| p.tracks.get(track as usize).and_then(|t| idx(t.insert));
    // the tracks each channel's pattern clips sit on (any clip, muted or not: live notes go there)
    let mut homes: HashMap<Id, Vec<u32>> = HashMap::new();
    for x in p.clips.iter().filter(|x| x.kind != ClipKind::Auto) {
        let Some(chs) = (x.kind == ClipKind::Pat).then(|| chans_of.get(&x.source)).flatten() else {
            if !x.muted {
                feed(idx(p.clip_insert(x)));
            }
            continue;
        };
        for &ch in chs {
            homes.entry(ch).or_default().push(x.track);
            let Some(c) = channel(ch).filter(|c| !c.frozen) else { continue };
            if !x.muted {
                feed(match c.insert.and_then(idx) {
                    Some(i) => Some(i),
                    None => track_ins(x.track),
                });
            }
        }
    }
    // a channel that is not frozen can be played live or auditioned: into its own insert, else
    // the tracks its patterns are on; one in no pattern goes wherever the keyboard points
    for c in p.channels.iter().filter(|c| !c.frozen) {
        if let Some(i) = c.insert.and_then(idx) {
            feed(Some(i));
            continue;
        }
        let Some(tracks) = homes.get(&c.id) else {
            return vec![false; p.inserts.len()];
        };
        for &t in tracks {
            feed(track_ins(t));
        }
    }
    fed.iter().map(|f| !f).collect()
}

/// Turns an automation target into graph indices; `None` if it no longer exists.
pub(super) fn resolve_target(p: &Project, t: &AutoTarget) -> Option<TargetRt> {
    resolve_target_with(p, t, &crate::engine::NoPlugins)
}

pub(super) fn resolve_target_with(p: &Project, t: &AutoTarget, factory: &dyn PluginFactory) -> Option<TargetRt> {
    Some(match t {
        AutoTarget::Fx { fx_id, param } => {
            let at = p.locate_fx(*fx_id)?;
            let f = at.fx;
            // only a slot effect's look-ahead re-plans the compensation: driven inside a Patcher,
            // or by a file that automates one the ops refuse, it would shift against the rest of
            // the mix, so it stays at the project's value
            if crate::catalog::sets_latency(f.kind, param) && !at.latency_automatable(param) {
                return None;
            }
            if f.kind == FxKind::Community {
                let ids = f.community.as_ref().and_then(|c| factory.community_param_ids(c))?;
                let idx = ids.iter().position(|id| id == param)?;
                return Some(TargetRt::Param { fx: *fx_id, idx, min: 0.0, max: 1.0, log: false });
            }
            if let Some(rest) = param.strip_prefix("band:") {
                let mut it = rest.split(':');
                let band: usize = it.next()?.parse().ok()?;
                let field = match it.next()? {
                    "f" => 0,
                    "g" => 1,
                    "q" => 2,
                    _ => return None,
                };
                if band >= MAX_BANDS {
                    return None;
                }
                TargetRt::Band { fx: *fx_id, band, field }
            } else {
                // a latency-affecting parameter (a look-ahead, a quality switch) may be
                // automated: when a sweep crosses a quantized class step
                // (`catalog::latency_class`), the audio thread reports it and the engine
                // re-plans the compensation, exactly as for a hosted plugin's latency report
                let defs = crate::catalog::params(f.kind);
                let idx = defs.iter().position(|d| d.id == param)?;
                let d = &defs[idx];
                TargetRt::Param { fx: *fx_id, idx, min: d.min as f32, max: d.max as f32, log: d.log }
            }
        }
        AutoTarget::Mix { fx_id } => {
            p.locate_fx(*fx_id)?;
            TargetRt::Mix { fx: *fx_id }
        }
        AutoTarget::InsertVol { id } => TargetRt::InsVol(p.inserts.iter().position(|m| m.id == *id)?),
        AutoTarget::InsertPan { id } => TargetRt::InsPan(p.inserts.iter().position(|m| m.id == *id)?),
        AutoTarget::InsertEq { id, param } => {
            TargetRt::InsEq(p.inserts.iter().position(|m| m.id == *id)?, crate::model::StripEq::param_index(param)?)
        }
        AutoTarget::InsertWidth { id } => TargetRt::InsWidth(p.inserts.iter().position(|m| m.id == *id)?),
        AutoTarget::TrackVol { id } => TargetRt::TrackVol(p.tracks.iter().position(|x| x.id == *id)?),
        AutoTarget::ChanVol { id } => TargetRt::ChanVol(p.channels.iter().position(|c| c.id == *id)?),
        AutoTarget::ChanPan { id } => TargetRt::ChanPan(p.channels.iter().position(|c| c.id == *id)?),
        AutoTarget::Synth { chan_id, param } => {
            let c = p.channels.iter().find(|c| c.id == *chan_id)?;
            // a Hybrid's parameters are the synth's; the sample layer's are the Hybrid's alone
            let idx = crate::poly::params::index_of(param)?;
            match c.src {
                ChannelSrc::Synth { .. } if !crate::poly::params::is_layer(idx) => {}
                ChannelSrc::Hybrid { .. } => {}
                _ => return None,
            }
            let d = &crate::poly::params::PARAMS[idx];
            TargetRt::Synth { chan: *chan_id, idx, min: d.min as f32, max: d.max as f32, log: d.log, choice: d.options.is_some() }
        }
        AutoTarget::Keys { chan_id, param } => {
            let i = p.channels.iter().position(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Keys { .. }))?;
            match param.as_str() {
                "release" => TargetRt::KeysRelease(i),
                "dynamics" => TargetRt::KeysDynamics(i),
                "attack" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Attack),
                "tone" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Tone),
                "width" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Width),
                "tune" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Tune),
                "noise" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Noise),
                "space" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Space),
                "body" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Body),
                "ensemble" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Ensemble),
                "vibrato" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::Vibrato),
                "vibratoRate" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::VibratoRate),
                "vibratoDelay" => TargetRt::KeysKnob(i, crate::rt::KeysKnob::VibratoDelay),
                _ => return None,
            }
        }
        AutoTarget::MusicBox { chan_id, param } => {
            let i = p.channels.iter().position(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::MusicBox { .. }))?;
            match param.as_str() {
                "ring" => TargetRt::MbRing(i),
                "brightness" => TargetRt::MbBrightness(i),
                "body" => TargetRt::MbBody(i),
                "mechanical" => TargetRt::MbMechanical(i),
                "spread" => TargetRt::MbSpread(i),
                "release" => TargetRt::MbRelease(i),
                _ => return None,
            }
        }
        AutoTarget::Piano { chan_id, param } => {
            p.channels.iter().find(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Piano { .. }))?;
            let idx = crate::piano::params::index_of(param).filter(|i| crate::piano::params::KNOBS[*i].live)?;
            TargetRt::Piano { chan: *chan_id, idx }
        }
        AutoTarget::Choir { chan_id, param } => {
            p.channels.iter().find(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Choir { .. }))?;
            let idx = crate::choir::params::index_of(param).filter(|i| crate::choir::params::KNOBS[*i].live)?;
            TargetRt::Choir { chan: *chan_id, idx }
        }
        AutoTarget::Guitar { chan_id, param } => {
            p.channels.iter().find(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Guitar { .. }))?;
            let idx = crate::guitar::params::index_of(param).filter(|i| crate::guitar::params::KNOBS[*i].live)?;
            TargetRt::Guitar { chan: *chan_id, idx }
        }
        AutoTarget::Flute { chan_id, param } => {
            p.channels.iter().find(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Flute { .. }))?;
            let idx = crate::flute::params::index_of(param).filter(|i| crate::flute::params::KNOBS[*i].live)?;
            TargetRt::Flute { chan: *chan_id, idx }
        }
        AutoTarget::Resonator { chan_id, param } => {
            let i = p.channels.iter().position(|c| c.id == *chan_id && matches!(c.src, ChannelSrc::Resonator { .. }))?;
            use crate::rt::ResKnob;
            let k = match param.as_str() {
                "exciter" => ResKnob::Exciter,
                "hardness" => ResKnob::Hardness,
                "grit" => ResKnob::Grit,
                "sustain" => ResKnob::Sustain,
                "material" => ResKnob::Material,
                "structure" => ResKnob::Structure,
                "position" => ResKnob::Position,
                "brightness" => ResKnob::Brightness,
                "decay" => ResKnob::Decay,
                "dynamics" => ResKnob::Dynamics,
                "motion" => ResKnob::Motion,
                "motionTarget" => ResKnob::MotionTarget,
                "life" => ResKnob::Life,
                "ensemble" => ResKnob::Ensemble,
                "space" => ResKnob::Space,
                _ => return None,
            };
            TargetRt::ResKnob(i, k)
        }
        AutoTarget::Plugin { fx_id, param_id } => {
            p.locate_fx(*fx_id).filter(|at| at.fx.kind == FxKind::Plugin)?;
            TargetRt::PluginParam { fx: *fx_id, param_id: *param_id }
        }
        AutoTarget::PluginInst { chan_id, param_id } => {
            p.channel(*chan_id)?.plugin()?;
            TargetRt::PluginInstParam { chan: *chan_id, param_id: *param_id }
        }
        // the clip id for now: `build_timeline` turns it into the clip's index once sorted
        AutoTarget::ClipGain { id } => TargetRt::ClipGain(p.clips.iter().find(|c| c.id == *id && c.kind == ClipKind::Audio)?.id as usize),
        AutoTarget::ClipPan { id } => TargetRt::ClipPan(p.clips.iter().find(|c| c.id == *id && c.kind == ClipKind::Audio)?.id as usize),
        // the selected-channel targets are global-scope only: the timeline resolves them
        // to a channel's own target first (see `midi_cc::resolve_scope_target`)
        AutoTarget::SelChanVol | AutoTarget::SelChanPan => return None,
    })
}

#[cfg(test)]
mod override_timeline_tests {
    use super::*;

    /// A tweak-overridden automation drops out of the timeline: no envelope, no drives,
    /// and clips that referenced it have nothing to play.
    #[test]
    fn an_overridden_automation_leaves_the_timeline() {
        let mut p = Project::empty();
        let track = p.tracks[0].id;
        let aid: Id = 501;
        p.automations.push(crate::model::Automation {
            id: aid,
            name: "a".into(),
            color: "#e0a44a".into(),
            target: AutoTarget::TrackVol { id: track },
            points: vec![crate::model::AutoPoint::at(0.0, 1.0), crate::model::AutoPoint::at(4.0, 0.0)],
        });
        p.clips.push(crate::model::Clip {
            id: 502,
            track: 0,
            start: 0.0,
            len: 8.0,
            offset: 0.0,
            kind: ClipKind::Auto,
            source: aid,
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
            root: 60,
            warp: Vec::new(),
            polarity: false,
            swap_stereo: false,
            group: None,
        });
        let none: HashSet<Id> = Default::default();
        let tl = build_timeline(
            &p,
            &super::midi_cc::plain_slots(&p.cc_maps),
            None,
            &mut |_| None,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &none,
            &HashMap::new(),
            &crate::engine::NoPlugins,
        );
        assert_eq!(tl.autos.len(), 1, "without an override the envelope drives");
        assert_eq!(tl.drives.len(), 1);
        let one: HashSet<Id> = [aid].into();
        let tl = build_timeline(
            &p,
            &super::midi_cc::plain_slots(&p.cc_maps),
            None,
            &mut |_| None,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &one,
            &HashMap::new(),
            &crate::engine::NoPlugins,
        );
        assert!(tl.autos.is_empty() && tl.drives.is_empty() && tl.clips.is_empty(), "the override drops envelope, clip and drive");
    }

    /// An overridden automation drives nothing while it lasts (`latency_driven` prunes the
    /// reported class): the timeline drops the lane and the manual value stands, so the
    /// compensation must answer the project's values, not the automated class.
    #[test]
    fn an_overridden_automation_keeps_no_latency_class() {
        let mut p = Project::empty();
        let ins = p.tracks[0].insert;
        let mut fx = crate::catalog::new_fx(7000, crate::model::FxKind::Limit, p.bpm);
        fx.params.insert("look".into(), 5.0);
        p.inserts.iter_mut().find(|m| m.id == ins).unwrap().fx.push(fx);
        let aid: Id = 501;
        p.automations.push(crate::model::Automation {
            id: aid,
            name: "look".into(),
            color: "#e0a44a".into(),
            target: AutoTarget::Fx { fx_id: 7000, param: "look".into() },
            points: vec![crate::model::AutoPoint::at(0.0, 1.0), crate::model::AutoPoint::at(4.0, 1.0)],
        });
        p.clips.push(crate::model::Clip {
            id: 502,
            track: 0,
            start: 0.0,
            len: 8.0,
            offset: 0.0,
            kind: ClipKind::Auto,
            source: aid,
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
            root: 60,
            warp: Vec::new(),
            polarity: false,
            swap_stereo: false,
            group: None,
        });
        let none: HashSet<Id> = Default::default();
        let driven = latency_driven(&p, &[], &none);
        assert!(driven.contains(&7000), "a live automation clip of a latency parameter drives it");
        let one: HashSet<Id> = [aid].into();
        let driven = latency_driven(&p, &[], &one);
        assert!(!driven.contains(&7000), "an overridden automation must not keep the reported class");
        // a MIDI CC binding onto the same parameter still drives it: the override named one
        // automation record, and the class answers to the binding until it is disabled
        p.automations.clear();
        p.cc_maps.push(crate::model::MidiMap {
            id: 503,
            cc: 7,
            channel: None,
            control: crate::model::CcControl::default(),
            target: AutoTarget::Fx { fx_id: 7000, param: "look".into() },
            min: 0.0,
            max: 1.0,
            enabled: true,
            curve: Default::default(),
            time_ms: 0,
        });
        let driven = latency_driven(&p, &[], &one);
        assert!(driven.contains(&7000), "an enabled CC binding keeps the parameter latency-driven");
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    fn clip(id: Id, source: Id) -> crate::model::Clip {
        serde_json::from_value(serde_json::json!({
            "id": id, "track": 0, "start": 0.0, "len": 4.0, "offset": 0, "kind": "audio", "ref": source,
            "muted": false, "gain": 0
        }))
        .unwrap()
    }

    fn timeline(p: &Project, audio: &Arc<Audio>) -> Timeline {
        let none: HashSet<Id> = Default::default();
        build_timeline(
            p,
            &super::midi_cc::plain_slots(&p.cc_maps),
            None,
            &mut |_| Some((audio.clone(), 1.0)),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &none,
            &HashMap::new(),
            &crate::engine::NoPlugins,
        )
    }

    fn audio(v: f32) -> Arc<Audio> {
        Arc::new(Audio::from_stereo(vec![v; 9600], 48000, 2))
    }

    #[test]
    fn a_clip_crossfades_new_audio_of_its_source_but_not_a_new_source() {
        let mut p = Project::empty();
        p.clips.push(clip(7, 1));
        let mut sent = HashMap::new();
        let (a, b, other) = (audio(0.1), audio(0.2), audio(0.3));
        let mut tl = timeline(&p, &a);
        mark_swaps(&mut tl, &p, &mut sent);
        assert!(tl.clips[0].swap.is_none(), "nothing played before");
        // a finished render of the same source: crossfade from what played
        let mut tl = timeline(&p, &b);
        mark_swaps(&mut tl, &p, &mut sent);
        assert!(tl.clips[0].swap.as_ref().is_some_and(|s| Arc::ptr_eq(&s.audio, &a)));
        // the same clip id now plays another source (Apply Vocal Leveler): no crossfade from
        // the old material read at the new mapping
        p.clips[0].source = 2;
        let mut tl = timeline(&p, &other);
        mark_swaps(&mut tl, &p, &mut sent);
        assert!(tl.clips[0].swap.is_none());
    }

    #[test]
    fn a_changed_polarity_or_stereo_swap_crossfades_from_the_old_setting() {
        let mut p = Project::empty();
        p.clips.push(clip(7, 1));
        let mut sent = HashMap::new();
        let a = audio(0.1);
        mark_swaps(&mut timeline(&p, &a), &p, &mut sent);
        // the same audio, the polarity inverted while it plays: the old setting fades out under the new
        p.clips[0].polarity = true;
        let mut tl = timeline(&p, &a);
        mark_swaps(&mut tl, &p, &mut sent);
        assert!(tl.clips[0].invert);
        let s = tl.clips[0].swap.as_ref().expect("a crossfade from the plain polarity");
        assert!(Arc::ptr_eq(&s.audio, &a) && !s.invert && !s.flip);
        // then the stereo swap: it fades from the inverted, unswapped sound
        p.clips[0].swap_stereo = true;
        let mut tl = timeline(&p, &a);
        mark_swaps(&mut tl, &p, &mut sent);
        let s = tl.clips[0].swap.as_ref().expect("a crossfade from the unswapped sides");
        assert!(s.invert && !s.flip && tl.clips[0].flip);
        // nothing changed: nothing to fade
        let mut tl = timeline(&p, &a);
        mark_swaps(&mut tl, &p, &mut sent);
        assert!(tl.clips[0].swap.is_none());
    }

    #[test]
    fn a_timeline_arriving_mid_crossfade_keeps_the_fade_running() {
        let mut p = Project::empty();
        p.clips.push(clip(7, 1));
        let mut sent = HashMap::new();
        let (a, b, c) = (audio(0.1), audio(0.2), audio(0.3));
        mark_swaps(&mut timeline(&p, &a), &p, &mut sent);
        let mut fading = timeline(&p, &b);
        mark_swaps(&mut fading, &p, &mut sent);
        fading.clips[0].swap.as_mut().unwrap().done = 480;
        // an unrelated edit rebuilds the timeline 10 ms into the fade: same audio, no swap
        let mut next = timeline(&p, &b);
        mark_swaps(&mut next, &p, &mut sent);
        assert!(next.clips[0].swap.is_none());
        crate::rt::carry_swaps(&mut next, &mut fading, 1440);
        let s = next.clips[0].swap.as_ref().expect("the fade carries over");
        assert!(Arc::ptr_eq(&s.audio, &a) && s.done == 480);
        assert!(fading.clips[0].swap.is_none(), "moved, not cloned");
        // a finished fade, or one under other audio, is not carried
        let mut later = timeline(&p, &b);
        next.clips[0].swap.as_mut().unwrap().done = 1440;
        crate::rt::carry_swaps(&mut later, &mut next, 1440);
        assert!(later.clips[0].swap.is_none());
        next.clips[0].swap.as_mut().unwrap().done = 0;
        let mut other = timeline(&p, &c);
        crate::rt::carry_swaps(&mut other, &mut next, 1440);
        assert!(other.clips[0].swap.is_none());
    }
}

#[cfg(test)]
mod resonator_route_tests {
    use super::*;
    use crate::resonator::{FxRoute, AUDITION};
    use crate::synth::Dest;

    fn resonator(id: Id) -> Channel {
        Channel { insert: None, ..Channel::new(id, "R", "#4ea8c9", ChannelSrc::Resonator { resonator: Default::default() }) }
    }

    fn pattern(id: Id, notes: Vec<crate::model::Note>) -> crate::model::Pattern {
        crate::model::Pattern {
            id,
            name: "P".into(),
            color: "#4ea8c9".into(),
            len: 4.0,
            min_len: 4.0,
            bar: 4.0,
            notes,
            swing: 0.0,
            channel_loops: Default::default(),
            channel_loop_modes: Default::default(),
            channel_rates: Default::default(),
        }
    }

    fn pat_clip(id: Id, track: u32, source: Id) -> crate::model::Clip {
        serde_json::from_value(serde_json::json!({
            "id": id, "track": track, "start": 0.0, "len": 4.0, "offset": 0, "kind": "pat", "ref": source,
            "muted": false, "gain": 0
        }))
        .unwrap()
    }

    /// Unrouted Resonators get one audition effect each, however many pattern homes the project
    /// has: memory follows the channels, not channels × inserts.
    #[test]
    fn audition_effects_stay_one_per_unrouted_channel() {
        let mut p = Project::routed();
        let tracks = p.tracks.len().min(32);
        for i in 0..16 {
            p.channels.push(resonator(9000 + i));
        }
        let drum = p.channels[0].id;
        for t in 0..tracks {
            p.patterns.push(pattern(500 + t as Id, vec![crate::model::Note::new(drum, 0.0, 1.0, Some(60))]));
            p.clips.push(pat_clip(600 + t as Id, t as u32, 500 + t as Id));
        }
        let routes = resonator_routes(&p);
        assert_eq!(routes.len(), 16, "one audition route per unrouted Resonator");
        assert!(routes.iter().all(|r| r.dest == Dest::Insert(AUDITION)));

        // a pattern with its notes on a playlist track adds that track's route only
        p.patterns.iter_mut().find(|pt| pt.id == 500).unwrap().notes.push(crate::model::Note::new(9000, 0.0, 1.0, Some(60)));
        let routes = resonator_routes(&p);
        assert_eq!(routes.len(), 17);
        assert!(routes.contains(&FxRoute { instrument: None, chan: 9000, dest: Dest::Track(0), bus_id: p.tracks[0].id }));
    }

    /// A bus that only moved to another index keeps its running effect (its Space tail).
    #[test]
    fn a_moved_bus_keeps_its_effect() {
        let old = [
            FxRoute { instrument: None, chan: 1, dest: Dest::Insert(5), bus_id: 77 },
            FxRoute { instrument: None, chan: 1, dest: Dest::Track(2), bus_id: 12 },
        ];
        let new = [
            FxRoute { instrument: None, chan: 1, dest: Dest::Insert(4), bus_id: 77 },
            FxRoute { instrument: None, chan: 1, dest: Dest::Track(1), bus_id: 12 },
        ];
        let fx = make_resonator_fx(&new, &old, 48_000.0, 512);
        assert!(fx.iter().all(|s| s.effect.is_none()), "moved buses reuse the running effects");
        // the same index on another bus is a different effect
        let other = [FxRoute { instrument: None, chan: 1, dest: Dest::Insert(5), bus_id: 78 }];
        assert!(make_resonator_fx(&other, &old, 48_000.0, 512)[0].effect.is_some());
    }
}

#[cfg(test)]
mod unfed_tests {
    use super::*;

    #[test]
    fn an_insert_listening_to_a_sidechain_is_fed() {
        let mut p = Project::routed();
        p.clips.clear();
        for m in &mut p.inserts {
            m.sends.clear();
        }
        // every channel frozen (a consolidated song): nothing feeds the last insert
        for c in &mut p.channels {
            c.frozen = true;
        }
        let k = p.inserts.len() - 1;
        assert!(unfed_inserts(&p)[k], "nothing feeds the last insert");
        let key = p.inserts[1].id;
        let mut fx = crate::catalog::new_fx(p.alloc_id(), FxKind::Comp, 120.0);
        fx.key = Some(key);
        p.inserts[k].fx.push(fx.clone());
        assert!(!unfed_inserts(&p)[k], "its sidechain can wake it");
        p.inserts[k].fx[0].bypass = true;
        assert!(unfed_inserts(&p)[k], "a bypassed effect hears no key");
        // without a frozen channel nothing is unfed (no freeze, nothing to park)
        p.channels.iter_mut().for_each(|c| c.frozen = false);
        p.inserts[k].fx.clear();
        assert!(unfed_inserts(&p).iter().all(|u| !u));
    }
}
