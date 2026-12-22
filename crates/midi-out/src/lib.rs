//! MIDI out (issue #477): the device layer behind Synkopa's MIDI output. The engine's
//! audio thread only pushes timestamped bytes into a ring and its drain thread paces them;
//! this crate receives one message at a time already due, routes it to the right port, and
//! owns every port it opens (one watcher thread, never the audio thread).
//!
//! Routing is two orthogonal things, like every serious DAW ships it: a *route* (a Synkopa
//! channel id → a port by its exact name; a similarly named device never inherits a route)
//! carries the channel's notes, and a per-port *clock* switch carries the transport
//! (`FA`/`FB`/`F8`/`F2`). A stop flush (`FC` + all-notes-off) reaches every open port.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The `chan` of a message that reaches every open port (transport start/stop/position and
/// the stop flush). Anything else is a Synkopa channel id routed by name.
pub const ALL_PORTS: u64 = u64::MAX;

/// One detected output port.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct MidiDevice {
    pub id: String,
    pub name: String,
}

/// The device layer, so tests can drive the manager without hardware (`wave-midi-in`'s
/// `Backend`, on the output side).
pub trait OutBackend: Send + Sync {
    fn list(&self) -> Vec<MidiDevice>;
    /// Opens the port by id. The connection dies with the returned box.
    fn connect(&self, id: &str) -> Result<Box<dyn OutPort>, String>;
}

/// One open output port.
pub trait OutPort: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String>;
}

/// A message already due: where it goes (a Synkopa channel id or [`ALL_PORTS`]) and the
/// bytes to speak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutMsg {
    pub chan: u64,
    pub bytes: [u8; 3],
}

struct Live {
    /// The port's exact name (the route's identity, not the id, which the system re-invents).
    name: String,
    port: Box<dyn OutPort>,
    /// Whether transport sync goes out here.
    clock: bool,
    /// Notes this port heard on and has not heard off, by Synkopa channel: released by the
    /// stop flush, when the channel's route moves, and on reconnect (CC 123 + sustain off
    /// go out first anyway).
    owned: Vec<(u64, u8, u8)>,
    /// A send failed (unplugged, closed by the system): the watcher reconnects by exact name.
    dead: bool,
}

/// The manager the app holds. Clone-free shared state behind one mutex; the watcher thread
/// reconciles open ports with what the routes and the clock switches want.
pub struct MidiOutManager {
    backend: Arc<dyn OutBackend>,
    inner: Mutex<Inner>,
    routes: Mutex<Vec<(u64, String)>>,
    clock: Mutex<Vec<String>>,
    /// The control-surface port (an MCU device in Mackie mode) by exact name. It is claimed
    /// exclusively: a channel route or a clock switch on the same name never opens a second
    /// connection and never sends into it — surface LEDs light on note-ons, so stray music
    /// bytes would fight the surface's own feedback.
    surface: Mutex<Option<String>>,
    /// The open surface port, apart from `ports` so the music flush and note bookkeeping
    /// never touch it.
    surface_live: Mutex<Option<Live>>,
    /// Bumped every time the surface connection instance changes (the claim moved, a
    /// reconnect, a fresh open): a consumer that saw the generation change knows the
    /// device on the other end knows nothing, even when `surface_connected` stayed true
    /// across the swap.
    surface_gen: AtomicU64,
}

struct Inner {
    ports: Vec<Live>,
}

impl MidiOutManager {
    pub fn new(backend: Arc<dyn OutBackend>) -> Arc<Self> {
        Arc::new(Self {
            backend,
            inner: Mutex::new(Inner { ports: vec![] }),
            routes: Mutex::new(vec![]),
            clock: Mutex::new(vec![]),
            surface: Mutex::new(None),
            surface_live: Mutex::new(None),
            surface_gen: AtomicU64::new(0),
        })
    }

    /// The output ports the system offers right now.
    pub fn list(&self) -> Vec<MidiDevice> {
        self.backend.list()
    }

