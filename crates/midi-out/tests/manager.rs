//! The manager's routing and hygiene against a fake device layer (no hardware): routes by
//! channel id, clock only to clock ports with the flush reaching all, exact-name matching,
//! reconnect flushes, and the owned-note book.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use wave_midi_out::*;

/// Every byte every fake port sent, with the port's id.
type Log = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

#[derive(Clone)]
struct FakePort {
    id: String,
    log: Log,
    fail: Arc<AtomicBool>,
}
impl OutPort for FakePort {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("the port is gone".into());
        }
        self.log.lock().push((self.id.clone(), bytes.to_vec()));
        Ok(())
    }
}

#[derive(Default)]
struct FakeBackend {
    ports: Mutex<Vec<MidiDevice>>,
    log: Log,
    fail: Arc<AtomicBool>,
}
impl FakeBackend {
    /// What the system offers right now (hot-plug simulation).
    fn set_ports(&self, names: &[&str]) {
        *self.ports.lock() = names.iter().map(|n| MidiDevice { id: format!("id-{n}"), name: n.to_string() }).collect();
    }
}

impl OutBackend for FakeBackend {
    fn list(&self) -> Vec<MidiDevice> {
        self.ports.lock().clone()
    }
    fn connect(&self, id: &str) -> Result<Box<dyn OutPort>, String> {
        Ok(Box::new(FakePort { id: id.into(), log: self.log.clone(), fail: self.fail.clone() }))
    }
}

fn backend(names: &[&str]) -> (Arc<FakeBackend>, Log) {
    let be = Arc::new(FakeBackend {
        ports: Mutex::new(names.iter().map(|n| MidiDevice { id: format!("id-{n}"), name: n.to_string() }).collect()),
        log: Arc::new(Mutex::new(vec![])),
        fail: Arc::new(AtomicBool::new(false)),
    });
    (be.clone(), be.log.clone())
}

fn sent_to(log: &Log, id: &str) -> Vec<Vec<u8>> {
    log.lock().iter().filter(|(p, _)| p == id).map(|(_, b)| b.clone()).collect()
}

/// The bytes a port sent that are NOT the connect/reset flush (CC 123 and CC 64 on all 16
/// channels — every connection opens with that reset now).
fn notes_sent_to(log: &Log, id: &str) -> Vec<Vec<u8>> {
    sent_to(log, id).into_iter().filter(|b| !((b[0] & 0xF0) == 0xB0 && (b[1] == 123 || b[1] == 64))).collect()
}

#[test]
fn notes_reach_the_routed_port_by_channel_id() {
    let (be, log) = backend(&["HW Synth", "Other"]);
    let m = MidiOutManager::new(be);
    m.reconcile();
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    assert_eq!(m.open_ports(), vec!["HW Synth".to_string()], "only the routed port opens");
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    assert_eq!(notes_sent_to(&log, "id-HW Synth"), vec![vec![0x92, 60, 100]]);
    assert!(sent_to(&log, "id-Other").is_empty());
    m.sink(OutMsg { chan: 8, bytes: [0x93, 60, 100] });
    assert_eq!(notes_sent_to(&log, "id-HW Synth").len(), 1, "an unrouted channel id goes nowhere");
}

#[test]
fn clock_reaches_only_clock_ports_but_the_flush_reaches_all() {
    let (be, log) = backend(&["Sync", "Notes"]);
    let m = MidiOutManager::new(be);
    m.set_clock_ports(vec!["Sync".into()]);
    m.set_routes(vec![(7, "Notes".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xF8, 0, 0] });
    assert_eq!(notes_sent_to(&log, "id-Sync"), vec![vec![0xF8, 0, 0]], "the clock port hears F8");
    assert!(notes_sent_to(&log, "id-Notes").is_empty(), "a notes-only port does not");
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xF2, 0, 0] });
    assert_eq!(notes_sent_to(&log, "id-Notes").len(), 0);
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xFC, 0, 0] });
    assert!(notes_sent_to(&log, "id-Notes").is_empty(), "transport Stop must not stop an independently running sequencer");
    assert_eq!(notes_sent_to(&log, "id-Sync").last().unwrap(), &vec![0xFC, 0, 0]);
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xB0, 123, 0] });
    assert_eq!(sent_to(&log, "id-Notes").last().unwrap(), &vec![0xB0, 123, 0], "the all-notes-off flush too");
}

#[test]
fn a_similar_name_never_inherits_a_route() {
    let (be, _log) = backend(&["HW Synth 2"]);
    let m = MidiOutManager::new(be);
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    m.reconcile();
    assert!(m.open_ports().is_empty(), "a lookalike port is never opened for the route");
}

