//! MIDI keyboard input. One device at a time, chosen by id, reopened when it comes back.
//!
//! The device layer is behind [`Backend`] so the manager (selection, hot-plug, status,
//! activity) is tested without hardware; [`MidirBackend`] is the real one.

use std::any::Any;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use wave_engine::midi::MidiMsg;

/// An input port as the OS lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiDevice {
    /// Stable per port (survives re-plugging on the same USB port); what `select` takes.
    pub id: String,
    pub name: String,
}

/// The last key event, for an activity light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastNote {
    pub key: u8,
    /// 1..127 as the instrument plays it, after the velocity curve or the fixed velocity
    /// (0 for a release).
    pub velocity: u8,
    /// 1..127 as the keyboard sent it, before any mapping (0 for a release).
    #[serde(default)]
    pub in_velocity: u8,
    pub on: bool,
}

/// How hard you play becomes how loud it sounds: a touch curve plus an output range, applied
/// to every note-on from the keyboard (live and recorded), like FL Studio's note-on velocity
/// curve and Ableton's Velocity device (Out Low / Out Hi).
///
/// The input `v` (1..127) is normalised to `x = (v - 1) / 126`, bent to `x ^ (4 ^ (-curve / 100))`
/// and scaled into `min..=max`. `curve` > 0 is a soft touch (light playing comes out louder),
/// < 0 a hard one; the default (0, 1, 127) changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VelocityCurve {
    /// -100 (hard) ..= 100 (soft).
    pub curve: i8,
    /// The quietest note-on that comes out (1..=127).
    pub min: u8,
    /// The loudest note-on that comes out (1..=127, at least `min`).
    pub max: u8,
}

impl Default for VelocityCurve {
    fn default() -> Self {
        Self { curve: 0, min: 1, max: 127 }
    }
}

impl VelocityCurve {
    /// In range: curve -100..=100, 1 <= min <= max <= 127 (a reversed range is swapped).
    pub fn sanitized(self) -> Self {
        let (a, b) = (self.min.clamp(1, 127), self.max.clamp(1, 127));
        Self { curve: self.curve.clamp(-100, 100), min: a.min(b), max: a.max(b) }
    }

    pub fn is_identity(self) -> bool {
        self == Self::default()
    }

    /// The velocity an instrument gets for a key struck at `v` (1..127). Pure arithmetic:
    /// safe on the driver callback (no allocation, no lock).
    pub fn map(self, v: u8) -> u8 {
        let c = self.sanitized();
        let x = (v.clamp(1, 127) - 1) as f64 / 126.0;
        let y = x.powf(4f64.powf(-(c.curve as f64) / 100.0));
        let out = c.min as f64 + (c.max - c.min) as f64 * y;
        (out.round() as u8).clamp(c.min, c.max)
    }

    fn pack(self) -> u32 {
        let c = self.sanitized();
        (c.curve as u8 as u32) << 16 | (c.min as u32) << 8 | c.max as u32
    }

