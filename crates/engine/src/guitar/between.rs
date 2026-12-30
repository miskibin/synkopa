//! Early reflections, rim dispersion and picking lookahead.
pub const AHEAD: f32 = 0.7;
/// First eight image sources at two close microphones. Delays in ms.
pub struct Early {
    history: Vec<f32>,
    offsets: [[usize; 2]; 8],
    at: usize,
    lp: f32,
    cut: f32,
}
impl Early {
    pub fn new(sr: f32) -> Self {
        let delays = [
            [2.9, 3.2],
            [5.3, 4.7],
            [6.4, 7.05],
            [10.1, 9.3],
            [13.2, 12.7],
            [16.8, 17.4],
            [21.5, 20.8],
            [29.2, 28.6],
        ];
        Self {
            history: vec![0.0; (0.032 * sr) as usize + 1],
            offsets: delays.map(|pair| pair.map(|ms| (ms * 0.001 * sr) as usize)),
            at: 0,
            lp: 0.0,
            cut: 1.0 - (-40500.0 / sr).exp(),
        }
    }
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.lp = 0.0;
    }
    pub fn run(&mut self, l: f32, r: f32) -> [f32; 2] {
        self.lp += self.cut * ((l + r) * 0.5 - self.lp);
        self.history[self.at] = self.lp;
        let n = self.history.len();
        let mut y = [0.0; 2];
        for (pair, g) in self.offsets.iter().zip([0.89, -0.73, 0.66, 0.58, -0.49, 0.39, 0.34, -0.25]) {
            for j in 0..2 {
                let t = self.at + n - pair[j];
                y[j] += self.history[if t < n { t } else { t - n }] * g;
            }
        }
        self.at = if self.at + 1 == n { 0 } else { self.at + 1 };
        y
    }
}

// Approximate flexural dispersion between the saddle and different
// parts of the rim. Short allpass sections spread a pulse in time.
pub struct Rim {
    history: [[f32; 256]; 4],
    lag: [usize; 4],
    cursor: usize,
}
impl Rim {
    pub fn new(sr: f32) -> Self {
        Self {
            history: [[0.; 256]; 4],
            lag: [0.33, 0.72, 0.49, 1.15].map(|t: f32| (0.001 * t * sr).round().clamp(1.0, 255.0) as usize),
            cursor: 0,
        }
    }
    pub fn reset(&mut self) {
        self.history = [[0.; 256]; 4];
        self.cursor = 0;
    }
    pub fn run(&mut self, x: f32) -> [f32; 2] {
        let mut a = [x, x];
        for (j, g) in [0.66, -0.46, -0.57, 0.51].into_iter().enumerate() {
            let i = j / 2;
            let delayed = self.history[j][(self.cursor + 256 - self.lag[j]) % 256];
            let y = delayed - g * a[i];
            self.history[j][self.cursor] = a[i] + g * y;
            a[i] = y;
        }
        self.cursor = (self.cursor + 1) % 256;
        a
    }
}
