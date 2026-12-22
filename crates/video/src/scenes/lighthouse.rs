//! Lighthouse. Keep the 1080-unit composition in sync with ui/src/views/lighthouseScene.ts.
//! The lamp faces you on every downbeat, the bass raises the sea, the highs light the stars and
//! the ship sails to the harbour over the length of the song.
use super::train::noise;
use super::*;

const INK: [u8; 3] = [7, 11, 22];
const PALE: [u8; 3] = [223, 232, 242];
const LAMP: [u8; 3] = [255, 217, 138];
const SEA: [u8; 3] = [31, 124, 140];
const HORIZON: f32 = 600.;
const LAMP_Y: f32 = 236.;
const BEAM: f32 = 1500.;
/// How much of the sea's colour each row of the swell keeps, back to front.
const ROWS: [f32; 6] = [0.36, 0.25, 0.17, 0.12, 0.08, 0.05];

fn row_y(k: f32) -> f32 {
    HORIZON + 28. + k * 34. + k * k * 9.
}

fn row_amp(k: f32, low: f32) -> f32 {
    (3. + k * 4.) * (0.6 + 2. * low)
}

/// A closed shape in 1080 units.
fn poly(pix: &mut Pixmap, u: f32, pts: &[(f32, f32)], rgb: [u8; 3], a: f32) {
    let mut p = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(x * u, y * u);
        } else {
            p.line_to(x * u, y * u);
        }
    }
    p.close();
    fill(pix, p.finish(), rgb, a);
}

/// A glow squashed to `rx` × `ry`.
fn oval_glow(pix: &mut Pixmap, u: f32, c: (f32, f32), r: (f32, f32), rgb: [u8; 3], a: f32) {
    if a <= 0.003 {
        return;
    }
    let col = |al: f32| Color::from_rgba8(rgb[0], rgb[1], rgb[2], (al * a.min(1.) * 255.) as u8);
    let stops = vec![GradientStop::new(0., col(0.55)), GradientStop::new(0.4, col(0.2)), GradientStop::new(1., col(0.))];
    let o = Point::from_xy(0., 0.);
    let Some(shader) = RadialGradient::new(o, o, 100., stops, SpreadMode::Pad, Transform::identity()) else { return };
    let Some(path) = PathBuilder::from_circle(0., 0., 100.) else { return };
    let paint = Paint { shader, anti_alias: true, ..Default::default() };
    let t = Transform::from_row(r.0 * u / 100., 0., 0., r.1 * u / 100., c.0 * u, c.1 * u);
    pix.fill_path(&path, &paint, FillRule::Winding, t, None);
}

/// The beam at `angle`: its sine is 1 pointing at you, -1 out to sea.
fn beam(pix: &mut Pixmap, u: f32, x: f32, angle: f32, rgb: [u8; 3], a: f32) {
    let (facing, side) = angle.sin_cos();
    if side.abs() < 0.02 {
        return;
    }
    let (spread, drop) = (70. + 130. * facing.max(0.), 60. + facing * 150.);
    let a = (a * (0.7 + 0.3 * facing)).clamp(0., 1.);
    let col = |al: f32| Color::from_rgba8(rgb[0], rgb[1], rgb[2], (al * a * 255.) as u8);
    let stops = vec![GradientStop::new(0., col(0.55)), GradientStop::new(0.4, col(0.25)), GradientStop::new(1., col(0.))];
    let end = x + side * BEAM;
    let Some(shader) =
        LinearGradient::new(Point::from_xy(x * u, 0.), Point::from_xy(end * u, 0.), stops, SpreadMode::Pad, Transform::identity())
    else {
        return;
    };
    let mut p = PathBuilder::new();
    p.move_to(x * u, (LAMP_Y - 7.) * u);
    p.line_to(end * u, (LAMP_Y + drop - spread) * u);
    p.line_to(end * u, (LAMP_Y + drop + spread) * u);
    p.line_to(x * u, (LAMP_Y + 7.) * u);
    p.close();
    if let Some(path) = p.finish() {
        pix.fill_path(&path, &Paint { shader, anti_alias: true, ..Default::default() }, FillRule::Winding, Transform::identity(), None);
    }
}

