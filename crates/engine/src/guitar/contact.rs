//! Contact between a moving fingertip and two banks of transverse modes.
//! Positions in metres, forces in newtons. No free-string shape is assigned
//! on release. The last impulse leaves both banks moving.

use super::string::{ACROSS, MODES};
use std::f32::consts::PI;
use wide::f32x4;
const Q: usize = MODES / 4;
const A: usize = ACROSS / 4;

pub(super) struct Pad {
    remaining: u32,
    twist: Twist,
    axial: Axial,
    roll: f32,
    duration: f32,
    dt: f32,
    reach: [f32; 2],
    origin: [f32; 2],
    y: [f32; 2],
    v: [f32; 2],
    catch: f32,
    follow: f32,
    lip: f32,
    edge: f32,
    hardness: f32,
    stroke: f32,
    shear: f32,
    noise: f32,
    rim_position: f32,
    rim_speed: f32,
    cushion: [f32; 3],
    spring: f32,
    prev: f32,
    grain: f32,
    freq: [f32; 2],
    z: [f32; 2],
    tail: u32,
    resting: bool,
    leading: bool,
    pole: [[f32; 2]; 4],
    modes: [[f32; 2]; 4],
    rolling: f32,
    weight: f32,
    press: f32,
    drag: f32,
    pub(crate) palm: f32,
    seed: u32,
    fret: [Projection; A],
    clearance: f32,
    pad: [Projection; Q],
    nail: [Projection; Q],
}

// Unit-displacement, velocity and force maps at the same point on the string.
#[derive(Clone, Copy, Default)]
struct Projection {
    y: f32x4,
    v: f32x4,
    kick: f32x4,
}
impl Projection {
    fn at(&self, b: &Self, t: f32) -> Self {
        Self {
            y: self.y + (b.y - self.y) * t,
            v: self.v + (b.v - self.v) * t,
            kick: self.kick + (b.kick - self.kick) * t,
        }
    }
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            remaining: 0,
            twist: Twist::default(),
            axial: Axial::default(),
            roll: 0.0,
            duration: 0.0,
            dt: 0.0,
            reach: [0.; 2],
            origin: [0.; 2],
            y: [0.; 2],
            v: [0.; 2],
            catch: 0.,
            follow: 0.,
            lip: 0.,
            edge: 0.,
            hardness: 0.,
            stroke: 0.,
            shear: 0.,
            noise: 0.0,
            cushion: [0.; 3],
            rim_position: -1.,
            rim_speed: 1.,
            spring: 0.,
            prev: 0.0,
            grain: 0.0,
            freq: [0.0; 2],
            z: [0.0; 2],
            tail: 0,
            resting: false,
            leading: true,
            pole: [[0.0; 2]; 4],
            modes: [[0.0; 2]; 4],
            rolling: 0.0,
            weight: 0.,
            press: 0.,
            drag: 0.,
            palm: 0.,
            seed: 1,
            clearance: 1.0,
            fret: [Projection::default(); A],
            pad: [Projection::default(); Q],
            nail: [Projection::default(); Q],
        }
    }
}
impl Pad {
    pub fn active(&self) -> bool {
        self.remaining > 0 || self.tail > 0
    }