    /// The project's channel routes (chan id → port name, exact). The app re-pushes on
    /// every state change. A channel whose route moved releases what it still holds on the
    /// OLD port first — its note-off will now arrive somewhere else, and the old port must
    /// not keep the note hanging behind it.
    pub fn set_routes(&self, routes: Vec<(u64, String)>) {
        let old = std::mem::replace(&mut *self.routes.lock(), routes.clone());
        let mut inner = self.inner.lock();
        for (chan, old_dev) in &old {
            let moved = routes.iter().find(|(id, _)| id == chan).map(|(_, d)| d.as_str()) != Some(old_dev.as_str());
            if !moved {
                continue;
            }
            let Some(live) = inner.ports.iter_mut().find(|l| &l.name == old_dev) else { continue };
            let Live { port, owned, .. } = live;
            let mut keep = Vec::new();
            for (sc, mch, key) in owned.drain(..) {
                if sc == *chan {
                    let _ = port.send(&[0x80 | mch, key, 0]);
                } else {
                    keep.push((sc, mch, key));
                }
            }
            *owned = keep;
        }
    }

    /// The ports transport sync goes out on (by exact name).
    pub fn set_clock_ports(&self, names: Vec<String>) {
        *self.clock.lock() = names;
    }

    /// Claims (or releases) the control-surface port by exact name. The watcher picks the
    /// change up on its next pass; the caller reconciles to apply it at once.
    pub fn set_surface_port(&self, name: Option<String>) {
        let mut claim = self.surface.lock();
        if *claim != name {
            *claim = name;
            self.surface_gen.fetch_add(1, Ordering::Relaxed); // the connection instance changes with the claim
        }
    }

    /// The claimed surface port's name, if any (exclusion checks, the status line).
    pub fn surface_port(&self) -> Option<String> {
        self.surface.lock().clone()
    }

    /// Which connection instance the surface sits on right now. It changes with the claim
    /// and on every (re)connect — the surface engine re-sends its whole state when it
    /// moves, because the device on that connection knows nothing.
    pub fn surface_generation(&self) -> u64 {
        self.surface_gen.load(Ordering::Relaxed)
    }

    /// Whether the surface port is open and taking bytes: the live connection exists, is
    /// alive, and IS the claimed port (a claim that moved leaves the old connection open
    /// until the watcher's next pass — it is not the surface's port anymore, and neither
    /// readiness nor feedback may ride it).
    pub fn surface_connected(&self) -> bool {
        let name = self.surface.lock().clone();
        let live = self.surface_live.lock();
        match (name.as_deref(), live.as_ref()) {
            (Some(claim), Some(l)) => !l.dead && l.name == claim,
            _ => false,
        }
    }

    /// Raw bytes to the claimed surface port only — pitch bends, note-on LEDs, whole SysEx
    /// frames (the music `sink` carries fixed 3-byte messages and never touches this port).
    pub fn surface_sink(&self, bytes: &[u8]) {
        let name = self.surface.lock().clone();
        let mut live = self.surface_live.lock();
        if let (Some(claim), Some(l)) = (name.as_deref(), live.as_mut()) {
            if l.name != claim {
                return; // the claim moved: the old connection is retired, never spoken to
            }
            if l.port.send(bytes).is_err() {
                l.dead = true; // the watcher reconnects; the engine re-sends on the generation change
            }
        }
    }

    /// One already-due message from the engine's drain thread. Send errors park the port
    /// (the watcher reconnects it); a full write never blocks the caller for long.
    pub fn sink(&self, msg: OutMsg) {
        // the surface claim is read before the ports, never nested with them
        let surface_name = self.surface.lock().clone();
        let mut inner = self.inner.lock();
        match msg.chan {
            ALL_PORTS => {
                // Only clock-enabled ports follow transport. Every routed port still releases
                // notes and sustain when playback stops.
                let flush = msg.bytes[0] & 0xF0 == 0xB0;
                for live in inner.ports.iter_mut() {
                    if flush || live.clock {
                        Self::deliver(live, &msg.bytes);
                    }
                }
                // the stop flush also releases what the gear still holds
                if msg.bytes[0] == 0xFC {
                    for live in inner.ports.iter_mut() {
                        live.owned.clear();
                    }
                }
            }
            chan => {
                let name = self.routes.lock().iter().find(|(id, _)| *id == chan).map(|(_, n)| n.clone());
                let Some(name) = name else { return };
                if surface_name.as_deref() == Some(name.as_str()) {
                    return; // music never speaks into the control surface
                }
                if let Some(live) = inner.ports.iter_mut().find(|l| l.name == name) {
                    // the book: note-ons the port holds (by Synkopa channel), dropped by
                    // their note-offs
                    if msg.bytes[0] & 0xF0 == 0x90 {
                        live.owned.push((msg.chan, msg.bytes[0] & 0x0F, msg.bytes[1]));
                    } else if msg.bytes[0] & 0xF0 == 0x80 {
                        live.owned.retain(|(_, n, k)| !(*n == msg.bytes[0] & 0x0F && *k == msg.bytes[1]));
                    }
                    Self::deliver(live, &msg.bytes);
                }
            }
        }
    }

