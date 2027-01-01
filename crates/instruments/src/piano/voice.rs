//! One struck note: up to [`MAX_MODES`] damped modes run as coupled rotations four at a time,
//! the hammer's knock as decaying noise bands, and the damper that falls when the key comes up.

use wide::f32x4;

use super::knock::{self, Knock};
use super::table::{self, BANDS, BAND_HZ, LAYER_VEL, MAX_MODES};
use super::{Params, CHUNK, HIGHEST_DAMPED, LOW};

const Q: usize = MAX_MODES / 4;
const ZERO: f32x4 = f32x4::ZERO;
/// Modes this quiet (linear) are dropped: 104 dB under full scale.
const CULL: f32 = 6e-6;
/// Knock noise stops after this long.
const NOISE_S: f32 = 0.35;

/// One band of the knock: its level, decay per sample and place in the noise.
#[derive(Clone, Copy, Default)]
struct Band {
    g: f32,
    k: f32,
    at: usize,
}

pub struct Voice {
    pub on: bool,
    pub key: u8,
    pub id: u32,
    pub held: bool,
    pub live: bool,
    pub age: u64,
    /// The key was struck again: the old vibration is choked by the hammer.
    pub choked: bool,
    /// The channel's note is fading out after a steal or a stop: gain and its step per sample.
    pub fade: f32,
    pub fade_step: f32,
    pub pan: (f32, f32),
    /// Loudest the note's modes are now (linear), for stealing and the picture.
    pub level: f32,
    n: usize,
    re: [f32x4; Q],
    im: [f32x4; Q],
    /// Rotation × decay per sample, undamped, and as it runs now.
    cr0: [f32x4; Q],
    ci0: [f32x4; Q],
    cr: [f32x4; Q],
    ci: [f32x4; Q],
    lr: [f32x4; Q],
    li: [f32x4; Q],
    rr: [f32x4; Q],
    ri: [f32x4; Q],
    /// Extra decay rate with the damper fully on, 1/s.
    sd: [f32x4; Q],
    /// Peak output gain of each mode, for culling.
    pk: [f32x4; Q],
    damp: f32,
    t: u32,
    contact: f32,
    bands: [Band; BANDS],
    noise_left: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            on: false,
            key: 0,
            id: 0,
            held: false,
            live: false,
            age: 0,
            choked: false,
            fade: 1.0,
            fade_step: 0.0,
            pan: (1.0, 1.0),
            level: 0.0,
            n: 0,
            re: [ZERO; Q],
            im: [ZERO; Q],
            cr0: [ZERO; Q],
            ci0: [ZERO; Q],
            cr: [ZERO; Q],
            ci: [ZERO; Q],
            lr: [ZERO; Q],
            li: [ZERO; Q],
            rr: [ZERO; Q],
            ri: [ZERO; Q],
            sd: [ZERO; Q],
            pk: [ZERO; Q],
            damp: 0.0,
            t: 0,
            contact: 1.0,
            bands: [Band::default(); BANDS],
            noise_left: 0,
        }
    }
}

impl Voice {
    pub fn modes(&self) -> usize {
        if self.on {
            self.n * 4
        } else {
            0
        }
    }