    fn unpack(v: u32) -> Self {
        Self { curve: (v >> 16) as u8 as i8, min: (v >> 8) as u8, max: v as u8 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiStatus {
    /// The device that is open right now.
    pub connected: Option<MidiDevice>,
    /// The device the user chose, open or not (it may be unplugged).
    pub selected: Option<MidiDevice>,
    /// Why the chosen device is not open, or the last open/IO error.
    pub error: Option<String>,
    pub last_note: Option<LastNote>,
    /// Key events received since the app started; a change means new activity.
    pub note_count: u64,
    /// The engine channel the keyboard plays (`None` = first pitched channel).
    pub target: Option<u64>,
    /// Every key plays at this velocity (1..127) whatever the keyboard sends; `None` = the
    /// keyboard's own velocity.
    pub fixed_velocity: Option<u8>,
    /// How the keyboard's own velocity is shaped (ignored while `fixed_velocity` is set).
    pub velocity_curve: VelocityCurve,
}

/// What to tell the UI about a key event as it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiNoteEvent {
    pub note: LastNote,
    pub count: u64,
}

/// An open connection; dropping it closes the port.
pub type Connection = Box<dyn Any + Send>;
/// Receives every raw message on the driver thread.
pub type RawSink = Box<dyn FnMut(&[u8]) + Send>;

pub trait Backend: Send + Sync {
    fn list(&self) -> Vec<MidiDevice>;
    /// Opens port `id`; `on_msg` gets every raw message on the driver's thread.
    fn connect(&self, id: &str, on_msg: RawSink) -> Result<Connection, String>;
}

/// Sinks the owner of the manager wires up.
pub struct Hooks {
    /// Every decoded message, in order (the engine's `midi_event`).
    pub message: Arc<dyn Fn(MidiMsg) + Send + Sync>,
    /// A device connected, disappeared or failed, or the selection changed (status.connected
    /// tells whether notes are flowing).
    pub status: Arc<dyn Fn(&MidiStatus) + Send + Sync>,
    /// A key went down or up.
    pub note: Arc<dyn Fn(&MidiNoteEvent) + Send + Sync>,
}

/// What reconciling the wish against the ports requires.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    Nothing,
    Open(String),
    Close(String),
    /// Wanted but not plugged in.
    Absent,
}

/// Decides from the chosen device, the open one and the listed ports.
fn plan(wanted: Option<&MidiDevice>, open: Option<&MidiDevice>, ports: &[MidiDevice]) -> (Plan, Option<MidiDevice>) {
    let Some(w) = wanted else {
        return (open.map(|o| Plan::Close(format!("{} closed", o.name))).unwrap_or(Plan::Nothing), None);
    };
    // the same port by id, else a port of the same name (ids may change with the USB slot)
    let found = ports.iter().find(|p| p.id == w.id).or_else(|| ports.iter().find(|p| p.name == w.name)).cloned();
    match (open, found) {
        (Some(o), Some(f)) if o.id == f.id => (Plan::Nothing, Some(f)),
        (Some(o), Some(f)) => (Plan::Close(format!("{} replaced by {}", o.name, f.name)), Some(f)),
        (Some(o), None) => (Plan::Close(format!("{} was disconnected", o.name)), None),
        (None, Some(f)) => (Plan::Open(f.id.clone()), Some(f)),
        (None, None) => (Plan::Absent, None),
    }
}

struct Inner {
    wanted: Option<MidiDevice>,
    open: Option<(MidiDevice, Connection)>,
    error: Option<String>,
    target: Option<u64>,
}

pub struct MidiInput {
    backend: Arc<dyn Backend>,
    hooks: Hooks,
    inner: Mutex<Inner>,
    /// Packed last key event: count in the top 40 bits, `on << 16 | key << 8 | velocity`.
    last: Arc<AtomicU64>,
    /// The fixed note-on velocity (0 = the keyboard's own); read by the driver callback.
    fixed: Arc<AtomicU8>,
    /// The packed [`VelocityCurve`]; read by the driver callback.
    curve: Arc<AtomicU32>,
}

/// Packed last key event: count in the top 32 bits, then input velocity, on, key, velocity.
fn pack(count: u64, n: LastNote) -> u64 {
    count << 32 | (n.in_velocity as u64) << 24 | (n.on as u64) << 16 | (n.key as u64) << 8 | n.velocity as u64
}

fn unpack(v: u64) -> (u64, Option<LastNote>) {
    let count = v >> 32;
    if count == 0 {
        return (0, None);
    }
    let n = LastNote { key: (v >> 8) as u8 & 0x7F, velocity: v as u8, in_velocity: (v >> 24) as u8, on: v >> 16 & 1 == 1 };
    (count, Some(n))
}

impl MidiInput {
    /// Creates the manager and its hot-plug watcher thread (it ends when the manager is dropped).
    pub fn start(backend: Arc<dyn Backend>, hooks: Hooks) -> Arc<Self> {
        Self::start_with(backend, hooks, Duration::from_millis(1000))
    }

