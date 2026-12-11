//! Portrait Playlist template. Placement is provided in seconds by the bounce's caller,
//! so this crate does not need the song model, tempo logic or any live UI.
use fontdue::{Font, FontSettings};
use tiny_skia::{ColorU8, Paint, Pixmap, Rect, Transform};

type Rgb = [u8; 3];
const INK: Rgb = [241, 245, 249];
const MUTED: Rgb = [169, 182, 199];
const PANEL: Rgb = [21, 28, 38];
const GRID: Rgb = [47, 60, 75];
const WINDOW: f64 = 10.0;

#[derive(Debug)]
pub struct Region {
    pub start: f64,
    pub end: f64,
    pub color: Rgb,
}

#[derive(Debug)]
pub struct Lane {
    pub name: String,
    /// In paint order, preserving overlaps in the Playlist.
    pub regions: Vec<Region>,
}

#[derive(Debug)]
pub struct ProjectCard {
    pub title: String,
    pub creator: String,
    /// Length of the selected musical range (seconds), excluding the effect tail.
    pub duration: f64,
    pub lanes: Vec<Lane>,
}

pub(crate) struct Scene {
    card: ProjectCard,
    /// Cached cover, title, labels and separators; only the timeline and spectrum animate.
    base: Pixmap,
    s: f32,
    color: Rgb,
    top: f32,
    row: f32,
}

fn fill(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: u8) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        let mut paint = Paint { anti_alias: false, ..Paint::default() };
        paint.set_color_rgba8(color[0], color[1], color[2], alpha);
        pix.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

fn glyph(fonts: &[Font; 2], c: char) -> (&Font, char) {
    if fonts[0].lookup_glyph_index(c) != 0 {
        (&fonts[0], c)
    } else if fonts[1].lookup_glyph_index(c) != 0 {
        (&fonts[1], c)
    } else {
        (&fonts[0], '?')
    }
}

fn text(pix: &mut Pixmap, fonts: &[Font; 2], msg: &str, [x, y]: [f32; 2], size: f32, limit: f32, color: Rgb) {
    let mut pen = x;
    let width = pix.width() as usize;
    let height = pix.height() as i32;
    let limit = x + limit;
    let mut chars = msg.trim().chars().filter(|c| !c.is_control()).peekable();
    while let Some(c) = chars.next() {
        let (font, c) = glyph(fonts, c);
        let m = font.metrics(c, size);
        let suffix = if chars.peek().is_some() { fonts[0].metrics('…', size).advance_width } else { 0.0 };
        let truncated = pen + m.advance_width + suffix > limit;
        let (m, mask) = if truncated { fonts[0].rasterize('…', size) } else { font.rasterize(c, size) };
        if pen + m.advance_width > limit {
            break;
        }
        let gx = pen.round() as i32 + m.xmin;
        let gy = y.round() as i32 - m.height as i32 - m.ymin;
        for (i, &v) in mask.iter().enumerate().filter(|(_, v)| **v > 0) {
            let px = gx + (i % m.width) as i32;
            let py = gy + (i / m.width) as i32;
            if px < 0 || px >= width as i32 || py < 0 || py >= height {
                continue;
            }
            let pixel = &mut pix.pixels_mut()[py as usize * width + px as usize];
            let blend = |above: u8, below: u8| ((u32::from(above) * u32::from(v) + u32::from(below) * u32::from(255 - v)) / 255) as u8;
            *pixel = ColorU8::from_rgba(blend(color[0], pixel.red()), blend(color[1], pixel.green()), blend(color[2], pixel.blue()), 255)
                .premultiply();
        }
        if truncated {
            break;
        }
        pen += m.advance_width;
    }
}

