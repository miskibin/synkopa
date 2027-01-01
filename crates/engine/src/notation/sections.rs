//! Notation under a meter that changes: each stretch of one meter is written on its own, and
//! the notes that ring over a change are tied across it.

use std::collections::HashSet;

use super::{hang_accidentals, notate_on, InNote, NotEvent, Score, Sheet, DIVISIONS, UNITS_PER_STEP};

/// Bars of one meter in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub meter: (u8, u8),
    pub bars: u32,
    /// The length of one of its bars, in units: the meter's, except for a bar a change cuts
    /// short at a place no meter counts.
    pub units: u32,
}

impl Section {
    pub fn new(meter: (u8, u8), bars: u32) -> Self {
        Section { meter, bars, units: nominal(meter) }
    }

    /// One bar a change cuts short after `units`, in the meter that counts it (or the next longer one).
    pub fn cut(units: u32) -> Self {
        let (mut num, mut den) = (units.div_ceil(12).clamp(1, 255), 16);
        while den > 4 && num % 2 == 0 {
            (num, den) = (num / 2, den / 2);
        }
        Section { meter: (num as u8, den), bars: 1, units }
    }
}

fn nominal((num, den): (u8, u8)) -> u32 {
    num as u32 * 4 * DIVISIONS / den as u32
}

/// A start this little before a change (steps) is the first beat after it, played early; an end
/// this little past one does not reach into the next bar.
const NEAR: f64 = 0.25;

/// Fits the one bar of a cut section, written in the longer meter that counts it, into its real
/// length: nothing starts or reaches past its end, every voice fills it, and a note that goes on
/// (`goes_on`, by note index) sounds up to it, whatever value it was rounded to.
fn cut_short(events: &mut Vec<NotEvent>, units: u32, goes_on: &dyn Fn(u32) -> bool) {
    let start = |e: &NotEvent| (f64::from(e.onset) * UNITS_PER_STEP).round() as u32;
    events.retain(|e| start(e) < units);
    for line in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        let mine = |e: &NotEvent| (e.staff, e.voice) == line;
        // the rest a held note was rounded away from belongs to the note
        let held = events.iter().filter(|e| mine(e) && e.note_ix.is_some_and(goes_on)).map(start).max();
        let last_note = events.iter().filter(|e| mine(e) && !e.rest).map(start).max();
        if let Some(from) = held.filter(|h| Some(*h) == last_note) {
            events.retain(|e| !(mine(e) && e.rest && start(e) > from));
        }
        let Some(last) = events.iter().filter(|e| mine(e)).map(start).max() else { continue };
        for e in events.iter_mut().filter(|e| mine(e)) {
            let from = start(e);
            if from == last {
                e.units = units - from;
                e.len_steps = (f64::from(e.units) / UNITS_PER_STEP) as f32;
                e.tie_start = false;
            }
        }
    }
}

