//! Unit tests for the channel functions' pieces the integration suite cannot reach: the
//! walk-index math of [`pick`], the [`splitmix`] mix, the echo's audibility cutoff, the
//! same-beat mono rule, and the live side ([`Live`]) one block at a time. The note
//! transforms of [`apply`] are covered end to end by `crates/engine/tests/chan_functions.rs`
//! (easy to miss with `--lib`); only their unique corner — a slide passing the key range —
//! lives here.

use super::*;
use crate::model::{Arp, Echo};
use crate::plug::PlugBank;
use crate::poly::SynthBank;
use crate::sources::Audio;
use crate::synth::VoicePool;
use std::sync::Arc;

// ---------------------------------------------------------------- fixtures

fn n(chan: usize, beat: f64, key: u8, len: f64) -> NoteRt {
    NoteRt {
        beat,
        len,
        sampler_trigger: None,
        chan,
        key,
        vel: 1.0,
        pan: 0.0,
        fine: 0.0,
        slide: false,
        origin: -1.0,
        glide: 0.0,
        string: None,
        sung: None,
    }
}

fn slide(chan: usize, beat: f64, key: u8, len: f64) -> NoteRt {
    NoteRt { slide: true, ..n(chan, beat, key, len) }
}

fn arp(mode: u8, rate: u8, range: u8, gate: f32) -> ChanFunc {
    ChanFunc { arp: Arp { mode, rate, range, gate }, ..ChanFunc::default() }
}

fn echof(times: u8, rate: u8, fade: f32) -> ChanFunc {
    ChanFunc { echo: Echo { on: true, times, rate, fade }, ..ChanFunc::default() }
}

fn mono(glide_ms: f32) -> ChanFunc {
    ChanFunc { mono: true, glide: glide_ms, ..ChanFunc::default() }
}

fn ranged(lo: u8, hi: u8) -> ChanFunc {
    ChanFunc { key_lo: lo, key_hi: hi, ..ChanFunc::default() }
}

/// A real sampler channel with audio, so live plays spawn countable voices.
fn chan(id: Id) -> ChanRt {
    ChanRt {
        patch_parent: None,
        keys_damping: None,
        id,
        kind: VoiceKind::Sample,
        sample: Some(Arc::new(Audio::from_stereo(vec![0.25; 48_000], 48_000, 2))),
        smp: crate::rt::SmpRt::default(),
        slices: None,
        keys: None,
        keys_release: -1.0,
        keys_sw: None,
        keys_auto: None,
        keys_dynamics: 1.0,
        keys_knobs: crate::rt::KeysKnobs::from_state(&crate::model::KeysState::default()),
        keys_strings: &[],
        keys_legato: None,
        mb_ring: 0.0,
        mb_brightness: 0.0,
        mb_body: 0.0,
        mb_mechanical: 0.0,
        mb_spread: 0.0,
        mb_release: 0.0,
        res: crate::resonator::Params::default(),
        root: 60,
        gain: 1.0,
        pan: 0.0,
        gain0: 1.0,
        pan0: 0.0,
        on: true,
        audible: crate::rt::Heard { song: true, pattern: true },
        insert: None,
        heard: None,
        midi_out: None,
        home: 0,
        func: ChanFunc::default(),
        frozen: false,
    }
}

/// Voices ever started on channel `id` (fresh slots carry chan_id 0; none are reused here).
fn played(voices: &VoicePool, id: Id) -> usize {
    voices.voices.iter().filter(|v| v.chan_id == id).count()
}

fn sounding(voices: &VoicePool, id: Id) -> usize {
    voices.voices.iter().filter(|v| v.alive && v.chan_id == id).count()
}

/// 120 BPM at 48 kHz: 2 beats per second.
const BPS: f64 = 2.0 / 48_000.0;
const SR: f32 = 48_000.0;

// ---------------------------------------------------------------- apply: key range

