//! MCU control surfaces (Mackie Control Universal): a device in Mackie mode drives the
//! mixer and the transport like a mixing desk, and the app writes its faders and LEDs back
//! (PR #738). One engine owns the claimed in/out port pair:
//!
//! * **Hardware → project.** Fader moves land as `putInsert` patches through an engine
//!   gesture — one undo step per hardware gesture, with FL pickup when the hardware fader
//!   sits far from the UI value (the first gesture is relative to where it was grabbed).
//!   Mute/solo/rec-arm/select are ordinary op batches. The transport buttons ask the app's
//!   shared handler (the same decisions the toolbar makes: input lifecycle, preview
//!   handover, take-write reporting). The bank pages the Mixer's visible insert order
//!   (`project.inserts`, master first); the master insert rides fader 9.
//! * **Project → hardware.** Every state event snapshots what the bank shows; a ~30 Hz
//!   thread diffs it against what the device was last told and sends only the changes
//!   (faders as pitch bends, buttons as note-on LEDs). Undo/redo, automation and UI drags
//!   re-sync the hardware through the same diff. Sends never happen on the audio thread —
//!   they go through `MidiOutManager::surface_sink`, and only when the surface port is open.
//! * **Absence is silent.** Device missing, port gone, disabled: the engine is inert, no
//!   error storms; on return it re-sends the whole state.
//!
//! The protocol itself lives in `crates/mcu` (`wave-mcu`), the port plumbing in
//! `wave-midi-out` (`set_surface_port` / `surface_sink`). The claimed input port never
//! reaches MIDI learn or the transport profiles: `SurfaceEngine::claims` filters it out and
//! the keyboard/transport manager must not open it (two openers on one port break WinMM).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use wave_engine::{Engine, Id, Insert, Op, StateDto, Track, VOL_UNITY};
use wave_mcu::{
    connection_response, fader_position, host_connection_reply_for, led, position_to_raw, raw_to_position, Button, Decoder, Event, Led,
    MASTER_STRIP, RAW_UNITY, STRIPS,
};
use wave_midi_in::{Backend, Connection, MidiDevice, RawSink};
use wave_midi_out::MidiOutManager;

/// UI notifications from the surface engine (`"mcu-select"`): the app hands Tauri's emit
/// in, tests record.
type Emit = Box<dyn Fn(&str, serde_json::Value) + Send + Sync>;

/// What the surface's transport buttons ASK the app for. Buttons carry intent, not
/// decisions: the toggles are resolved against the transport AS IT IS when the action
/// runs (the app applies them in button order — see [`SurfaceTransport::resolve`]),
/// because two presses drained in one batch must each toggle even though none of the
/// actions has run yet. The app answers through [`SurfaceEngine::set_transport_hook`] —
/// the same shared transport decisions the toolbar's commands make (a playing pattern
/// loop hands over, the mic follows record/monitor, a take that could not be written is
/// reported), never a bare engine flag flip.
pub enum SurfaceTransport {
    /// The desk's Play button: play the song from `from` beats, or stop it when it plays.
    PlayToggle(f64),
    Stop,
    /// The desk's Record button: arm, or disarm when armed.
    RecordToggle,
}

/// The concrete transport action a request resolves to.
pub enum ResolvedTransport {
    Play(f64),
    Stop,
    Record(bool),
}

impl SurfaceTransport {
    /// Resolves this request against the transport as it is NOW (the app's worker
    /// resolves each action right before applying it, in button order).
    pub fn resolve(self, e: &Engine) -> ResolvedTransport {
        match self {
            SurfaceTransport::PlayToggle(from) => {
                if e.transport().playing {
                    ResolvedTransport::Stop
                } else {
                    ResolvedTransport::Play(from)
                }
            }
            SurfaceTransport::Stop => ResolvedTransport::Stop,
            SurfaceTransport::RecordToggle => ResolvedTransport::Record(!e.transport().rec),
        }
    }
}

/// The app-side transport handler (installed once at startup; tests install the
/// engine-level equivalent).
pub type TransportHook = Arc<dyn Fn(SurfaceTransport) + Send + Sync>;

/// Spawns the single FIFO worker thread that resolves each [`SurfaceTransport`] intent
/// against `engine` in button order and runs `exec` synchronously before moving to the
/// next button press (so a `Record` press finishes arming/opening input before a queued
/// `Play` behind it starts).
pub fn spawn_transport_worker<F>(engine: Arc<Engine>, mut exec: F) -> TransportHook
where
    F: FnMut(ResolvedTransport) + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel::<SurfaceTransport>();
    std::thread::Builder::new()
        .name("wave-mcu-transport".into())
        .spawn(move || {
            while let Ok(act) = rx.recv() {
                exec(act.resolve(&engine));
            }
        })
        .expect("spawn wave-mcu-transport thread");
    let tx = Mutex::new(tx); // mpsc Sender is not Sync; the hook is
    Arc::new(move |act| {
        let _ = tx.lock().send(act);
    })
}

/// A fader gesture ends this long after its last move (the CC burst commit uses 400 ms).
const GESTURE_IDLE: Duration = Duration::from_millis(350);
/// How far the hardware fader may sit from the UI value and still take the value it is at
/// directly (a hair of travel) instead of picking up relatively (FL Studio).
const PICKUP: f32 = 0.06;
/// The surface port is claimed for these roles at once: faders (all nine strips), bank
/// paging, mute/solo/rec-arm/select, transport.
const FEEDBACK_HZ_MS: u64 = 33;
/// Bounds on bytes queued by the MIDI driver callback between ~30 Hz driver ticks.
const INBOX_MAX_MSGS: usize = 256;
const INBOX_MAX_BYTES: usize = 8192;

/// Bounded queue of epoch-stamped driver chunks.
#[derive(Default)]
struct Inbox {
    queue: VecDeque<(u64, Vec<u8>)>,
    bytes: usize,
}

impl Inbox {
    fn push(&mut self, stamp: u64, data: &[u8]) {
        if self.queue.len() >= INBOX_MAX_MSGS || self.bytes.saturating_add(data.len()) > INBOX_MAX_BYTES {
            return;
        }
        self.bytes += data.len();
        self.queue.push_back((stamp, data.to_vec()));
    }

    fn drain(&mut self) -> Vec<(u64, Vec<u8>)> {
        self.bytes = 0;
        self.queue.drain(..).collect()
    }

    fn clear(&mut self) {
        self.queue.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The user's surface setup: one MCU device, one input port and one output port, persisted
/// in `settings.json` like the clock ports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct McuSurfaceConfig {
    pub enabled: bool,
    pub input: Option<MidiDevice>,
    /// The output port by exact name (`MidiOutManager` claims ports by name).
    pub output: Option<String>,
}

/// Config and live status in one read: the Settings card's model, command returns, and
/// the mock's answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct McuSurfaceState {
    pub config: McuSurfaceConfig,
    pub status: SurfaceStatus,
}

/// What the Settings card shows about the configured surface.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SurfaceStatus {
    pub enabled: bool,
    pub input_connected: bool,
    pub output_connected: bool,
}

/// The project facts the bank shows, extracted from a state event (a small copy instead of
/// holding the event's whole project).
#[derive(Clone)]
struct Snap {
    /// `(id, vol, muted, solo)` in the Mixer's visible order, master first.
    inserts: Vec<(Id, f32, bool, bool)>,
    /// Inserts a record-armed track plays into.
    armed: Vec<Id>,
    playing: bool,
    rec: bool,
    start_beat: f64,
}

impl Snap {
    fn of(dto: &StateDto) -> Self {
        Snap {
            inserts: dto.project.inserts.iter().map(|m| (m.id, m.vol, m.muted, m.solo)).collect(),
            armed: dto.project.tracks.iter().filter(|t| t.arm).map(|t| t.insert).collect(),
            playing: dto.transport.playing,
            rec: dto.transport.rec,
            start_beat: dto.transport.start_beat,
        }
    }
}

/// What the device was last told (or should be told): faders in wire units, LEDs on/off.
#[derive(Clone, PartialEq)]
struct Mirror {
    /// Which insert each strip drives now (`None` = past the end of the bank).
    bank: [Option<Id>; STRIPS],
    /// `[0..8)` strips by page, `[8]` the master fader.
    faders: [u16; 9],
    mute: [bool; STRIPS],
    solo: [bool; STRIPS],
    rec: [bool; STRIPS],
    sel: [bool; STRIPS],
    play: bool,
    rec_arm: bool,
}

impl Mirror {
    fn quiet() -> Self {
        Mirror {
            bank: [None; STRIPS],
            faders: [RAW_UNITY; 9],
            mute: [false; STRIPS],
            solo: [false; STRIPS],
            rec: [false; STRIPS],
            sel: [false; STRIPS],
            play: false,
            rec_arm: false,
        }
    }
}

/// One strip's open fader gesture: the insert it grabbed, where the hardware was grabbed,
/// where the value started, and the engine gesture it rides (each move re-reads the insert
/// and applies the new volume onto the record as the project has it now, so a mute or a
/// pan pressed mid-sweep survives the next move; concurrent volume edits still lose to
/// the next move — the same last-wins as a second mouse on one fader).
struct StripGesture {
    id: Id,
    base_vol: f32,
    base_raw: u16,
    /// False when the grab point matched the UI within [`PICKUP`]: the fader speaks for
    /// itself. True when the gesture picks up relative to the grab point instead.
    relative: bool,
    /// The engine gesture this sweep opened or joined (`Engine::gesture_token`): a project
    /// load or another gesture having taken the slot ends the sweep — writing through a dead
    /// token would leak ordinary undo steps per move, or resurrect an insert of a replaced
    /// project.
    token: u64,
    last_move: Instant,
    /// The volume this sweep last applied: if an external edit or undo/redo (which keeps a
    /// held gesture open) moves the insert's volume under the hand, the pickup anchor rebases
    /// onto the new volume instead of jumping back to the old one.
    last_vol: Option<f32>,
}