    pub fn start(
        &mut self,
        w: &[f32x4; Q],
        sr: f32,
        f0: f32,
        length: f32,
        beta: f32,
        force: f32,
        side: f32,
        hard: f32,
        samples: u32,
        angle: f32,
        velocity: f32,
        winding: f32,
        noise: f32,
        clearance: f32,
    ) {
        let tension = 68.0;
        let compliance = length * beta * (1.0 - beta) / tension;
        let h = hard.clamp(0.0, 1.0);
        let dt = 1.0 / sr;
        if !self.active() {
            self.axial = Axial::default();
        }
        self.remaining = samples.max(1);
        self.duration = self.remaining as f32 * dt;
        self.dt = dt;
        self.hardness = h;
        // How far the lip projects beyond the pad in this direction.
        // On a glancing pass the string can miss the nail altogether.
        let reach = 0.58 * h + 0.43 * angle + 0.19 * velocity + 0.28 * force - 0.18 * side.abs();
        self.lip = ((reach - 0.07) * 2.1).clamp(0.0, 1.0);
        // A passing finger flicks through. A supported stroke reaches
        // full depth earlier and slows before the lip lets go.
        self.follow = (0.44 + 0.65 * velocity + 0.33 * angle - 0.18 * side + 0.28 * h).clamp(0.0, 1.0);
        self.catch = 0.76 - 0.19 * self.lip - 0.16 * self.follow + 0.07 * angle;
        // Time to traverse the rounded underside. A hard edge is shorter.
        self.edge = ((0.00021 + 0.00115 * (1.0 - h).powi(2) * (0.44 + 0.85 * self.follow)) * (1.0 + 0.29 * angle)
            / (1.0 + 0.39 * velocity))
            .min(self.duration * 0.34);
        // A trailing corner of the nail clears slowly on a flat stroke.
        self.rim_position = if beta < 0.5 && velocity > -0.45 {
            -0.000035 - 0.00016 * angle.abs()
        } else {
            -1.0
        };
        self.rim_speed = (0.42 + 0.32 * angle + 0.19 * velocity + 0.15 * h).max(0.06);
        self.stroke = force;
        self.shear = 0.0;
        self.clearance = clearance * length / 0.65;
        self.tail = (0.062 * sr) as u32;
        let parked = self.resting;
        self.origin = if parked { self.reach } else { [0.; 2] };
        self.resting = false;
        self.leading = !parked && beta < 0.6;
        self.axial.tune(sr, winding, length, beta);
        if !parked {
            self.twist = Twist::default();
            self.twist.tune(length, beta, f0, sr);
            self.roll = 0.0;
        }
        self.rolling = 0.0;
        self.weight = (1.15 + 0.8 * angle + 0.65 * velocity).max(0.16);
        let high = (1.0 + 0.12 * angle + 0.06 * velocity).max(0.7);
        let wire = 840.0 / length;
        for (i, p) in self.pole.iter_mut().enumerate() {
            let freq = [wire, 2760.0 * high, 4080.0 * high, 6270.0 * high][i].min(sr * 0.42);
            let (s, c) = (2.0 * PI * freq / sr).sin_cos();
            let gain = (-[320.0, 290.0, 420.0, 178.0][i] / sr).exp();
            *p = [gain * c, gain * s];
        }
        self.noise = noise * (0.84 + 0.27 * angle) * (0.89 + 0.18 * velocity) / (0.36 + 0.46 * force);
        self.cushion = [0.; 3];
        self.spring = 0.0;
        self.prev = 0.0;
        self.grain = 0.0;
        self.seed = velocity.to_bits() | 1;
        let (s, c) = (2.0 * PI * (3650.0 + 1100.0 * velocity + 1300.0 * h) / sr).sin_cos();
        let r = (-2350.0 / sr).exp();
        self.freq = [r * c, r * s];
        if !parked {
            self.y = [0.0; 2];
            self.v = [
                force * (0.13 + 0.17 * velocity.max(0.0) + 0.28 * (1.0 - self.follow) * h),
                force * (0.14 + 0.13 * angle) * side.signum(),
            ];
        }
        let travel = force * (compliance + 1.0 / 3200.0 + 1.0 / (1800.0 + 14000.0 * h));
        self.reach = [travel, travel * side];
        // The pad meets the string on the near side of the finger.
        // On oblique strokes the string escapes closer to the corner
        // of the nail. Limit both points on very short strings.
        let sweep = (0.0105 * angle + 0.0065 * velocity + 0.0040 * (side - 0.6)) / length;
        for q in 0..Q {
            let at = |nail: bool, fret: bool| {
                let mut y = [0.; 4];
                let mut v = [0.; 4];
                let mut kick = [0.; 4];
                let pos = if fret {
                    0.9438743
                } else if nail {
                    (beta + sweep).clamp(0.018, 0.98)
                } else {
                    (beta + 0.005 / length - sweep * 0.25).clamp(0.018, 0.98)
                };
                let radius = if fret {
                    0.001
                } else if nail {
                    0.0032 - 0.0026 * h
                } else {
                    0.0075
                };
                for j in 0..4 {
                    let n = (4 * (if q >= A { q - A } else { q }) + j + 1) as f32;
                    let omega = w[q].to_array()[j] * sr;
                    if omega >= 2.0 * PI * 13000.0_f32.min(0.45 * sr) {
                        continue;
                    }
                    let k = n * PI / length;
                    let shape = (k * pos * length).sin() * (-0.5 * (radius * k).powi(2)).exp();
                    // Bridge force = T k y_n. Modal mass = total mass / 2.
                    y[j] = shape / (tension * k);
                    v[j] = -omega * y[j];
                    kick[j] = -4.0 * f0 * (2.0 * PI * f0 * n / omega) * shape;
                }
                Projection {
                    y: y.into(),
                    v: v.into(),
                    kick: kick.into(),
                }
            };
            self.pad[q] = at(false, false);
            self.nail[q] = at(true, false);
            if q < A {
                self.fret[q] = at(false, true);
            }
        }
    }

