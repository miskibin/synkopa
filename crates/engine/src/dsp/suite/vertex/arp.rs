//! Vertex's own arpeggiator: the classic patterns (Up, Down, Up/Down, Random, Sparkle, As
//! played) over 1–4 octaves, with gate and swing, sample-accurate.
//!
//! It runs on its own clock, started by the first key of a phrase, so its steps fall on the
//! same samples whatever the host's block size. The full step arp with chords, strum and
//! patterns from the Keystone engine is a later wave's (Vertex's Arp page in M2).

use super::params::ARP_BEATS;

const MAX_HELD: usize = 32;

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    key: u8,
    vel: f32,
    tuning: f32,
}

/// What the arp wants played now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArpOut {
    On { key: u8, vel: f32, tuning: f32, id: i32 },
    Off { key: u8, id: i32 },
}

#[derive(Clone, Debug)]
pub struct Arp {
    /// Keys in the order they went down.
    held: [Held; MAX_HELD],
    n: usize,
    /// Samples since the phrase started, and the time of the next step and of the next note-off.
    t: f64,
    next_step: f64,
    off_at: Option<f64>,
    step: u64,
    playing: Option<(u8, i32)>,
    rng: u32,
    id: i32,
    pub running: bool,
}

impl Default for Arp {
    fn default() -> Self {
        Arp {
            held: [Held::default(); MAX_HELD],
            n: 0,
            t: 0.0,
            next_step: 0.0,
            off_at: None,
            step: 0,
            playing: None,
            rng: 0x1357_9BDF,
            id: -1,
            running: false,
        }
    }
}

/// The arp's settings for one stretch of time.
#[derive(Clone, Copy, Debug)]
pub struct ArpSet {
    pub mode: u8,
    pub rate: usize,
    pub octaves: u8,
    pub gate: f32,
    pub swing: f32,
    pub step_samples: f64,
}

impl ArpSet {
    pub fn new(mode: u8, rate: usize, octaves: u8, gate: f32, swing: f32, bpm: f64, sr: f32) -> Self {
        let beats = ARP_BEATS[rate.min(ARP_BEATS.len() - 1)];
        let step_samples = (beats * 60.0 / bpm.clamp(20.0, 999.0) * sr as f64).max(16.0);
        ArpSet { mode, rate, octaves: octaves.clamp(1, 4), gate: gate.clamp(0.05, 1.0), swing: swing.clamp(0.0, 0.75), step_samples }
    }
}

impl Arp {
    pub fn key_down(&mut self, key: u8, vel: f32, tuning: f32) {
        self.key_up(key);
        if self.n == MAX_HELD {
            self.held.copy_within(1.., 0);
            self.n -= 1;
        }
        self.held[self.n] = Held { key, vel, tuning };
        self.n += 1;
        if !self.running {
            self.running = true;
            self.t = 0.0;
            self.next_step = 0.0;
            self.step = 0;
        }
    }

    pub fn key_up(&mut self, key: u8) {
        if let Some(i) = self.held[..self.n].iter().position(|h| h.key == key) {
            self.held.copy_within(i + 1..self.n, i);
            self.n -= 1;
        }
    }

    pub fn clear(&mut self) {
        self.n = 0;
    }

    pub fn holding(&self) -> bool {
        self.n > 0
    }

    /// Samples until the arp next has something to do (at least 1), or None.
    pub fn until_next(&self) -> Option<u32> {
        if !self.running {
            return None;
        }
        let mut t = self.next_step;
        if let Some(o) = self.off_at {
            t = t.min(o);
        }
        Some(((t - self.t).ceil().max(1.0)).min(u32::MAX as f64) as u32)
    }

