//! The piece of amber the sound lies in: a polished slab, lit from above, seen as light that went
//! through it. Its thickness, light and gloss are worked out once per window size ([`Stone::new`]);
//! [`Stone::draw`] then colours them, so the stone can change with every knob and note.
//!
//! What it shows is the sound: the colour follows the filter (a closed one is dark cognac, an open
//! one honey), noise leaves bubbles in it, and it lights up from inside while notes play.

use tiny_skia::Pixmap;

/// Room around the slab for its shadow and the light it lets onto the table.
const MARGIN: f32 = 26.0;
/// How far in from the edge the polish curves.
const BEVEL: f32 = 30.0;
/// The colour of a reflection.
const GLOSS: [f32; 3] = [1.0, 0.95, 0.86];

#[derive(Clone, Copy)]
struct Spot {
    /// How much amber the light passed (1 = 255/64).
    depth: u8,
    light: u8,
    gloss: u8,
    /// How much of the pixel is stone.
    cover: u8,
    /// Outside: light through the stone onto the table, and the shadow.
    spill: u8,
    shade: u8,
}

pub struct Stone {
    spots: Vec<Spot>,
    w: usize,
    /// Device position of the first spot.
    at: (i32, i32),
}

/// What the sound does to the stone, each 0..1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// How open the filter is.
    pub open: f32,
    pub glow: f32,
}

fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    (n ^ (n >> 15)) as f32 / u32::MAX as f32
}

/// Smooth noise, 0..1.
fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let s = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (fx, fy, ix, iy) = (s(x - ix), s(y - iy), ix as i32, iy as i32);
    let (a, b) = (hash(ix, iy), hash(ix + 1, iy));
    let (c, d) = (hash(ix, iy + 1), hash(ix + 1, iy + 1));
    a + (b - a) * fx + (c + (d - c) * fx - a - (b - a) * fx) * fy
}