/// One part over `sections`. `key`, `scale` and `split` as in [`Sheet`]. A measure where the
/// meter changes names it (`NotMeasure::time`); the score's own meter is the first one.
pub fn notate_sections(notes: &[InNote], sections: &[Section], key: Option<u8>, scale: u32, split: u8) -> Score {
    let mut out: Option<Score> = None;
    // notes written up to the last change and sounding on
    let mut open: HashSet<u32> = HashSet::new();
    let (mut at, mut bar) = (0u32, 0u32);
    for (k, sec) in sections.iter().enumerate() {
        let (from, to) = (at as f64 / UNITS_PER_STEP, (at + sec.bars * sec.units) as f64 / UNITS_PER_STEP);
        let last = k + 1 == sections.len();
        let mut from_ix: Vec<u32> = Vec::new();
        let mut on: HashSet<u32> = HashSet::new();
        let mut here: Vec<InNote> = Vec::new();
        for (ix, n) in notes.iter().enumerate() {
            let (ix, start) = (ix as u32, n.step as f64);
            let end = start + n.len as f64;
            let starts = (k == 0 || start >= from - NEAR) && (start < to - NEAR || (last && start < to));
            let goes_on = open.contains(&ix) && end > from + NEAR;
            if !starts && !goes_on {
                continue;
            }
            let start = start.max(from);
            if !last && end > to + NEAR {
                on.insert(ix);
            }
            from_ix.push(ix);
            here.push(InNote { midi: n.midi, step: (start - from) as f32, len: (end.min(to) - start) as f32, spell: n.spell });
        }
        let bar_beats = nominal(sec.meter) as f64 / DIVISIONS as f64;
        let sheet = Sheet { bar_beats, meter: Some(sec.meter), total_steps: sec.bars as f64 * bar_beats * 4.0, key, scale, split };
        let mut s = notate_on(&here, &sheet);
        // a start rounded onto the change would open a bar that is not there
        s.measures.truncate(sec.bars as usize);
        s.events.retain(|e| e.measure < sec.bars);
        if sec.units != nominal(sec.meter) {
            cut_short(&mut s.events, sec.units, &|ix| on.contains(&from_ix[ix as usize]));
        }
        let mut tied = HashSet::new();
        for e in &mut s.events {
            if let Some(ix) = e.note_ix.as_mut() {
                *ix = from_ix[*ix as usize];
                e.tie_stop |= open.contains(ix) && e.onset < 0.01;
                if on.contains(ix) && ((e.onset + e.len_steps) as f64 - (to - from)).abs() < 0.05 {
                    e.tie_start = true;
                    tied.insert(*ix);
                }
            }
        }
        if !open.is_empty() {
            // what is tied over the change is not struck again: it leaves the bar's accidentals alone
            let mut first: Vec<&mut NotEvent> = s.events.iter_mut().filter(|e| e.measure == 0).collect();
            first.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.onset.total_cmp(&b.onset)).then(a.voice.cmp(&b.voice)));
            hang_accidentals(first.into_iter(), s.fifths);
        }
        for e in &mut s.events {
            e.measure += bar;
            e.onset += from as f32;
        }
        let changes = k > 0 && sections[k - 1].meter != sec.meter;
        for (i, m) in s.measures.iter_mut().enumerate() {
            m.index += bar;
            m.units = sec.units;
            m.time = (changes && i == 0).then_some(sec.meter);
        }
        match out.as_mut() {
            None => out = Some(s),
            Some(all) => {
                all.measures.append(&mut s.measures);
                all.events.append(&mut s.events);
                all.shortened += s.shortened;
                all.quantized += s.quantized;
            }
        }
        // one a voice cut short before the change has ended there
        open = tied;
        at += sec.bars * sec.units;
        bar += sec.bars;
    }
    out.unwrap_or_else(|| notate_on(&[], &Sheet { bar_beats: 4.0, meter: Some((4, 4)), total_steps: 16.0, key, scale, split }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(midi: u8, step: f32, len: f32) -> InNote {
        InNote { midi, step, len, spell: None }
    }
    fn played(s: &Score) -> Vec<&NotEvent> {
        s.events.iter().filter(|e| !e.rest).collect()
    }

    #[test]
    fn one_meter_reads_as_without_sections() {
        let notes = [n(60, 0.0, 6.0), n(64, 6.0, 14.0), n(67, 24.0, 4.0)];
        let sheet = Sheet { bar_beats: 4.0, meter: Some((4, 4)), total_steps: 32.0, key: Some(0), scale: 1, split: 0 };
        assert_eq!(notate_sections(&notes, &[Section::new((4, 4), 2)], Some(0), 1, 0), notate_on(&notes, &sheet));
    }

    #[test]
    fn a_change_of_meter_keeps_time_and_names_itself() {
        // two bars of 4/4, two of 3/4, one of 6/8: a quarter on every beat
        let sections = [Section::new((4, 4), 2), Section::new((3, 4), 2), Section::new((6, 8), 1)];
        let notes: Vec<InNote> = (0..17).map(|i| n(60 + i % 5, i as f32 * 4.0, 4.0)).collect();
        let s = notate_sections(&notes, &sections, Some(0), 1, 0);
        assert_eq!((s.time_num, s.time_den), (4, 4));
        assert_eq!(
            s.measures.iter().map(|m| (m.index, m.units, m.time)).collect::<Vec<_>>(),
            [(0, 192, None), (1, 192, None), (2, 144, Some((3, 4))), (3, 144, None), (4, 144, Some((6, 8))),]
        );
        let mut seen = HashSet::new();
        for e in played(&s) {
            let ix = e.note_ix.unwrap();
            if seen.insert(ix) {
                assert_eq!((e.onset, e.midi), (ix as f32 * 4.0, Some(notes[ix as usize].midi)));
            }
        }
        assert_eq!(seen.len(), 17);
        // every bar is full
        for m in &s.measures {
            let sum: u32 = s.events.iter().filter(|e| e.measure == m.index && e.voice == 1).map(|e| e.units).sum();
            assert_eq!(sum, m.units, "bar {}", m.index);
        }
    }

    #[test]
    fn a_note_over_a_change_is_tied_and_struck_once() {
        let s = notate_sections(&[n(61, 8.0, 14.0)], &[Section::new((4, 4), 1), Section::new((3, 4), 1)], Some(0), 1, 0);
        let p = played(&s);
        assert_eq!(p[0].onset, 8.0);
        assert!(!p[0].tie_stop && p[0].tie_start && p[0].accidental.is_some());
        let next = p.iter().find(|e| e.onset == 16.0).unwrap();
        assert!(next.tie_stop && next.accidental.is_none());
        assert_eq!(p.iter().filter(|e| !e.tie_stop).count(), 1);
        assert!(!p.last().unwrap().tie_start);
        assert_eq!(p.iter().map(|e| e.len_steps).sum::<f32>(), 14.0);
    }

    #[test]
    fn a_sharp_struck_after_a_tied_one_is_written() {
        // C sharp held into the 3/4 bar and struck again there: the tied head has no sharp, the new one does
        let s = notate_sections(
            &[n(61, 8.0, 12.0), n(61, 20.0, 4.0), n(61, 24.0, 4.0)],
            &[Section::new((4, 4), 1), Section::new((3, 4), 1)],
            Some(0),
            1,
            0,
        );
        let sharps: Vec<_> = played(&s).iter().map(|e| (e.onset, e.accidental.is_some())).collect();
        assert_eq!(sharps, [(8.0, true), (16.0, false), (20.0, true), (24.0, false)]);
    }

    #[test]
    fn a_note_held_over_an_odd_cut_goes_on_after_it() {
        for units in [47, 50, 58, 62, 100] {
            let sections = [Section::cut(units), Section::new((4, 4), 1)];
            for start in [0.0, 2.0] {
                let s = notate_sections(&[n(60, start, 16.0)], &sections, Some(0), 1, 0);
                let p = played(&s);
                assert!(p.iter().any(|e| e.measure == 0 && e.tie_start), "{units} from {start}");
                assert!(p.iter().any(|e| e.measure == 1 && e.tie_stop), "{units} from {start}");
                assert_eq!(p.iter().filter(|e| !e.tie_stop).count(), 1, "{units} from {start}");
                let bar: u32 = s.events.iter().filter(|e| e.measure == 0).map(|e| e.units).sum();
                assert_eq!(bar, units, "the bar is full and no longer");
            }
            // and rests end with the bar too
            let s = notate_sections(&[n(60, 0.0, 1.0)], &sections, Some(0), 1, 0);
            assert_eq!(s.events.iter().filter(|e| e.measure == 0).map(|e| e.units).sum::<u32>(), units);
        }
    }

    #[test]
    fn a_note_played_just_before_a_change_lands_on_it() {
        let s = notate_sections(&[n(60, 0.0, 4.0), n(62, 15.9, 4.0)], &[Section::new((4, 4), 1), Section::new((3, 4), 1)], Some(0), 1, 0);
        assert_eq!(played(&s).iter().map(|e| (e.measure, e.onset)).collect::<Vec<_>>(), [(0, 0.0), (1, 16.0)]);
        assert!(played(&s).iter().all(|e| !e.tie_start && !e.tie_stop));
    }

    #[test]
    fn a_bar_cut_short_takes_the_meter_that_counts_it() {
        assert_eq!(Section::cut(96), Section { meter: (2, 4), bars: 1, units: 96 });
        assert_eq!(Section::cut(72), Section { meter: (3, 8), bars: 1, units: 72 });
        // between the sixteenths: the next longer meter, but its own length
        assert_eq!(Section::cut(50), Section { meter: (5, 16), bars: 1, units: 50 });
        let s = notate_sections(&[n(60, 0.0, 4.0), n(62, 50.0 / 12.0, 4.0)], &[Section::cut(50), Section::new((4, 4), 1)], None, 0, 0);
        assert_eq!(s.measures.iter().map(|m| m.units).collect::<Vec<_>>(), [50, 192]);
        assert!((played(&s)[1].onset - 50.0 / 12.0).abs() < 0.01);
    }
}