struct St {
    cfg: McuSurfaceConfig,
    /// The bank page over `inserts[1..]` (session-scoped, never in the project).
    page: usize,
    selected: Option<Id>,
    /// The open input port; dropping the connection closes it.
    conn: Option<(MidiDevice, Connection)>,
    /// The connection generation queued bytes belong to: work a retired connection left
    /// in the inbox is dropped, never executed against the current bank and project.
    epoch: u64,
    decoder: Decoder,
    gestures: [Option<StripGesture>; 9],
    /// Whether this engine opened the engine-level gesture (a UI drag holds its own; its
    /// moves merge into it and this engine must not end it).
    holds_gesture: bool,
    /// The [`Engine::gesture_token`] this engine opened, for the cleanup check: only the
    /// gesture this engine started is ended by it.
    gesture_token: Option<u64>,
    /// Faders with a hand on them right now (the devices' touch events): no motor echo
    /// while a strip is touched, idle timeout or not.
    touched: [bool; 9],
    /// Strips whose touch just released: resend their fader on the next pass even when the
    /// target value matches `sent.faders[s]` (e.g. moved while held or paged to an equal value).
    fader_dirty: [bool; 9],
    /// A handshake query that arrived before the output port was open: replied once output connects.
    pending_handshake: Option<(u8, [u8; 7], [u8; 4])>,
    snap: Option<Snap>,
    full_resend: bool,
    /// The [`MidiOutManager::surface_generation`] last spoken to: a change forces the
    /// full resend, because a reconnect that lands between passes never flips the
    /// boolean connected state.
    out_gen: u64,
    sent: Mirror,
}

/// The surface engine. One thread drives it (`start`); device bytes arrive through a
/// bounded ring the driver's callback pushes into (a copy and nothing else there), state
/// events arrive from `Engine::on_change`.
pub struct SurfaceEngine {
    engine: Arc<Engine>,
    midi_out: Arc<MidiOutManager>,
    midi_in: Arc<dyn Backend>,
    emit: Emit,
    /// The app's transport handler (the shared toolbar decisions — see
    /// [`SurfaceTransport`]).
    #[allow(clippy::type_complexity)] // the hook slot reads fine as written
    transport: Mutex<Option<TransportHook>>,
    inbox: Arc<Mutex<Inbox>>,
    /// The connection generation the driver stamps queued bytes with (read at push time;
    /// retired generations are dropped at drain).
    conn_epoch: Arc<AtomicU64>,
    st: Mutex<St>,
    /// Set by [`Self::apply_config`] so the driver thread reconciles the input port on the
    /// next ~33 ms tick instead of waiting up to a second.
    reconcile_now: AtomicBool,
    /// True while this engine's own thread is inside an engine call (its ops fire
    /// `on_change`, whose listener calls [`Self::on_state`] on the same thread — without
    /// the flag that listener would block on the state lock this thread already holds).
    busy: AtomicBool,
    /// A state event arrived while the driver held the state lock and [`Self::on_state`]
    /// could not take it without blocking: the driver refreshes its snapshot at the end
    /// of the pass instead (the event must not be lost).
    needs_snap: AtomicBool,
}

impl SurfaceEngine {
    pub fn new(engine: Arc<Engine>, midi_out: Arc<MidiOutManager>, midi_in: Arc<dyn Backend>, emit: Emit) -> Arc<Self> {
        Arc::new(Self {
            engine,
            midi_out,
            midi_in,
            emit,
            transport: Mutex::new(None),
            inbox: Arc::new(Mutex::new(Inbox::default())),
            conn_epoch: Arc::new(AtomicU64::new(0)),
            reconcile_now: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            needs_snap: AtomicBool::new(false),
            st: Mutex::new(St {
                cfg: McuSurfaceConfig::default(),
                page: 0,
                selected: None,
                conn: None,
                epoch: 0,
                decoder: Decoder::new(),
                gestures: Default::default(),
                holds_gesture: false,
                gesture_token: None,
                touched: [false; 9],
                fader_dirty: [false; 9],
                pending_handshake: None,
                snap: None,
                full_resend: false,
                out_gen: 0,
                sent: Mirror::quiet(),
            }),
        })
    }

    /// Installs the app's transport handler (once, at startup, where the audio lifecycle
    /// the buttons must share lives). Without one the transport buttons stay inert.
    pub fn set_transport_hook(&self, f: TransportHook) {
        *self.transport.lock() = Some(f);
    }

    /// The driver thread: input reconcile about once a second, everything else at the
    /// feedback cadence. Idle parking: when the surface is off the pass costs a lock and a
    /// couple of atomics.
    pub fn start(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("wave-mcu".into())
            .spawn(move || {
                let mut tick = 0u32;
                loop {
                    if tick.is_multiple_of(30) || me.reconcile_now.swap(false, Ordering::Relaxed) {
                        me.reconcile_input();
                    }
                    me.drain_and_speak();
                    me.end_idle_gestures(Instant::now());
                    tick = tick.wrapping_add(1);
                    std::thread::sleep(Duration::from_millis(FEEDBACK_HZ_MS));
                }
            })
            .expect("spawn wave-mcu thread");
    }

    /// The user's surface setup: claims and releases the ports, resets the bank and marks
    /// everything for a fresh full send.
    pub fn apply_config(&self, cfg: McuSurfaceConfig) {
        let mut st = self.st.lock();
        let input_changed = st.conn.is_some() && st.cfg.input.as_ref().map(|d| &d.id) != cfg.input.as_ref().map(|d| &d.id);
        if input_changed || !cfg.enabled {
            st.conn = None; // dropping the connection closes the old port
            st.decoder.clear();
            self.retire_connection(&mut st); // bytes the old connection queued are not executed
        }
        st.cfg = cfg.clone();
        st.page = 0;
        if st.holds_gesture {
            self.end_engine_gesture(&mut st); // the open undo step must not leak past the reset
        }
        st.gestures = Default::default();
        st.touched = [false; 9];
        st.fader_dirty = [false; 9];
        st.pending_handshake = None;
        st.full_resend = true;
        self.midi_out.set_surface_port(cfg.enabled.then_some(cfg.output).flatten());
        self.reconcile_now.store(true, Ordering::Relaxed);
    }

    /// Retires the current connection's queued work: the generation moves on, and anything
    /// still sitting in the inbox under it is dropped at the next drain.
    fn retire_connection(&self, st: &mut St) {
        st.epoch += 1;
        self.conn_epoch.store(st.epoch, Ordering::Relaxed);
        self.inbox.lock().clear();
    }

    /// Config and live status read under one lock so `config.enabled` and `status.enabled`
    /// never disagree across a concurrent `apply_config`.
    pub fn state(&self) -> McuSurfaceState {
        let st = self.st.lock();
        McuSurfaceState {
            config: st.cfg.clone(),
            status: SurfaceStatus {
                enabled: st.cfg.enabled,
                input_connected: st.conn.is_some(),
                output_connected: self.midi_out.surface_connected(),
            },
        }
    }

    #[cfg(test)]
    pub fn config(&self) -> McuSurfaceConfig {
        self.st.lock().cfg.clone()
    }

    /// Whether this engine claims `name` as its input port: the exclusion MIDI learn, the
    /// transport profiles and the keyboard picker consult.
    pub fn claims(&self, name: &str) -> bool {
        let st = self.st.lock();
        st.cfg.enabled && st.cfg.input.as_ref().map(|d| d.name == name).unwrap_or(false)
    }

    /// Whether this engine claims the port with exact `id` (catches an absent claimed id
    /// that is not in `midi_in.list()` right now).
    pub fn claims_id(&self, id: &str) -> bool {
        let st = self.st.lock();
        st.cfg.enabled && st.cfg.input.as_ref().map(|d| d.id == id).unwrap_or(false)
    }

    /// The UI selected a mixer insert (or cleared it): the Select LEDs follow.
    pub fn set_selected(&self, id: Option<Id>) {
        let mut st = self.st.lock();
        st.selected = id;
    }

    /// Every state event lands here (UI edits, undo/redo, automation, the surface's own
    /// writes): a small snapshot for the next diff pass. Never sends synchronously, and
    /// never blocks: while the driver holds the state lock (it holds it across its engine
    /// calls, whose `Engine::notify` runs the listeners) a blocking take here would lock
    /// the two threads against each other — the event is flagged and the driver refreshes
    /// its snapshot at the end of the pass instead. Calls from this engine's own
    /// engine-writes are ignored — [`Self::drain_and_speak`] takes a fresh snapshot
    /// itself once its ops are done.
    pub fn on_state(&self, dto: &StateDto) {
        if self.busy.load(Ordering::Relaxed) {
            return;
        }
        match self.st.try_lock() {
            Some(mut st) => st.snap = Some(Snap::of(dto)),
            None => self.needs_snap.store(true, Ordering::Relaxed),
        }
    }

    // --------------------------------------------------------- device → project

