//! MCU control surfaces (Mackie Control Universal): a device in Mackie mode drives the
//! mixer and the transport like a mixing desk, and the app writes its faders and LEDs back
//! (PR #738). One engine owns the claimed in/out port pair:
//!
//! * **Hardware → project.** Fader moves land as `putInsert` patches through an engine
//!   gesture — one undo step per hardware gesture, with FL pickup when the hardware fader
//!   sits far from the UI value (the first gesture is relative to where it was grabbed).
//!   Mute/solo/rec-arm/select are ordinary op batches. The bank pages the Mixer's visible
//!   insert order (`project.inserts`, master first); the master insert rides fader 9.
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
use std::sync::atomic::{AtomicBool, Ordering};
use wave_engine::{Engine, Id, Insert, Op, StateDto, Track, VOL_UNITY};
use wave_mcu::{
    connection_response, fader_position, host_connection_reply, led, position_to_raw, raw_to_position, Button, Decoder, Event, Led,
    MASTER_STRIP, RAW_UNITY, STRIPS,
};
use wave_midi_in::{Backend, Connection, MidiDevice, RawSink};
use wave_midi_out::MidiOutManager;

/// UI notifications from the surface engine (`"mcu-select"`): the app hands Tauri's emit
/// in, tests record.
type Emit = Box<dyn Fn(&str, serde_json::Value) + Send + Sync>;

/// A fader gesture ends this long after its last move (the CC burst commit uses 400 ms).
const GESTURE_IDLE: Duration = Duration::from_millis(350);
/// How far the hardware fader may sit from the UI value and still take the value it is at
/// directly (a hair of travel) instead of picking up relatively (FL Studio).
const PICKUP: f32 = 0.06;
/// The surface port is claimed for these roles at once: faders (all nine strips), bank
/// paging, mute/solo/rec-arm/select, transport.
const FEEDBACK_HZ_MS: u64 = 33;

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

/// One strip's open fader gesture: where the hardware was grabbed, where the value started,
/// and the insert as the last move applied it (`putInsert` replaces the whole record; the
/// fx in the payload are ignored for an existing insert, and a concurrent edit of the same
/// insert's other fields loses to the next move — the same last-wins as a second mouse on
/// one fader).
struct StripGesture {
    insert: Insert,
    base_vol: f32,
    base_raw: u16,
    /// False when the grab point matched the UI within [`PICKUP`]: the fader speaks for
    /// itself. True when the gesture picks up relative to the grab point instead.
    relative: bool,
    last_move: Instant,
}

struct St {
    cfg: McuSurfaceConfig,
    /// The bank page over `inserts[1..]` (session-scoped, never in the project).
    page: usize,
    selected: Option<Id>,
    /// The open input port; dropping the connection closes it.
    conn: Option<(MidiDevice, Connection)>,
    decoder: Decoder,
    gestures: [Option<StripGesture>; 9],
    /// Whether this engine opened the engine-level gesture (a UI drag holds its own; its
    /// moves merge into it and this engine must not end it).
    holds_gesture: bool,
    snap: Option<Snap>,
    full_resend: bool,
    was_connected: bool,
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
    inbox: Arc<Mutex<VecDeque<Vec<u8>>>>,
    st: Mutex<St>,
    /// True while this engine's own thread is inside an engine call (its ops fire
    /// `on_change`, whose listener calls [`Self::on_state`] on the same thread — without
    /// the flag that listener would block on the state lock this thread already holds).
    busy: AtomicBool,
}

impl SurfaceEngine {
    pub fn new(engine: Arc<Engine>, midi_out: Arc<MidiOutManager>, midi_in: Arc<dyn Backend>, emit: Emit) -> Arc<Self> {
        Arc::new(Self {
            engine,
            midi_out,
            midi_in,
            emit,
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            busy: AtomicBool::new(false),
            st: Mutex::new(St {
                cfg: McuSurfaceConfig::default(),
                page: 0,
                selected: None,
                conn: None,
                decoder: Decoder::new(),
                gestures: Default::default(),
                holds_gesture: false,
                snap: None,
                full_resend: false,
                was_connected: false,
                sent: Mirror::quiet(),
            }),
        })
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
                    if tick.is_multiple_of(30) {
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
        }
        st.cfg = cfg.clone();
        st.page = 0;
        if st.holds_gesture {
            self.end_engine_gesture(&mut st); // the open undo step must not leak past the reset
        }
        st.gestures = Default::default();
        st.full_resend = true;
        self.midi_out.set_surface_port(cfg.enabled.then_some(cfg.output).flatten());
    }

