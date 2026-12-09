//! Where anything but the room's noise sounds: singing, playing, a breath. A frame is active when
//! one octave band stands clearly above the take's noise in that band for longer than a tick or a
//! rustle of the mic. The analysis learns the noise profile from the frames left over (the real
//! pauses), as FL Studio's Edison learns it from a selection, without anyone selecting.

/// Octave bands the activity detector watches, Hz: from bass fundamentals to breath noise.
const BANDS: [f32; 8] = [40.0, 150.0, 300.0, 600.0, 1200.0, 2400.0, 4800.0, 9600.0];
/// How long a frame counts as active after the last active one, and before the first, s.
const HOLD_S: f32 = 0.1;
/// The shortest sound that counts as activity, s.
const MIN_RUN_S: f32 = 0.16;
const PRE_S: f32 = 0.15;
/// How fast the untouched signal fades in at an onset and out after a hold, s.
const OPEN_S: f32 = 0.12;
const CLOSE_S: f32 = 0.25;

/// 0..1 per frame: 1 where anything but the noise floor sounds (singing, playing, a breath),
/// 0 in the pauses. A frame is active when one octave band stands clearly above the take's noise
/// in that band (by four standard deviations of a noise-only band, at least 3 dB), held for
/// [`HOLD_S`], opened [`PRE_S`] early, and faded in and out so nothing is switched.
pub fn activity(power: &[f32], noise: &[f32], frames: usize, bins: usize, sr: u32, hop: usize) -> Vec<f32> {
    let n = 2 * (bins - 1);
    let bin = |hz: f32| ((hz * n as f32 / sr as f32).round() as usize).min(bins - 1);
    let bands: Vec<(usize, usize)> = BANDS.windows(2).map(|w| (bin(w[0]), bin(w[1]).max(bin(w[0]) + 1))).collect();
    let fps = sr as f32 / hop as f32;
    // each band's power ratio to the noise, averaged over ~85 ms: a breath or a note lasts that
    // long, a tick or a rustle of the mic does not
    let smooth = ((0.085 * fps).round() as usize).max(1);
    let thresholds: Vec<f32> = bands.iter().map(|&(a, b)| (4.0 * 4.34 / (((b - a) * smooth) as f32).sqrt()).max(4.0)).collect();
    let band_noise: Vec<f32> = bands.iter().map(|&(a, b)| noise[a..b].iter().sum::<f32>().max(1e-20)).collect();
    let ratio = |t: usize, i: usize| {
        let (a, b) = bands[i];
        power[t * bins + a..t * bins + b].iter().sum::<f32>() / band_noise[i]
    };
    let mut on = vec![false; frames];
    for (t, o) in on.iter_mut().enumerate() {
        let lo = t.saturating_sub(smooth / 2);
        let hi = (lo + smooth).min(frames);
        *o = thresholds.iter().enumerate().any(|(band, &th)| {
            let r = (lo..hi).map(|u| ratio(u, band)).sum::<f32>() / (hi - lo) as f32;
            10.0 * r.max(1e-9).log10() > th
        });
    }
    // a breath or a note sounds for a while; a tick, a knock or a rustle in a pause does not
    let min_run = (MIN_RUN_S * fps).round() as usize;
    let mut t = 0;
    while t < frames {
        if !on[t] {
            t += 1;
            continue;
        }
        let start = t;
        while t < frames && on[t] {
            t += 1;
        }
        if t - start < min_run {
            on[start..t].fill(false);
        }
    }
    let (hold, pre) = ((HOLD_S * fps) as usize, (PRE_S * fps).ceil() as usize);
    let mut target = vec![0f32; frames];
    for t in 0..frames {
        if on[t] {
            for v in &mut target[t.saturating_sub(pre)..(t + hold + 1).min(frames)] {
                *v = 1.0;
            }
        }
    }
    // fades: rising over OPEN_S ending where the target opens, falling over CLOSE_S after it closes
    let (up, down) = (1.0 / (OPEN_S * fps).max(1.0), 1.0 / (CLOSE_S * fps).max(1.0));
    let mut a = vec![0f32; frames];
    let mut cur = 0f32;
    for t in 0..frames {
        cur = if target[t] >= cur { target[t] } else { (cur - down).max(target[t]) };
        a[t] = cur;
    }
    cur = 0.0;
    for t in (0..frames).rev() {
        cur = if target[t] >= cur { target[t] } else { (cur - up).max(target[t]) };
        a[t] = a[t].max(cur);
    }
    // raised-cosine shape of the linear ramps
    a.iter().map(|&x| 0.5 - 0.5 * (std::f32::consts::PI * x).cos()).collect()
}
