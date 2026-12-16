//! The shared roll clock: when roll hits fall (a grid that ends on a target beat, speeds up in
//! steps, swings and adds fills). Build's Roll uses it today; drum devices can use the same
//! clock later, so rolls land the same way everywhere.

/// The roll's step (in beats) at module progress `m` (0..1): a quarter note, doubling at three
/// points that `plan` sets (Late: 50, 75, 87.5 %; Even: 25, 50, 75 %; Early: 12.5, 25, 50 %),
/// never faster than `fastest` (an index 0..3: 1/4, 1/8, 1/16, 1/32).
#[inline]
pub fn roll_step(m: f32, plan: usize, fastest: usize) -> f64 {
    let at: [f32; 3] = match plan {
        1 => [0.25, 0.5, 0.75],
        2 => [0.125, 0.25, 0.5],
        _ => [0.5, 0.75, 0.875],
    };
    let k = at.iter().filter(|&&a| m >= a).count().min(fastest.min(3));
    1.0 / (1u32 << k) as f64
}

/// What a roll hit is: a step on the grid, or a fill between two steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollHit {
    Step,
    Fill,
}

/// When the roll's hits fall: a grid that ends on `anchor` (the drop), speeding up as the roll
/// rises, with swing on the off-steps and random fills from `fill_from`. It only says when;
/// each device plays its own sounds on it (Build's Roll today, Pulse's rolls later).
#[derive(Clone, Copy, Debug)]
pub struct RollClock {
    pub anchor: f64,
    /// Steps plan (Late, Even, Early).
    pub plan: usize,
    /// Fastest step: 1 = 1/8, 2 = 1/16, 3 = 1/32 notes.
    pub fastest: usize,
    /// Off-steps come this much of a step late (0..1).
    pub swing: f64,
    /// Chance of a fill between two steps (0..1).
    pub fill: f32,
    /// Fills only from this beat on (None: no fills).
    pub fill_from: Option<f64>,
}

impl RollClock {
    /// Step length (beats) at roll progress `m`.
    pub fn step(&self, m: f32) -> f64 {
        roll_step(m, self.plan, self.fastest)
    }

    /// The hit that falls in (`prev`, `b`], if any.
    pub fn hit(&self, m: f32, prev: f64, b: f64) -> Option<RollHit> {
        let step = self.step(m);
        let k = ((b - self.anchor) / step).floor();
        let odd = (k as i64).rem_euclid(2) == 1;
        let g = self.anchor + k * step + if odd { self.swing * step } else { 0.0 };
        if prev < g && g <= b {
            return Some(RollHit::Step);
        }
        match self.fill_from {
            Some(from) if self.fill > 0.0 && b >= from => {
                let half = step * 0.5;
                let k2 = ((b - self.anchor) / half).floor();
                let g2 = self.anchor + k2 * half;
                let h = ((k2 as i64).wrapping_mul(0x9E37_79B9) as u32 >> 8) as f32 / (1u32 << 24) as f32;
                (k2 as i64).rem_euclid(2) == 1 && prev < g2 && g2 <= b && h < self.fill
            }
            _ => false,
        }
        .then_some(RollHit::Fill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_doubles_speed_at_its_steps() {
        assert_eq!(roll_step(0.0, 0, 3), 1.0);
        assert_eq!(roll_step(0.6, 0, 3), 0.5);
        assert_eq!(roll_step(0.8, 0, 3), 0.25);
        assert_eq!(roll_step(0.9, 0, 3), 0.125);
        assert_eq!(roll_step(0.9, 0, 1), 0.5, "capped by the knob");
        assert_eq!(roll_step(0.3, 1, 3), 0.5);
    }

    #[test]
    fn hits_land_on_the_grid_that_ends_on_the_anchor() {
        let c = RollClock { anchor: 16.0, plan: 0, fastest: 3, swing: 0.0, fill: 0.0, fill_from: None };
        let dt = 1.0 / 1024.0;
        let hits: Vec<f64> = (0..16 * 1024)
            .filter_map(|i| {
                let b = i as f64 * dt;
                c.hit(0.0, b - dt, b).map(|_| b)
            })
            .collect();
        assert_eq!(hits.len(), 16);
        assert!(hits.iter().all(|h| h.fract() == 0.0));
        let swung = RollClock { swing: 0.5, ..c };
        let late = (0..2048).find(|i| swung.hit(0.0, (*i as f64 - 1.0) * dt + 1.0, *i as f64 * dt + 1.0).is_some());
        assert_eq!(late, Some(512), "the off-step comes half a step late");
    }
}