    pub fn config(&self) -> McuSurfaceConfig {
        self.st.lock().cfg.clone()
    }

    pub fn status(&self) -> SurfaceStatus {
        let st = self.st.lock();
        SurfaceStatus { enabled: st.cfg.enabled, input_connected: st.conn.is_some(), output_connected: self.midi_out.surface_connected() }
    }

    /// Whether this engine claims `name` as its input port: the exclusion MIDI learn, the
    /// transport profiles and the keyboard picker consult.
    pub fn claims(&self, name: &str) -> bool {
        let st = self.st.lock();
        st.cfg.enabled && st.cfg.input.as_ref().map(|d| d.name == name).unwrap_or(false)
    }

    /// The UI selected a mixer insert (or cleared it): the Select LEDs follow.
    pub fn set_selected(&self, id: Option<Id>) {
        let mut st = self.st.lock();
        st.selected = id;
    }

    /// Every state event lands here (UI edits, undo/redo, automation, the surface's own
    /// writes): a small snapshot for the next diff pass. Never sends synchronously. Calls
    /// from this engine's own engine-writes are ignored — [`Self::drain_and_speak`] takes
    /// a fresh snapshot itself once its ops are done.
    pub fn on_state(&self, dto: &StateDto) {
        if self.busy.load(Ordering::Relaxed) {
            return;
        }
        self.st.lock().snap = Some(Snap::of(dto));
    }

    // --------------------------------------------------------- device → project