#[test]
fn a_dead_port_reconnects_under_its_own_name_and_flushes_first() {
    let (be, log) = backend(&["HW Synth"]);
    let m = MidiOutManager::new(be.clone());
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    be.fail.store(true, Ordering::SeqCst); // the device disappears mid-note
    m.sink(OutMsg { chan: 7, bytes: [0x92, 62, 100] }); // this one fails: the port is parked
    assert_eq!(notes_sent_to(&log, "id-HW Synth").len(), 1);
    be.fail.store(false, Ordering::SeqCst);
    m.reconcile(); // the watcher's pass: reconnect + flush
    let after = sent_to(&log, "id-HW Synth");
    assert_eq!(after[33], vec![0xB0, 123, 0], "the reconnect opens with all-notes-off");
    assert_eq!(after[34], vec![0xB0, 64, 0], "and sustain off");
    assert!(m.held_notes("HW Synth").is_empty(), "the book died with the port");
    m.sink(OutMsg { chan: 7, bytes: [0x92, 64, 100] });
    assert_eq!(sent_to(&log, "id-HW Synth").last().unwrap(), &vec![0x92, 64, 100], "new notes leave again");
}

#[test]
fn the_stop_flush_releases_the_owned_notes_and_clears_the_book() {
    let (be, _log) = backend(&["HW Synth"]);
    let m = MidiOutManager::new(be);
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    m.sink(OutMsg { chan: 7, bytes: [0x92, 62, 100] });
    m.sink(OutMsg { chan: 7, bytes: [0x82, 60, 0] });
    assert_eq!(m.held_notes("HW Synth"), vec![(7, 2, 62)], "one note still held (chan 7, midi ch 2, key 62)");
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xFC, 0, 0] });
    assert!(m.held_notes("HW Synth").is_empty(), "the stop flush clears the book");
}

#[test]
fn a_port_nothing_wants_anymore_closes() {
    let (be, _log) = backend(&["HW Synth"]);
    let m = MidiOutManager::new(be);
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    assert_eq!(m.open_ports().len(), 1);
    m.set_routes(vec![]);
    m.reconcile();
    assert!(m.open_ports().is_empty(), "the connection dies with the route");
}

#[test]
fn a_doubly_offered_name_is_ambiguous_and_sends_to_nothing() {
    let (be, log) = backend(&["HW Synth", "HW Synth"]); // two ports, one name
    let m = MidiOutManager::new(be);
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    assert!(m.open_ports().is_empty(), "an ambiguous name opens nothing");
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    assert!(log.lock().is_empty(), "and nothing is sent anywhere");
}