    /// The hammer hits: sets every mode's rotation, decay and first amplitude. No allocation.
    #[allow(clippy::too_many_arguments)]
    pub fn strike(&mut self, key: u8, vel: f32, f0: f32, p: &Params, soft: f32, id: u32, live: bool, age: u64, seed: u32, sr: f32) {
        let keys = table::keys();
        let Some(k) = nearest(keys, key) else { return };
        let Some(blend) = table::blends().get((key.max(LOW) - LOW) as usize) else { return };
        let shift = f0 / k.f0;
        let v127 = (vel.clamp(0.0, 1.0) * 127.0).max(1.0);
        // the hammer: harder felt plays like a faster strike, at the same level
        let hv = v127 * 2f32.powf((p.hammer - 0.5) * 1.6) * (1.0 - 0.28 * soft);
        let level = level_db(v127, p.dynamics) - layer_db(hv, k) - 3.5 * soft;
        let g = 10f32.powf(level / 20.0);
        let mut rng = seed | 1;
        let mut rand = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let nyq = sr * 0.46;
        let mut lanes = [[0f32; 4]; 8];
        let (mut fill, mut q) = (0, 0);
        let damped = key <= HIGHEST_DAMPED;
        let dk = 6.9078 / damper_t60(key);
        // the pair of modes of one partial beats: Unison moves them apart or together
        let (mut cur, mut centre, mut slowest) = (0u8, 0f32, 0f32);
        let (ring, sing) = (1.0 / p.sustain.clamp(0.25, 4.0), 1.25 * sing(key));
        for (i, m) in k.modes.iter().enumerate() {
            if m.partial != 0 && m.partial != cur {
                cur = m.partial;
                let (mut s, mut w) = (0.0, 0.0);
                slowest = f32::MAX;
                for x in k.modes[i..].iter().take_while(|x| x.partial == cur) {
                    let e = (x.l[0] * x.l[0] + x.l[1] * x.l[1] + x.r[0] * x.r[0] + x.r[1] * x.r[1]) / x.sigma;
                    s += e * x.ratio;
                    w += e;
                    slowest = slowest.min(x.sigma);
                }
                centre = s / w.max(1e-30);
            }
            let ratio = if m.partial != 0 { centre + (m.ratio - centre) * p.unison } else { m.ratio };
            // the soundboard does not change with the key; the strings do
            let hz = k.f0 * ratio * if m.partial != 0 || k.f0 * m.ratio > 1500.0 { shift } else { 1.0 };
            if hz >= nyq {
                continue;
            }
            let mut db = layered(hv, m.soft, m.mid);
            if m.partial == 0 {
                db += p.knock_db;
            }
            if soft > 0.0 {
                // una corda strikes two of three strings on softer felt
                db -= soft * 2.2 * (hz / 1500.0).min(3.0);
            }
            // slow felt mutes the top, a fast hammer opens it, more than the measured layers show
            db += p.tilt * (hv / 72.0).log2() * (hz / 1000.0).log2().clamp(0.0, 3.0);
            let pi = (m.partial as usize).min(table::PARTIALS - 1);
            db += blend.db[pi];
            // no two strikes are the same
            db += (rand() - 0.5) * 0.7;
            let a = g * 10f32.powf(db / 20.0) * (1.0 - ((hz / nyq - 0.85) / 0.15).clamp(0.0, 1.0));
            // the longer song is the low partials' second, slow decay; the first drop and the top fade as measured
            let slow = (2.0 - m.sigma / slowest.max(1e-6)).clamp(0.0, 1.0);
            let song = 1.0 + (sing - 1.0) * slow * (1.0 - (hz / 700.0).log2() / 1.5).clamp(0.0, 1.0);
            let sigma = m.sigma * if m.partial != 0 { ring * blend.sigma[pi] / song } else { 1.0 };
            let w = std::f32::consts::TAU * hz / sr;
            let r = (-sigma / sr).exp();
            let pk = (m.l[0].hypot(m.l[1])).max(m.r[0].hypot(m.r[1]));
            if pk * a < CULL * 0.5 {
                continue;
            }
            // the felt sits an eighth along the string: partials with a node there slip past it
            let touch = (std::f32::consts::PI * m.partial as f32 / 7.7).sin().powi(2);
            let sd = if damped && m.partial != 0 { dk * (0.3 + 1.1 * touch) * (m.partial as f32).min(9.0).sqrt() } else { 0.0 };
            for (l, x) in lanes.iter_mut().zip([r * w.cos(), r * w.sin(), m.l[0], m.l[1], m.r[0], m.r[1], sd, pk]) {
                l[fill] = x;
            }
            self.re_lane(q, fill, a);
            fill += 1;
            if fill == 4 {
                self.store(q, &lanes);
                (fill, q) = (0, q + 1);
                lanes = [[0.0; 4]; 8];
                if q == Q {
                    break;
                }
            }
        }
        if fill > 0 && q < Q {
            for i in fill..4 {
                self.re_lane(q, i, 0.0);
            }
            self.store(q, &lanes);
            q += 1;
        }
        self.n = q;
        for i in 0..q {
            (self.cr[i], self.ci[i]) = (self.cr0[i], self.ci0[i]);
        }
        self.damp = 0.0;
        self.t = 0;
        self.contact = (k.contact * sr * 2f32.powf((0.5 - p.hammer) * 0.8 + (64.0 - v127) / 127.0 * 0.5)).max(2.0);
        for (b, (n, hz)) in self.bands.iter_mut().zip(k.noise.iter().zip(BAND_HZ)) {
            let db = n.db + level + layered(hv, n.soft, n.mid) + p.knock_db;
            *b = Band {
                g: if hz < nyq { 10f32.powf(db / 20.0) } else { 0.0 },
                k: (-n.decay / sr).exp(),
                at: (rand() * (knock::LEN - 1) as f32) as usize,
            };
        }
        self.noise_left = (NOISE_S * sr) as u32;
        (self.on, self.key, self.id, self.held, self.live, self.age) = (true, key, id, true, live, age);
        (self.choked, self.fade, self.fade_step, self.pan) = (false, 1.0, 0.0, (1.0, 1.0));
        self.level = g;
    }

