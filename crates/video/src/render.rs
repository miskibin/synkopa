//! Frame rendering: the visualizer canvas — dimmed cover art (or a dark gradient), one of the
//! scenes over it ([`crate::scenes`]: Horizon from the audio alone, or a song scene) and a
//! progress line. Every frame is a pure function of (frame index, analysis, song, options), so
//! exports are deterministic and snapshot-testable.

use crate::analysis::Analysis;
use crate::scenes::{Palette, Scenes, Style};
use crate::song::Song;
use tiny_skia::{Color, ColorU8, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect, SpreadMode, Transform};

/// The dark theme's `viz` surface token (`ui/src/ui/theme.ts`); the video keeps the app's look.
const BG: [u8; 3] = [0x0f, 0x11, 0x15];

/// The looks the export dialog offers: each is one accent color, whose lighter companion
/// highlights. The names are the dialog's; the colors are the app theme's accents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Blue,
    Emerald,
    Amber,
    Mono,
}

impl Accent {
    /// `name` is one of `"blue" | "emerald" | "amber" | "mono"`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "blue" => Some(Self::Blue),
            "emerald" => Some(Self::Emerald),
            "amber" => Some(Self::Amber),
            "mono" => Some(Self::Mono),
            _ => None,
        }
    }

    /// `(base, highlight)` — the highlight is the same hue, lighter.
    pub fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::Blue => ([0x4f, 0x8e, 0xf7], [0x8f, 0xb6, 0xff]),
            Self::Emerald => ([0x4e, 0xc0, 0x8a], [0x93, 0xe6, 0xc0]),
            Self::Amber => ([0xe0, 0xa4, 0x4a], [0xf2, 0xcd, 0x92]),
            Self::Mono => ([0xa8, 0xb0, 0xbb], [0xee, 0xf1, 0xf5]),
        }
    }
}

/// Video geometry, the accent to draw with, plus the decoded cover art the renderer fits
/// behind the visuals.
pub struct VideoOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub accent: Accent,
    /// What is drawn over the background.
    pub style: Style,
    /// The song scenes draw with the project's own colours; off, everything is in the accent.
    pub project_colors: bool,
}

/// Decoded cover art pixels (RGBA8, row-major, `width * height * 4`).
#[derive(Clone, Debug)]
pub struct CoverArt {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Draws frames: the background once, then the scene over it per frame.
pub struct FrameRenderer {
    w: u32,
    h: u32,
    frames: usize,
    fps: u32,
    accent_hi: [u8; 3],
    scene: Scenes,
}

impl FrameRenderer {
    /// `song`: what the scenes draw from beyond the mixdown (the arrangement, notes, levels,
    /// tempo and key). A song scene without one draws Horizon, which needs only the audio.
    pub fn new(opts: &VideoOptions, analysis: Analysis, cover: Option<&CoverArt>, song: Option<Song>) -> Self {
        let (accent, accent_hi) = opts.accent.colors();
        let mut base = Pixmap::new(opts.width, opts.height).expect("canvas size");
        background(&mut base, cover.map(|c| cover_fit(c, opts.width, opts.height)).as_ref());
        let pal = Palette { accent, accent_hi, project: opts.project_colors };
        let style = if song.is_some() || opts.style == Style::Train { opts.style } else { Style::Horizon };
        let scene = Scenes::new(style, song.unwrap_or_default(), &analysis, pal, base);
        Self { w: opts.width, h: opts.height, frames: analysis.frames, fps: analysis.fps, accent_hi, scene }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Draw video frame `frame` onto `pix` (its size must match the options this renderer was
    /// built with). Clamps the index so a tail race can't panic.
    pub fn draw(&self, frame: usize, pix: &mut Pixmap) {
        let frame = frame.min(self.frames - 1);
        self.scene.draw(frame, pix);
        // the progress line: the audio is the timeline, so frame index is the song position
        let frac = (frame + 1) as f32 / self.frames as f32;
        let rect = Rect::from_xywh(0.0, self.h as f32 - 3.0, self.w as f32 * frac, 3.0).expect("progress rect");
        pix.fill_path(&PathBuilder::from_rect(rect), &paint(self.accent_hi, 0.9), FillRule::Winding, Transform::identity(), None);
    }
}

/// Dimmed cover art, or the app's dark gradient.
fn background(pix: &mut Pixmap, cover: Option<&Pixmap>) {
    let (w, h) = (pix.width() as f32, pix.height() as f32);
    let rect = Rect::from_xywh(0.0, 0.0, w, h).expect("background rect");
    let path = PathBuilder::from_rect(rect);
    if let Some(cover) = cover {
        pix.data_mut().copy_from_slice(cover.data());
        // dim the art so the visuals read on top of it
        pix.fill_path(&path, &paint(BG, 0.68), FillRule::Winding, Transform::identity(), None);
        return;
    }
    let mut p = paint(BG, 1.0);
    p.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, h),
        vec![stop(0.0, BG, 1.0), stop(1.0, darker(&BG, 0.45), 1.0)],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("gradient");
    pix.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
}

fn paint(color: [u8; 3], alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], (alpha * 255.0) as u8);
    p.anti_alias = true;
    p
}

fn stop(position: f32, color: [u8; 3], alpha: f32) -> GradientStop {
    GradientStop::new(position, Color::from_rgba8(color[0], color[1], color[2], (alpha * 255.0) as u8))
}

fn darker(c: &[u8; 3], k: f32) -> [u8; 3] {
    [(c[0] as f32 * k) as u8, (c[1] as f32 * k) as u8, (c[2] as f32 * k) as u8]
}

/// Scale `art` to cover the canvas (center crop), bilinear, over the background color.
fn cover_fit(art: &CoverArt, w: u32, h: u32) -> Pixmap {
    let mut pix = Pixmap::new(w, h).expect("canvas size");
    let (aw, ah) = (art.width.max(1) as f64, art.height.max(1) as f64);
    let scale = (f64::from(w) / aw).max(f64::from(h) / ah);
    let dx = (f64::from(w) - aw * scale) / 2.0;
    let dy = (f64::from(h) - ah * scale) / 2.0;
    let src = &art.rgba;
    let sw = art.width.max(1) as usize;
    let sh = art.height.max(1) as usize;
    for y in 0..h as usize {
        let sy = ((y as f64 - dy) / scale).clamp(0.0, (sh - 1) as f64);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = (sy - y0 as f64) as f32;
        for x in 0..w as usize {
            let sx = ((x as f64 - dx) / scale).clamp(0.0, (sw - 1) as f64);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = (sx - x0 as f64) as f32;
            let px = |xx: usize, yy: usize| {
                let o = (yy * sw + xx) * 4;
                [src[o] as f32, src[o + 1] as f32, src[o + 2] as f32, src[o + 3] as f32]
            };
            let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
            let mix = |i: usize| a[i] * (1.0 - fx) * (1.0 - fy) + b[i] * fx * (1.0 - fy) + c[i] * (1.0 - fx) * fy + d[i] * fx * fy;
            let (r, g, bl, al) = (mix(0), mix(1), mix(2), mix(3).min(255.0));
            let alpha = al / 255.0;
            let (r, g, bl) = (
                r * alpha + BG[0] as f32 * (1.0 - alpha),
                g * alpha + BG[1] as f32 * (1.0 - alpha),
                bl * alpha + BG[2] as f32 * (1.0 - alpha),
            );
            pix.pixels_mut()[y * w as usize + x] = ColorU8::from_rgba(r as u8, g as u8, bl as u8, 255).premultiply();
        }
    }
    pix
}
