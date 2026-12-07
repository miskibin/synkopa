use wave_engine::structure::{Section, SectionLabel, SourceStructure};

const FPS: usize = 100;
pub const CLASSES: usize = 10;
const LABELS: [Option<SectionLabel>; CLASSES] = [
    None,
    None,
    Some(SectionLabel::Intro),
    Some(SectionLabel::Outro),
    Some(SectionLabel::Break),
    Some(SectionLabel::Bridge),
    Some(SectionLabel::Inst),
    Some(SectionLabel::Solo),
    Some(SectionLabel::Verse),
    Some(SectionLabel::Chorus),
];

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

pub fn decode(beat: &[f32], downbeat: &[f32], boundary: &[f32], function: &[f32], threshold: f32) -> SourceStructure {
    let beats = metrical(beat, downbeat, threshold);
    SourceStructure {
        downbeats: beats.into_iter().filter(|&(_, number)| number == 1).map(|(frame, _)| frame as f64 / FPS as f64).collect(),
        sections: sections(boundary, function),
    }
}

/// All-in-one's boundary peak picking. Zero out points outside a local maximum
/// of radius 48, then require a maximum and positive prominence over ±12 s.
fn sections(boundary: &[f32], function: &[f32]) -> Vec<Section> {
    let n = boundary.len();
    let boundary: Vec<_> = boundary.iter().copied().map(sigmoid).collect();
    let local = |i: usize, radius: usize| i.saturating_sub(radius)..(i + radius + 1).min(n);
    let peaks: Vec<f32> =
        (0..n).map(|i| if boundary[local(i, 48)].iter().all(|&x| x <= boundary[i]) { boundary[i] } else { 0.0 }).collect();
    let mut bounds = vec![0];
    const RADIUS: usize = 12 * FPS;
    for (i, &peak) in peaks.iter().enumerate().skip(1) {
        if peak == 0.0 {
            continue;
        }
        let window = &peaks[local(i, RADIUS)];
        if window.iter().all(|&x| x <= peak) && window.iter().sum::<f32>() < (2 * RADIUS + 1) as f32 * peak {
            bounds.push(i);
        }
    }
    bounds.push(n);
    bounds
        .windows(2)
        .filter_map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            if start == end {
                return None;
            }
            let mut totals = [0.0f64; CLASSES];
            for i in start..end {
                let frame: [f32; CLASSES] = std::array::from_fn(|label| function[label * n + i]);
                let maximum = frame.into_iter().fold(f32::NEG_INFINITY, f32::max);
                let weights = frame.map(|p| (p - maximum).exp());
                let sum = weights.iter().sum::<f32>();
                for (total, weight) in totals.iter_mut().zip(weights) {
                    *total += f64::from(weight / sum);
                }
            }
            let best = (0..CLASSES).rev().max_by(|&a, &b| totals[a].total_cmp(&totals[b]))?;
            Some(Section {
                start: start as f64 / FPS as f64,
                end: end as f64 / FPS as f64,
                label: LABELS[best]?,
                confidence: (totals[best] / (end - start) as f64) as f32,
            })
        })
        .collect()
}

/// Quantised log-spaced tempo states from madmom's BeatStateSpace.
fn intervals() -> Vec<usize> {
    let min = 60.0 * FPS as f64 / 215.0;
    let max = 60.0 * FPS as f64 / 55.0;
    for count in 60.. {
        let mut intervals: Vec<_> =
            (0..count).map(|i| (min * (max / min).powf(f64::from(i) / f64::from(count - 1))).round_ties_even() as usize).collect();
        intervals.dedup();
        if intervals.len() >= 60 {
            return intervals;
        }
    }
    unreachable!()
}

fn metrical(beat: &[f32], downbeat: &[f32], threshold: f32) -> Vec<(usize, usize)> {
    let combined: Vec<_> = beat
        .iter()
        .zip(downbeat)
        .map(|(&beat, &downbeat)| {
            let (beat, downbeat) = (sigmoid(beat), sigmoid(downbeat));
            let other_beat = (beat - downbeat).max(1e-8);
            let neither = ((1.0 - beat) + (1.0 - downbeat)) / 2.0;
            let sum = other_beat + downbeat + neither;
            [other_beat / sum, downbeat / sum]
        })
        .collect();
    let active = |a: &[f32; 2]| a[0].max(a[1]) >= threshold;
    let Some(first) = combined.iter().position(active) else { return vec![] };
    let last = combined.iter().rposition(active).unwrap_or(first);
    let activations = &combined[first..=last];
    let obs: Vec<_> = activations
        .iter()
        .map(|&[beat, downbeat]| {
            let log = |prob: f32| f64::from(prob.max(f32::MIN_POSITIVE)).ln();
            [log((1.0 - (beat + downbeat)) / 15.0), log(beat), log(downbeat)]
        })
        .collect();
    let (three, four) = std::thread::scope(|scope| {
        let three = scope.spawn(|| meter_path(3, &obs));
        let four = meter_path(4, &obs);
        (three.join().expect("meter worker"), four)
    });
    let path = if three.0 >= four.0 { three.1 } else { four.1 };
    let mut result = vec![];
    let mut i = 0;
    while i < path.len() {
        let number = path[i];
        if number == 0 {
            i += 1;
            continue;
        }
        let from = i;
        while i < path.len() && path[i] != 0 {
            i += 1;
        }
        let peak = (from..i)
            .rev()
            .max_by(|&a, &b| activations[a][0].max(activations[a][1]).total_cmp(&activations[b][0].max(activations[b][1])))
            .unwrap_or(from);
        result.push((first + peak, path[peak]));
    }
    result
}

