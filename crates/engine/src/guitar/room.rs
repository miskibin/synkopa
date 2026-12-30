//! Eight independent paths in a small room, with an orthogonal
//! scattering junction and frequency-dependent absorption at each wall.
struct Path {
    delay: Vec<f32>,
    pos: usize,
    state: f32,
    feedback: f32,
    time: f32,
}

pub struct Room {
    paths: [Path; 8],
    cut: f32,
    width_delay: Vec<f32>,
    write: usize,
    low: f32,
    knee: f32,
    speed: f32,
    back: [f32; 2],
    size: f32,
}
impl Room {
    pub fn new(sr: f32, size: f32) -> Self {
        let mut room = Self {
            paths: [18.53, 21.07, 24.41, 29.3, 32.11, 36.73, 41.27, 46.19].map(|ms| {
                let n = (ms * 0.001 * sr) as usize | 1;
                Path {
                    delay: vec![0.0; n],
                    pos: 0,
                    state: 0.0,
                    feedback: 0.0,
                    time: n as f32 / sr,
                }
            }),
            cut: 1.0 - (-28000.0 / sr).exp(),
            width_delay: vec![0.0; (sr * 0.00218).round().max(1.0) as usize],
            write: 0,
            low: 0.0,
            back: [0.; 2],
            speed: 2.0 * (std::f32::consts::PI * 108.0 / sr).sin(),
            knee: 1.0 - (-2950.0 / sr).exp(),
            size: -1.0,
        };
        room.set(size);
        room
    }
    pub fn reset(&mut self) {
        for line in &mut self.paths {
            line.delay.fill(0.0);
            line.state = 0.0;
        }
        self.width_delay.fill(0.0);
        self.low = 0.0;
        self.back = [0.; 2];
    }
    pub fn set(&mut self, size: f32) {
        if size != self.size {
            let time = 0.34 * 6.5_f32.powf(size.clamp(0.0, 1.0));
            for line in &mut self.paths {
                line.feedback = (-6.9078 * line.time / time).exp()
            }
            self.size = size;
        }
    }
    // A differential low-frequency reflection in the close pair.
    // Low reflection from the back and the player's torso. Opposite
    // signs give the two capsules a different view of the same motion.
    pub fn back(&mut self, pressure: f32) -> f32 {
        let d = 0.365;
        self.back[0] += self.speed * self.back[1];
        self.back[1] += self.speed * (pressure - self.back[0] - d * self.back[1]);
        d * self.back[1]
    }
    pub fn near(&mut self, m: f32) -> f32 {
        self.low += (m - self.low) * self.knee;
        let old = self.width_delay[self.write];
        self.width_delay[self.write] = self.low;
        self.write += 1;
        if self.write == self.width_delay.len() {
            self.write = 0
        }
        self.low - old
    }
    pub fn scatter(&mut self, l: f32, r: f32) -> [f32; 2] {
        let mut u = [0.; 8];
        for (x, p) in u.iter_mut().zip(&mut self.paths) {
            let s = p.delay[p.pos];
            p.state += (s - p.state) * self.cut;
            *x = p.state + 0.35 * (s - p.state);
        }
        let left = u[0] + u[1] - u[2] - u[3] + u[4] - u[5] + u[6] - u[7];
        let right = u[0] - u[1] + u[2] - u[3] - u[4] - u[5] + u[6] + u[7];
        for h in [1, 2, 4] {
            for group in u.chunks_exact_mut(2 * h) {
                for j in 0..h {
                    let a = group[j];
                    let b = group[j + h];
                    group[j] = a + b;
                    group[j + h] = a - b;
                }
            }
        }
        for ((p, x), send) in self.paths.iter_mut().zip(u).zip([l, -r, r, l, -l, r, l, r]) {
            p.delay[p.pos] = 0.35355338 * (send + p.feedback * x);
            p.pos += 1;
            if p.pos == p.delay.len() {
                p.pos = 0
            }
        }
        [0.75 * left, 0.75 * right]
    }
}