    /// Opens the configured input port when it appears, drops it when it vanishes. Runs
    /// about once a second; silent when the device is absent.
    fn reconcile_input(&self) {
        let inbox = Arc::clone(&self.inbox);
        let epoch = Arc::clone(&self.conn_epoch);
        let sink: RawSink = Box::new(move |bytes| {
            let stamp = epoch.load(Ordering::Relaxed);
            inbox.lock().push(stamp, bytes);
        });
        let mut st = self.st.lock();
        let Some(wanted) = (st.cfg.enabled).then(|| st.cfg.input.clone()).flatten() else {
            st.conn = None;
            self.retire_connection(&mut st);
            return;
        };
        let listed = self.midi_in.list();
        // resolve the wanted port first, then hold the live connection against it: ids
        // move between USB slots, so a device that vanished and came back under a new id
        // with the same name is a REPLACEMENT, not the connection we hold
        let resolved = listed
            .iter()
            .find(|d| d.id == wanted.id)
            .or_else(|| {
                let mut same = listed.iter().filter(|d| d.name == wanted.name);
                let first = same.next()?;
                same.next().is_none().then_some(first)
            })
            .cloned();
        let healthy = match (&st.conn, &resolved) {
            (Some((cur, _)), Some(dev)) => cur.id == dev.id,
            _ => false,
        };
        if healthy {
            return;
        }
        st.conn = None; // stale, replaced or dead: close before any replacement opens
        self.retire_connection(&mut st);
        if let Some(dev) = resolved {
            match self.midi_in.connect(&dev.id, sink) {
                Ok(conn) => {
                    st.conn = Some((dev, conn));
                    st.decoder.clear();
                    st.full_resend = true; // the device (re)joined and knows nothing
                }
                Err(e) => log::debug!("MCU surface port {}: {e}", dev.name),
            }
        } // absent: silent until it is listed again
    }

    /// One pass of the driver thread: drain the device ring, decode, act; then speak the
    /// diffs. Everything under one state lock, engine locks taken inside (always
    /// surface-state → engine-core, never the reverse).
    fn drain_and_speak(&self) {
        let mut st = self.st.lock();
        if !st.cfg.enabled {
            return;
        }
        let events = {
            let epoch = st.epoch;
            let drained = self.inbox.lock().drain();
            let mut events = Vec::new();
            for (stamp, bytes) in drained {
                if stamp != epoch {
                    continue; // work a retired connection queued: never executed
                }
                match st.decoder.feed(&bytes) {
                    Ok(mut ev) => events.append(&mut ev),
                    Err(e) => {
                        log::debug!("MCU surface bytes undecodable ({e:?}); resyncing");
                        st.decoder.clear();
                    }
                }
                if st.decoder.pending().len() > 512 {
                    st.decoder.clear(); // a frame that never ends must not grow forever
                }
            }
            events
        };
        if !events.is_empty() {
            // this engine's writes fire `on_change` on this very thread: the listener must
            // not block on the state lock (see `busy`)
            self.busy.store(true, Ordering::Relaxed);
            for event in events {
                match event {
                    Event::FaderMove { strip, raw } => self.on_fader(&mut st, strip, raw),
                    Event::Button { button, pressed } => {
                        if let Button::FaderTouch(_) = button {
                            // a fader touch is state, not a click: it holds (and releases)
                            // the motor-silence of the strip it names
                            self.on_touch(&mut st, button, pressed);
                        } else if pressed {
                            self.on_button(&mut st, button);
                        }
                    }
                    Event::HostConnectionQuery { device, serial, challenge } => {
                        // genuine Mackie/Logic units wait for this before trusting the host:
                        // echo the unit's own device id, and if the output port is not open
                        // yet, hold the query and answer as soon as it connects
                        if self.midi_out.surface_connected() {
                            self.midi_out.surface_sink(&host_connection_reply_for(device, &serial, &connection_response(&challenge)));
                        } else {
                            st.pending_handshake = Some((device, serial, challenge));
                        }
                    }
                    _ => {}
                }
            }
            self.busy.store(false, Ordering::Relaxed);
            st.snap = Some(Snap::of(&self.engine.state())); // the writes just changed the project
        }
        if self.needs_snap.swap(false, Ordering::Relaxed) {
            // a state event arrived while this pass held the state lock (see `on_state`):
            // the engine has the newer project than the last snapshot taken
            st.snap = Some(Snap::of(&self.engine.state()));
        }
        self.speak_diffs(&mut st);
    }

    /// A fader moved: begin or continue that strip's gesture and apply the value as one
    /// transient `putInsert` inside it.
    fn on_fader(&self, st: &mut St, strip: u8, raw: u16) {
        let slot = strip.min(MASTER_STRIP) as usize;
        let Some(insert_id) = self.insert_at(st, strip) else { return };
        let Some(g) = st.gestures[slot].take() else {
            // the first move of a gesture: grab point, pickup decision, and the undo
            // gesture (ours only when none was open — a UI drag keeps its own). The target
            // must exist before the gesture opens: a concurrent removal must not leak an
            // open undo step with nothing in it.
            let Some(snap) = st.snap.clone() else { return };
            let Some((_, ui_vol, _, _)) = snap.inserts.iter().find(|(id, ..)| *id == insert_id) else { return };
            let ui_pos = *ui_vol;
            let hw_pos = raw_to_position(raw, VOL_UNITY);
            let relative = (hw_pos - ui_pos).abs() > PICKUP;
            if self.engine.insert(insert_id).is_none() {
                return;
            }
            // Atomically join a live gesture (e.g. a UI drag) or open our own under the
            // engine's core lock — no TOCTOU window where a racing UI drag gets banked or
            // mistakenly marked as owned by the surface.
            let token = if st.holds_gesture {
                match self.engine.gesture_token() {
                    Some(t) => t,
                    None => {
                        let (t, opened) = self.engine.begin_or_join_gesture(Some("Control surface fader".into()));
                        st.holds_gesture = opened;
                        st.gesture_token = opened.then_some(t);
                        t
                    }
                }
            } else {
                let (t, opened) = self.engine.begin_or_join_gesture(Some("Control surface fader".into()));
                if opened {
                    st.holds_gesture = true;
                    st.gesture_token = Some(t);
                }
                t
            };
            st.gestures[slot] = Some(StripGesture {
                id: insert_id,
                base_vol: ui_pos,
                base_raw: raw,
                relative,
                token,
                last_move: Instant::now(),
                last_vol: None,
            });
            return self.apply_fader(st, slot, raw);
        };
        let mut g = StripGesture { last_move: Instant::now(), ..g };
        // the strip keeps driving what it grabbed — and only while the gesture it opened
        // (or joined) is still the engine's live one: a removal, a project load, another
        // gesture taking the slot, or a re-page mid gesture (the bank moved under it) makes
        // it let go. Applying anyway would resurrect the gone insert (`putInsert` upserts)
        // or leak an ordinary undo step per move through the dead gesture.
        if insert_id != g.id || self.engine.gesture_token() != Some(g.token) {
            self.release_gesture(st, slot);
            return;
        }
        // undo/redo keeps a held gesture open from the restored project: if the insert's
        // volume moved externally under the hand, rebase the pickup anchor so a relative
        // sweep never jumps back to the pre-undo value.
        if let Some(prev) = g.last_vol {
            let Some(cur) = self.engine.insert(g.id) else {
                self.release_gesture(st, slot);
                return;
            };
            if (cur.vol - prev).abs() > 1e-5 {
                let hw_pos = raw_to_position(raw, VOL_UNITY);
                g.base_vol = cur.vol;
                g.base_raw = raw;
                g.relative = (hw_pos - cur.vol).abs() > PICKUP;
                g.last_vol = None;
            }
        }
        st.gestures[slot] = Some(g);
        self.apply_fader(st, slot, raw);
    }

    /// The value this gesture says the fader is at now, applied as a transient op batch
    /// onto the insert as the project has it NOW (`putInsert` replaces the record whole:
    /// a cached record would cancel a mute, a pan or a routing pressed mid-sweep).
    fn apply_fader(&self, st: &mut St, slot: usize, raw: u16) {
        let Some(g) = st.gestures[slot].as_ref() else { return };
        let (id, value) = (
            g.id,
            if g.relative {
                let travel = raw_to_position(raw, VOL_UNITY) - raw_to_position(g.base_raw, VOL_UNITY);
                (g.base_vol + travel).clamp(0.0, 1.0)
            } else {
                raw_to_position(raw, VOL_UNITY)
            },
        );
        let rev = self.engine.revision();
        let mut insert = match self.engine.insert(id) {
            Some(m) => m,
            None => {
                // the insert vanished mid-gesture (an undo, a script): the strip lets go
                self.release_gesture(st, slot);
                return;
            }
        };
        insert.vol = value;
        if self.engine.apply_labeled(&[Op::PutInsert { insert }], true, Some(rev), None).is_ok() {
            if let Some(g) = st.gestures[slot].as_mut() {
                g.last_vol = Some(value);
            }
        } else {
            // a UI edit raced the read: this frame loses (the edit stands — the guard did
            // its job), the next move re-reads and re-applies
        }
    }

    /// One strip lets go: drop its gesture, and when it was the last one and this engine
    /// holds the undo gesture, close it — a leak would swallow every later sweep's undo.
    fn release_gesture(&self, st: &mut St, slot: usize) {
        st.gestures[slot] = None;
        if st.gestures.iter().any(|g| g.is_some()) || !st.holds_gesture {
            return;
        }
        self.end_engine_gesture(st);
        st.full_resend = true;
    }

    /// Closes the engine-level undo gesture this engine opened — and only if it is still
    /// the live one, checked and ended atomically under one engine lock (`end_gesture_if_token`):
    /// a UI drag opening right before cleanup can never be folded shut. Its ops fire
    /// `on_change` on this very thread: the listener must see `busy` and not block on the
    /// state lock. The previous `busy` value is restored, not cleared: called inside the
    /// event loop (a sweep interrupted mid-batch), the rest of the batch keeps its protection.
    fn end_engine_gesture(&self, st: &mut St) {
        st.holds_gesture = false;
        if let Some(token) = st.gesture_token.take() {
            let prev = self.busy.swap(true, Ordering::Relaxed);
            let ended = self.engine.end_gesture_if_token(token);
            self.busy.store(prev, Ordering::Relaxed);
            if ended {
                st.snap = Some(Snap::of(&self.engine.state()));
            }
        }
    }