#[test]
fn a_slide_passes_the_key_range_unlike_a_plain_note() {
    // a slide never sounds: it keeps bending what plays, whatever the range says
    let out = apply(vec![slide(0, 0.0, 90, 0.5), n(0, 0.0, 47, 1.0)], &[ranged(48, 72)], &[false], &[5], 4.0);
    assert_eq!(out.iter().filter(|x| !x.slide).count(), 0, "the plain note below the range is silent");
    assert!(out.iter().any(|x| x.slide && x.key == 90), "the slide passes");
    // and a channel without a functions entry plays as it is
    let out = apply(vec![n(1, 0.0, 90, 1.0)], &[ranged(48, 72)], &[false], &[5], 4.0);
    assert_eq!(out.len(), 1);
}

// ---------------------------------------------------------------- apply: arpeggiator

// ---------------------------------------------------------------- apply: arpeggiator

// ---------------------------------------------------------------- pick / splitmix

#[test]
fn pick_walks_up_down_and_bounces_without_repeating_the_ends() {
    let rand = || 7u64;
    // up (mode 0 and 1) and down (mode 2) over 3 keys
    assert_eq!((0..5).map(|i| pick(0, 3, i, rand).unwrap()).collect::<Vec<_>>(), vec![0, 1, 2, 0, 1]);
    assert_eq!((0..5).map(|i| pick(1, 3, i, rand).unwrap()).collect::<Vec<_>>(), vec![0, 1, 2, 0, 1]);
    assert_eq!((0..5).map(|i| pick(2, 3, i, rand).unwrap()).collect::<Vec<_>>(), vec![2, 1, 0, 2, 1]);
    // up-down bounces: 0,1,2,1,0,1,2 — the ends never repeat
    assert_eq!((0..7).map(|i| pick(3, 3, i, rand).unwrap()).collect::<Vec<_>>(), vec![0, 1, 2, 1, 0, 1, 2]);
    // one key: every mode picks it; no keys: none
    assert_eq!(pick(3, 1, 3, rand), Some(0));
    assert_eq!(pick(4, 0, 0, rand), None);
    assert_eq!(pick(1, 0, 9, rand), None);
    // random mode picks by the closure's remainder
    assert_eq!(pick(4, 3, 0, || 5).unwrap(), 2, "5 % 3");
    assert_eq!(pick(4, 3, 0, || 7).unwrap(), 1, "7 % 3");
}

#[test]
fn splitmix_pins_deterministic_values() {
    assert_eq!(splitmix(0), 0xe220_a839_7b1d_cdaf);
    assert_eq!(splitmix(1), 0x910a_2dec_8902_5cc1);
    assert_eq!(splitmix(7), 0x63cb_e1e4_5932_0dd7);
    assert_eq!(splitmix(7), splitmix(7), "deterministic");
}

// ---------------------------------------------------------------- apply: echo

#[test]
fn echo_drops_the_tail_below_minus_60_db() {
    let out = apply(vec![n(0, 0.0, 60, 0.5)], &[echof(8, 5, 0.01)], &[false], &[7], 8.0);
    let echoes = out.iter().filter(|x| x.beat > 0.0).count();
    assert_eq!(echoes, 1, "the second repeat (0.0001) is below −60 dB and ends the tail");
    // a repeat count of 0 still plays one repeat (times clamps to 1..=8) — pinned behaviour
    let out = apply(vec![n(0, 0.0, 60, 0.5)], &[echof(0, 5, 0.5)], &[false], &[7], 8.0);
    assert_eq!(out.len(), 2, "times 0 = one repeat");
}

// ---------------------------------------------------------------- apply: mono

#[test]
fn two_notes_on_one_beat_keep_the_highest() {
    let out = apply(vec![n(0, 0.0, 60, 1.0), n(0, 0.0, 64, 1.0)], &[mono(0.0)], &[false], &[7], 8.0);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, 64);
}

// ---------------------------------------------------------------- Live

/// The three banks a live test plays into, plus its live-side state.
struct Rig {
    voices: VoicePool,
    synths: SynthBank,
    plugs: PlugBank,
    live: Live,
    chans: Vec<ChanRt>,
}

