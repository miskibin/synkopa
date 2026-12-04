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

#[test]
fn notes_reach_the_routed_port_by_channel_id() {
    let (be, log) = backend(&["HW Synth", "Other"]);
    let m = MidiOutManager::new(be);
    m.reconcile();
    m.set_routes(vec![(7, "HW Synth".into())]);
    m.reconcile();
    assert_eq!(m.open_ports(), vec!["HW Synth".to_string()], "only the routed port opens");
    m.sink(OutMsg { chan: 7, bytes: [0x92, 60, 100] });
    assert_eq!(sent_to(&log, "id-HW Synth"), vec![vec![0x92, 60, 100]]);
    assert!(sent_to(&log, "id-Other").is_empty());
    m.sink(OutMsg { chan: 8, bytes: [0x93, 60, 100] });
    assert_eq!(sent_to(&log, "id-HW Synth").len(), 1, "an unrouted channel id goes nowhere");
}

#[test]
fn clock_reaches_only_clock_ports_but_the_flush_reaches_all() {
    let (be, log) = backend(&["Sync", "Notes"]);
    let m = MidiOutManager::new(be);
    m.set_clock_ports(vec!["Sync".into()]);
    m.set_routes(vec![(7, "Notes".into())]);
    m.reconcile();
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xF8, 0, 0] });
    assert_eq!(sent_to(&log, "id-Sync").len(), 1, "the clock port hears F8");
    assert!(sent_to(&log, "id-Notes").is_empty(), "a notes-only port does not");
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xF2, 0, 0] });
    assert_eq!(sent_to(&log, "id-Notes").len(), 0);
    m.sink(OutMsg { chan: ALL_PORTS, bytes: [0xFC, 0, 0] });
    assert_eq!(sent_to(&log, "id-Notes"), vec![vec![0xFC, 0, 0]], "the stop flush reaches every open port");
    assert_eq!(sent_to(&log, "id-Sync").last().unwrap(), &vec![0xFC, 0, 0]);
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
    assert_eq!(sent_to(&log, "id-HW Synth").len(), 1);
    be.fail.store(false, Ordering::SeqCst);
    m.reconcile(); // the watcher's pass: reconnect + flush
    let after = sent_to(&log, "id-HW Synth");
    assert_eq!(after[1], vec![0xB0, 123, 0], "the reconnect opens with all-notes-off");
    assert_eq!(after[2], vec![0xB0, 64, 0], "and sustain off");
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
    assert_eq!(m.held_notes("HW Synth"), vec![(2, 62)], "one note still held (midi channel 2, key 62)");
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
