//! Night train. Keep the 1080-unit composition in sync with ui/src/views/trainScene.ts.
//! Only the carriage lights, passing train and foreground poles move.
use super::*;

// A stable skyline, independent of resolution, frame order and platform RNG.
pub(super) fn noise(seed: u32) -> f32 {
    ((seed.wrapping_mul(2654435761) ^ seed.wrapping_mul(17431)) >> 16) as f32 / 65536.
}

const INK: [u8; 3] = [18, 14, 30];
const LIGHT: [u8; 3] = [255, 222, 150];

impl Scenes {
    pub(super) fn train_static(&self, pix: &mut Pixmap) {
        let u = self.h / 1080.;
        let w = self.w / u;
        let tint = self.pal.of([255, 91, 47]);
        let stops = vec![
            GradientStop::new(0., Color::from_rgba8(20, 17, 44, 200)),
            GradientStop::new(0.42, Color::from_rgba8(tint[0], tint[1], tint[2], 100)),
            GradientStop::new(0.69, Color::from_rgba8(tint[0], tint[1], tint[2], 240)),
        ];
        if let Some(shader) =
            LinearGradient::new(Point::from_xy(0., 0.), Point::from_xy(0., self.h), stops, SpreadMode::Pad, Transform::identity())
        {
            let paint = Paint { shader, ..Default::default() };
            pix.fill_rect(Rect::from_xywh(0., 0., self.w, self.h).unwrap(), &paint, Transform::identity(), None);
        }
        let sun = self.w * 0.69;
        glow(pix, sun, 427. * u, 650. * u, tint, 0.9);
        fill_circle(pix, sun, 427. * u, (w * 0.25).min(186.) * u, self.pal.warm(), 1.);
        for i in 0..150 {
            fill_circle(pix, noise(i) * self.w, noise(i * 31) * 355. * u, 1.3 * u, LIGHT, 0.5);
        }
        for i in 0..20 {
            fill_rect(pix, noise(i * 57) * self.w, (260. + noise(i * 27) * 310.) * u, noise(i * 41) * 430. * u, 6. * u, INK, 0.2);
        }
        for (layer, width) in [54., 93., 137.].into_iter().enumerate() {
            for j in 0..(w / width).ceil() as u32 {
                let seed = 73 * layer as u32 + j;
                let x = j as f32 * width;
                let y = 538. + layer as f32 * 78. - noise(seed * 13 + 1).powi(3) * 235.;
                let shade = [0.58, 0.81, 1.][layer];
                fill_rect(pix, x * u, y * u, (width + 1.) * u, (930. - y) * u, INK, shade);
                fill_rect(pix, (x + 8.) * u, (y - 16.) * u, width * 0.6 * u, 16. * u, INK, shade);
                if noise(seed + 8) > 0.55 {
                    fill_rect(pix, (x + 21.) * u, (y - 86.) * u, 3. * u, 70. * u, INK, shade);
                    fill_circle(pix, (x + 22.) * u, (y - 86.) * u, 3. * u, tint, 1.);
                }
                for col in 0..(width / 16.) as u32 {
                    for row in 0..22 {
                        let light = noise(seed * 187 + col * 13 + row * 19);
                        if light > 0.71 {
                            fill_rect(
                                pix,
                                (x + 8. + col as f32 * 16.) * u,
                                (y + 10. + row as f32 * 17.) * u,
                                8. * u,
                                5. * u,
                                if light > 0.94 { LIGHT } else { tint },
                                0.66,
                            );
                        }
                    }
                }
            }
        }
        fill_rect(pix, 0., 776. * u, self.w, 45. * u, INK, 1.);
        fill_rect(pix, 0., 776. * u, self.w, 4. * u, tint, 1.);
        fill_rect(pix, 0., 925. * u, self.w, 155. * u, INK, 1.);
        for j in 0..(w / 480.).ceil() as usize {
            let x = (55. + j as f32 * 480.) * u;
            fill_rect(pix, x, 820. * u, 57. * u, 110. * u, INK, 1.);
            line_seg(pix, x + 32. * u, 911. * u, x + 175. * u, 810. * u, 27. * u, INK, 1.);
        }
    }

    pub(super) fn train_overlay(&self, f: usize, pix: &mut Pixmap) {
        let u = self.h / 1080.;
        let w = self.w / u;
        let sec = (f as f64 / self.fps) as f32;
        let tint = self.pal.of([255, 91, 47]);
        let low = self.bands.get(f).map_or(0., |b| b[0].clamp(0., 1.));
        let light = if self.pal.project { LIGHT } else { self.pal.accent_hi };
        let front = w - ((sec * 432. + w * 0.72) % (w + 7. * 546. + 160.));
        for j in 0..7 {
            let x = front + j as f32 * 546.;
            if x > w || x < -546. {
                continue;
            }
            fill_rect(pix, x * u, 630. * u, 538. * u, 135. * u, [39, 30, 48], 1.);
            fill_rect(pix, (x + 10.) * u, 620. * u, 516. * u, 12. * u, [52, 34, 57], 1.);
            fill_rect(pix, x * u, 720. * u, 538. * u, 14. * u, tint, 1.);
            fill_rect(pix, x * u, 633. * u, 538. * u, 5. * u, tint, 1.);
            for m in 0..8 {
                let q = x + 19. + 64. * m as f32;
                fill_rect(pix, q * u, 651. * u, 49. * u, 53. * u, light, 0.65 + 0.35 * low);
                if noise(j * 8 + m) > 0.45 {
                    fill_circle(pix, (q + 22.) * u, 687. * u, 8. * u, INK, 1.);
                    fill_rect(pix, (q + 10.) * u, 695. * u, 22. * u, 10. * u, INK, 1.);
                }
                if m % 4 == 0 {
                    fill_rect(pix, (q + 22.) * u, 644. * u, 4. * u, 107. * u, INK, 1.);
                }
            }
        }
        glow(pix, front * u, 721. * u, 145. * u, light, 1.);
        fill_rect(pix, (front - 5.) * u, 714. * u, 16. * u, 16. * u, light, 1.);
        for j in 0..(w / 1260.).ceil() as usize + 1 {
            let x = j as f32 * 1260. - (sec * 810.) % 1260.;
            fill_rect(pix, x * u, 260. * u, 22. * u, self.h, INK, 1.);
            fill_rect(pix, (x - 170.) * u, 260. * u, 175. * u, 14. * u, INK, 1.);
            fill_rect(pix, (x - 170.) * u, 274. * u, 110. * u, 8. * u, light, 1.);
            glow(pix, (x - 115.) * u, 278. * u, 145. * u, tint, 0.6 + low);
        }
        for j in 0..80 {
            let x = (noise(j + 9) * (w + 230.) - sec * 820.).rem_euclid(w + 230.) - 230.;
            fill_rect(pix, x * u, (946. + noise(j * 31) * 125.) * u, noise(j + 97) * 220. * u, 4. * u, tint, 0.34);
        }
    }
}