    /// A fader touch (a hand on a motor fader): while it is held the strip does not echo
    /// — the idle timeout has already let go of the gesture, and the motor must not fight
    /// the hand. Releasing touch always schedules a catch-up send for that strip, even if
    /// the project value happens to match what we last sent.
    fn on_touch(&self, st: &mut St, button: Button, pressed: bool) {
        let Button::FaderTouch(strip) = button else { return };
        let slot = strip.min(MASTER_STRIP) as usize;
        let was = st.touched[slot];
        st.touched[slot] = pressed;
        if was && !pressed {
            st.fader_dirty[slot] = true;
        }
    }

    /// Ends the fader gestures idle for longer than [`GESTURE_IDLE`] — one undo step for
    /// the whole sweep, and the strips stop suppressing their fader echo.
    fn end_idle_gestures(&self, now: Instant) {
        let mut st = self.st.lock();
        if !st.gestures.iter().any(|g| g.is_some()) {
            return;
        }
        if st.gestures.iter().flatten().any(|g| now.duration_since(g.last_move) < GESTURE_IDLE) {
            return;
        }
        st.gestures = Default::default();
        if st.holds_gesture {
            self.end_engine_gesture(&mut st);
        }
        // the gesture suppressed echoes; the next pass catches up — a UI drag's gesture
        // needs this just as much as one this engine opened
        st.full_resend = true;
    }

    /// A button press (releases carry no action; the protocol's press is the note bang's
    /// Note On).
    fn on_button(&self, st: &mut St, button: Button) {
        match button {
            Button::Mute(s) => {
                let Some(id) = self.insert_at(st, s) else { return };
                self.patch_insert(id, "Mute", |m| {
                    if m.muted {
                        m.muted = false;
                    } else {
                        m.muted = true;
                        m.solo = false;
                    }
                });
            }
            Button::Solo(s) => {
                let Some(id) = self.insert_at(st, s) else { return };
                self.exclusive_solo(id);
            }
            Button::Rec(s) => {
                let Some(id) = self.insert_at(st, s) else { return };
                self.toggle_arm(id);
            }
            Button::Select(s) => {
                let Some(id) = self.insert_at(st, s) else { return };
                st.selected = Some(id);
                (self.emit)("mcu-select", serde_json::json!({ "insertId": id }));
            }
            Button::BankLeft | Button::ChannelLeft => {
                st.page = st.page.saturating_sub(1);
                st.full_resend = true;
            }
            Button::BankRight | Button::ChannelRight => {
                let count = self.page_count(st);
                if count > 0 && st.page + 1 < count {
                    st.page += 1;
                    st.full_resend = true;
                }
            }
            Button::Play => {
                // the intent only: the toggle is resolved when the action runs (the
                // app's worker applies them in button order), so two presses drained
                // from the device in one batch each toggle
                let from = st.snap.as_ref().map(|s| s.start_beat).unwrap_or(0.0);
                self.ask_transport(SurfaceTransport::PlayToggle(from));
            }
            Button::Stop => self.ask_transport(SurfaceTransport::Stop),
            Button::Record => self.ask_transport(SurfaceTransport::RecordToggle),
            _ => {}
        }
    }

    /// The mixer insert strip `strip` drives right now (`strip` 8 = the master fader's
    /// insert), or `None` past the end of the bank.
    fn insert_at(&self, st: &St, strip: u8) -> Option<Id> {
        let snap = st.snap.as_ref()?;
        if strip == MASTER_STRIP {
            return snap.inserts.first().map(|(id, ..)| *id);
        }
        let ids: Vec<Id> = snap.inserts.iter().skip(1).map(|(id, ..)| *id).collect();
        let pc = ids.len().div_ceil(STRIPS);
        let page = st.page.min(pc.saturating_sub(1));
        let idx = page * STRIPS + strip as usize;
        ids.get(idx).copied()
    }

    /// Hands a transport request to the app's shared handler (the toolbar's decisions —
    /// input lifecycle, preview handover, take-write reporting). Inert when none was
    /// installed.
    fn ask_transport(&self, act: SurfaceTransport) {
        if let Some(h) = self.transport.lock().as_ref() {
            h(act);
        }
    }

    fn page_count(&self, st: &St) -> usize {
        let Some(snap) = st.snap.as_ref() else { return 0 };
        snap.inserts.len().saturating_sub(1).div_ceil(STRIPS)
    }

    /// Applies a button op batch guarded by `if_revision` so a concurrent UI edit between
    /// read and apply is never clobbered; retries briefly on revision conflict.
    fn apply_checked(&self, label: &str, mut build: impl FnMut(&wave_engine::Project) -> Vec<Op>) {
        for _ in 0..3 {
            let rev = self.engine.revision();
            let p = self.engine.project();
            let ops = build(&p);
            if ops.is_empty() {
                return;
            }
            match self.engine.apply_labeled(&ops, false, Some(rev), Some(label)) {
                Ok(_) => return,
                Err(e) if e.to_string().contains("revision") => continue,
                Err(e) => {
                    log::debug!("MCU surface {label}: {e}");
                    return;
                }
            }
        }
    }

    /// One insert field edit as its own undo step (a button press is a click, not a drag).
    fn patch_insert(&self, id: Id, label: &str, mut f: impl FnMut(&mut Insert)) {
        self.apply_checked(label, |p| {
            let Some(m) = p.inserts.iter().find(|m| m.id == id) else { return Vec::new() };
            let mut next = m.clone();
            f(&mut next);
            vec![Op::PutInsert { insert: next }]
        });
    }

    /// FL's solo from a strip: this insert alone; while it is the only soloed one, the same
    /// press releases every solo.
    fn exclusive_solo(&self, id: Id) {
        self.apply_checked("Solo", |p| {
            let Some(m) = p.inserts.iter().find(|m| m.id == id) else { return Vec::new() };
            let soloed = p.inserts.iter().filter(|x| x.solo).count();
            let release = m.solo && soloed == 1;
            let mut ops: Vec<Op> = Vec::new();
            for x in &p.inserts {
                let solo = if release { false } else { x.id == id };
                if x.solo == solo {
                    continue;
                }
                let mut next = x.clone();
                next.solo = solo;
                if solo {
                    next.muted = false;
                }
                ops.push(Op::PutInsert { insert: next });
            }
            ops
        });
    }

    /// The Rec button arms (or disarms) every playlist track that plays into the insert:
    /// `arm` is a track property, the insert only carries the routing. LED = any of them
    /// armed.
    fn toggle_arm(&self, id: Id) {
        self.apply_checked("Record arm", |p| {
            let routed: Vec<&Track> = p.tracks.iter().filter(|t| t.insert == id).collect();
            if routed.is_empty() {
                return Vec::new(); // no track there to arm: the button is inert, like a disabled control
            }
            let arm = !routed.iter().any(|t| t.arm);
            routed
                .iter()
                .filter(|t| t.arm != arm)
                .map(|t| {
                    let mut next: Track = (**t).clone();
                    next.arm = arm;
                    Op::PutTrack { track: next }
                })
                .collect()
        });
    }

    // --------------------------------------------------------- project → device

    /// The diffs pass: what the bank shows now against what the device was last told, only
    /// the changes out (the throttle is the pass itself, at [`FEEDBACK_HZ_MS`]).
    fn speak_diffs(&self, st: &mut St) {
        let connected = self.midi_out.surface_connected();
        let gen = self.midi_out.surface_generation();
        if gen != st.out_gen {
            // a new connection instance (the claim moved, a reconnect, a fresh open): the
            // device now on the other end knows nothing. The boolean connected state can
            // stay true across a swap that lands between passes — the generation cannot.
            st.out_gen = gen;
            st.full_resend = true;
        }
        if !connected {
            return;
        }
        if let Some((device, serial, challenge)) = st.pending_handshake.take() {
            self.midi_out.surface_sink(&host_connection_reply_for(device, &serial, &connection_response(&challenge)));
        }
        let Some(snap) = st.snap.clone() else { return };
        let target = target_mirror(&snap, st.page, st.selected);
        let send_all = st.full_resend || st.sent.bank != target.bank;
        let held = |st: &St, s: usize| st.gestures[s].is_some() || st.touched[s];
        let mut dirty = false;
        for s in 0..STRIPS {
            let says = |on: bool| if on { Led::On } else { Led::Off };
            if send_all || st.sent.mute[s] != target.mute[s] {
                self.midi_out.surface_sink(&led(Button::Mute(s as u8), says(target.mute[s])));
                dirty = true;
            }
            if send_all || st.sent.solo[s] != target.solo[s] {
                self.midi_out.surface_sink(&led(Button::Solo(s as u8), says(target.solo[s])));
                dirty = true;
            }
            if send_all || st.sent.rec[s] != target.rec[s] {
                self.midi_out.surface_sink(&led(Button::Rec(s as u8), says(target.rec[s])));
                dirty = true;
            }
            if send_all || st.sent.sel[s] != target.sel[s] {
                self.midi_out.surface_sink(&led(Button::Select(s as u8), says(target.sel[s])));
                dirty = true;
            }
            // a strip under the user's hand does not echo (a held gesture, or fingers on
            // the fader: the motorized fader moves to the applied value when it lets go,
            // pickup included)
            if held(st, s) {
                continue;
            }
            if send_all || st.fader_dirty[s] || st.sent.faders[s] != target.faders[s] {
                self.midi_out.surface_sink(&fader_position(s as u8, target.faders[s]));
                st.fader_dirty[s] = false;
                dirty = true;
            }
        }
        // the master strip sits under the same no-echo rule as the bank strips
        if !held(st, MASTER_STRIP as usize) && (send_all || st.fader_dirty[8] || st.sent.faders[8] != target.faders[8]) {
            self.midi_out.surface_sink(&fader_position(MASTER_STRIP, target.faders[8]));
            st.fader_dirty[8] = false;
            dirty = true;
        }
        let says = |on: bool| if on { Led::On } else { Led::Off };
        if send_all || st.sent.play != target.play {
            self.midi_out.surface_sink(&led(Button::Play, says(target.play)));
            self.midi_out.surface_sink(&led(Button::Stop, says(!target.play)));
            dirty = true;
        }
        if send_all || st.sent.rec_arm != target.rec_arm {
            self.midi_out.surface_sink(&led(Button::Record, says(target.rec_arm)));
            dirty = true;
        }
        if dirty {
            // the mirror records what the device was TOLD: a fader held silent (a gesture,
            // a touch) keeps its last-sent value, so the pass after it lets go re-sends it
            let mut sent = target;
            for s in 0..STRIPS {
                if held(st, s) {
                    sent.faders[s] = st.sent.faders[s];
                }
            }
            if held(st, MASTER_STRIP as usize) {
                sent.faders[8] = st.sent.faders[8];
            }
            st.sent = sent;
        }
        st.full_resend = false;
    }
}