struct Lane {
    start: usize,
    len: usize,
    beat: usize,
    observed: usize,
    transitions: Vec<(usize, f64)>,
}

/// Viterbi search with madmom's 55–215 BPM state space and observation lambda
/// of 16. Inside a beat each frame has one possible predecessor, so only
/// beat-start states need a backpointer.
fn meter_path(meter: usize, obs: &[[f64; 3]]) -> (f64, Vec<usize>) {
    let intervals = intervals();
    let count = intervals.len();
    let offsets: Vec<_> = intervals
        .iter()
        .scan(0, |sum, &len| {
            let offset = *sum;
            *sum += len;
            Some(offset)
        })
        .collect();
    let period_states = intervals.iter().sum::<usize>();
    let transitions: Vec<Vec<_>> = intervals
        .iter()
        .map(|&from| {
            let weights: Vec<_> = intervals
                .iter()
                .map(|&to| {
                    let w = (-100.0 * (to as f64 / from as f64 - 1.0).abs()).exp();
                    if w > f64::EPSILON {
                        w
                    } else {
                        0.0
                    }
                })
                .collect();
            let sum = weights.iter().sum::<f64>();
            weights.into_iter().map(|w| (w / sum).ln()).collect()
        })
        .collect();
    let lanes: Vec<_> = (0..meter)
        .flat_map(|beat| {
            let previous_beat = (beat + meter - 1) % meter;
            intervals.iter().enumerate().map({
                let offsets = &offsets;
                let intervals = &intervals;
                let transitions = &transitions;
                move |(to, &len)| Lane {
                    start: beat * period_states + offsets[to],
                    len,
                    beat,
                    observed: len.div_ceil(16),
                    transitions: (0..count)
                        .filter_map(|from| {
                            let prob = transitions[from][to];
                            let last = previous_beat * period_states + offsets[from] + intervals[from] - 1;
                            prob.is_finite().then_some((last, prob))
                        })
                        .collect(),
                }
            })
        })
        .collect();
    let mut previous = vec![-((meter * period_states) as f64).ln(); meter * period_states];
    let mut current = previous.clone();
    let lane_count = lanes.len();
    let mut back = vec![0u16; obs.len() * lane_count];
    for (&frame, preceding) in obs.iter().zip(back.chunks_exact_mut(lane_count)) {
        for (lane, pointer) in lanes.iter().zip(preceding) {
            let end = lane.start + lane.len;
            let split = lane.start + lane.observed;
            let density = frame[if lane.beat == 0 { 2 } else { 1 }];
            let mut best = f64::NEG_INFINITY;
            for &(from, log_prob) in &lane.transitions {
                let score = previous[from] + log_prob;
                if score > best {
                    best = score;
                    *pointer = from as u16;
                }
            }
            current[lane.start] = best + density;
            for (to, &from) in current[lane.start + 1..split].iter_mut().zip(&previous[lane.start..]) {
                *to = from + density;
            }
            for (to, &from) in current[split..end].iter_mut().zip(&previous[split - 1..]) {
                *to = from + frame[0];
            }
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let mut state = (0..previous.len()).rev().max_by(|&a, &b| previous[a].total_cmp(&previous[b])).unwrap_or(0);
    let score = previous[state];
    let mut path = vec![0; obs.len()];
    let mut lane_index = lanes.partition_point(|lane| lane.start <= state) - 1;
    for (i, beat) in path.iter_mut().enumerate().rev() {
        let lane = &lanes[lane_index];
        if state - lane.start < lane.observed {
            *beat = lane.beat + 1;
        }
        if state == lane.start {
            state = usize::from(back[i * lane_count + lane_index]);
            lane_index = lanes.partition_point(|lane| lane.start <= state) - 1;
        } else {
            state -= 1;
        }
    }
    (score, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_offset_four_four_beats_and_downbeats() {
        let mut beat = vec![-10.0; 820];
        let mut downbeat = beat.clone();
        for (i, frame) in (13usize..820).step_by(50).enumerate() {
            // Madmom tracks a several-frame activation around each beat.
            for index in frame - 3..=frame + 3 {
                let falloff = 0.7 * frame.abs_diff(index) as f32;
                beat[index] = 5.0 - falloff;
                if i % 4 == 0 {
                    downbeat[index] = 7.0 - falloff;
                }
            }
        }
        let tracks = metrical(&beat, &downbeat, 0.19);
        assert_eq!(tracks, (13..820).step_by(50).enumerate().map(|(i, f)| (f, i % 4 + 1)).collect::<Vec<_>>());
        assert!(metrical(&[-9.0; 20], &[-9.0; 20], 0.19).is_empty());
    }

    #[test]
    fn peaks_split_sections_and_start_end_labels_are_omitted() {
        let n = 3000;
        let mut boundary = vec![-1000.0; n];
        boundary[0] = 3.0;
        boundary[900] = 1.0;
        boundary[1600] = 3.0;
        let mut function = vec![-4.0; n * CLASSES];
        function[..1600].fill(4.0);
        function[9 * n + 1600..10 * n].fill(4.0);
        let found = sections(&boundary, &function);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start, found[0].end, found[0].label), (16.0, 30.0, SectionLabel::Chorus));
        assert!(found[0].confidence > 0.99);
    }
}