    #[inline]
    fn re_lane(&mut self, q: usize, i: usize, a: f32) {
        let mut x = if i == 0 { [0.0; 4] } else { self.re[q].to_array() };
        x[i] = a;
        self.re[q] = f32x4::from_array(x);
        self.im[q] = ZERO;
    }

    #[inline]
    fn store(&mut self, q: usize, l: &[[f32; 4]; 8]) {
        let v = l.map(f32x4::from_array);
        (self.cr0[q], self.ci0[q]) = (v[0], v[1]);
        (self.lr[q], self.li[q], self.rr[q], self.ri[q]) = (v[2], v[3], v[4], v[5]);
        (self.sd[q], self.pk[q]) = (v[6], v[7]);
    }

    /// How hard the damper presses, 0..1, and its glide: a changed value re-derives the running
    /// decays (once per chunk at most).
    pub fn set_damper(&mut self, to: f32, sr: f32) {
        if (self.damp - to).abs() < 1e-3 && (to != 0.0 || self.damp == 0.0) {
            return;
        }
        self.damp = if (self.damp - to).abs() < 0.02 { to } else { self.damp + (to - self.damp) * 0.25 };
        let k = f32x4::splat(-self.damp / sr);
        for i in 0..self.n {
            // e^x ≈ 1 + x + x²/2 for these tiny steps
            let x = self.sd[i] * k;
            let r = x * x * 0.5 + x + 1.0;
            self.cr[i] = self.cr0[i] * r;
            self.ci[i] = self.ci0[i] * r;
        }
    }

    /// Adds `m` ≤ [`CHUNK`] samples.
    pub fn render(&mut self, noise: &Knock, l: &mut [f32; CHUNK], r: &mut [f32; CHUNK], m: usize, cull: f32) {
        let (mut sl, mut sr_) = ([0f32; CHUNK], [0f32; CHUNK]);
        self.ring(&mut sl, &mut sr_, m);
        if self.noise_left > 0 {
            for (b, noise) in self.bands.iter_mut().zip(&noise.bands).filter(|(b, _)| b.g > 1e-7) {
                for i in 0..m {
                    let x = noise[(b.at + i) & (knock::LEN - 1)];
                    sl[i] += x[0] * b.g;
                    sr_[i] += x[1] * b.g;
                    b.g *= b.k;
                }
                b.at = (b.at + m) & (knock::LEN - 1);
            }
            self.noise_left = self.noise_left.saturating_sub(m as u32);
        }
        for i in 0..m {
            let mut g = self.fade;
            if (self.t as f32) < self.contact {
                g *= 0.5 - 0.5 * (std::f32::consts::PI * (self.t as f32 + 0.5) / self.contact).cos();
            }
            self.t = self.t.saturating_add(1);
            l[i] += sl[i] * g * self.pan.0;
            r[i] += sr_[i] * g * self.pan.1;
            if self.fade_step > 0.0 {
                self.fade = (self.fade - self.fade_step).max(0.0);
            }
        }
        if self.fade <= 0.0 {
            self.on = false;
            return;
        }
        self.sweep(cull);
    }

    /// The modes themselves, `m` samples on.
    fn ring(&mut self, sl: &mut [f32; CHUNK], sr: &mut [f32; CHUNK], m: usize) {
        #[cfg(target_arch = "x86_64")]
        if super::simd::available() {
            // whole passes of four groups: the ones past the end are silent
            let n = self.n.next_multiple_of(4).min(Q);
            self.re[self.n..n].fill(ZERO);
            self.im[self.n..n].fill(ZERO);
            let out = [&self.lr[..], &self.li[..], &self.rr[..], &self.ri[..]];
            // SAFETY: the processor has AVX2 and FMA
            unsafe { super::simd::modes(&mut self.re, &mut self.im, [&self.cr, &self.ci], out, n, sl, sr, m) };
            return;
        }
        let mut a = [ZERO; CHUNK];
        let mut b = [ZERO; CHUNK];
        let (oa, ob) = (&mut a[..m], &mut b[..m]);
        // two groups side by side keep both multiply ports busy through the rotation's latency
        let mut i = 0;
        while i < self.n {
            let (mut re, mut im) = (self.re[i], self.im[i]);
            let (cr, ci, lr, li, rr, ri) = (self.cr[i], self.ci[i], self.lr[i], self.li[i], self.rr[i], self.ri[i]);
            if i + 1 < self.n {
                let j = i + 1;
                let (mut re2, mut im2) = (self.re[j], self.im[j]);
                let (cr2, ci2, lr2, li2, rr2, ri2) = (self.cr[j], self.ci[j], self.lr[j], self.li[j], self.rr[j], self.ri[j]);
                for (x, y) in oa.iter_mut().zip(ob.iter_mut()) {
                    *x += (re * lr - im * li) + (re2 * lr2 - im2 * li2);
                    *y += (re * rr - im * ri) + (re2 * rr2 - im2 * ri2);
                    (re, im) = (re * cr - im * ci, re * ci + im * cr);
                    (re2, im2) = (re2 * cr2 - im2 * ci2, re2 * ci2 + im2 * cr2);
                }
                (self.re[j], self.im[j]) = (re2, im2);
            } else {
                for (x, y) in oa.iter_mut().zip(ob.iter_mut()) {
                    *x += re * lr - im * li;
                    *y += re * rr - im * ri;
                    (re, im) = (re * cr - im * ci, re * ci + im * cr);
                }
            }
            (self.re[i], self.im[i]) = (re, im);
            i += 2;
        }
        for i in 0..m {
            sl[i] = a[i].reduce_add();
            sr[i] = b[i].reduce_add();
        }
    }