    pub(super) fn approach(&mut self, amount: f32) {
        self.v[0] += 1.32 * amount;
        self.v[1] += 0.54 * amount;
    }
    pub fn rest(&mut self, pressure: f32) {
        self.rim_position = -1.;
        self.resting = true;
        self.v = [0.036 + 0.21 * pressure, 0.054 + 0.03 * pressure];
        self.weight *= 1.14;
        self.reach = [0.00009 + 0.00046 * pressure, 0.00005];
    }

    // The string can kiss the crown of the first fret ahead of the stop.
    // Backward Euler on the short, stiff, one-sided spring at that point.
    fn rattle(&self, re: &[f32x4; Q], im: &mut [f32x4; Q]) -> f32 {
        let mut y = f32x4::ZERO;
        for q in 0..A {
            y += self.fret[q].y * re[q];
        }
        let gap = y.reduce_add() - self.clearance;
        if gap <= 0.0 {
            return 0.0;
        }
        let mut v = f32x4::ZERO;
        let mut mass = v;
        for q in 0..A {
            let p = self.fret[q];
            v += p.v * im[q];
            mass += p.kick * p.v;
        }
        let k = 85000.0;
        let d = 1.1 + k * self.dt;
        let f = ((gap * k + d * v.reduce_add()) / (1.0 + self.dt * d * mass.reduce_add())).clamp(0.0, 6.0);
        for q in 0..A {
            im[q] -= self.fret[q].kick * (self.dt * f);
        }
        f
    }
    // If the returning string overtakes the retreating edge, take
    // the impulse from the relative velocity and give it to the nail.
    fn graze(&mut self, re: &[f32x4; Q], im: &mut [f32x4; Q]) -> f32 {
        if self.rim_position < -0.004 || self.tail as f32 * self.dt < 0.055 {
            return 0.;
        }
        self.rim_position -= self.dt * self.rim_speed;
        let mut y = f32x4::ZERO;
        for q in 0..A {
            y += self.nail[q].y * re[q];
        }
        let gap = self.rim_position - y.reduce_add();
        if gap <= 0.0 {
            return 0.0;
        }
        let mut v = f32x4::ZERO;
        let mut mass = f32x4::ZERO;
        for q in 0..A {
            let p = self.nail[q];
            v += p.v * im[q];
            mass += p.kick * p.v;
        }
        let k = 520.0 + 1530.0 * self.hardness;
        let inv = 1.0 / 0.00016;
        let d = 0.185 + k * self.dt;
        let force = ((k * gap - d * (self.rim_speed + v.reduce_add())) / (1.0 + d * self.dt * (mass.reduce_add() + inv)))
            .clamp(0.0, self.stroke);
        for q in 0..A {
            im[q] += self.nail[q].kick * (self.dt * force);
        }
        self.rim_speed += force * self.dt * inv;
        force
    }
    pub fn interact(&mut self, re: &[f32x4; Q], im: &mut [f32x4; Q]) -> f32 {
        let incident = self.twist.incoming();
        let spin = incident[0] + incident[1];
        let torque = incident[0] / self.twist.mobility.max(0.05);
        let buzz = self.rattle(re, im);
        if self.remaining == 0 {
            self.tail = self.tail.saturating_sub(1);
            self.resting = false;
            self.twist.scatter(incident, 0.0);
            let longitudinal = self.axial.run(0.0, 0.0);
            let fade = (self.tail as f32 * self.dt * 160.0).min(1.0);
            let skim = self.graze(re, im);
            return fade * (self.sound(0.08 * buzz + 1.6 * skim) + self.noise * (0.20 * torque + 0.41 * longitudinal));
        }
        let dt = self.dt;
        let left = self.remaining as f32 * dt;
        let t = if self.resting { 0.0 } else { 1.0 - left / self.duration };
        self.remaining -= 1;
        let blend = ((t - self.catch) / (0.875 - self.catch)).clamp(0.0, 1.0);
        // The tilted front of the nail can touch first. The pad takes
        // over as the nail deflects. On the way out only the lip remains.
        let first = ((self.duration - left) * 920.0).min(1.0);
        let glint = if self.resting || !self.leading {
            0.0
        } else {
            (1.0 - first).powi(2) * self.hardness * (0.23 + self.weight * 0.091).min(1.0)
        };
        let nail = self.lip * blend * blend * (3.0 - 2.0 * blend) + glint;
        let mut y = [f32x4::ZERO; 2];
        let mut v = y;
        let mut inverse = y;
        for q in 0..Q {
            let j = (q >= A) as usize;
            let p = self.pad[q].at(&self.nail[q], nail);
            y[j] += re[q] * p.y;
            v[j] += im[q] * p.v;
            inverse[j] += p.kick * p.v;
        }
        let edge = if self.resting { 1.0 } else { (left / self.edge).min(1.0) };
        // A quadratic profile brings the back edge away from the string.
        // Solve for loss of pressure against its current travel and speed.
        let u = 1.0 - edge;
        let depth = 0.00115 + 0.96 * self.reach[0];
        let relief = depth * u * u;
        let retreat = 2.0 * depth * u / self.edge;
        let release = (edge * 9.0).min(1.0);
        // Drive the small mass from a moving attachment on the finger.
        let inv_mass = 1.0 / 0.00038;
        let drive = 3200.0;
        let damp = 2.2;
        let a = 2.24 * self.follow - 0.77;
        let profile = if self.resting { 1.0 } else { t * t * (1.0 + a * (1.0 - t)) };
        let speed = t * (2.0 + a * (2.0 - 3.0 * t)) / self.duration;
        let mut force = [0.0; 2];
        let mut slip = 0.0;
        let mut distance = 0.0;
        for j in 0..2 {
            let travel = self.reach[j] - self.origin[j];
            let base = self.origin[j] + travel * profile;
            let push = drive * (base - self.y[j]) + damp * travel * speed;
            let denom = 1.0 + inv_mass * dt * (damp + drive * dt);
            let free = (self.v[j] + inv_mass * dt * push) / denom;
            let mass = inv_mass / denom;
            let k = (1800.0 + 14000.0 * nail * self.hardness + 12500.0 * glint) * release;
            let d = (1.8 - 1.42 * nail) * release + k * dt;
            let gap = self.y[j] - y[j].reduce_add() - if j == 1 { self.shear + self.roll } else { relief };
            let relative = free - v[j].reduce_add() - if j == 0 { retreat } else { spin };
            // The same impulse slows the fingertip and accelerates the
            // string. Include both inverse masses in the implicit solve.
            let admittance = if j == 1 { self.twist.mobility } else { 0.0 };
            let trial = (k * gap + d * relative) / (1.0 + d * (admittance + dt * (mass + inverse[j].reduce_add())));
            if j == 0 {
                force[j] = trial.clamp(0.0, 3.8 * self.stroke);
            } else {
                // Small surface irregularities change the slip threshold.
                // Advance over them at the speed of the moving contact.
                let sweep =
                    (0.22 * retreat.min(2.0) + relative.abs() + speed * self.reach[1].abs() + 0.06) * (1.0 + 1.5 * nail);
                self.grain += dt * sweep * 38200.0;
                if self.grain >= 1.0 {
                    self.grain = self.grain.fract();
                    self.seed ^= self.seed << 13;
                    self.seed ^= self.seed >> 17;
                    self.seed ^= self.seed << 5;
                }
                let rough = self.seed as i32 as f32 / i32::MAX as f32;
                self.rolling = (0.66 + 0.49 * nail * nail) * rough * force[0] * (0.023 + 0.087 * nail) * sweep.min(1.0);
                self.drag = (0.09 + 0.95 * nail * nail) * rough * force[0].sqrt() * (0.03 + 0.13 * nail) * sweep.min(1.0);
                let limit = force[0] * (0.32 + 0.32 * nail + 0.10 * rough * self.noise.min(1.9));
                // As the contact normal turns, tangential traction rolls off.
                let turning = (u * 2.7).min(1.0) * self.reach[1].signum() * force[0] * (0.78 + 0.22 * nail);
                force[j] = trial.clamp(-limit - turning, limit - turning);
                if k > 1.0 {
                    let step = ((trial - force[j]) / k).clamp(-0.00035, 0.00035);
                    self.shear += step;
                    distance = step;
                    // Work done in sliding the nail, radiated by the
                    // flexing lip. A stuck surface produces no rasp.
                    slip = rough * nail * (force[j] * step / dt).abs().sqrt();
                }
            }
            self.v[j] = free - dt * force[j] * mass;
            self.y[j] += self.v[j] * dt;
        }
        // Sliding over the surface roughness perturbs the contact point's
        // normal velocity. Launch those waves into the string too.
        force[0] += self.rolling * self.noise.min(1.6) * 0.82;
        for q in 0..Q {
            let p = self.pad[q].at(&self.nail[q], nail);
            im[q] += p.kick * (force[(q >= A) as usize] * dt);
        }
        self.twist.scatter(incident, force[1]);
        self.roll += dt * (spin + self.twist.mobility * force[1]);
        let drag = (force[0] * self.reach[1] * 105.0 + force[1] * 0.64) * (0.14 + 0.86 * nail);
        let longitudinal = self.axial.run(distance, drag);
        self.noise * (0.24 * torque + 0.156 * longitudinal)
            + self.sound(force[0] + 1.25 * force[1] + self.rolling + 0.19 * slip + 0.08 * buzz)
    }