fn rig(func: ChanFunc) -> Rig {
    Rig {
        voices: VoicePool::new(SR),
        synths: SynthBank::default(),
        plugs: PlugBank::default(),
        live: Live::default(),
        chans: vec![chan(7)],
    }
    .with_func(func)
}

impl Rig {
    fn with_func(mut self, func: ChanFunc) -> Self {
        self.chans[0].func = func;
        self
    }

    fn key_down(&mut self, key: u8, len: Option<f32>) -> bool {
        let mut o = Out { voices: &mut self.voices, synths: &mut self.synths, plugs: &mut self.plugs, sr: SR };
        self.live.key_down(&mut o, &self.chans, 0, Dest::Insert(0), key, 1.0, len, BPS)
    }

    fn key_up(&mut self, key: u8) {
        let mut o = Out { voices: &mut self.voices, synths: &mut self.synths, plugs: &mut self.plugs, sr: SR };
        self.live.key_up(&mut o, &self.chans, 7, key);
    }

    /// One second (two beats at 120 BPM) of live clock.
    fn run(&mut self, beat: f64) {
        self.run_len(48_000, beat, true);
    }

    fn run_len(&mut self, n: usize, beat: f64, grid: bool) {
        let mut o = Out { voices: &mut self.voices, synths: &mut self.synths, plugs: &mut self.plugs, sr: SR };
        self.live.run(&mut o, &self.chans, n, beat, BPS, grid);
    }

    fn run_without_chan(&mut self, beat: f64) {
        let mut o = Out { voices: &mut self.voices, synths: &mut self.synths, plugs: &mut self.plugs, sr: SR };
        self.live.run(&mut o, &[], 48_000, beat, BPS, true);
    }

    fn played(&self) -> usize {
        played(&self.voices, 7)
    }

    fn sounding(&self) -> usize {
        sounding(&self.voices, 7)
    }

    /// Arpeggio steps walked since the keys went down.
    fn steps(&self) -> u64 {
        self.live.slots.iter().find(|s| s.chan == 7).map_or(0, |s| s.step_i)
    }
}

#[test]
fn an_arpeggio_channel_plays_nothing_until_a_step_fires() {
    let mut r = rig(arp(1, 4, 1, 1.0)); // one beat per step, full gate
    assert!(r.key_down(60, None), "the slot takes the key");
    assert_eq!(r.played(), 0, "the arpeggiator holds the key: nothing sounds yet");
    // a short block (0.1 beats): the chord starts from silence, so a step plays at once,
    // at the key-down's beat; the next grid step is past the block
    r.run_len(4800, 0.5, true);
    assert_eq!(r.played(), 1, "one step at the chord start");
    r.key_up(60);
}

#[test]
fn the_arpeggio_relocks_to_the_clock_after_a_jump() {
    let mut r = rig(arp(1, 0, 1, 1.0)); // 16 beats per step (rate index 0)
    r.key_down(60, None);
    r.run_len(4800, 0.5, true);
    assert_eq!(r.played(), 1, "the chord-start step, off the grid");
    // the transport jumps to beat 16.5: the next step locks to the clock's grid (32.0),
    // past this block — nothing fires in the jump block
    r.run_len(4800, 16.5, true);
    assert_eq!(r.played(), 1, "the relocked step is beyond the block");
    r.key_up(60);
}

/// A step that lands exactly on the clock's grid must move on to the next one: it used to be
/// its own successor, and the block never ended (the audio thread hung).
#[test]
fn a_held_arpeggio_walks_the_grid_while_the_song_plays() {
    for rate in 0..RATE_BEATS.len() as u8 {
        let step = RATE_BEATS[rate as usize];
        for start in [0.0, 0.3 * step, step, 7.0 * step] {
            let mut r = rig(arp(1, rate, 1, 0.5));
            r.key_down(60, None);
            // five steps of the clock in 5 ms blocks
            let blocks = (5.0 * step / (240.0 * BPS)).ceil() as usize;
            let mut fired = 0;
            for b in 0..blocks {
                let before = r.steps();
                r.run_len(240, start + b as f64 * 240.0 * BPS, true);
                let now = r.steps();
                assert!(now - before <= 1, "one step at most in a 5 ms block (rate {rate}, from {start})");
                fired += now - before;
            }
            assert!((5..=6).contains(&fired), "rate {rate} from {start}: {fired} steps in five");
        }
    }
}