    pub fn start_with(backend: Arc<dyn Backend>, hooks: Hooks, poll: Duration) -> Arc<Self> {
        let m = Arc::new(Self {
            backend,
            hooks,
            inner: Mutex::new(Inner { wanted: None, open: None, error: None, target: None }),
            last: Arc::new(AtomicU64::new(0)),
            fixed: Arc::new(AtomicU8::new(0)),
            curve: Arc::new(AtomicU32::new(VelocityCurve::default().pack())),
        });
        let weak: Weak<Self> = Arc::downgrade(&m);
        thread::Builder::new()
            .name("wave-midi-watch".into())
            .spawn(move || loop {
                thread::sleep(poll);
                let Some(m) = weak.upgrade() else { break };
                m.reconcile();
            })
            .expect("spawn midi watcher");
        m
    }

    pub fn list(&self) -> Vec<MidiDevice> {
        self.backend.list()
    }

    pub fn status(&self) -> MidiStatus {
        let g = self.inner.lock();
        self.status_of(&g)
    }

    fn status_of(&self, g: &Inner) -> MidiStatus {
        let (note_count, last_note) = unpack(self.last.load(Relaxed));
        MidiStatus {
            connected: g.open.as_ref().map(|(d, _)| d.clone()),
            selected: g.wanted.clone(),
            error: g.error.clone(),
            last_note,
            note_count,
            target: g.target,
            fixed_velocity: Some(self.fixed.load(Relaxed)).filter(|v| *v > 0),
            velocity_curve: VelocityCurve::unpack(self.curve.load(Relaxed)),
        }
    }

    /// Chooses the device (`None` = no device) and opens it now. Remembered across unplugging:
    /// when it returns it is reopened. Blocking (driver calls): not for the UI thread.
    pub fn select(&self, id: Option<&str>, name_hint: Option<&str>) -> MidiStatus {
        let ports = self.backend.list();
        let wanted = id.map(|id| {
            let name = ports
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone())
                .or_else(|| name_hint.map(String::from))
                .unwrap_or_else(|| id.to_string());
            MidiDevice { id: id.to_string(), name }
        });
        {
            let mut g = self.inner.lock();
            g.wanted = wanted;
            g.error = None;
        }
        self.reconcile()
    }

    /// The engine channel the keyboard plays.
    pub fn set_target(&self, target: Option<u64>) -> MidiStatus {
        let mut g = self.inner.lock();
        g.target = target;
        self.status_of(&g)
    }

    /// Plays every key at `vel` (clamped to 1..127), or at the keyboard's velocity (`None`).
    /// Takes effect on the next key, live and when recording.
    pub fn set_fixed_velocity(&self, vel: Option<u8>) -> MidiStatus {
        self.fixed.store(vel.map_or(0, |v| v.clamp(1, 127)), Relaxed);
        self.status()
    }

    /// Shapes the keyboard's own velocity (sanitized); takes effect on the next key, live and
    /// when recording. A fixed velocity, while set, wins over it.
    pub fn set_velocity_curve(&self, c: VelocityCurve) -> MidiStatus {
        self.curve.store(c.pack(), Relaxed);
        self.status()
    }

    pub fn target(&self) -> Option<u64> {
        self.inner.lock().target
    }