    // Nail flexure responds to changes of traction, including the
    // initial collision and the sudden unloading over the lip.
    fn sound(&mut self, load: f32) -> f32 {
        // The lip bends under load and springs free at loss of contact.
        // Couple to the short nail modes mostly on a falling force.
        let landing = self.remaining as f32 * self.dt > self.edge * 1.6;
        let delta = load - self.prev;
        let flex = (self.spring - load).max(0.0);
        self.spring += (load - self.spring) * (self.dt * 10200.0).min(1.0);
        let change = if landing {
            delta * 0.46
        } else {
            delta * (0.35 + 0.43 * self.lip) - flex * (0.19 + 0.74 * self.lip) * self.dt * 7400.0
        };
        // Low frequency reaction through the wrist. The broad hand
        // contact cannot transmit rapid changes in the load.
        self.press += (load - self.press) * (self.dt * 2250.0 / (1.0 + self.dt * 1125.0));
        self.palm +=
            (self.noise * self.weight * (load - self.press) - self.palm) * (self.dt * 1200.0 / (1.0 + self.dt * 600.0));
        self.drag *= 0.86;
        self.prev = load;
        let [c, s] = self.freq;
        let [a, b] = self.z;
        self.z = [a * c - b * s + change, b * c + a * s];
        let mut pulse = 0.25 * b + 0.11 * change;
        for (i, (z, [c, s])) in self.modes.iter_mut().zip(self.pole).enumerate() {
            *z = [c * z[0] - s * z[1] + change, c * z[1] + s * z[0]];
            pulse += z[1] * [0.09, 0.62, 0.67, 0.46][i];
        }
        // Nail and soft tissue move together while loaded. When
        // contact breaks the unsupported nail rings more freely.
        // Trapezoidal resonator with pressure-dependent frequency and loss.
        let pressure = (load * 1.35).clamp(0.0, 1.0);
        let g = (PI * self.dt * (870.0 + 850.0 * self.lip + 660.0 * pressure + 400.0 * self.follow)).min(0.52);
        let r = 0.082 + 0.89 * pressure + 0.075 * (1.0 - self.lip);
        let [v, x, old] = self.cushion;
        let drive = delta + 2.8 * self.drag + 0.5 * flex;
        let speed = (v + g * (drive - x)) / (1.0 + g * (g + r));
        let position = x + g * speed;
        self.cushion = [2.0 * speed - v, 2.0 * position - x, drive];
        self.noise
            * ((0.20 + 0.05 * self.weight) * pulse + 2.36 * self.drag + (0.33 + 0.38 * self.lip) * speed + 0.14 * (drive - old))
    }
}