fn ship(pix: &mut Pixmap, u: f32, x: f32, y: f32, lamp: [u8; 3]) {
    let mut rect = |dx: f32, dy: f32, w: f32, h: f32, c: [u8; 3]| fill_rect(pix, (x + dx) * u, (y + dy) * u, w * u, h * u, c, 1.);
    rect(-46., -36., 62., 20., INK);
    rect(-34., -50., 32., 15., INK);
    rect(-12., -68., 12., 20., INK);
    rect(36., -62., 3., 44., INK);
    for i in 0..5 {
        rect(-40. + i as f32 * 11., -30., 6., 6., lamp);
    }
    poly(pix, u, &[(x - 62., y - 17.), (x + 70., y - 20.), (x + 54., y + 5.), (x - 52., y + 5.)], INK, 1.);
    fill_circle(pix, (x + 37.5) * u, (y - 63.) * u, 3.5 * u, lamp, 1.);
}

fn tower(pix: &mut Pixmap, u: f32, x: f32, w: f32, stripe: [u8; 3], lamp: [u8; 3]) {
    let right = w.max(x + 160.) + 10.;
    let rock = [
        (x - 250., 790.),
        (x - 196., 662.),
        (x - 142., 612.),
        (x - 118., 560.),
        (x - 62., 522.),
        (x + 74., 514.),
        (x + 150., 548.),
        (right, 578.),
        (right, 790.),
    ];
    poly(pix, u, &rock, INK, 1.);
    let rect = |pix: &mut Pixmap, dx: f32, y: f32, w: f32, h: f32, c: [u8; 3]| fill_rect(pix, (x + dx) * u, y * u, w * u, h * u, c, 1.);
    // the keeper's house
    rect(pix, 52., 474., 84., 48., INK);
    poly(pix, u, &[(x + 44., 476.), (x + 94., 446.), (x + 144., 476.)], INK, 1.);
    rect(pix, 70., 490., 12., 14., lamp);
    rect(pix, 104., 490., 12., 14., lamp);
    // five bands from the rock to the gallery, narrowing
    for i in 0..5 {
        let y0 = 522. - i as f32 * 50.;
        let (y1, a) = (y0 - 50., 36. - i as f32 * 2.6);
        let b = a - 2.6;
        let col = if i % 2 == 1 { stripe } else { [170, 182, 198] };
        poly(pix, u, &[(x - a, y0), (x + a, y0), (x + b, y1), (x - b, y1)], col, 1.);
        // the side turned from the moon
        poly(pix, u, &[(x + a * 0.1, y0), (x + a, y0), (x + b, y1), (x + b * 0.1, y1)], INK, 0.5);
    }
    rect(pix, -34., 262., 68., 11., INK);
    rect(pix, -20., 206., 40., 58., INK);
    poly(pix, u, &[(x - 26., 208.), (x, 178.), (x + 26., 208.)], INK, 1.);
    rect(pix, -1.5, 160., 3., 22., INK);
    rect(pix, -15., 213., 30., 45., lamp);
    rect(pix, -6., 213., 2., 45., INK);
    rect(pix, 4., 213., 2., 45., INK);
}

impl Scenes {
    pub(super) fn lighthouse_static(&self, pix: &mut Pixmap) {
        let u = self.h / 1080.;
        let w = self.w / u;
        let tint = self.pal.of(SEA);
        fill_rect(pix, 0., 0., self.w, self.h, INK, 1.);
        fill_vgrad(pix, 0., 0., self.w, HORIZON * 0.55 * u, tint, 0.04, 0.275);
        fill_vgrad(pix, 0., HORIZON * 0.55 * u, self.w, HORIZON * 0.45 * u, tint, 0.275, 0.82);
        for i in 1..=140 {
            let a = 0.15 + 0.4 * noise(i * 7);
            fill_circle(pix, noise(i) * self.w, noise(i * 31) * 470. * u, (0.8 + noise(i * 13)) * u, PALE, a);
        }
        let moon = w * 0.26;
        oval_glow(pix, u, (moon, 190.), (330., 330.), PALE, 0.5);
        fill_circle(pix, moon * u, 190. * u, 58. * u, PALE, 0.95);
        for (dx, y, r) in [(-18., 178., 13.), (16., 204., 18.), (14., 166., 7.)] {
            fill_circle(pix, (moon + dx) * u, y * u, r * u, tint, 0.18);
        }
        // the far coast
        let mut coast = vec![(0., HORIZON)];
        let mut x = 0;
        while x as f32 <= w * 0.5 {
            coast.push((x as f32, HORIZON - (26. + 30. * noise(x + 5)) * (1. - x as f32 / (w * 0.5))));
            x += 30;
        }
        coast.push((w * 0.5, HORIZON));
        poly(pix, u, &coast, INK, 0.45);
        fill_vgrad(pix, 0., HORIZON * u, self.w, self.h - HORIZON * u, tint, 0.59, 0.157);
    }

