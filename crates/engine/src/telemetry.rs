//! The binary frame the UI draws from. Layout is documented in docs/architecture.md.

use crate::analysis::FxAnalysis;
use crate::model::{Id, Note};
use crate::rt::{Shared, MAX_INSERTS};

pub const MAGIC: u32 = 0x5456_4157;

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn f32s(&mut self, v: &[f32]) {
        for &x in v {
            self.f32(x)
        }
    }
}

/// The notes of a pattern recording so far, for the Piano roll to draw while it runs: in the
/// pattern's steps as they will land (see `Engine::pat_rec_frame`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatRecFrame {
    pub pattern: Id,
    /// Which take (a new one starts over).
    pub serial: u32,
    /// Index in the take of the first of `done`: finished notes are sent once, in order.
    pub offset: u32,
    pub done: Vec<Note>,
    /// Keys still held, each as long as it has been held so far.
    pub held: Vec<Note>,
}

/// `rec` = (track, clipStart, seconds, peakOffset, new peaks); `pat_rec` = the pattern
/// recording's notes so far; `collisions` = the mix assistant's, `None` when they are the last
/// frame's.
pub fn frame(
    seq: u32,
    shared: &Shared,
    insert_ids: &[Id],
    fx: Option<&[FxAnalysis]>,
    rec: Option<&(u32, f64, f32, u32, Vec<f32>)>,
    collisions: Option<&[crate::masking::Collision]>,
    pat_rec: Option<&PatRecFrame>,
) -> Vec<u8> {
    let nfx = fx.map(|f| f.len()).unwrap_or(0);
    let mut w = W(Vec::with_capacity(
        64 + insert_ids.len() * 12
            + nfx * (148 + 4 * (128 * 2 + 256 * 2))
            + fx.map(|f| f.iter().map(|a| a.xy.len() * 4).sum::<usize>()).unwrap_or(0)
            + rec.map(|r| r.4.len() * 4 + 32).unwrap_or(4),
    ));
    w.u32(MAGIC);
    w.u32(seq);
    // the playhead shows what is heard, not what the mixer is rendering (playback latency)
    w.f64(shared.heard_beat());
    let playing = shared.playing.load(std::sync::atomic::Ordering::Relaxed);
    let recording = shared.recording.load(std::sync::atomic::Ordering::Relaxed);
    let previewing = shared.preview_pos() >= 0.0;
    w.u8(playing as u8 | (recording as u8) << 1 | (previewing as u8) << 2);
    w.u8(0);
    w.u16(0);
    w.f32(shared.take_in_level());
    w.f32(shared.preview_pos());
    w.f32(shared.cpu());
    let n = insert_ids.len().min(MAX_INSERTS);
    w.u32(n as u32);
    for (i, id) in insert_ids.iter().take(n).enumerate() {
        let (l, r) = shared.take_meter(i);
        let (rl, rr) = shared.take_rms(i);
        w.u32(*id as u32);
        w.f32(l);
        w.f32(r);
        // smoothed RMS per side, appended after the peak pair (additive wire change)
        w.f32(rl);
        w.f32(rr);
    }
    w.u32(nfx as u32);
    for a in fx.unwrap_or(&[]) {
        w.u32(a.id as u32);
        w.f32(a.in_peak);
        w.f32(a.out_peak);
        w.f32(a.gr);
        w.f32s(&a.meters);
        w.f32s(&a.spec_in);
        w.f32s(&a.spec_out);
        w.f32s(&a.scope_in);
        w.f32s(&a.scope_out);
        // X/Y points for a vectorscope (Stereo, Analyzer): count of L/R pairs, then the pairs
        w.u32((a.xy.len() / 2) as u32);
        w.f32s(&a.xy);
    }
    match rec {
        None => w.u32(0),
        Some((track, start, secs, off, peaks)) => {
            w.u32(1);
            w.u32(*track);
            w.f64(*start);
            w.f32(*secs);
            w.u32(*off);
            w.u32((peaks.len() / 2) as u32);
            w.f32s(peaks);
        }
    }
    // trailing: the pattern loop preview's position (beats into the pattern, −1 = stopped)
    w.f64(shared.pat_beat());
    // trailing: output underruns since the engine started (late callbacks + driver xruns)
    w.u32(shared.underruns());
    // trailing: the mix assistant's collisions (masker, protect, lo Hz, hi Hz, centre Hz,
    // overlap 0..1, key peak dBFS), or u32::MAX when nothing changed since the last frame
    w.u32(collisions.map_or(u32::MAX, |c| c.len() as u32));
    for x in collisions.unwrap_or_default() {
        w.u32(x.masker as u32);
        w.u32(x.protect as u32);
        w.f32(x.lo);
        w.f32(x.hi);
        w.f32(x.center);
        w.f32(x.overlap);
        w.f32(x.key_db);
    }
    // trailing: beats of count-in left before the pattern loop starts (0 = none)
    w.f64(shared.pat_count());
    // trailing: the pattern recording's notes (0 | 1 + pattern, serial, offset, the new
    // finished notes, the held ones), each {u32 channel, u32 key, f32 velocity, f32 step, f32 len}
    match pat_rec {
        None => w.u32(0),
        Some(r) => {
            w.u32(1);
            w.u32(r.pattern as u32);
            w.u32(r.serial);
            w.u32(r.offset);
            for list in [&r.done, &r.held] {
                w.u32(list.len() as u32);
                for n in list.iter() {
                    w.u32(n.ch as u32);
                    w.u32(n.p.unwrap_or(60) as u32);
                    w.f32(n.v);
                    w.f32(n.step);
                    w.f32(n.len);
                }
            }
        }
    }
    let (audition_id, audition_pos) = shared.chord_preview();
    w.u32(audition_id);
    w.f32(audition_pos);
    // trailing: the sounding pianos: channel, pedal 0..1, then a byte per string as struck and
    // as ringing along (0 still .. 255 full scale, 0.35 dB a step)
    let pianos = shared.pianos.read();
    w.u32(pianos.len() as u32);
    for (chan, pedal, strings) in &pianos {
        w.u32(*chan as u32);
        w.f32(*pedal);
        w.0.extend_from_slice(strings);
    }
    // trailing: the sounding choirs: channel, singers, then 8 bytes each (`choir::bank::Seen`)
    let choirs = shared.choirs.read();
    w.u32(choirs.len() as u32);
    for (chan, cast) in &choirs {
        w.u32(*chan as u32);
        w.u32(cast.len() as u32);
        w.0.extend(cast.iter().flatten());
    }
    // trailing: the sounding guitars: channel, then 4 bytes a string (`guitar::bank::Seen`)
    let guitars = shared.guitars.read();
    w.u32(guitars.len() as u32);
    for (chan, strings) in &guitars {
        w.u32(*chan as u32);
        w.0.extend(strings.iter().flatten());
    }
    // Four (key, air) pairs packed into eight bytes per channel.
    let flutes = shared.flutes.read();
    if flutes.is_empty() {
        return w.0;
    }
    w.u32(flutes.len() as u32);
    for (chan, keys) in flutes {
        w.u32(chan as u32);
        w.0.extend_from_slice(&keys);
    }
    w.0
}