// Surface velocity of a twisting string. Two lengths of delay line
// return waves reflected at the saddle and at the nut or stopped fret.
// The contact splits an outgoing wave into both halves of the string.
const PATH: usize = 256;
struct Twist {
    waves: [[f32; PATH]; 2],
    delay: [f32; 2],
    pos: usize,
    filtered: [f32; 2],
    mobility: f32,
    loss: [f32; 2],
    cut: f32,
}
impl Default for Twist {
    fn default() -> Self {
        Self {
            waves: [[0.; PATH]; 2],
            delay: [1.; 2],
            pos: 0,
            filtered: [0.; 2],
            mobility: 0.,
            loss: [0.; 2],
            cut: 0.,
        }
    }
}
impl Twist {
    fn tune(&mut self, length: f32, beta: f32, f0: f32, sr: f32) {
        let density = 68.0 / (2.0 * length * f0).powi(2);
        // Estimated shear-wave speeds. The winding adds rotational inertia.
        let winding = ((density - 0.001) * 950.0).clamp(0.0, 1.0);
        let speed = 900.0 - 315.0 * winding;
        self.delay = [beta, 1.0 - beta].map(|x| (2.0 * x * length * sr / speed).clamp(1.0, (PATH - 2) as f32));
        self.mobility = (1.0 / (density * speed)).min(3.2);
        self.loss = self.delay.map(|d| (-d * (23.0 + 61.0 * winding) / sr).exp());
        self.cut = 1.0 - (-171000.0 / sr).exp();
    }
    fn incoming(&mut self) -> [f32; 2] {
        std::array::from_fn(|j| {
            let d = self.delay[j];
            let i = (self.pos + PATH - d as usize) % PATH;
            let a = self.waves[j][i];
            let x = a + (self.waves[j][(i + PATH - 1) % PATH] - a) * d.fract();
            self.filtered[j] += self.cut * (x - self.filtered[j]);
            -self.filtered[j] * self.loss[j]
        })
    }
    fn scatter(&mut self, incoming: [f32; 2], force: f32) {
        let dv = self.mobility * force;
        self.waves[0][self.pos] = incoming[1] + dv;
        self.waves[1][self.pos] = incoming[0] + dv;
        self.pos = (self.pos + 1) % PATH;
    }
}