    /// Opens, closes or reports the chosen device according to what is plugged in.
    pub fn reconcile(&self) -> MidiStatus {
        let ports = self.backend.list();
        let mut g = self.inner.lock();
        let before = (g.open.as_ref().map(|(d, _)| d.id.clone()), g.error.clone(), g.wanted.clone());
        let open_dev = g.open.as_ref().map(|(d, _)| d.clone());
        let (action, found) = plan(g.wanted.as_ref(), open_dev.as_ref(), &ports);
        if let (Some(f), Some(w)) = (&found, g.wanted.as_mut()) {
            *w = f.clone(); // keep the freshest id/name of the chosen device
        }
        match action {
            Plan::Nothing => {
                if g.open.is_some() {
                    g.error = None;
                }
            }
            Plan::Absent => {
                let n = g.wanted.as_ref().map(|d| d.name.clone()).unwrap_or_default();
                g.error.get_or_insert(format!("{n} is not connected"));
            }
            Plan::Close(why) => {
                g.open = None; // drops the connection
                g.error = if g.wanted.is_none() { None } else { Some(why) };
                if let (Some(f), true) = (found.as_ref(), g.wanted.is_some()) {
                    // replaced by another port of the same device: reopen below
                    let id = f.id.clone();
                    self.open_port(&mut g, &id, f.clone());
                }
            }
            Plan::Open(id) => {
                let dev = found.clone().expect("open implies a port");
                self.open_port(&mut g, &id, dev);
            }
        }
        let after = (g.open.as_ref().map(|(d, _)| d.id.clone()), g.error.clone(), g.wanted.clone());
        let st = self.status_of(&g);
        drop(g);
        if before != after {
            (self.hooks.status)(&st);
        }
        st
    }

    fn open_port(&self, g: &mut Inner, id: &str, dev: MidiDevice) {
        let sink = CallbackState {
            message: self.hooks.message.clone(),
            note: self.hooks.note.clone(),
            last: self.last.clone(),
            fixed: self.fixed.clone(),
            curve: self.curve.clone(),
        };
        match self.backend.connect(id, Box::new(move |raw: &[u8]| sink.handle(raw))) {
            Ok(conn) => {
                g.open = Some((dev, conn));
                g.error = None;
            }
            Err(e) => {
                g.open = None;
                g.error = Some(format!("could not open {}: {e}", dev.name));
            }
        }
    }
}

/// Everything a driver callback needs.
struct CallbackState {
    message: Arc<dyn Fn(MidiMsg) + Send + Sync>,
    note: Arc<dyn Fn(&MidiNoteEvent) + Send + Sync>,
    last: Arc<AtomicU64>,
    fixed: Arc<AtomicU8>,
    curve: Arc<AtomicU32>,
}

impl CallbackState {
    fn handle(&self, raw: &[u8]) {
        let Some(mut m) = MidiMsg::parse(raw) else { return };
        let mut in_vel = 0;
        if let MidiMsg::NoteOn { vel, .. } = &mut m {
            in_vel = *vel;
            *vel = match self.fixed.load(Relaxed) {
                0 => VelocityCurve::unpack(self.curve.load(Relaxed)).map(*vel),
                f => f,
            };
        }
        (self.message)(m);
        let n = match m {
            MidiMsg::NoteOn { key, vel, .. } => LastNote { key, velocity: vel, in_velocity: in_vel, on: true },
            MidiMsg::NoteOff { key, .. } => LastNote { key, velocity: 0, in_velocity: 0, on: false },
            _ => return,
        };
        let count = (self.last.load(Relaxed) >> 32) + 1;
        self.last.store(pack(count, n), Relaxed);
        (self.note)(&MidiNoteEvent { note: n, count });
    }
}

// ---------------------------------------------------------------- the real backend

/// MIDI inputs through `midir` (WinMM / CoreMIDI / ALSA).
pub struct MidirBackend;

impl Backend for MidirBackend {
    fn list(&self) -> Vec<MidiDevice> {
        let Ok(mut input) = midir::MidiInput::new("wave-list") else { return vec![] };
        input.ignore(midir::Ignore::All);
        input.ports().iter().filter_map(|p| Some(MidiDevice { id: p.id(), name: input.port_name(p).ok()? })).collect()
    }

    fn connect(&self, id: &str, mut on_msg: RawSink) -> Result<Connection, String> {
        let mut input = midir::MidiInput::new("Synkopa").map_err(|e| e.to_string())?;
        input.ignore(midir::Ignore::All);
        let port = input.ports().into_iter().find(|p| p.id() == id).ok_or("the port is gone")?;
        let conn = input.connect(&port, "wave-in", move |_us, bytes, _| on_msg(bytes), ()).map_err(|e| e.to_string())?;
        Ok(Box::new(conn))
    }
}

#[cfg(test)]
mod tests;