#[test]
fn moving_a_route_releases_what_it_held_on_the_old_port() {
    let (be, log) = backend(&["A", "B"]);
    let m = MidiOutManager::new(be.clone());
    m.set_routes(vec![(7, "A".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    m.sink(OutMsg { chan: 7, bytes: [0x92, 64, 100] });
    assert_eq!(m.held_notes("A").len(), 2);
    // the channel now routes to B: its held notes leave through A before the swap counts
    m.set_routes(vec![(7, "B".into())]);
    m.reconcile();
    let released = notes_sent_to(&log, "id-A").iter().filter(|b| b[0] & 0xF0 == 0x80).count();
    assert_eq!(released, 2, "both held notes released on the old port");
    assert!(m.held_notes("A").is_empty());
    // a second channel still routed to A keeps its own notes there
    m.set_routes(vec![(7, "B".into()), (8, "A".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: 8, bytes: [0x93, 70, 100] });
    m.set_routes(vec![(8, "B".into())]);
    m.reconcile();
    let released = notes_sent_to(&log, "id-A").iter().filter(|b| b[0] & 0xF0 == 0x80 && b[1] == 70).count();
    assert_eq!(released, 1, "the second channel's note released too, the first channel's stayed released");
}

#[test]
fn a_port_that_returns_after_vanishing_is_flushed_before_use() {
    let (be, log) = backend(&["HW Synth"]);
    let m = MidiOutManager::new(be.clone());
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    assert_eq!(m.open_ports().len(), 1);
    // the device vanishes from the system: the port closes (releasing its notes)
    be.set_ports(&[]);
    m.reconcile();
    assert!(m.open_ports().is_empty());
    let before = log.lock().len();
    // the device returns: the reconnect reset (CC 123 + sustain off) precedes any note
    be.set_ports(&["HW Synth"]);
    m.reconcile();
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    let after = sent_to(&log, "id-HW Synth")[before..].to_vec();
    assert_eq!(after[0], vec![0xB0, 123, 0], "the returning port opens with all-notes-off");
    assert_eq!(after[1], vec![0xB0, 64, 0], "and sustain off");
    assert_eq!(after.last().unwrap(), &vec![0x92, 60, 100]);
}

#[test]
fn system_realtime_messages_leave_as_one_byte() {
    // the engine pads the ring's fixed width; midir wants the real size
    assert_eq!(live_len(&[0xF8, 0, 0]), 1);
    assert_eq!(live_len(&[0xFA, 0, 0]), 1);
    assert_eq!(live_len(&[0xFC, 0, 0]), 1);
    assert_eq!(live_len(&[0xF2, 16, 0]), 3, "song position is a real three-byte message");
    assert_eq!(live_len(&[0x92, 60, 100]), 3);
}

/// A port that dies on its second note, from a driver that takes its time to open it again.
struct SlowReturn {
    log: Log,
    opened: std::sync::atomic::AtomicUsize,
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    go: Mutex<std::sync::mpsc::Receiver<()>>,
}
struct Fragile(Log, usize);
impl OutPort for Fragile {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        // the first connection fails for key 62 alone: the system still takes what comes after
        if self.1 == 0 && bytes[1] == 62 {
            return Err("a write failed".into());
        }
        self.0.lock().push((format!("conn-{}", self.1), bytes.to_vec()));
        Ok(())
    }
}
impl Drop for Fragile {
    fn drop(&mut self) {
        self.0.lock().push((format!("conn-{}", self.1), vec![]));
    }
}
impl OutBackend for SlowReturn {
    fn list(&self) -> Vec<MidiDevice> {
        vec![MidiDevice { id: "id-Synth".into(), name: "Synth".into() }]
    }
    fn connect(&self, _: &str) -> Result<Box<dyn OutPort>, String> {
        let n = self.opened.fetch_add(1, Ordering::SeqCst);
        if n > 0 {
            let _ = self.entered.lock().send(());
            let _ = self.go.lock().recv();
        }
        Ok(Box::new(Fragile(self.log.clone(), n)))
    }
}

/// Such a note would sound on the gear with nobody left to release it.
#[test]
fn no_note_leaves_through_a_dead_port_while_it_reconnects() {
    use std::{sync::mpsc, thread, time::Duration};
    let log: Log = Arc::default();
    let (entered, reopening) = mpsc::channel();
    let (release, go) = mpsc::channel();
    let m = MidiOutManager::new(Arc::new(SlowReturn {
        log: log.clone(),
        opened: Default::default(),
        entered: Mutex::new(entered),
        go: Mutex::new(go),
    }));
    m.set_routes(vec![(7, "Synth".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: 7, bytes: [0x90, 62, 100] }); // fails: the port is parked
    let watcher = m.clone();
    let pass = thread::spawn(move || watcher.reconcile());
    reopening.recv_timeout(Duration::from_secs(5)).expect("the port is being opened again");
    assert_eq!(sent_to(&log, "conn-0").last().unwrap(), &Vec::<u8>::new(), "the dead one is closed first");
    m.sink(OutMsg { chan: 7, bytes: [0x90, 64, 100] });
    release.send(()).unwrap();
    pass.join().unwrap();
    assert!(notes_out(&log, "conn-0").is_empty(), "nothing sounds that the book has lost");
    m.sink(OutMsg { chan: 7, bytes: [0x90, 65, 100] });
    assert_eq!(notes_out(&log, "conn-1"), vec![vec![0x90, 65, 100]], "the new connection plays on");
    assert_eq!(m.held_notes("Synth"), vec![(7, 0, 65)]);
}
fn notes_out(log: &Log, id: &str) -> Vec<Vec<u8>> {
    sent_to(log, id).into_iter().filter(|b| b.first().is_some_and(|s| s & 0xF0 == 0x90)).collect()
}

/// A driver that does not come back from opening a port until `free` is dropped.
struct Stuck {
    entered: std::sync::mpsc::Sender<()>,
    free: Mutex<std::sync::mpsc::Receiver<()>>,
}
impl OutBackend for Stuck {
    fn list(&self) -> Vec<MidiDevice> {
        vec![MidiDevice { id: "id-Synth".into(), name: "Synth".into() }]
    }
    fn connect(&self, _: &str) -> Result<Box<dyn OutPort>, String> {
        let _ = self.entered.send(());
        let _ = self.free.lock().recv();
        Err("the driver gave up".into())
    }
}

#[test]
fn a_driver_that_hangs_does_not_hold_up_edits_or_messages() {
    use std::{sync::mpsc, thread, time::Duration};
    let (entered, opening) = mpsc::channel();
    let (hold, free) = mpsc::channel::<()>();
    let m = MidiOutManager::new(Arc::new(Stuck { entered, free: Mutex::new(free) }));
    m.set_routes(vec![(7, "Synth".into())]);
    let watcher = m.clone();
    let pass = thread::spawn(move || watcher.reconcile());
    opening.recv_timeout(Duration::from_secs(5)).expect("the port is being opened");
    // every project edit sets the routes; the engine's drain thread sends what is due
    let (tx, rx) = mpsc::channel();
    let editor = m.clone();
    thread::spawn(move || {
        editor.set_routes(vec![(7, "Synth".into()), (8, "Synth".into())]);
        editor.sink(OutMsg { chan: 7, bytes: [0x90, 60, 100] });
        let _ = tx.send(());
    });
    let answered = rx.recv_timeout(Duration::from_secs(2));
    drop(hold);
    answered.expect("an edit goes through while the driver hangs");
    pass.join().unwrap();
    assert!(m.open_ports().is_empty());
}