/// What the bank should show for `page` of `snap`'s inserts (`selected` lights Select).
fn target_mirror(snap: &Snap, page: usize, selected: Option<Id>) -> Mirror {
    let ids: Vec<Id> = snap.inserts.iter().skip(1).map(|(id, ..)| *id).collect();
    let pc = ids.len().div_ceil(STRIPS);
    let page = page.min(pc.saturating_sub(1));
    let mut m = Mirror::quiet();
    for s in 0..STRIPS {
        let idx = page * STRIPS + s;
        let Some(id) = ids.get(idx).copied() else { continue };
        let Some((_, vol, muted, solo)) = snap.inserts.iter().find(|(i, ..)| *i == id) else { continue };
        m.bank[s] = Some(id);
        m.faders[s] = position_to_raw(*vol, VOL_UNITY);
        m.mute[s] = *muted;
        m.solo[s] = *solo;
        m.rec[s] = snap.armed.contains(&id);
        m.sel[s] = selected == Some(id);
    }
    if let Some((_, vol, _, _)) = snap.inserts.first() {
        m.faders[8] = position_to_raw(*vol, VOL_UNITY);
    }
    m.play = snap.playing;
    m.rec_arm = snap.rec;
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use wave_engine::{NoPlugins, Project};

    /// Every byte every fake port sent, with the port's name.
    type Log = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// A recording `OutBackend`: every byte the manager sends lands in a shared log;
    /// `present` lets tests unplug and replug the output port without changing the claim.
    struct RecOut {
        log: Log,
        present: Arc<AtomicBool>,
    }

    impl OutBackend for RecOut {
        fn list(&self) -> Vec<OutDevice> {
            if self.present.load(Ordering::Relaxed) {
                vec![OutDevice { id: "out1".into(), name: "Test MCU Out".into() }]
            } else {
                vec![]
            }
        }
        fn connect(&self, _id: &str) -> Result<Box<dyn OutPort>, String> {
            Ok(Box::new(RecPort { log: Arc::clone(&self.log) }))
        }
    }

    struct RecPort {
        log: Log,
    }

    impl OutPort for RecPort {
        fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
            self.log.lock().push(("Test MCU Out".into(), bytes.to_vec()));
            Ok(())
        }
    }

    use wave_midi_out::{MidiDevice as OutDevice, OutBackend, OutPort};

    /// A scripted `Backend`: the tests push device bytes through the stored sink, and may
    /// rewrite the device list (ids move, ports vanish).
    struct FakeIn {
        sink: Mutex<Option<RawSink>>,
        devices: Mutex<Vec<MidiDevice>>,
    }

    impl Backend for FakeIn {
        fn list(&self) -> Vec<MidiDevice> {
            self.devices.lock().clone()
        }
        fn connect(&self, _id: &str, on_msg: RawSink) -> Result<Connection, String> {
            *self.sink.lock() = Some(on_msg);
            Ok(Box::new(()))
        }
    }

    impl FakeIn {
        fn device_send(&self, bytes: &[u8]) {
            if let Some(sink) = self.sink.lock().as_mut() {
                sink(bytes);
            }
        }
    }

    struct Rig {
        engine: Arc<Engine>,
        out: Arc<MidiOutManager>,
        out_present: Arc<AtomicBool>,
        input: Arc<FakeIn>,
        surface: Arc<SurfaceEngine>,
        log: Log,
        emitted: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
        /// The transport intents the surface asked for (the app's FIFO worker drains this
        /// in order; see `flush_transport`).
        tq: Arc<Mutex<Vec<SurfaceTransport>>>,
    }

    fn plain_insert(id: Id, vol: f32) -> Insert {
        Insert {
            id,
            name: format!("Insert {id}"),
            color: "#8b93a1".into(),
            vol,
            pan: 0.0,
            width: 1.0,
            muted: false,
            solo: false,
            fx: vec![],
            sends: vec![],
            master: false,
            eq: Default::default(),
        }
    }

    fn rig(n_inserts: usize) -> Rig {
        let mut project = Project::empty(); // ships the master and inserts 1..8 already
        for i in 1..=n_inserts as u64 {
            let ins = plain_insert(i, VOL_UNITY);
            match project.inserts.iter_mut().find(|m| m.id == i) {
                Some(slot) => *slot = ins,
                None => project.inserts.push(ins),
            }
        }
        rig_project(project)
    }

    /// The rig over a ready-made project (built without ops: an empty undo stack, for the
    /// token-reuse cases).
    fn rig_project(project: Project) -> Rig {
        let engine = Engine::new(project, Arc::new(NoPlugins));
        let log = Arc::new(Mutex::new(Vec::new()));
        let out_present = Arc::new(AtomicBool::new(true));
        let out = MidiOutManager::new(Arc::new(RecOut { log: Arc::clone(&log), present: Arc::clone(&out_present) }));
        let input = Arc::new(FakeIn {
            sink: Mutex::new(None),
            devices: Mutex::new(vec![MidiDevice { id: "in1".into(), name: "Test MCU In".into() }]),
        });
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let emitted_cb = Arc::clone(&emitted);
        let surface = SurfaceEngine::new(
            engine.clone(),
            out.clone(),
            input.clone(),
            Box::new(move |ev, v| emitted_cb.lock().push((ev.to_owned(), v))),
        );
        Rig { engine, out, out_present, input, surface, log, emitted, tq: Arc::new(Mutex::new(Vec::new())) }
    }

    fn in_device() -> MidiDevice {
        MidiDevice { id: "in1".into(), name: "Test MCU In".into() }
    }
    const OUT_NAME: &str = "Test MCU Out";

    /// Claim both ports, reconcile them, and let the surface see the project once. The
    /// transport hook mirrors the app's worker: intents are queued and only `flush_transport`
    /// runs them, in order, each toggle resolved against the transport as it is then.
    fn activate(r: &Rig) {
        let tq = Arc::clone(&r.tq);
        r.surface.set_transport_hook(Arc::new(move |act| tq.lock().push(act)));
        r.surface.apply_config(McuSurfaceConfig { enabled: true, input: Some(in_device()), output: Some(OUT_NAME.to_owned()) });
        r.out.reconcile();
        r.surface.reconcile_input();
        let sink = r.surface.clone();
        r.engine.on_change(move |dto| sink.on_state(dto));
        r.surface.on_state(&r.engine.state());
    }

    /// The app worker's drain: the queued intents run in order, each toggle resolved
    /// against the transport as it is when the action runs. The input/mic lifecycle has
    /// no rig here — the engine-level equivalent is applied directly.
    fn flush_transport(r: &Rig) {
        let acts: Vec<SurfaceTransport> = std::mem::take(&mut *r.tq.lock());
        for act in acts {
            match act.resolve(&r.engine) {
                ResolvedTransport::Play(from) => {
                    if r.engine.pattern_loop_playing() {
                        let _ = r.engine.pattern_play(None, 0.0, None);
                    }
                    r.engine.play(from);
                }
                ResolvedTransport::Stop => {
                    let _ = r.engine.stop();
                }
                ResolvedTransport::Record(on) => {
                    r.engine.set_transport(None, None, Some(on), None);
                }
            }
        }
    }

    /// One driver pass: device bytes are already in the ring; decode, act, speak.
    fn pass(r: &Rig) {
        r.surface.drain_and_speak();
    }

    fn press(r: &Rig, button: Button) {
        r.input.device_send(&[0x90, button.note(), 0x7F]);
        r.input.device_send(&[0x80, button.note(), 0x00]);
        pass(r);
    }

    fn insert_vol(r: &Rig, id: Id) -> f32 {
        r.engine.project().inserts.iter().find(|m| m.id == id).unwrap().vol
    }

    fn fader_sends(r: &Rig, strip: u8) -> Vec<u16> {
        r.log
            .lock()
            .iter()
            .filter(|(p, b)| p == OUT_NAME && b.len() == 3 && b[0] == (0xE0 | strip))
            .map(|(_, b)| ((b[2] as u16) << 7) | b[1] as u16)
            .collect()
    }

    fn log_len(r: &Rig) -> usize {
        r.log.lock().len()
    }

    #[test]
    fn a_hardware_fader_sweep_is_one_undo_step() {
        let r = rig(1);
        activate(&r);
        for raw in [14383u16, 14000, 14500] {
            r.input.device_send(&fader_position(0, raw));
            pass(&r);
        }
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        let expect = VOL_UNITY + (raw_to_position(14500, VOL_UNITY) - raw_to_position(14383, VOL_UNITY));
        assert!((insert_vol(&r, 1) - expect).abs() < 1e-4, "vol {}", insert_vol(&r, 1));
        // exactly one undo step: the first undo returns to the gesture's start value
        r.engine.undo();
        assert_eq!(insert_vol(&r, 1), VOL_UNITY);
        r.engine.redo();
        assert!((insert_vol(&r, 1) - expect).abs() < 1e-4);
    }

    #[test]
    fn a_far_hardware_fader_picks_up_instead_of_jumping() {
        let r = rig(1);
        activate(&r);
        // the hardware grabs at the top of its travel while the UI sits at unity: the
        // gesture must be relative, not a jump to +6 dB
        r.input.device_send(&fader_position(0, 15383));
        pass(&r);
        assert!((insert_vol(&r, 1) - VOL_UNITY).abs() < 1e-4, "the grab itself must not jump");
        assert!((insert_vol(&r, 1) - raw_to_position(15383, VOL_UNITY)).abs() > 0.05, "it jumped");
        // moving away from the grab point applies the travel from the start value
        r.input.device_send(&fader_position(0, 16383));
        pass(&r);
        let expect = VOL_UNITY + (raw_to_position(16383, VOL_UNITY) - raw_to_position(15383, VOL_UNITY));
        assert!((insert_vol(&r, 1) - expect).abs() < 1e-4, "vol {}", insert_vol(&r, 1));
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
    }

    #[test]
    fn a_close_hardware_fader_takes_its_position_directly() {
        let r = rig(1);
        activate(&r);
        // unity is 0x2000 and the grab lands within PICKUP of the UI value: absolute
        r.input.device_send(&fader_position(0, 8192));
        r.input.device_send(&fader_position(0, 4096));
        pass(&r);
        assert!((insert_vol(&r, 1) - raw_to_position(4096, VOL_UNITY)).abs() < 1e-4);
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
    }

    #[test]
    fn strip_buttons_write_their_ops_one_undo_step_each() {
        let r = rig(2);
        // one track playing into insert 1, for the Rec button
        r.engine
            .apply_labeled(
                &[Op::PutTrack {
                    track: wave_engine::Track {
                        id: 100,
                        name: "Lane".into(),
                        color: "#4f8ef7".into(),
                        muted: false,
                        solo: false,
                        arm: false,
                        vol: VOL_UNITY,
                        h: 56.0,
                        insert: 1,
                        icon: None,
                        grouped: false,
                        collapsed: false,
                        consolidated: None,
                    },
                }],
                false,
                None,
                Some("test"),
            )
            .unwrap();
        activate(&r);

        press(&r, Button::Mute(0));
        assert!(r.engine.project().inserts.iter().find(|m| m.id == 1).unwrap().muted);
        r.engine.undo();
        assert!(!r.engine.project().inserts.iter().find(|m| m.id == 1).unwrap().muted);

        press(&r, Button::Solo(0));
        assert!(r.engine.project().inserts.iter().find(|m| m.id == 1).unwrap().solo);
        press(&r, Button::Solo(1));
        // exclusive solo: insert 2 alone (the project ships with its own default inserts)
        let solo_of = |id: Id| r.engine.project().inserts.iter().find(|m| m.id == id).unwrap().solo;
        assert!(solo_of(2));
        assert!(!solo_of(1));
        assert!(!solo_of(0), "the master never solos");
        press(&r, Button::Solo(1));
        assert!(r.engine.project().inserts.iter().all(|m| !m.solo), "the only solo releases");

        let armed = |id: Id| r.engine.project().tracks.iter().find(|t| t.id == id).unwrap().arm;
        press(&r, Button::Rec(0));
        assert!(armed(100), "armed (the project ships with its own un-armed lanes)");
        press(&r, Button::Rec(0));
        assert!(!armed(100), "disarmed");

        press(&r, Button::Select(1));
        let emitted = r.emitted.lock();
        assert!(emitted.iter().any(|(ev, v)| ev == "mcu-select" && v["insertId"] == 2));
    }

    #[test]
    fn transport_buttons_drive_the_transport() {
        let r = rig(1);
        activate(&r);
        press(&r, Button::Play);
        flush_transport(&r);
        assert!(r.engine.state().transport.playing);
        press(&r, Button::Play);
        flush_transport(&r);
        assert!(!r.engine.state().transport.playing, "play toggles");
        press(&r, Button::Record);
        flush_transport(&r);
        assert!(r.engine.state().transport.rec);
        press(&r, Button::Play);
        flush_transport(&r);
        press(&r, Button::Stop);
        flush_transport(&r);
        assert!(!r.engine.state().transport.playing);
    }

    #[test]
    fn bank_buttons_page_over_the_visible_insert_order() {
        let r = rig(20);
        activate(&r);
        pass(&r);
        let first_bank = r.surface.st.lock().sent.bank;
        assert_eq!(first_bank, [Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), Some(8)]);
        press(&r, Button::BankRight);
        let second_bank = r.surface.st.lock().sent.bank;
        assert_eq!(second_bank[0], Some(9));
        // 19 non-master inserts = 3 pages: clamped at the last
        for _ in 0..5 {
            press(&r, Button::BankRight);
        }
        let last_bank = r.surface.st.lock().sent.bank;
        assert_eq!(last_bank, [Some(17), Some(18), Some(19), Some(20), None, None, None, None]);
        press(&r, Button::BankLeft);
        assert_eq!(r.surface.st.lock().sent.bank[0], Some(9));
        // the master fader is always the ninth
        assert_eq!(*fader_sends(&r, MASTER_STRIP).last().unwrap(), position_to_raw(VOL_UNITY, VOL_UNITY));
    }

    #[test]
    fn feedback_sends_changes_only_and_undo_resyncs() {
        let r = rig(4);
        activate(&r);
        pass(&r);
        let after_full = log_len(&r);
        assert_eq!(fader_sends(&r, 0), vec![position_to_raw(VOL_UNITY, VOL_UNITY)]);
        // repeated passes with an unchanged project send nothing
        for _ in 0..3 {
            r.surface.on_state(&r.engine.state());
            pass(&r);
        }
        assert_eq!(log_len(&r), after_full);
        // a UI-side edit moves the hardware fader
        let m = plain_insert(1, 0.5);
        r.engine.apply_labeled(&[Op::PutInsert { insert: m }], false, None, Some("ui")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert_eq!(fader_sends(&r, 0), vec![position_to_raw(VOL_UNITY, VOL_UNITY), position_to_raw(0.5, VOL_UNITY)]);
        // and undo moves it back
        r.engine.undo();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert_eq!(fader_sends(&r, 0).last().copied(), Some(position_to_raw(VOL_UNITY, VOL_UNITY)), "undo re-synced the fader");
    }

    #[test]
    fn a_strip_under_the_hands_does_not_echo_until_released() {
        let r = rig(1);
        activate(&r);
        pass(&r);
        let sent_before = fader_sends(&r, 0).len();
        // grab (relative: hardware top, UI unity) and sweep while the project also moves
        r.input.device_send(&fader_position(0, 16383));
        pass(&r);
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        assert_eq!(fader_sends(&r, 0).len(), sent_before, "no echo under the hands");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert!(fader_sends(&r, 0).len() > sent_before, "release catches the fader up");
    }

    #[test]
    fn reconnecting_the_surface_port_resends_the_full_state() {
        let r = rig(2);
        activate(&r);
        pass(&r);
        let full_len = log_len(&r);
        // claim released: nothing goes out
        r.out.set_surface_port(None);
        r.out.reconcile();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert_eq!(log_len(&r), full_len);
        assert!(!r.out.surface_connected());
        // claim back: the whole state goes out again
        r.out.set_surface_port(Some(OUT_NAME.to_owned()));
        r.out.reconcile();
        assert!(r.out.surface_connected());
        pass(&r);
        assert!(log_len(&r) > full_len);
        assert_eq!(fader_sends(&r, 0), vec![position_to_raw(VOL_UNITY, VOL_UNITY); 2]);
    }

    #[test]
    fn the_surface_claim_beats_music_routes_and_clock_switches() {
        let r = rig(1);
        activate(&r);
        assert!(r.out.surface_connected());
        // a channel route and a clock switch on the same port must not open a second
        // connection or send into the surface
        r.out.set_routes(vec![(42, OUT_NAME.to_owned())]);
        r.out.set_clock_ports(vec![OUT_NAME.to_owned()]);
        r.out.reconcile();
        assert!(r.out.open_ports().is_empty(), "no music port opened on the surface name");
        assert!(r.out.surface_connected());
        let before = log_len(&r);
        r.out.sink(wave_midi_out::OutMsg { chan: 42, bytes: [0x90, 60, 100] });
        assert_eq!(log_len(&r), before, "music never speaks into the surface");
    }

    #[test]
    fn the_claimed_input_port_is_excluded_from_learn_and_profiles() {
        let r = rig(1);
        assert!(!r.surface.claims("Test MCU In"));
        r.surface.apply_config(McuSurfaceConfig { enabled: true, input: Some(in_device()), output: Some(OUT_NAME.to_owned()) });
        assert!(r.surface.claims("Test MCU In"));
        assert!(!r.surface.claims("Something Else"));
        r.surface.apply_config(McuSurfaceConfig::default());
        assert!(!r.surface.claims("Test MCU In"), "disabled claims nothing");
    }

    #[test]
    fn a_device_handshake_gets_the_challenge_response() {
        let r = rig(1);
        activate(&r);
        let serial = *b"0000abc";
        let challenge = [0x11u8, 0x22, 0x33, 0x44];
        let mut frame = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0x01];
        frame.extend_from_slice(&serial);
        frame.extend_from_slice(&challenge);
        frame.push(0xF7);
        r.input.device_send(&frame);
        pass(&r);
        let expect = wave_mcu::host_connection_reply(&serial, &connection_response(&challenge));
        assert!(r.log.lock().iter().any(|(p, b)| p == OUT_NAME && b == &expect));
    }

    #[test]
    fn a_fresh_insert_appears_on_the_bank_without_pressing_anything() {
        let r = rig(2);
        activate(&r);
        pass(&r);
        // a fresh insert lands at the end of the visible order: page 1 of this project
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(5_000, 0.25) }], false, None, Some("add")).unwrap();
        r.surface.on_state(&r.engine.state());
        press(&r, Button::BankRight);
        assert_eq!(r.surface.st.lock().sent.bank[0], Some(5_000));
        assert_eq!(fader_sends(&r, 0).last().copied(), Some(position_to_raw(0.25, VOL_UNITY)), "the new strip's fader was told");
    }

    #[test]
    fn removing_inserts_mid_session_repages_safely() {
        let r = rig(10);
        activate(&r);
        press(&r, Button::BankRight);
        assert_eq!(r.surface.st.lock().sent.bank[0], Some(9));
        // remove insert 9 (the page's first): the window shows 10..16, no panic
        r.engine.apply_labeled(&[Op::RemoveInsert { id: 9 }], false, None, Some("del")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        let bank = r.surface.st.lock().sent.bank;
        assert_eq!(bank, [Some(10), None, None, None, None, None, None, None]);
    }

    #[test]
    fn an_insert_removed_mid_sweep_is_not_resurrected_by_the_next_fader_move() {
        let r = rig(2);
        activate(&r);
        // a sweep opens on strip 0 (insert 1)
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        // the insert is removed while the hardware holds (a UI delete, an undo, a script)
        r.engine.apply_labeled(&[Op::RemoveInsert { id: 1 }], false, None, Some("del")).unwrap();
        r.surface.on_state(&r.engine.state());
        // the next move must let go, not re-create the gone insert (`putInsert` upserts)
        r.input.device_send(&fader_position(0, 15600));
        pass(&r);
        let p = r.engine.project();
        assert!(!p.inserts.iter().any(|m| m.id == 1), "the removed insert stayed gone");
        assert!(r.surface.st.lock().gestures[0].is_none(), "the strip let go");
        assert!(!r.engine.in_gesture(), "the interrupted sweep closed its undo step");
    }

    #[test]
    fn a_config_reset_mid_sweep_closes_the_undo_gesture() {
        let r = rig(2);
        activate(&r);
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        assert!(r.surface.st.lock().holds_gesture);
        // re-applying the config (a Settings save) mid-sweep must not leak the open undo
        // gesture: a leak would swallow the one-undo-step property of every later sweep
        r.surface.apply_config(r.surface.config());
        assert!(!r.engine.in_gesture(), "no engine gesture left open");
        assert!(!r.surface.st.lock().holds_gesture);
        // and a fresh sweep afterwards still undoes as one step
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        r.input.device_send(&fader_position(0, 16000));
        pass(&r);
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        r.engine.undo();
        assert!((insert_vol(&r, 1) - VOL_UNITY).abs() < 1e-4, "the fresh sweep undid as one step");
    }

    #[test]
    fn the_master_fader_does_not_echo_while_under_the_hands() {
        let r = rig(1);
        activate(&r);
        pass(&r);
        let before = fader_sends(&r, MASTER_STRIP).len();
        r.input.device_send(&fader_position(MASTER_STRIP, 16383));
        pass(&r);
        r.input.device_send(&fader_position(MASTER_STRIP, 15000));
        pass(&r);
        assert_eq!(fader_sends(&r, MASTER_STRIP).len(), before, "no echo under the hands");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert!(fader_sends(&r, MASTER_STRIP).len() > before, "release catches the master up");
    }

    #[test]
    fn a_fader_suppressed_under_the_hands_catches_up_after_unrelated_traffic() {
        let r = rig(2);
        activate(&r);
        pass(&r);
        // strip 0 grabs; while it sweeps, a UI edit to ANOTHER strip marks the diff pass
        // dirty — the suppressed fader must not then be recorded as already sent
        r.input.device_send(&fader_position(0, 16383));
        pass(&r);
        let before = fader_sends(&r, 0).len();
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(2, 1.0) }], false, None, Some("ui")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r); // strip 1's fader goes out; strip 0 stays silent under the hands
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert!(fader_sends(&r, 0).len() > before, "the suppressed fader caught up on release");
    }

    #[test]
    fn an_undo_mid_sweep_starts_a_fresh_gesture_on_the_next_move() {
        let r = rig(1);
        // a second undo step, so the undo below does not remove the insert itself
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, 0.999) }], false, None, Some("seed")).unwrap();
        activate(&r);
        r.input.device_send(&fader_position(0, 14383));
        pass(&r);
        // the user undoes while the hardware holds: undo takes back the in-progress sweep
        // (leaving the seed edit below intact) and continues the gesture from there
        r.engine.undo();
        assert!((insert_vol(&r, 1) - 0.999).abs() < 1e-4, "undo mid-sweep takes back the sweep, not the seed edit");
        r.surface.on_state(&r.engine.state());
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        r.input.device_send(&fader_position(0, 15600));
        pass(&r);
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        // the post-undo moves are ONE undo step back to the undone value — not one step
        // per move — and the seed edit below survives until its own undo
        r.engine.undo();
        assert!((insert_vol(&r, 1) - 0.999).abs() < 1e-4, "the fresh sweep undid as one step");
        r.engine.undo();
        assert!((insert_vol(&r, 1) - VOL_UNITY).abs() < 1e-4, "the seed edit below undid on the next step");
    }

    #[test]
    fn a_relative_sweep_rebases_its_pickup_anchor_after_undo_moves_the_volume() {
        let r = rig(1);
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, 0.95) }], false, None, Some("high")).unwrap();
        activate(&r);
        // grab far from 0.95 (relative pickup) and move slightly
        r.input.device_send(&fader_position(0, 2000));
        pass(&r);
        r.input.device_send(&fader_position(0, 2200));
        pass(&r);
        // undo twice: once takes back the sweep (back to 0.95), once takes back "high" (back to VOL_UNITY)
        r.engine.undo();
        r.engine.undo();
        assert!((insert_vol(&r, 1) - VOL_UNITY).abs() < 1e-4);
        r.surface.on_state(&r.engine.state());
        // nudging the fader must rebase onto VOL_UNITY instead of jumping back to 0.95
        r.input.device_send(&fader_position(0, 2300));
        pass(&r);
        assert!((insert_vol(&r, 1) - VOL_UNITY).abs() < 0.05, "rebased pickup stayed near VOL_UNITY, got {}", insert_vol(&r, 1));
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
    }

    #[test]
    fn a_mute_pressed_mid_sweep_survives_the_next_fader_move() {
        let r = rig(2);
        activate(&r);
        r.input.device_send(&fader_position(0, 14383));
        pass(&r);
        // the UI mutes the insert while the sweep holds
        let mut m = plain_insert(1, VOL_UNITY);
        m.muted = true;
        r.engine.apply_labeled(&[Op::PutInsert { insert: m }], false, None, Some("ui mute")).unwrap();
        r.surface.on_state(&r.engine.state());
        // the next move applies the volume onto the record as the project has it NOW —
        // a cached record would cancel the mute with the next `putInsert`
        r.input.device_send(&fader_position(0, 15600));
        pass(&r);
        let p = r.engine.project();
        let m = p.inserts.iter().find(|m| m.id == 1).unwrap();
        assert!(m.muted, "the mute pressed mid-sweep survived the fader move");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
    }

    #[test]
    fn the_idle_timer_never_ends_a_gesture_the_surface_no_longer_owns() {
        let r = rig(1);
        // a second undo step, so the undo below does not remove the insert itself
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, 0.999) }], false, None, Some("seed")).unwrap();
        activate(&r);
        r.input.device_send(&fader_position(0, 14383));
        pass(&r);
        assert!(r.surface.st.lock().holds_gesture);
        // undo closes the surface's gesture under it; a UI drag then opens its own
        r.engine.undo();
        r.engine.begin_gesture(Some("ui drag".into()));
        // the idle pass must not fold the UI drag shut with the surface's stale cleanup
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        assert!(r.engine.in_gesture(), "the UI drag survived the surface's idle pass");
        r.engine.end_gesture();
    }

    #[test]
    fn a_gesture_token_is_never_reused_across_an_undo_on_an_empty_stack() {
        // the project ships without undo steps (rig_project): an undo now clears any live
        // gesture WITHOUT moving the revision, so the gesture id must not be the revision
        let r = rig(1);
        activate(&r);
        r.input.device_send(&fader_position(0, 14383));
        pass(&r);
        assert!(r.surface.st.lock().holds_gesture);
        let stale = r.surface.st.lock().gesture_token;
        let rev_before = r.engine.revision();
        // undo with an empty stack leaves the revision unchanged
        r.engine.undo();
        assert_eq!(r.engine.revision(), rev_before, "empty-stack undo leaves revision unchanged");
        // a UI drag opens the next gesture: it must get a DIFFERENT token than the
        // dropped one, or the stale sweep would ride (and later end) the UI drag
        r.engine.begin_gesture(Some("ui drag".into()));
        let fresh = r.engine.gesture_token();
        assert_ne!(stale, fresh, "a new gesture never inherits a dropped gesture's token");
        // the stale sweep lets go on its next move instead of riding the UI drag
        r.surface.on_state(&r.engine.state());
        r.input.device_send(&fader_position(0, 15000));
        pass(&r);
        assert!(r.surface.st.lock().gestures[0].is_none(), "the stale sweep released");
        assert!(r.engine.in_gesture(), "the UI drag still stands");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        assert!(r.engine.in_gesture(), "the idle pass did not fold the UI drag shut");
        r.engine.end_gesture();
    }

    #[test]
    fn a_touched_fader_does_not_echo_until_the_hand_leaves() {
        let r = rig(1);
        activate(&r);
        pass(&r);
        let before = fader_sends(&r, 0).len();
        // a hand lands on the fader (the touch press), then the UI moves the volume: no
        // motor echo while the touch holds — not even after the idle timeout
        r.input.device_send(&[0x90, 0x68, 0x7F]);
        pass(&r);
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, 0.5) }], false, None, Some("ui")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert_eq!(fader_sends(&r, 0).len(), before, "no motor echo while touched");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        pass(&r);
        assert_eq!(fader_sends(&r, 0).len(), before, "still silent while the hand holds");
        // the hand leaves: the fader catches up
        r.input.device_send(&[0x80, 0x68, 0x00]);
        pass(&r);
        assert!(fader_sends(&r, 0).len() > before, "release catches the fader up");
    }

    #[test]
    fn two_transport_presses_in_one_batch_toggle_twice() {
        let r = rig(1);
        activate(&r);
        // both presses drain in one pass: each queues an intent, and the actions run in
        // button order with each toggle resolved when it runs (deciding at press time
        // would queue two identical actions — twice the same value leaves the flag on)
        for _ in 0..2 {
            r.input.device_send(&[0x90, Button::Record.note(), 0x7F]);
            r.input.device_send(&[0x80, Button::Record.note(), 0x00]);
        }
        pass(&r);
        assert_eq!(r.tq.lock().len(), 2, "both intents queued before any action ran");
        flush_transport(&r);
        assert!(!r.engine.transport().rec, "two record presses in one batch toggle twice");
        for _ in 0..2 {
            r.input.device_send(&[0x90, Button::Play.note(), 0x7F]);
            r.input.device_send(&[0x80, Button::Play.note(), 0x00]);
        }
        pass(&r);
        flush_transport(&r);
        assert!(!r.engine.transport().playing, "two play presses in one batch toggle twice");
    }

    #[test]
    fn bytes_queued_by_a_retired_connection_never_execute() {
        let r = rig(2);
        activate(&r);
        // a press queues in the inbox, but the surface is disabled before the driver runs
        r.input.device_send(&[0x90, Button::Mute(0).note(), 0x7F]);
        r.surface.apply_config(McuSurfaceConfig::default());
        assert!(r.surface.inbox.lock().is_empty(), "the disabled surface revoked the queued bytes");
        pass(&r);
        assert!(!r.engine.project().inserts.iter().find(|m| m.id == 1).unwrap().muted, "the retired press never executed");
        // and re-enabling cannot resurrect them either
        r.surface.apply_config(McuSurfaceConfig { enabled: true, input: Some(in_device()), output: Some(OUT_NAME.to_owned()) });
        r.surface.reconcile_input();
        pass(&r);
        assert!(!r.engine.project().inserts.iter().find(|m| m.id == 1).unwrap().muted, "the re-enabled surface stayed clean");
    }

    #[test]
    fn an_input_back_under_a_new_id_is_reopened() {
        let r = rig(1);
        activate(&r);
        assert_eq!(r.surface.st.lock().conn.as_ref().map(|(d, _)| d.id.clone()), Some("in1".into()));
        // the port vanishes and comes back under a new id with the same name (the USB
        // slot moved): the held connection is stale and must be replaced, not kept
        *r.input.devices.lock() = vec![MidiDevice { id: "in2".into(), name: "Test MCU In".into() }];
        r.surface.reconcile_input();
        assert_eq!(r.surface.st.lock().conn.as_ref().map(|(d, _)| d.id.clone()), Some("in2".into()), "the replacement was opened");
    }

    #[test]
    fn touch_release_resends_fader_even_when_target_matches_last_sent() {
        let r = rig(1);
        activate(&r);
        pass(&r);
        let before = fader_sends(&r, 0).len();
        // hand grabs fader, UI moves away and back to unity while held: sent.faders[0] still
        // matches target, yet releasing touch must still push the position back to the motor
        r.input.device_send(&[0x90, 0x68, 0x7F]);
        pass(&r);
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, 0.4) }], false, None, Some("ui")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        r.engine.apply_labeled(&[Op::PutInsert { insert: plain_insert(1, VOL_UNITY) }], false, None, Some("ui")).unwrap();
        r.surface.on_state(&r.engine.state());
        pass(&r);
        assert_eq!(fader_sends(&r, 0).len(), before, "no echo while touched");
        r.input.device_send(&[0x80, 0x68, 0x00]);
        pass(&r);
        assert!(fader_sends(&r, 0).len() > before, "touch release catches the motor up");
    }

    #[test]
    fn handshake_echoes_device_id_and_flushes_when_output_connects() {
        let r = rig(1);
        r.surface.apply_config(McuSurfaceConfig { enabled: true, input: Some(in_device()), output: Some(OUT_NAME.to_owned()) });
        r.surface.reconcile_input(); // input open, output NOT reconciled yet
        r.surface.on_state(&r.engine.state());
        let serial = *b"lc00001";
        let challenge = [0x11u8, 0x22, 0x33, 0x44];
        let mut frame = vec![0xF0, 0x00, 0x00, 0x66, wave_mcu::DEVICE_LOGIC_CONTROL, 0x01];
        frame.extend_from_slice(&serial);
        frame.extend_from_slice(&challenge);
        frame.push(0xF7);
        r.input.device_send(&frame);
        pass(&r);
        assert!(r.log.lock().is_empty(), "output not connected yet");
        r.out.reconcile();
        pass(&r);
        let expect = host_connection_reply_for(wave_mcu::DEVICE_LOGIC_CONTROL, &serial, &connection_response(&challenge));
        assert!(r.log.lock().iter().any(|(p, b)| p == OUT_NAME && b == &expect), "pending handshake flushed with Logic Control id");
    }

    #[test]
    fn fader_move_joins_live_ui_gesture_without_claiming_ownership() {
        let r = rig(1);
        activate(&r);
        r.engine.begin_gesture(Some("UI drag".into()));
        r.input.device_send(&fader_position(0, 12000));
        pass(&r);
        assert!(!r.surface.st.lock().holds_gesture, "surface joined the UI gesture instead of claiming ownership");
        r.surface.end_idle_gestures(Instant::now() + GESTURE_IDLE + Duration::from_millis(1));
        assert!(r.engine.in_gesture(), "idle timeout left the UI drag open");
        r.engine.end_gesture();
    }

    #[test]
    fn end_gesture_if_token_atomically_leaves_a_newer_ui_gesture_open() {
        let r = rig(1);
        activate(&r);
        r.input.device_send(&fader_position(0, 14383));
        pass(&r);
        let stale = r.surface.st.lock().gesture_token.expect("surface opened a gesture");
        // a UI drag opens a new gesture (banking the surface's one and advancing gesture_seq)
        r.engine.begin_gesture(Some("UI drag".into()));
        let ui_token = r.engine.gesture_token().expect("UI drag token");
        assert_ne!(stale, ui_token);
        assert!(!r.engine.end_gesture_if_token(stale), "stale token cannot close the UI drag");
        assert_eq!(r.engine.gesture_token(), Some(ui_token), "UI drag stays live");
        assert!(r.engine.end_gesture_if_token(ui_token), "matching token closes its own gesture");
        assert!(!r.engine.in_gesture());
    }

    #[test]
    fn record_then_play_waits_for_slow_input_open_in_fifo_worker() {
        let r = rig(1);
        activate(&r);
        let (input_started_tx, input_started_rx) = std::sync::mpsc::channel::<()>();
        let (release_input_tx, release_input_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let ord = Arc::clone(&order);
        let eng = Arc::clone(&r.engine);
        r.surface.set_transport_hook(spawn_transport_worker(Arc::clone(&r.engine), move |act| match act {
            ResolvedTransport::Record(on) => {
                eng.set_transport(None, None, Some(on), None);
                ord.lock().push("rec_start");
                let _ = input_started_tx.send(());
                // simulate a slow audio.set_input(true) opening the mic
                let _ = release_input_rx.recv();
                ord.lock().push("rec_input_ready");
            }
            ResolvedTransport::Play(from) => {
                assert!(eng.transport().rec, "record must already be armed before play starts");
                eng.play(from);
                ord.lock().push("play");
                let _ = done_tx.send(());
            }
            ResolvedTransport::Stop => {
                let _ = eng.stop();
            }
        }));
        // queue Record then Play in one driver pass
        r.input.device_send(&[0x90, Button::Record.note(), 0x7F]);
        r.input.device_send(&[0x80, Button::Record.note(), 0x00]);
        r.input.device_send(&[0x90, Button::Play.note(), 0x7F]);
        r.input.device_send(&[0x80, Button::Play.note(), 0x00]);
        pass(&r);
        input_started_rx.recv_timeout(Duration::from_secs(2)).expect("record started");
        // while input opening is blocked, Play must NOT have run yet
        std::thread::sleep(Duration::from_millis(30));
        assert!(!r.engine.transport().playing, "play waited while record opened input");
        assert_eq!(*order.lock(), vec!["rec_start"]);
        // let input open complete: Play runs immediately after
        release_input_tx.send(()).unwrap();
        done_rx.recv_timeout(Duration::from_secs(2)).expect("play finished after record");
        assert!(r.engine.transport().playing);
        assert_eq!(*order.lock(), vec!["rec_start", "rec_input_ready", "play"]);
    }

    #[test]
    fn reopening_same_surface_port_after_disconnect_race_resends_full_state() {
        let r = rig(2);
        activate(&r);
        pass(&r);
        let initial_sends = fader_sends(&r, 0).len();
        assert_eq!(initial_sends, 1);
        // device vanishes WITHOUT changing the claim; watcher drops the handle and bumps gen
        r.out_present.store(false, Ordering::Relaxed);
        r.out.reconcile();
        assert!(!r.out.surface_connected());
        // simulate the race where a feedback pass saw the post-removal generation and cleared
        // full_resend while the port was dying
        {
            let mut st = r.surface.st.lock();
            st.out_gen = r.out.surface_generation();
            st.full_resend = false;
        }
        // same device comes back under the unchanged claim: opening from None bumps gen again
        r.out_present.store(true, Ordering::Relaxed);
        r.out.reconcile();
        assert!(r.out.surface_connected());
        pass(&r);
        assert_eq!(fader_sends(&r, 0).len(), initial_sends + 1, "reopening from None forced a full resend");
    }
}