    /// Advances the arp's clock by `n` samples.
    pub fn advance(&mut self, n: u32) {
        if self.running {
            self.t += n as f64;
        }
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    /// The note of step `s` (key, velocity, tuning).
    fn pick(&mut self, set: &ArpSet) -> Option<(u8, f32, f32)> {
        let n = self.n;
        if n == 0 {
            return None;
        }
        let mut sorted = [Held::default(); MAX_HELD];
        sorted[..n].copy_from_slice(&self.held[..n]);
        if set.mode != 6 {
            sorted[..n].sort_unstable_by_key(|h| h.key);
        }
        let oct = set.octaves as usize;
        let len = n * oct;
        let s = self.step as usize;
        let i = match set.mode {
            2 => len - 1 - s % len,
            3 => {
                if len < 2 {
                    0
                } else {
                    let period = 2 * len - 2;
                    let k = s % period;
                    if k < len {
                        k
                    } else {
                        period - k
                    }
                }
            }
            4 => self.rand() as usize % len,
            5 => {
                // sparkle: mostly upward, with random octave leaps
                let base = s % n;
                let o = if self.rand().is_multiple_of(3) { self.rand() as usize % oct } else { 0 };
                o * n + base
            }
            _ => s % len,
        };
        let h = sorted[i % n];
        let key = (h.key as usize + 12 * (i / n)).min(127) as u8;
        Some((key, h.vel, h.tuning))
    }

    /// The next due action at the arp's current time, if one is due.
    pub fn poll(&mut self, set: &ArpSet) -> Option<ArpOut> {
        if !self.running {
            return None;
        }
        if let Some(o) = self.off_at {
            if self.t >= o {
                self.off_at = None;
                if let Some((key, id)) = self.playing.take() {
                    return Some(ArpOut::Off { key, id });
                }
            }
        }
        if self.t >= self.next_step {
            if self.n == 0 {
                // the phrase ended: stop once the last note is off
                if self.playing.is_none() {
                    self.running = false;
                }
                return None;
            }
            if let Some((key, id)) = self.playing.take() {
                self.off_at = None;
                return Some(ArpOut::Off { key, id });
            }
            let (key, vel, tuning) = self.pick(set)?;
            let l = set.step_samples;
            // swing delays every second step
            let pair = (self.step / 2) as f64 * 2.0 * l;
            let next = self.step + 1;
            self.next_step = pair + if next % 2 == 1 { l * (1.0 + set.swing as f64 * 0.5) } else { 2.0 * l };
            let this_len = self.next_step - self.t;
            self.off_at = Some(self.t + (this_len * set.gate as f64).max(8.0));
            self.step = next;
            self.id = self.id.wrapping_sub(1).min(-1);
            self.playing = Some((key, self.id));
            return Some(ArpOut::On { key, vel, tuning, id: self.id });
        }
        None
    }

    /// Ends the phrase now: the sounding note's off, if any.
    pub fn stop(&mut self) -> Option<ArpOut> {
        self.n = 0;
        self.running = false;
        self.off_at = None;
        self.playing.take().map(|(key, id)| ArpOut::Off { key, id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mode: u8, keys: &[u8], steps: usize) -> Vec<u8> {
        let mut a = Arp::default();
        for &k in keys {
            a.key_down(k, 1.0, 0.0);
        }
        let set = ArpSet::new(mode, 4, 2, 0.5, 0.0, 120.0, 48_000.0);
        let mut out = vec![];
        let mut guard = 0;
        while out.len() < steps && guard < 100_000 {
            guard += 1;
            while let Some(o) = a.poll(&set) {
                if let ArpOut::On { key, .. } = o {
                    out.push(key);
                }
            }
            let n = a.until_next().unwrap();
            a.advance(n);
        }
        out
    }

    #[test]
    fn patterns() {
        assert_eq!(run(1, &[64, 60, 67], 7), vec![60, 64, 67, 72, 76, 79, 60]);
        assert_eq!(run(2, &[64, 60, 67], 4), vec![79, 76, 72, 67]);
        assert_eq!(run(3, &[60, 64], 7), vec![60, 64, 72, 76, 72, 64, 60]);
        assert_eq!(run(6, &[64, 60], 3), vec![64, 60, 76]);
        assert!(run(4, &[60, 64, 67], 16).iter().all(|k| [60, 64, 67, 72, 76, 79].contains(k)));
    }

    #[test]
    fn steps_are_on_the_grid() {
        let mut a = Arp::default();
        a.key_down(60, 1.0, 0.0);
        let set = ArpSet::new(1, 4, 1, 0.5, 0.0, 120.0, 48_000.0);
        let mut ons = vec![];
        let mut t = 0u64;
        while ons.len() < 4 {
            while let Some(o) = a.poll(&set) {
                if matches!(o, ArpOut::On { .. }) {
                    ons.push(t);
                }
            }
            let n = a.until_next().unwrap();
            a.advance(n);
            t += n as u64;
        }
        // 1/16 at 120 bpm = 6000 samples
        assert_eq!(ons, vec![0, 6000, 12000, 18000]);
    }
}
