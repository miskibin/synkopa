//! Text in Geist, drawn glyph by glyph (the plugin has no text system to lean on).

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};

use super::ui::Canvas;

const GEIST: &[u8] = include_bytes!("../../../plugin-windows/fonts/Geist-Medium.ttf");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

pub struct Text {
    font: Option<Font>,
    /// Glyphs by character and size (in quarter pixels): a page uses a few hundred.
    glyphs: HashMap<(char, u32), (Metrics, Vec<u8>)>,
}

impl Text {
    pub fn new() -> Self {
        Self { font: Font::from_bytes(GEIST, FontSettings::default()).ok(), glyphs: HashMap::new() }
    }

    /// `text` with its baseline at `y`.
    #[allow(clippy::too_many_arguments)] // where, how big, which colour
    pub fn put(&mut self, g: &mut Canvas, text: &str, x: f32, y: f32, size: f32, color: [u8; 3], align: Align) {
        let Some(font) = &self.font else { return };
        let quarters = (size * g.scale * 4.0).round() as u32;
        let px = quarters as f32 / 4.0;
        let mut pen = x * g.scale;
        if align == Align::Center {
            pen -= text.chars().map(|c| font.metrics(c, px).advance_width).sum::<f32>() / 2.0;
        }
        let base = (y * g.scale).round();
        if self.glyphs.len() > 2000 {
            self.glyphs.clear();
        }
        for c in text.chars() {
            let (m, coverage) = self.glyphs.entry((c, quarters)).or_insert_with(|| font.rasterize(c, px));
            if m.width > 0 {
                g.glyph(coverage, m.width, pen.round() as i32 + m.xmin, base as i32 - m.height as i32 - m.ymin, color);
            }
            pen += m.advance_width;
        }
    }
}