impl Scene {
    pub(crate) fn new(mut base: Pixmap, card: ProjectCard, color: Rgb) -> Self {
        // Reuse the bundled OFL Geist face used by the plugin windows.
        let fonts = [
            include_bytes!("../../plugin-windows/fonts/Geist-Medium.ttf").as_slice(),
            include_bytes!("../../plugin-windows/fonts/Geist-Medium-LatinExt.ttf").as_slice(),
        ]
        .map(|bytes| Font::from_bytes(bytes, FontSettings::default()).expect("bundled Geist font"));
        let s = base.width() as f32 / 1080.0;
        let mut rect = |x: f32, y: f32, w: f32, h: f32, rgb, a| fill(&mut base, x * s, y * s, w * s, h * s, rgb, a);
        rect(78.0, 269.0, 7.0, 160.0, color, 255);
        rect(76.0, 529.0, 849.0, 663.0, PANEL, 245);
        rect(76.0, 529.0, 849.0, 2.0, color, 255);
        rect(76.0, 1253.0, 849.0, 133.0, PANEL, 225);

        let top = 656.0;
        let row = (494.0 / card.lanes.len().max(1) as f32).min(148.0);
        for i in 0..card.lanes.len() {
            rect(94.0, top + i as f32 * row, 812.0, row - 4.0, GRID, if i % 2 == 0 { 125 } else { 72 });
        }
        let mut label =
            |msg: &str, x: f32, y: f32, size: f32, limit: f32, rgb| text(&mut base, &fonts, msg, [x * s, y * s], size * s, limit * s, rgb);
        label("SYNKOPA   /   PROJECT", 111.0, 300.0, 29.0, 830.0, color);
        label(&card.title, 108.0, 397.0, 82.0, 796.0, INK);
        if !card.creator.trim().is_empty() {
            label(&card.creator, 111.0, 458.0, 35.0, 870.0, MUTED);
        }
        label("ARRANGEMENT", 112.0, 603.0, 32.0, 820.0, INK);
        label("MIX", 111.0, 1308.0, 27.0, 250.0, MUTED);
        for (i, lane) in card.lanes.iter().enumerate() {
            label(&lane.name, 114.0, top + i as f32 * row + row / 2.0 + 10.0, 27.0, 173.0, INK);
        }
        Self { card, base, s, color, top, row }
    }

    pub(crate) fn draw(&self, elapsed: f64, pix: &mut Pixmap) {
        pix.data_mut().copy_from_slice(self.base.data());
        let musical = elapsed.min(self.card.duration);
        let (left, span) = window(self.card.duration, musical);
        let x = |time: f64| 305.0 + ((time - left) / span).clamp(0.0, 1.0) as f32 * 587.0;
        let mut rect = |x: f32, y: f32, w: f32, h: f32, color, a| fill(pix, x * self.s, y * self.s, w * self.s, h * self.s, color, a);
        let rows_height = self.row * self.card.lanes.len() as f32;
        // A time ruler, not a fictional constant-tempo bar grid.
        let step = if span < 3.0 { 0.5 } else { 1.0 };
        let mut tick = (left / step).ceil() * step;
        while tick < left + span {
            rect(x(tick), self.top, 2.0, rows_height, GRID, 215);
            tick += step;
        }
        for (i, lane) in self.card.lanes.iter().enumerate() {
            let y = self.top + i as f32 * self.row;
            for r in lane.regions.iter().filter(|r| r.start < left + span && r.end > left) {
                let x0 = x(r.start);
                let width = x(r.end) - x0;
                let active = elapsed >= r.start && elapsed < r.end;
                rect(x0, y + 11.0, width - 1.0, self.row - 30.0, r.color, if active { 229 } else { 135 });
                rect(x0, y + 11.0, width - 1.0, 3.0, r.color, 255);
            }
        }
        rect(x(musical) - 1.5, self.top - 10.0, 4.0, rows_height + 12.0, self.color, 255);
        rect(97.0, 1424.0, 806.0, 4.0, GRID, 220);
        rect(97.0, 1424.0, 806.0 * (musical / self.card.duration.max(0.001)) as f32, 4.0, self.color, 255);
    }
}

fn window(duration: f64, elapsed: f64) -> (f64, f64) {
    let span = duration.clamp(1.0, WINDOW);
    ((elapsed - span * 0.34).clamp(0.0, (duration - span).max(0.0)), span)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_never_scrolls_past_the_selection() {
        assert_eq!(window(5.0, 2.0), (0.0, 5.0));
        assert_eq!(window(42.0, 0.0), (0.0, 10.0));
        assert_eq!(window(42.0, 42.0), (32.0, 10.0));
        assert!((window(42.0, 6.0).0 - 2.6).abs() < 1e-8);
    }

    #[test]
    fn cursor_and_region_advance_but_the_title_is_static() {
        let card = ProjectCard {
            title: "Test beat".into(),
            creator: "Michał".into(),
            duration: 5.0,
            lanes: vec![Lane { name: "Drums".into(), regions: vec![Region { start: 1.0, end: 3.0, color: [238, 159, 65] }] }],
        };
        let mut pix = Pixmap::new(720, 1280).unwrap();
        pix.fill(tiny_skia::Color::BLACK);
        let scene = Scene::new(pix.clone(), card, [103, 226, 190]);
        scene.draw(0.1, &mut pix);
        let before = pix.clone();
        scene.draw(2.0, &mut pix);
        assert_ne!(before.data(), pix.data());
        let title_end = 330 * 720 * 4;
        assert_eq!(&before.data()[..title_end], &pix.data()[..title_end]);
    }
}
