//! Text on the video canvas: Geist Medium (SIL OFL, the font `crates/plugin-windows/fonts`
//! bundles, with its Latin Extended part for names like "Łódź"), rasterised by `fontdue` and
//! composited onto the `tiny-skia` pixmap. Glyph bitmaps are cached per (character, size), so a
//! label redrawn every frame is rasterised once.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use tiny_skia::Pixmap;

struct Fonts {
    main: fontdue::Font,
    ext: fontdue::Font,
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let load =
            |bytes: &[u8]| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).expect("the bundled Geist font parses");
        Fonts {
            main: load(include_bytes!("../../plugin-windows/fonts/Geist-Medium.ttf")),
            ext: load(include_bytes!("../../plugin-windows/fonts/Geist-Medium-LatinExt.ttf")),
        }
    })
}

/// The font that has `c`, and the character to draw (`?` when neither has it).
fn font_for(c: char) -> (&'static fontdue::Font, char) {
    let f = fonts();
    if f.main.lookup_glyph_index(c) != 0 {
        (&f.main, c)
    } else if f.ext.lookup_glyph_index(c) != 0 {
        (&f.ext, c)
    } else {
        (&f.main, '?')
    }
}

/// Whether the bundled fonts draw `c` (rather than `?`).
pub fn has_glyph(c: char) -> bool {
    font_for(c).1 == c
}

/// Horizontal anchor of a run of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

struct Glyph {
    metrics: fontdue::Metrics,
    coverage: Vec<u8>,
}

/// A glyph cache; one per renderer.
#[derive(Default)]
pub struct Text {
    cache: RefCell<HashMap<(char, u32), std::rc::Rc<Glyph>>>,
}

impl Text {
    fn glyph(&self, c: char, px: f32) -> std::rc::Rc<Glyph> {
        let key = (c, (px * 4.0).round() as u32);
        if let Some(g) = self.cache.borrow().get(&key) {
            return g.clone();
        }
        let (font, ch) = font_for(c);
        let (metrics, coverage) = font.rasterize(ch, px);
        let g = std::rc::Rc::new(Glyph { metrics, coverage });
        let mut cache = self.cache.borrow_mut();
        // a song's labels are a few hundred distinct glyphs; a runaway (every size of every
        // character) is cleared rather than kept
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(key, g.clone());
        g
    }

    /// Width of `s` at `px` pixels.
    pub fn width(&self, s: &str, px: f32) -> f32 {
        s.chars().map(|c| self.glyph(c, px).metrics.advance_width).sum()
    }

    /// `s` cut to `max` pixels with an ellipsis (empty when not even that fits).
    pub fn fit(&self, s: &str, px: f32, max: f32) -> String {
        if self.width(s, px) <= max {
            return s.to_owned();
        }
        let dots = self.glyph('…', px).metrics.advance_width;
        let mut out = String::new();
        let mut w = 0.0;
        for c in s.chars() {
            let a = self.glyph(c, px).metrics.advance_width;
            if w + a + dots > max {
                break;
            }
            w += a;
            out.push(c);
        }
        if out.is_empty() {
            return out;
        }
        out.push('…');
        out
    }

    /// Draw `s` with its baseline at `y`, anchored at `x` by `align`, in `rgb` at `alpha`.
    /// `track` adds that many pixels between letters (the small caps labels).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, pix: &mut Pixmap, s: &str, x: f32, y: f32, px: f32, rgb: [u8; 3], alpha: f32, align: Align, track: f32) {
        if alpha <= 0.0 || s.is_empty() {
            return;
        }
        let n = s.chars().count() as f32;
        let w = self.width(s, px) + track * (n - 1.0).max(0.0);
        let mut pen = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        let (pw, ph) = (pix.width() as i32, pix.height() as i32);
        let a = alpha.clamp(0.0, 1.0);
        let data = pix.data_mut();
        for c in s.chars() {
            let g = self.glyph(c, px);
            let m = &g.metrics;
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (y - m.height as f32 - m.ymin as f32).round() as i32;
            for row in 0..m.height as i32 {
                let yy = gy + row;
                if yy < 0 || yy >= ph {
                    continue;
                }
                for col in 0..m.width as i32 {
                    let xx = gx + col;
                    if xx < 0 || xx >= pw {
                        continue;
                    }
                    let cov = g.coverage[(row * m.width as i32 + col) as usize];
                    if cov == 0 {
                        continue;
                    }
                    let sa = cov as f32 / 255.0 * a;
                    let o = ((yy * pw + xx) * 4) as usize;
                    // premultiplied source-over
                    for (k, ch) in rgb.iter().enumerate() {
                        let d = data[o + k] as f32;
                        data[o + k] = (*ch as f32 * sa + d * (1.0 - sa)).round().min(255.0) as u8;
                    }
                    let da = data[o + 3] as f32;
                    data[o + 3] = (255.0 * sa + da * (1.0 - sa)).round().min(255.0) as u8;
                }
            }
            pen += m.advance_width + track;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_draws_ink_where_it_says_and_fits_long_names() {
        let t = Text::default();
        let mut pix = Pixmap::new(200, 40).unwrap();
        pix.fill(tiny_skia::Color::BLACK);
        t.draw(&mut pix, "Łódź 01", 10.0, 30.0, 20.0, [255, 255, 255], 1.0, Align::Left, 0.0);
        let lit = pix.data().chunks(4).filter(|p| p[0] > 128).count();
        assert!(lit > 50, "glyphs were drawn: {lit}");
        // nothing left of the anchor
        let left = (0..40).flat_map(|y| (0..8).map(move |x| (y * 200 + x) * 4)).filter(|&o| pix.data()[o] > 0).count();
        assert_eq!(left, 0);
        assert!(t.width("Guitar", 12.0) > t.width("Gu", 12.0));
        let cut = t.fit("A very long insert name", 12.0, 60.0);
        assert!(cut.ends_with('…') && t.width(&cut, 12.0) <= 60.0, "{cut}");
        assert_eq!(t.fit("Kick", 12.0, 200.0), "Kick");
    }
}
