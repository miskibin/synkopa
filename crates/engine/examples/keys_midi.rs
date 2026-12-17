//! Renders a MIDI file (its notes, all parts merged) on one Synkopa Instruments instrument.
//!   cargo run --release -p wave-engine --example keys_midi -- <kit dir> <instrument[@keyswitch]> <in.mid> <out.wav> [from-beat] [beats] [transpose] [bpm]
use std::path::Path;
use std::sync::Arc;

use wave_engine::keys::KeysBank;
use wave_engine::*;

const SR: u32 = 48000;
const CH: Id = 7;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (id, art) = a[1].split_once('@').map_or((a[1].clone(), None), |(i, k)| (i.to_string(), k.parse::<u8>().ok()));
    let m = wave_engine::midi_file::parse(&std::fs::read(&a[2]).unwrap()).unwrap();
    let from: f64 = a.get(4).and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let beats: f64 = a.get(5).and_then(|x| x.parse().ok()).unwrap_or(m.end - from);
    let tr: i16 = a.get(6).and_then(|x| x.parse().ok()).unwrap_or(0);
    let bpm: f64 = a.get(7).and_then(|x| x.parse().ok()).unwrap_or(m.bpm.unwrap_or(120.0));
    let mut notes = vec![];
    for p in &m.parts {
        for n in &p.notes {
            if n.start >= from && n.start < from + beats {
                let k = (n.key as i16 + tr).clamp(0, 127) as u8;
                notes.push(Note {
                    v: n.vel as f32 / 127.0,
                    ..Note::new(CH, ((n.start - from) * 4.0) as f32, (n.len * 4.0) as f32, Some(k))
                });
            }
        }
    }
    let info = wave_engine::keys::instrument(&id).expect("instrument");
    let bank = KeysBank::load_instrument(info, Path::new(&a[0])).unwrap();
    let steps = beats * 4.0;
    let mut p = Project::empty();
    p.bpm = bpm;
    p.inserts[0].fx.clear();
    // REVERB=1: a hall on the master, as a cello is usually heard
    if std::env::var("REVERB").is_ok() {
        let fx: Fx = serde_json::from_str(
            r#"{"id":900,"type":"reverb","bypass":false,"mix":1,"params":{"size":2.2,"pre":18,"lo":120,"hi":7500,"mix":24,"space":2}}"#,
        )
        .unwrap();
        p.inserts[0].fx.push(fx);
    }
    let keys = KeysState { instrument: id.clone(), articulation: art, ..Default::default() };
    p.channels.push(Channel { name: "Keys".into(), root: 60, ..Channel::new(CH, "", "#4f8ef7", ChannelSrc::Keys { keys }) });
    p.patterns = vec![Pattern {
        id: 1,
        name: "P".into(),
        color: "#4f8ef7".into(),
        len: steps,
        min_len: steps,
        bar: 4.0,
        notes,
        swing: 0.0,
        channel_loops: Default::default(),
        channel_rates: Default::default(),
        channel_loop_modes: Default::default(),
    }];
    p.clips = vec![Clip {
        warp: Vec::new(),
        polarity: false,
        swap_stereo: false,
        id: 1,
        track: 0,
        start: 0.0,
        len: steps,
        offset: 0.0,
        kind: ClipKind::Pat,
        source: 1,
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
        group: None,
    }];
    let e = Engine::new(p, Arc::new(NoPlugins));
    e.set_keys_bank(&id, Some(Arc::new(bank)));
    let x = e.render(0.0, beats, 2.5, SR).unwrap();
    wave_engine::sources::write_wav_pcm16(Path::new(&a[3]), &x, SR, true).unwrap();
}