    pub(super) fn lighthouse_overlay(&self, f: usize, pix: &mut Pixmap) {
        let u = self.h / 1080.;
        let w = self.w / u;
        let sec = (f as f64 / self.fps) as f32;
        let tint = self.pal.of(SEA);
        let lamp = if self.pal.project { LAMP } else { self.pal.accent_hi };
        let [low, _, high] = self.bands.get(f).copied().unwrap_or_default().map(|v| v.clamp(0., 1.));
        let power = 0.65 + 0.35 * self.master.get(f).map_or(0., |m| m.clamp(0., 1.));
        let beat = self.beat(f);
        // half a turn a bar: one of the two beams faces you on the downbeat
        let (bar, start, len) = self.song.bar_of(beat);
        let turn = (bar.rem_euclid(2) as f64 + (beat - start) / len) as f32;
        let angle = PI * (turn + 0.5);
        let (x, moon) = (w * 0.76, w * 0.26);

        for i in 1..=40u32 {
            let a = (high * 1.6).min(1.) * (0.5 + 0.5 * (sec * (2. + 3. * noise(i)) + i as f32).sin());
            let (sx, sy) = (noise(i * 3 + 500) * w, noise(i * 17 + 40) * 440.);
            fill_circle(pix, sx * u, sy * u, (1.6 + 1.6 * noise(i * 5)) * u, PALE, a);
        }
        let from = w * 0.06;
        let progress = if self.song.len > 0. { (beat / self.song.len).clamp(0., 1.) as f32 } else { 0. };
        let sx = from + ((x - 300.).max(from) - from) * progress;
        ship(pix, u, sx, HORIZON + 2. + (sec * 1.7).sin() * (1. + 4. * low), lamp);

        let far = if angle.sin() < 0. { angle } else { angle + PI };
        beam(pix, u, x, far, lamp, power);
        let near = far + PI;
        let facing = near.sin().max(0.);

        // the swell: rows of water, nearer ones larger, faster and darker, each opaque and
        // only as deep as the next one hides
        for (i, keep) in ROWS.into_iter().enumerate() {
            let k = i as f32;
            let (y, amp, len) = (row_y(k), row_amp(k, low), 26. + k * 15.);
            let drift = sec * (0.5 + k * 0.13) * if i % 2 == 1 { -1. } else { 1. };
            if i == 3 {
                tower(pix, u, x, w, self.pal.of([200, 85, 61]), lamp);
            }
            let mut crest = PathBuilder::new();
            let mut q = -24.;
            while q <= w + 24. {
                let yy = y - amp * ((q / len + drift + k * 2.1).sin() + 0.45 * (q / (len * 0.43) - drift * 1.7 + k).sin());
                if q < 0. {
                    crest.move_to(q * u, yy * u);
                } else {
                    crest.line_to(q * u, yy * u);
                }
                q += 24.;
            }
            let mut water = crest.clone();
            stroke(pix, crest.finish(), tint, (0.35 + 0.6 * low).min(1.), (2. + k * 0.5) * u);
            let foot = if i < 5 { row_y(k + 1.) + row_amp(k + 1., low) * 1.45 + 2. } else { 1090. };
            water.line_to((w + 48.) * u, foot * u);
            water.line_to(-24. * u, foot * u);
            water.close();
            let col = std::array::from_fn(|c| (f32::from(INK[c]) + (f32::from(tint[c]) - f32::from(INK[c])) * keep).round() as u8);
            fill(pix, water.finish(), col, 1.);
        }

        // the moon's path on the water
        for i in 0..15u32 {
            let k = i as f32;
            let len = (24. + 90. * noise(i * 11 + 3)) * (1. + 0.6 * high) * (0.6 + k / 12.);
            let mx = moon + (sec * 1.4 + k * 1.9).sin() * (8. + k * 2.) - len / 2.;
            fill_rect(pix, mx * u, (HORIZON + 10. + k * 23.) * u, len * u, (2.5 + k * 0.22) * u, PALE, 0.34 - k * 0.018);
        }
        // where the near beam lands on the water
        oval_glow(pix, u, (x + near.cos() * 760., 840.), (420., 80.), lamp, 0.55 * facing * power);
        beam(pix, u, x, near, lamp, power);
        oval_glow(pix, u, (x, LAMP_Y), (120., 120.), lamp, power);
        // the flash as a beam swings past you
        let flash = facing.powi(24);
        oval_glow(pix, u, (x, LAMP_Y), (130. + 230. * flash, 130. + 230. * flash), lamp, flash * power);
    }
}