    /// Sends and books; one send error parks the port for the watcher.
    fn deliver(live: &mut Live, bytes: &[u8]) {
        if live.port.send(bytes).is_err() {
            // the port is gone (unplugged, or the system closed it): the watcher reconnects
            // by exact name; nothing is dropped into the void here
            live.dead = true;
        }
    }

    /// The watcher: opens what the routes and the clock switches want, reconnects what died,
    /// closes what nothing wants anymore. One exact-name scan a second — hot plugs appear
    /// within that, never automatically under a lookalike name.
    pub fn start(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("wave-midi-out-ports".into())
            .spawn(move || loop {
                me.reconcile();
                std::thread::sleep(Duration::from_millis(1000));
            })
            .expect("spawn midi-out port watcher");
    }

    /// One reconcile pass: the wanted set (clock ports + routed names) against the open
    /// ports, by exact name. A name the system offers twice is ambiguous: nothing opens for
    /// it, and an open port under that name closes (which endpoint would it even be?). The
    /// claimed surface port is handled after, on its own.
    pub fn reconcile(&self) {
        let want_clock = self.clock.lock().clone();
        let routes = self.routes.lock().clone();
        let surface_name = self.surface.lock().clone();
        let mut want: Vec<(String, bool)> = want_clock.iter().map(|n| (n.clone(), true)).collect();
        for (_, name) in routes {
            if !want.iter().any(|(n, _)| *n == name) {
                want.push((name, false));
            }
        }
        // the surface claim wins: no music route and no clock switch opens the same port again
        want.retain(|(name, _)| surface_name.as_deref() != Some(name.as_str()));
        let listed = self.backend.list();
        let mut inner = self.inner.lock();
        want.retain(|(name, _)| listed.iter().filter(|d| &d.name == name).count() == 1);
        // a port nothing wants anymore closes — after its held notes leave through it
        let mut i = 0;
        while i < inner.ports.len() {
            let wanted = want.iter().any(|(n, _)| n == &inner.ports[i].name);
            if wanted {
                i += 1;
                continue;
            }
            let live = &mut inner.ports[i];
            for (_, mch, key) in &live.owned {
                let _ = live.port.send(&[0x80 | mch, *key, 0]);
            }
            inner.ports.remove(i);
        }
        // a dead port reconnects only under its own exact name; before anything new leaves,
        // the gear is flushed (CC 123 + sustain off on all 16 channels — Nota's hygiene)
        for (name, clock) in want.iter_mut() {
            let idx = inner.ports.iter().position(|l| &l.name == name);
            match idx {
                Some(i) => {
                    inner.ports[i].clock = *clock;
                    if inner.ports[i].dead {
                        // the dead handle is dropped before the reconnect opens: a second
                        // open must not fight the first (WinMM refuses a device another
                        // handle still holds)
                        drop(inner.ports.remove(i));
                        if let Some(dev) = listed.iter().find(|d| &d.name == name) {
                            if let Ok(mut port) = self.backend.connect(&dev.id) {
                                for n in 0u8..16 {
                                    let _ = port.send(&[0xB0 | n, 123, 0]);
                                    let _ = port.send(&[0xB0 | n, 64, 0]);
                                }
                                inner.ports.push(Live { name: name.clone(), port, clock: *clock, owned: Vec::new(), dead: false });
                            }
                        }
                    }
                }
                None => {
                    if let Some(dev) = listed.iter().find(|d| &d.name == name) {
                        if let Ok(mut port) = self.backend.connect(&dev.id) {
                            // a device seen for the first time (or back after vanishing) is in
                            // an unknown state: the same reset as a reconnect, and one whose
                            // reset fails stays out — the next pass retries it
                            let mut ok = true;
                            for n in 0u8..16 {
                                ok &= port.send(&[0xB0 | n, 123, 0]).is_ok();
                                ok &= port.send(&[0xB0 | n, 64, 0]).is_ok();
                            }
                            if ok {
                                inner.ports.push(Live { name: name.clone(), port, clock: *clock, owned: Vec::new(), dead: false });
                            }
                        }
                    }
                }
            }
        }
        drop(inner);
        self.reconcile_surface(&listed, surface_name.as_deref());
    }