// A short longitudinal return. Grip compresses the windings or
// stretches the nylon surface before it slips off the lip. The axial
// modes ring at multiples of the material wave speed over twice the
// speaking length, independent of transverse pitch.
#[derive(Default)]
struct Axial {
    modes: [[f32; 2]; 6],
    poles: [[f32; 2]; 6],
    gains: [f32; 6],
    traction: f32,
    winding: f32,
    turns: f32,
    step: f32,
}
impl Axial {
    fn tune(&mut self, sr: f32, winding: f32, length: f32, beta: f32) {
        self.winding = winding;
        let v = if winding > 0.0 { 3620.0 } else { 1670.0 };
        for j in 0..6 {
            let n = (j + 1) as f32;
            let f = n * v / (2.0 * length);
            let r = (-(34.0 + f * 0.0048) / sr).exp();
            let (s, c) = (2.0 * PI * f / sr).sin_cos();
            self.poles[j] = [r * c, r * s];
            self.gains[j] = if f < 11500.0_f32.min(sr * 0.42) {
                (PI * n * beta).sin() / n.sqrt()
            } else {
                0.0
            };
        }
    }
    fn run(&mut self, slide: f32, grip: f32) -> f32 {
        let drive = grip - self.traction;
        self.traction = grip;
        let mut y = 0.0;
        self.turns += slide.abs() * self.winding;
        let tick = if self.turns >= 1.0 {
            self.turns = self.turns.fract();
            grip * 0.14
        } else {
            0.0
        };
        self.step += 0.19 * (tick - self.step);
        let x = drive + tick - self.step;
        for j in 0..6 {
            let [a, b] = self.modes[j];
            let [c, s] = self.poles[j];
            self.modes[j] = [a * c - b * s + self.gains[j] * x, b * c + a * s];
            y += b;
        }
        y
    }
}