fn layers(x: f32, y: f32) -> f32 {
    noise(x, y) * 0.55 + noise(x * 2.1 + 7.0, y * 2.1) * 0.3 + noise(x * 4.3, y * 4.3 + 3.0) * 0.15
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far inside the slab (`w` × `h`) a point is, negative outside. No edge of a found stone is
/// quite straight.
fn inside(x: f32, y: f32, w: f32, h: f32) -> f32 {
    let (cx, cy) = (x - w / 2.0, y - h / 2.0);
    let along = noise(x * 0.011 + 3.0, if cy < 0.0 { 1.0 } else { 9.0 }) - 0.5;
    let up = noise(if cx < 0.0 { 21.0 } else { 33.0 }, y * 0.02) - 0.5;
    let (hw, hh) = (w / 2.0 - 4.0 + up * 10.0, h / 2.0 - 4.0 + along * 9.0);
    // the corners are worn differently
    let r = match (cx < 0.0, cy < 0.0) {
        (true, true) => 34.0,
        (false, true) => 46.0,
        (false, false) => 30.0,
        (true, false) => 50.0,
    };
    let (qx, qy) = (cx.abs() - hw + r, cy.abs() - hh + r);
    r - qx.max(0.0).hypot(qy.max(0.0)) - qx.max(qy).min(0.0)
}

fn dome(d: f32) -> f32 {
    let t = 1.0 - (d / BEVEL).clamp(0.0, 1.0);
    (1.0 - t * t).sqrt()
}

impl Stone {
    /// A slab of `w` × `h` logical pixels at (`x`, `y`), `scale` device pixels to one.
    pub fn new(x: f32, y: f32, w: f32, h: f32, scale: f32) -> Self {
        let at = (((x - MARGIN) * scale).floor() as i32, ((y - MARGIN) * scale).floor() as i32);
        let (pw, ph) = (((w + 2.0 * MARGIN) * scale).ceil() as usize, ((h + 2.0 * MARGIN) * scale).ceil() as usize);
        let mut spots = Vec::with_capacity(pw * ph);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        for j in 0..ph {
            let py = (at.1 as f32 + j as f32 + 0.5) / scale - y;
            for i in 0..pw {
                let px = (at.0 as f32 + i as f32 + 0.5) / scale - x;
                let d = inside(px, py, w, h);
                let cover = (d * scale + 0.5).clamp(0.0, 1.0);
                let mut spot = Spot { depth: 0, light: 0, gloss: 0, cover: byte(cover), spill: 0, shade: 0 };
                if cover < 1.0 {
                    // the lamp hangs above, a little left: shadow and light fall down and right
                    let s = inside(px - 4.0, py - 9.0, w, h);
                    spot.shade = byte(0.6 * smooth(-16.0, 6.0, s));
                    spot.spill = byte(0.5 * smooth(-15.0, 16.0, inside(px - 5.0, py - 10.0, w, h)) * smooth(0.55, 1.0, py / h));
                }
                if cover > 0.0 {
                    let z = dome(d);
                    let e = 0.75;
                    // flat past the bevel
                    let (gx, gy) = if d > BEVEL + 2.0 {
                        (0.0, 0.0)
                    } else {
                        (
                            dome(inside(px + e, py, w, h)) - dome(inside(px - e, py, w, h)),
                            dome(inside(px, py + e, w, h)) - dome(inside(px, py - e, w, h)),
                        )
                    };
                    // the surface leans away from the middle; its gentle swell keeps the face alive
                    let swell = (noise(px * 0.012, py * 0.02 + 40.0) - 0.5) * 0.24;
                    let (nx, ny) = (-gx * BEVEL / (2.0 * e) * 0.55 + swell, -gy * BEVEL / (2.0 * e) * 0.55 + swell * 0.6);
                    // resin came in flows, one over another: warped layers, lying at a slant
                    let bend = layers(px * 0.008 + 11.0, py * 0.016) * 3.0;
                    let flow = layers(px * 0.006 + bend, py * 0.03 - px * 0.004 + bend * 1.4);
                    let veil = smooth(0.36, 0.86, layers(px * 0.012 - bend * 0.5, py * 0.03 + bend));
                    let depth = z * (1.0 + 1.0 * flow) + 0.34;
                    // lit from above left, the light gathers at the far side
                    let far = smooth(-0.15, 1.1, 0.72 * py / h + 0.28 * px / w);
                    let rim = (nx * 0.35 + ny).max(0.0);
                    let light = 0.34 + 0.26 * far * far + 0.17 * rim.min(1.0) + 0.13 * veil * (0.5 + 0.5 * far) - 0.12 * (-ny).max(0.0);
                    // a long window's reflection along the top edge, and a thin one below
                    let top = smooth(0.30, 0.62, -ny) * smooth(1.25, 0.70, -ny) * smooth(0.02, 0.10, px / w) * smooth(0.97, 0.70, px / w);
                    let low = smooth(0.55, 1.0, ny) * 0.10;
                    let fresnel = (1.0 - z).powi(3) * 0.12;
                    spot.depth = byte(depth / 4.0);
                    spot.light = byte(light);
                    spot.gloss = byte(top * 0.36 + low + fresnel);
                }
                spots.push(spot);
            }
        }
        Self { spots, w: pw, at }
    }

    pub fn draw(&self, pix: &mut Pixmap, look: Look) {
        // Beer–Lambert: amber lets red through, stops blue first
        let dense = 2.35 - 1.75 * look.open;
        let body: Vec<[f32; 3]> = (0..256).map(|i| [0.20, 0.95, 3.1].map(|k: f32| (-k * dense * i as f32 / 64.0).exp())).collect();
        // from inside the light has half the way to go
        let ember: Vec<[f32; 3]> = (0..256)
            .map(|i| [0.10, 0.62, 2.6].map(|k: f32| (-k * (0.7 + 0.3 * dense) * i as f32 / 64.0).exp() * 0.55 * look.glow))
            .collect();
        // the face of the stone is hundreds of thousands of pixels, up to 30 times a second: whole
        // numbers and tables there, the exact blend only along the edge and on the table
        const ONE: f32 = 4095.0;
        let level = |i: usize| i as f32 / 255.0;
        let through: Vec<[u32; 3]> = body.iter().map(|c| c.map(|v| (v * 2.1 * ONE) as u32)).collect();
        let inner: Vec<[u32; 3]> = ember.iter().map(|c| c.map(|v| (v * ONE) as u32)).collect();
        let lights: Vec<[u32; 2]> = (0..256).map(|i| [level(i) * level(i), 0.35 + level(i)].map(|v| (v * 1024.0) as u32)).collect();
        let shine: Vec<[u32; 3]> = (0..256).map(|i| GLOSS.map(|k| (level(i) * level(i) * k * ONE) as u32)).collect();
        let screen: Vec<u8> = (0..=ONE as usize).map(|i| ((i as f32 / ONE).sqrt() * 255.0) as u8).collect();

        let (pw, ph) = (pix.width() as i32, pix.height() as i32);
        // the columns of the slab that are in the picture
        let from = (-self.at.0).clamp(0, self.w as i32) as usize;
        let to = (pw - self.at.0).clamp(from as i32, self.w as i32) as usize;
        let data = pix.data_mut();
        for (j, row) in self.spots.chunks_exact(self.w).enumerate() {
            let y = self.at.1 + j as i32;
            if y < 0 || y >= ph || from == to {
                continue;
            }
            let at = ((y * pw + self.at.0 + from as i32) * 4) as usize;
            for (px, s) in data[at..].as_chunks_mut::<4>().0.iter_mut().zip(&row[from..to]) {
                let (depth, light) = (s.depth as usize, s.light as usize);
                if s.cover == 255 {
                    let (t, e, l, g) = (&through[depth], &inner[depth], &lights[light], &shine[s.gloss as usize]);
                    for c in 0..3 {
                        px[c] = screen[(((t[c] * l[0] + e[c] * l[1]) >> 10) + g[c]).min(ONE as u32) as usize];
                    }
                    continue;
                }
                if (s.cover | s.spill | s.shade) == 0 {
                    continue;
                }
                let (cover, light, gloss) = (level(s.cover as usize), level(light), level(s.gloss as usize));
                let dark = 1.0 - level(s.shade as usize);
                let spill = level(s.spill as usize) * (0.05 + 0.03 * look.open + 0.22 * look.glow);
                for c in 0..3 {
                    // light adds up squared: the screen's own curve, near enough
                    let was = f32::from(px[c]) / 255.0;
                    let table = was * was * dark * dark + spill * [1.0, 0.42, 0.08][c];
                    let stone = body[depth][c] * light * light * 2.1 + ember[depth][c] * (0.35 + light) + gloss * gloss * GLOSS[c];
                    px[c] = ((table + (stone - table) * cover).clamp(0.0, 1.0).sqrt() * 255.0) as u8;
                }
            }
        }
    }
}

/// The bubbles `noise` (0..1) leaves: place in the slab (0..1), radius in logical pixels.
pub fn bubbles(noise: f32) -> impl Iterator<Item = (f32, f32, f32)> {
    // a few are always there: real amber has them
    let n = 5 + (noise * 70.0) as i32;
    (0..n).map(|i| {
        let r = hash(i, 5);
        (0.03 + 0.94 * hash(i, 1), 0.10 + 0.80 * hash(i, 2), 1.1 + 2.6 * r * r * r)
    })
}