    /// Opens the configured input port when it appears, drops it when it vanishes. Runs
    /// about once a second; silent when the device is absent.
    fn reconcile_input(&self) {
        let inbox = Arc::clone(&self.inbox);
        let sink: RawSink = Box::new(move |bytes| {
            let mut q = inbox.lock();
            if q.len() < 256 {
                q.push_back(bytes.to_vec());
            }
        });
        let mut st = self.st.lock();
        let Some(wanted) = (st.cfg.enabled).then(|| st.cfg.input.clone()).flatten() else {
            st.conn = None;
            return;
        };
        let listed = self.midi_in.list();
        let healthy = match &st.conn {
            Some((cur, _)) => {
                let same = |d: &MidiDevice| d.id == cur.id || d.name == cur.name;
                listed.iter().any(same) && (cur.id == wanted.id || cur.name == wanted.name)
            }
            None => false,
        };
        if healthy {
            return;
        }
        // by id first, else by one unambiguous name (ids move between USB slots)
        let found = listed
            .iter()
            .find(|d| d.id == wanted.id)
            .or_else(|| {
                let mut same = listed.iter().filter(|d| d.name == wanted.name);
                let first = same.next()?;
                same.next().is_none().then_some(first)
            })
            .cloned();
        match found {
            Some(dev) => match self.midi_in.connect(&dev.id, sink) {
                Ok(conn) => {
                    st.conn = Some((dev, conn));
                    st.decoder.clear();
                    st.full_resend = true; // the device (re)joined and knows nothing
                }
                Err(e) => log::debug!("MCU surface port {}: {e}", dev.name),
            },
            None => st.conn = None,
        }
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
            let mut q = self.inbox.lock();
            let drained: Vec<Vec<u8>> = q.drain(..).collect();
            drop(q);
            let mut events = Vec::new();
            for bytes in drained {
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
                        if pressed {
                            self.on_button(&mut st, button);
                        }
                    }
                    Event::HostConnectionQuery { serial, challenge } => {
                        // genuine Mackie units wait for this before they trust the host
                        self.midi_out.surface_sink(&host_connection_reply(&serial, &connection_response(&challenge)));
                    }
                    _ => {}
                }
            }
            self.busy.store(false, Ordering::Relaxed);
            st.snap = Some(Snap::of(&self.engine.state())); // the writes just changed the project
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
            // gesture (ours only when none was open — a UI drag keeps its own)
            let Some(snap) = st.snap.clone() else { return };
            let Some((_, ui_vol, _, _)) = snap.inserts.iter().find(|(id, ..)| *id == insert_id) else { return };
            let ui_pos = *ui_vol;
            let hw_pos = raw_to_position(raw, VOL_UNITY);
            let relative = (hw_pos - ui_pos).abs() > PICKUP;
            if !st.holds_gesture && !self.engine.in_gesture() {
                self.engine.begin_gesture(Some("Control surface fader".into()));
                st.holds_gesture = true;
            }
            let project = self.engine.project();
            let Some(m) = project.inserts.iter().find(|m| m.id == insert_id) else { return };
            st.gestures[slot] =
                Some(StripGesture { insert: m.clone(), base_vol: ui_pos, base_raw: raw, relative, last_move: Instant::now() });
            return self.apply_fader(st, slot, raw);
        };
        let g = StripGesture { last_move: Instant::now(), ..g };
        // the strip keeps driving what it grabbed: an undo, a removal or a re-page mid
        // gesture (the bank moved under it) makes it let go — applying anyway would
        // resurrect the gone insert, because `putInsert` upserts
        if insert_id != g.insert.id {
            self.release_gesture(st, slot);
            return;
        }
        st.gestures[slot] = Some(g);
        self.apply_fader(st, slot, raw);
    }

    /// The value this gesture says the fader is at now, applied as a transient op batch.
    fn apply_fader(&self, st: &mut St, slot: usize, raw: u16) {
        let Some(g) = st.gestures[slot].as_mut() else { return };
        let value = if g.relative {
            let travel = raw_to_position(raw, VOL_UNITY) - raw_to_position(g.base_raw, VOL_UNITY);
            (g.base_vol + travel).clamp(0.0, 1.0)
        } else {
            raw_to_position(raw, VOL_UNITY)
        };
        g.insert.vol = value;
        let insert = g.insert.clone();
        if self.engine.apply_labeled(&[Op::PutInsert { insert }], true, None, None).is_err() {
            // the insert vanished mid-gesture (an undo, a script): the strip lets go
            self.release_gesture(st, slot);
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

    /// Closes the engine-level undo gesture this engine opened. Its ops fire `on_change`
    /// on this very thread: the listener must see `busy` and not block on the state lock.
    fn end_engine_gesture(&self, st: &mut St) {
        st.holds_gesture = false;
        self.busy.store(true, Ordering::Relaxed);
        self.engine.end_gesture();
        self.busy.store(false, Ordering::Relaxed);
        st.snap = Some(Snap::of(&self.engine.state()));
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
                let Some(snap) = st.snap.clone() else { return };
                if snap.playing {
                    let _ = self.engine.stop();
                } else {
                    self.engine.play(snap.start_beat);
                }
            }
            Button::Stop => {
                let _ = self.engine.stop();
            }
            Button::Record => {
                let Some(snap) = st.snap.clone() else { return };
                self.engine.set_transport(None, None, Some(!snap.rec), None);
            }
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

    fn page_count(&self, st: &St) -> usize {
        let Some(snap) = st.snap.as_ref() else { return 0 };
        snap.inserts.len().saturating_sub(1).div_ceil(STRIPS)
    }

    /// One insert field edit as its own undo step (a button press is a click, not a drag).
    fn patch_insert(&self, id: Id, label: &str, f: impl FnOnce(&mut Insert)) {
        let mut p = self.engine.project();
        let Some(m) = p.inserts.iter_mut().find(|m| m.id == id) else { return };
        f(m);
        let insert = m.clone();
        let _ = self.engine.apply_labeled(&[Op::PutInsert { insert }], false, None, Some(label));
    }

    /// FL's solo from a strip: this insert alone; while it is the only soloed one, the same
    /// press releases every solo.
    fn exclusive_solo(&self, id: Id) {
        let p = self.engine.project();
        let Some(m) = p.inserts.iter().find(|m| m.id == id) else { return };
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
        if !ops.is_empty() {
            let _ = self.engine.apply_labeled(&ops, false, None, Some("Solo"));
        }
    }

    /// The Rec button arms (or disarms) every playlist track that plays into the insert:
    /// `arm` is a track property, the insert only carries the routing. LED = any of them
    /// armed.
    fn toggle_arm(&self, id: Id) {
        let p = self.engine.project();
        let routed: Vec<&Track> = p.tracks.iter().filter(|t| t.insert == id).collect();
        if routed.is_empty() {
            return; // no track there to arm: the button is inert, like a disabled control
        }
        let arm = !routed.iter().any(|t| t.arm);
        let ops: Vec<Op> = routed
            .iter()
            .filter(|t| t.arm != arm)
            .map(|t| {
                let mut next: Track = (**t).clone();
                next.arm = arm;
                Op::PutTrack { track: next }
            })
            .collect();
        if !ops.is_empty() {
            let _ = self.engine.apply_labeled(&ops, false, None, Some("Record arm"));
        }
    }

    // --------------------------------------------------------- project → device

    /// The diffs pass: what the bank shows now against what the device was last told, only
    /// the changes out (the throttle is the pass itself, at [`FEEDBACK_HZ_MS`]).
    fn speak_diffs(&self, st: &mut St) {
        let connected = self.midi_out.surface_connected();
        if connected && !st.was_connected {
            st.full_resend = true; // the port came back: the device knows nothing
        }
        st.was_connected = connected;
        if !connected {
            return;
        }
        let Some(snap) = st.snap.clone() else { return };
        let target = target_mirror(&snap, st.page, st.selected);
        let send_all = st.full_resend || st.sent.bank != target.bank;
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
            // a strip under the user's hand does not echo (the motorized fader moves to the
            // applied value when the gesture ends, pickup included)
            if st.gestures[s].is_some() {
                continue;
            }
            if send_all || st.sent.faders[s] != target.faders[s] {
                self.midi_out.surface_sink(&fader_position(s as u8, target.faders[s]));
                dirty = true;
            }
        }
        // the master strip sits under the same no-echo rule as the bank strips
        if st.gestures[MASTER_STRIP as usize].is_none() && (send_all || st.sent.faders[8] != target.faders[8]) {
            self.midi_out.surface_sink(&fader_position(MASTER_STRIP, target.faders[8]));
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
            st.sent = target;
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

    /// A recording `OutBackend`: every byte the manager sends lands in a shared log.
    struct RecOut {
        log: Log,
    }

    impl OutBackend for RecOut {
        fn list(&self) -> Vec<OutDevice> {
            vec![OutDevice { id: "out1".into(), name: "Test MCU Out".into() }]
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

    /// A scripted `Backend`: the tests push device bytes through the stored sink.
    struct FakeIn {
        sink: Mutex<Option<RawSink>>,
    }

    impl Backend for FakeIn {
        fn list(&self) -> Vec<MidiDevice> {
            vec![MidiDevice { id: "in1".into(), name: "Test MCU In".into() }]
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
        input: Arc<FakeIn>,
        surface: Arc<SurfaceEngine>,
        log: Log,
        emitted: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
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
        let engine = Engine::new(Project::empty(), Arc::new(NoPlugins));
        let ops: Vec<Op> = (1..=n_inserts as u64).map(|i| Op::PutInsert { insert: plain_insert(i, VOL_UNITY) }).collect();
        engine.apply_labeled(&ops, false, None, Some("test")).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let out = MidiOutManager::new(Arc::new(RecOut { log: Arc::clone(&log) }));
        let input = Arc::new(FakeIn { sink: Mutex::new(None) });
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let emitted_cb = Arc::clone(&emitted);
        let surface = SurfaceEngine::new(
            engine.clone(),
            out.clone(),
            input.clone(),
            Box::new(move |ev, v| emitted_cb.lock().push((ev.to_owned(), v))),
        );
        Rig { engine, out, input, surface, log, emitted }
    }

    fn in_device() -> MidiDevice {
        MidiDevice { id: "in1".into(), name: "Test MCU In".into() }
    }
    const OUT_NAME: &str = "Test MCU Out";

    /// Claim both ports, reconcile them, and let the surface see the project once.
    fn activate(r: &Rig) {
        r.surface.apply_config(McuSurfaceConfig { enabled: true, input: Some(in_device()), output: Some(OUT_NAME.to_owned()) });
        r.out.reconcile();
        r.surface.reconcile_input();
        let sink = r.surface.clone();
        r.engine.on_change(move |dto| sink.on_state(dto));
        r.surface.on_state(&r.engine.state());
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
        assert!(r.engine.state().transport.playing);
        press(&r, Button::Play);
        assert!(!r.engine.state().transport.playing, "play toggles");
        press(&r, Button::Record);
        assert!(r.engine.state().transport.rec);
        press(&r, Button::Play);
        press(&r, Button::Stop);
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
        let expect = host_connection_reply(&serial, &connection_response(&challenge));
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
}