    /// Open, reconnect or close the claimed surface port. No hygiene flush here: an MCU
    /// device does not hold notes, and its LEDs must not be told anything before the surface
    /// engine has re-sent the real state.
    fn reconcile_surface(&self, listed: &[MidiDevice], surface_name: Option<&str>) {
        let mut live = self.surface_live.lock();
        let Some(name) = surface_name else {
            if live.is_some() {
                self.surface_gen.fetch_add(1, Ordering::Relaxed);
            }
            *live = None;
            return;
        };
        // the claim is only as good as one unambiguous port of that exact name
        let matches: Vec<&MidiDevice> = listed.iter().filter(|d| d.name == name).collect();
        let Some(dev) = (matches.len() == 1).then(|| matches[0]) else {
            // the device is gone or ambiguous: nothing stays open
            if live.is_some() {
                self.surface_gen.fetch_add(1, Ordering::Relaxed);
            }
            *live = None;
            return;
        };
        if let Some(cur) = live.as_ref() {
            if !cur.dead && cur.name == name {
                return; // healthy, still the claimed port
            }
            // the claim moved, or the connection died: the old port closes first — a dead
            // handle must not survive under the reconnect, or a second open fights the
            // first (WinMM refuses a device another handle still holds)
            self.surface_gen.fetch_add(1, Ordering::Relaxed);
            *live = None;
        }
        if let Ok(port) = self.backend.connect(&dev.id) {
            // a new claim, or the port died and came back: the generation moves on EVERY
            // successful open, also when this pass opened from a None slot — a feedback
            // pass that ran mid-removal consumed the flag against the dead slot, and the
            // device now on the line must still get the full resend. A reconnect whose
            // open or send fails keeps no stale entry behind; the next pass retries.
            self.surface_gen.fetch_add(1, Ordering::Relaxed);
            *live = Some(Live { name: name.to_owned(), port, clock: false, owned: Vec::new(), dead: false });
        }
    }

    /// What the watcher holds open right now (tests, and the status line's say).
    pub fn open_ports(&self) -> Vec<String> {
        self.inner.lock().ports.iter().map(|l| l.name.clone()).collect()
    }

    /// Notes a port holds per the book (tests; a future status readout).
    pub fn held_notes(&self, name: &str) -> Vec<(u64, u8, u8)> {
        self.inner.lock().ports.iter().find(|l| l.name == name).map(|l| l.owned.clone()).unwrap_or_default()
    }
}

/// The real device layer: midir's `MidiOutput`, one throwaway instance per scan (like
/// `wave-midi-in`'s list) and one connection per open port.
pub struct MidirOutBackend;

impl OutBackend for MidirOutBackend {
    fn list(&self) -> Vec<MidiDevice> {
        let Ok(out) = midir::MidiOutput::new("wave-out-list") else { return vec![] };
        out.ports().into_iter().map(|p| MidiDevice { id: p.id(), name: out.port_name(&p).unwrap_or_default() }).collect()
    }

    fn connect(&self, id: &str) -> Result<Box<dyn OutPort>, String> {
        let out = midir::MidiOutput::new("Synkopa").map_err(|e| e.to_string())?;
        let port = out.find_port_by_id(id).ok_or("the port is gone")?;
        let conn = out.connect(&port, "Synkopa out").map_err(|e| e.to_string())?;
        Ok(Box::new(MidirPort(conn)))
    }
}

struct MidirPort(midir::MidiOutputConnection);

/// How many of `bytes` are the real message: system real-time status bytes (`F8` clock,
/// `FA`/`FB`/`FC` transport) are one byte long, and everything padded after them is either
/// rejected by midir or read as running-status note data by a receiver.
pub fn live_len(bytes: &[u8]) -> usize {
    match bytes.first() {
        Some(&s) if s >= 0xF8 => 1,
        _ => bytes.len(),
    }
}

impl OutPort for MidirPort {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.0.send(&bytes[..live_len(bytes)]).map_err(|e| e.to_string())
    }
}