    /// Drops groups that have died away and notes the loudest that is left.
    fn sweep(&mut self, cull: f32) {
        let lim = CULL * CULL * cull * cull;
        let (mut i, mut top) = (0, 0f32);
        while i < self.n {
            let e = (self.re[i] * self.re[i] + self.im[i] * self.im[i]) * self.pk[i] * self.pk[i];
            let e = e.to_array().into_iter().fold(0.0, f32::max);
            top = top.max(e);
            if e < lim {
                self.n -= 1;
                let z = self.n;
                for a in [
                    &mut self.re,
                    &mut self.im,
                    &mut self.cr0,
                    &mut self.ci0,
                    &mut self.cr,
                    &mut self.ci,
                    &mut self.lr,
                    &mut self.li,
                    &mut self.rr,
                    &mut self.ri,
                    &mut self.sd,
                    &mut self.pk,
                ] {
                    a[i] = a[z];
                }
            } else {
                i += 1;
            }
        }
        self.level = top.sqrt() * self.fade;
        if self.n == 0 && self.noise_left == 0 {
            self.on = false;
        }
    }
}

/// The measured key closest to `key`.
pub fn nearest(keys: &[table::Key], key: u8) -> Option<&table::Key> {
    let i = (key.max(LOW) - LOW + 1) as usize / 3;
    keys.get(i.min(keys.len().max(1) - 1))
}

/// Level of a mode at hammer velocity `v` (0..127+), dB against the loud layer. Beyond the
/// measured layers it goes on at the same slope, less and less.
fn layered(v: f32, soft: f32, mid: f32) -> f32 {
    let [a, b, c] = LAYER_VEL.map(f32::log2);
    let x = v.max(1.0).log2();
    if x < a {
        let s = ((mid - soft) / (b - a)).clamp(0.0, 30.0);
        soft - s * 1.5 * (1.0 - (-(a - x) / 1.5).exp())
    } else if x < b {
        soft + (mid - soft) * (x - a) / (b - a)
    } else if x < c {
        mid + (0.0 - mid) * (x - b) / (c - b)
    } else {
        let s = (-mid / (c - b)).clamp(0.0, 30.0);
        s * 0.5 * (1.0 - (-(x - c) / 0.5).exp())
    }
}

/// What the layers alone would do to the note's level at `v`: energy of all its modes, dB.
fn layer_db(v: f32, k: &table::Key) -> f32 {
    let mut e = 0.0;
    let mut e0 = 0.0;
    for m in k.modes.iter().filter(|m| m.partial != 0) {
        let x = (m.l[0] * m.l[0] + m.l[1] * m.l[1] + m.r[0] * m.r[0] + m.r[1] * m.r[1]) / m.sigma.max(2.0);
        e0 += x;
        e += x * 10f32.powf(layered(v, m.soft, m.mid) / 10.0);
    }
    10.0 * (e / e0.max(1e-30)).max(1e-12).log10()
}

/// The note's level against velocity 108, dB: at full Dynamics 40 dB from the softest to the
/// loudest a pianist plays.
fn level_db(v: f32, dynamics: f32) -> f32 {
    let x = (v / 108.0).log2();
    // about 12 dB per doubling, easing off towards ppp so quiet notes still speak
    dynamics * 12.0 * if x > 0.0 { x } else { x / (1.0 - 0.12 * x) }
}

/// How much longer than on the measured instrument the strings sing: a nine-foot grand holds its
/// melody register longer.
fn sing(key: u8) -> f32 {
    1.0 + 0.25 * ((key as f32 - 40.0) / 20.0).clamp(0.0, 1.0)
}

/// Seconds a damped string takes to fall 60 dB.
fn damper_t60(key: u8) -> f32 {
    let x = (key as f32 - 21.0) / 67.0;
    1.2 * (0.2f32 / 1.2).powf(x.clamp(0.0, 1.0))
}
