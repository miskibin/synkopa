//! Voices: which notes of a staff share a stem and a line of rests. Most music on one staff
//! is a single voice, and reads best as one; a second appears only while a note really sounds
//! on under a moving line. The assignment is a search over the whole staff: each attack goes
//! to one voice or divides between two, and the cheapest reading wins. No note is ever left
//! out: where a third line would be needed, a note is written shorter than it sounds.

use super::Heard;

/// Readings kept at each attack.
const BEAM: usize = 24;
/// Writing a note shorter than it sounds: the fixed cost, and per 16th cut.
const CUT: f32 = 1.45;
const CUT_16TH: f32 = 1.45;
/// Bringing in a second voice.
const SECOND: f32 = 5.7;
/// One attack in two voices although its notes last equally long.
const SPLIT_EQUAL: f32 = 24.0;

#[derive(Clone)]
struct Line {
    end: u32,
    key: f32,
}

#[derive(Clone)]
struct Reading {
    cost: f32,
    voices: [Line; 2],
    /// The choice at each attack so far, as a link into `trail`.
    link: usize,
}

/// One attack's division: how many of its notes (highest first) go to voice 1.
#[derive(Clone, Copy)]
struct Step {
    top: usize,
    /// Voice of an undivided attack (0 or 1).
    voice: u8,
    from: usize,
}

/// Assigns a staff's notes (sorted by start) to voices and cuts the ends that one voice cannot
/// hold. Returns each note's voice (0 or 1) and how many notes were written clearly shorter.
pub fn assign(notes: &mut [Heard], played: bool) -> (Vec<u8>, usize) {
    let mut attacks: Vec<Vec<usize>> = Vec::new();
    for i in 0..notes.len() {
        match attacks.last_mut() {
            Some(a) if notes[a[0]].start == notes[i].start => a.push(i),
            _ => attacks.push(vec![i]),
        }
    }
    for a in &mut attacks {
        a.sort_by_key(|&i| std::cmp::Reverse(notes[i].midi));
    }
    let mut trail: Vec<Step> = vec![Step { top: 0, voice: 0, from: 0 }];
    let idle = |key| Line { end: 0, key };
    let mut beam = vec![Reading { cost: 0.0, voices: [idle(72.0), idle(55.0)], link: 0 }];
    for (ai, a) in attacks.iter().enumerate() {
        let start = notes[a[0]].start;
        let next = attacks.get(ai + 1).map_or(u32::MAX, |b| notes[b[0]].start);
        let mut out: Vec<Reading> = Vec::with_capacity(beam.len() * (a.len() + 1));
        for r in &beam {
            for (top, voice) in (1..a.len()).map(|k| (k, 0u8)).chain([(a.len(), 0), (a.len(), 1)]) {
                let mut s = r.clone();
                let groups: [(&[usize], usize); 2] = [(&a[..top], voice as usize), (&a[top..], 1)];
                for (group, v) in groups {
                    if group.is_empty() {
                        continue;
                    }
                    let (short, long) = group.iter().map(|&i| notes[i].end).fold((u32::MAX, 0), |(l, h), e| (l.min(e), h.max(e)));
                    let key = group.iter().map(|&i| notes[i].midi as f32).sum::<f32>() / group.len() as f32;
                    // a chord has one length: its members are cut to a common one
                    s.cost += cut_cost(start, long, short.max(next.min(long)), played) + cut_cost(start, long, short, played) * 0.85;
                    let end = long;
                    let line = &s.voices[v];
                    if line.end > start {
                        s.cost += cut_cost_line(line.end, start, played);
                    }
                    if v == 1 {
                        s.cost += if line.end + 12 < start || line.end == 0 { SECOND } else { SECOND * 0.45 };
                    }
                    s.cost += (key - line.key).abs().min(24.0) * 0.07;
                    s.voices[v] = Line { end, key };
                }
                if top < a.len() {
                    let end_of = |g: &[usize]| g.iter().map(|&i| notes[i].end).max().unwrap();
                    if end_of(&a[..top]) == end_of(&a[top..]) {
                        s.cost += SPLIT_EQUAL;
                    }
                }
                // the upper voice stays above the lower one while both sound
                if s.voices[0].end > start && s.voices[1].end > start {
                    s.cost += (s.voices[1].key - s.voices[0].key).clamp(0.0, 12.0) * 6.8;
                    s.cost += 0.4;
                }
                trail.push(Step { top, voice, from: r.link });
                s.link = trail.len() - 1;
                out.push(s);
            }
        }
        out.sort_by(|x, y| x.cost.total_cmp(&y.cost));
        // readings that agree on both voices from here on: the cheapest stands for them all
        let mut seen: Vec<(u32, u32)> = Vec::with_capacity(BEAM);
        out.retain(|r| {
            let key = (r.voices[0].end.max(start), r.voices[1].end.max(start));
            let fresh = seen.iter().filter(|k| **k == key).count() < 2 && seen.len() < BEAM;
            if fresh {
                seen.push(key);
            }
            fresh
        });
        beam = out;
    }
    let mut voice = vec![0u8; notes.len()];
    let mut link = beam.first().map_or(0, |r| r.link);
    for a in attacks.iter().rev() {
        let s = trail[link];
        for (k, &i) in a.iter().enumerate() {
            voice[i] = if k < s.top { s.voice } else { 1 };
        }
        link = s.from;
    }
    // now that the voices are known: one length per chord, and no voice overlapping itself
    let mut cut = 0;
    for v in 0..2u8 {
        let mut ends: Vec<(u32, Vec<usize>)> = Vec::new();
        for i in 0..notes.len() {
            if voice[i] != v {
                continue;
            }
            match ends.last_mut() {
                Some(e) if e.0 == notes[i].start => e.1.push(i),
                _ => ends.push((notes[i].start, vec![i])),
            }
        }
        for k in 0..ends.len() {
            let limit = ends.get(k + 1).map_or(u32::MAX, |e| e.0);
            let g = &ends[k].1;
            let firm = g.iter().any(|&i| notes[i].firm);
            // the length most of the chord has, the longer one of a tie
            let len = common_end(g.iter().map(|&i| (notes[i].end, !firm || notes[i].firm))).min(limit);
            for &i in g {
                cut += (notes[i].end > len + 6) as usize;
                notes[i].firm = firm && (notes[i].firm || notes[i].end != len) && len != limit || len == limit;
                notes[i].end = len;
            }
        }
    }
    (voice, cut)
}

/// The end most members share; among equals the later one.
fn common_end(ends: impl Iterator<Item = (u32, bool)>) -> u32 {
    let mut tally: Vec<(u32, usize)> = Vec::new();
    for (e, counts) in ends {
        match tally.iter_mut().find(|t| t.0 == e) {
            Some(t) => t.1 += counts as usize,
            None => tally.push((e, counts as usize)),
        }
    }
    tally.into_iter().max_by_key(|t| (t.1, t.0)).map_or(0, |t| t.0)
}

fn cut_cost(start: u32, end: u32, to: u32, played: bool) -> f32 {
    if end <= to {
        return 0.0;
    }
    let (lost, len) = ((end - to) as f32, (end - start) as f32);
    if played && lost <= 0.35 * len {
        return 0.3;
    }
    CUT + CUT_16TH * (lost / 12.0).min(16.0)
}

/// A voice still sounding when its next attack comes.
fn cut_cost_line(end: u32, start: u32, played: bool) -> f32 {
    let lost = (end - start) as f32;
    if lost <= 3.0 || (played && lost <= 14.0) {
        return 0.2;
    }
    CUT + CUT_16TH * (lost / 12.0).min(16.0)
}