#[test]
fn mono_keys_replace_each_other_while_a_glide_reuses_the_voice() {
    // no glide: every key starts a new note and cuts the sounding one
    let mut r = rig(mono(0.0));
    r.key_down(60, None);
    assert_eq!(r.sounding(), 1);
    r.key_down(64, None);
    assert_eq!(r.played(), 2, "a fresh note for the new key");
    // with glide: a legato key slides the sounding note instead of starting again
    let mut r = rig(mono(500.0));
    r.key_down(60, None);
    r.key_down(64, None);
    assert_eq!(r.played(), 1, "the glide took over: still the first note");
}

#[test]
fn releasing_the_top_mono_key_hands_the_note_back_without_a_new_attack() {
    let mut r = rig(mono(500.0));
    r.key_down(60, None);
    r.key_down(64, None);
    r.key_up(64);
    assert_eq!(r.played(), 1, "the glide returned to 60: no new note");
    r.key_up(60);
    assert!(!r.live.owns(7), "the last key up releases the note and frees the slot");
}

#[test]
fn releasing_the_top_mono_key_restarts_the_previous_note_without_glide() {
    let mut r = rig(mono(0.0));
    r.key_down(60, None);
    r.key_down(64, None);
    r.key_up(64);
    assert_eq!(r.played(), 3, "60 sounds again: a new note (a cut takeover)");
}

#[test]
fn an_audition_ends_by_itself_and_frees_the_slot() {
    let mut r = rig(ChanFunc::default());
    assert!(r.key_down(60, Some(0.5)), "the audition is taken");
    assert_eq!(r.played(), 1);
    r.run(0.0); // 1 s > the 0.5 s audition
    assert!(!r.live.owns(7), "the audition ended: the slot is free again");
}

#[test]
fn pending_echoes_play_one_step_apart() {
    let mut r = rig(echof(2, 5, 0.5)); // half a beat apart = 12 000 samples at 120 BPM
    r.key_down(60, None);
    assert_eq!(r.played(), 1, "only the key sounds at once");
    r.run(0.0); // 1 s covers both repeats
    assert_eq!(r.played(), 3, "the key + two repeats, half a beat apart");
    r.key_up(60);
}

#[test]
fn an_audition_on_a_mono_channel_stops_the_sounding_note() {
    let mut r = rig(mono(0.0));
    r.key_down(60, None);
    r.key_down(64, Some(0.25));
    assert_eq!(r.played(), 2, "the audition stops the held note and plays itself");
    r.run(0.0);
    assert!(r.live.owns(7), "the audition ended, but the key is still held");
    r.key_up(60);
    assert!(!r.live.owns(7), "released: nothing held, nothing sounding");
}

#[test]
fn a_channel_gone_from_the_table_frees_its_slot() {
    let mut r = rig(ChanFunc::default());
    r.key_down(60, None);
    assert!(r.live.owns(7));
    r.run_without_chan(0.0);
    assert!(!r.live.owns(7), "the channel vanished: the slot is recycled");
}

#[test]
fn all_off_and_voices_gone_free_the_slots() {
    let mut r = rig(mono(0.0));
    r.key_down(60, None);
    assert!(r.live.owns(7));
    r.live.voices_gone();
    assert!(r.live.owns(7), "the key is still held: the slot stays");
    r.key_up(60);
    assert!(!r.live.owns(7), "released: nothing held, nothing sounding");
    r.key_down(62, None);
    assert!(r.live.owns(7));
    r.live.all_off();
    assert!(!r.live.owns(7), "panic path: every slot dropped");
}
