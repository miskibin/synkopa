//! The scenes of the visualizer video: the workspace backgrounds of the app (Horizon, Song map,
//! Key & notes, Mix stage, Signal grid, Schematic) drawn at video size from the song itself — its
//! audio, arrangement, notes and the per-insert levels of the very render the video carries.
//!
//! Like the app's, every scene is a STATIC layer (background, grid, the arrangement: drawn once)
//! under a per-frame OVERLAY. Levels are smoothed once, ahead of time, so every frame is still a
//! pure function of its index: exports stay deterministic and a frame can be drawn on its own.

// Drawing helpers take a shape's geometry, colour and alpha as plain arguments.
#![allow(clippy::too_many_arguments)]

mod lighthouse;
mod train;

use crate::analysis::Analysis;
use crate::song::{chord_name, events, first_at, note_name, Event, Song};
use crate::text::{Align, Text};
use std::f32::consts::{PI, TAU};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, RadialGradient, Rect, Shader,
    SpreadMode, Stroke, StrokeDash, Transform,
};

/// What the video draws over its background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// One hairline with the mix breathing out from its centre: needs only the audio.
    #[default]
    Horizon,
    SongMap,
    Keys,
    Stage,
    Glyphs,
    Schematic,
    Train,
    Lighthouse,
}

impl Style {
    pub const ALL: [Style; 8] =
        [Style::Horizon, Style::SongMap, Style::Keys, Style::Stage, Style::Glyphs, Style::Schematic, Style::Train, Style::Lighthouse];

    /// `"horizon" | "songmap" | "keys" | "stage" | "glyphs" | "schematic" | "train" | "lighthouse"`
    /// (the app's names); `"spectrum"`, the look Horizon replaced, still reads as Horizon.
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "spectrum" {
            return Some(Style::Horizon);
        }
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Horizon => "horizon",
            Style::SongMap => "songmap",
            Style::Keys => "keys",
            Style::Stage => "stage",
            Style::Glyphs => "glyphs",
            Style::Schematic => "schematic",
            Style::Train => "train",
            Style::Lighthouse => "lighthouse",
        }
    }
}

// the app's dark theme (ui/src/ui/theme.ts), which the video keeps
const FG: [u8; 3] = [0xe6, 0xe9, 0xee];
const FG3: [u8; 3] = [0xa8, 0xb0, 0xbb];
const FG5: [u8; 3] = [0x6b, 0x73, 0x80];
const DARK: [u8; 3] = [0x0a, 0x0c, 0x10];
const AMBER: [u8; 3] = [0xe0, 0xa4, 0x4a];

/// The colours a scene draws with: the project's own (tracks, inserts, channels) or the accent.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub accent: [u8; 3],
    pub accent_hi: [u8; 3],
    /// Project colours; off draws everything in the accent.
    pub project: bool,
}

impl Palette {
    fn of(&self, c: [u8; 3]) -> [u8; 3] {
        if self.project {
            c
        } else {
            self.accent
        }
    }
    /// The marker colour (the schematic's square, the keyboard's root): amber, or the accent's highlight.
    fn warm(&self) -> [u8; 3] {
        if self.project {
            AMBER
        } else {
            self.accent_hi
        }
    }
}

/// Seconds a note takes to fall to the keys on Key & notes (as in the app), and a cell keeps
/// glowing on Signal grid.
const FALL_S: f64 = 3.0;
const GLOW_S: f64 = 2.0;
/// Drum lanes Key & notes draws beside the keyboard.
const MAX_DRUMS: usize = 16;
const GLYPHS: [char; 18] = ['·', '·', '·', '·', '+', '·', '□', '—', '·', '/', '\\', '_', '×', '|', '·', '+', '□', '·'];

pub struct Scenes {
    style: Style,
    w: f32,
    h: f32,
    /// Pixels per 1080p pixel (the scenes are laid out for 1080 on the short side).
    u: f32,
    fps: f64,
    frames: usize,
    song: Song,
    ev: Vec<Event>,
    max_note: f64,
    max_clip: f64,
    /// Smoothed peak and loudness per frame and insert, `frames × inserts`.
    lv: Vec<f32>,
    loud: Vec<f32>,
    /// Smoothed master level and low/mid/high per frame.
    master: Vec<f32>,
    bands: Vec<[f32; 3]>,
    pal: Palette,
    text: Text,
    base: Pixmap,
    keys: KeysGeom,
    grid: GridGeom,
    map: MapGeom,
}

#[derive(Default)]
struct KeysGeom {
    lo: u8,
    hi: u8,
    kw: f32,
    ky: f32,
    kh: f32,
    /// Where notes start falling.
    top: f32,
    x: Vec<f32>,
    /// Drum lane width, the drum channels with a lane, their centres, and channel → lane.
    dw: f32,
    drums: Vec<usize>,
    drum_x: Vec<f32>,
    lane: Vec<Option<usize>>,
}

#[derive(Default)]
struct GridGeom {
    cols: usize,
    rows: usize,
    cell: f32,
    x0: f32,
    y0: f32,
}

#[derive(Default)]
struct MapGeom {
    x0: f32,
    x1: f32,
    top: f32,
    row_h: f32,
    /// Row (track) → line on the map, for the rows that hold clips.
    line: Vec<Option<usize>>,
    bottom: f32,
}

impl Scenes {
    /// `base`: the background (cover art or gradient) at video size, which the static layer
    /// is drawn onto.
    pub fn new(style: Style, song: Song, analysis: &Analysis, pal: Palette, base: Pixmap) -> Self {
        let (w, h) = (base.width() as f32, base.height() as f32);
        let frames = analysis.frames;
        let fps = f64::from(analysis.fps.max(1));
        let ev = events(&song);
        let max_note = ev.iter().map(|e| e.end - e.at).fold(0.0, f64::max);
        let max_clip = song.clips.iter().map(|c| c.end - c.start).fold(0.0, f64::max);
        let n = song.levels.inserts;
        let rows = song.levels.beats.len();
        // the app's meter ballistics, ahead of time: a fast rise, a decay of 0.86 per 60 Hz frame
        let decay = 0.86f32.powf(60.0 / fps as f32);
        let mut lv = vec![0f32; frames * n];
        let mut loud = vec![0f32; frames * n];
        // the stage starts where each insert sits on average, then follows how loud it plays lately
        let mean: Vec<f32> = (0..n)
            .map(|i| if rows == 0 { 0.0 } else { (0..rows).map(|r| song.levels.rms[r * n + i]).sum::<f32>() / rows as f32 })
            .collect();
        let k_loud = (0.8 / fps as f32).min(1.0);
        for f in 0..frames {
            for i in 0..n {
                let r = f.min(rows.saturating_sub(1));
                let (peak, rms) = if rows == 0 { (0.0, 0.0) } else { (song.levels.peak[r * n + i], song.levels.rms[r * n + i]) };
                let shaped = if peak > 0.002 { peak.min(1.0).powf(0.72) } else { 0.0 };
                let prev = if f == 0 { 0.0 } else { lv[(f - 1) * n + i] };
                lv[f * n + i] = if shaped > prev { prev + (shaped - prev) * 0.6 } else { prev * decay };
                let pl = if f == 0 { mean[i] } else { loud[(f - 1) * n + i] };
                loud[f * n + i] = pl + (rms - pl) * k_loud;
            }
        }
        let mut master = vec![0f32; frames];
        let mut bands = vec![[0f32; 3]; frames];
        let b = analysis.bands.max(1);
        for f in 0..frames {
            let raw = analysis.wave.get(f).copied().unwrap_or(0.0);
            let prev = if f == 0 { 0.0 } else { master[f - 1] };
            master[f] = if raw > prev { prev + (raw - prev) * 0.6 } else { prev * decay };
            let prev = if f == 0 { [0.0; 3] } else { bands[f - 1] };
            for (third, out) in bands[f].iter_mut().enumerate() {
                let (s, e) = (third * b / 3, ((third + 1) * b / 3).max(third * b / 3 + 1));
                let v = (s..e).map(|i| analysis.spectrum.get(f * b + i).copied().unwrap_or(0.0)).sum::<f32>() / (e - s) as f32;
                let p = prev[third];
                *out = if v > p { p + (v - p) * 0.6 } else { p * decay };
            }
        }
        let mut s = Scenes {
            style,
            w,
            h,
            u: w.min(h) / 1080.0,
            fps,
            frames,
            song,
            ev,
            max_note,
            max_clip,
            lv,
            loud,
            master,
            bands,
            pal,
            text: Text::default(),
            base,
            keys: KeysGeom::default(),
            grid: GridGeom::default(),
            map: MapGeom::default(),
        };
        let mut base = s.base.clone();
        match style {
            Style::SongMap => s.map_static(&mut base),
            Style::Keys => s.keys_static(&mut base),
            Style::Stage => s.stage_static(&mut base),
            Style::Glyphs => s.glyphs_static(&mut base),
            Style::Schematic => s.schematic_static(&mut base),
            Style::Train => s.train_static(&mut base),
            Style::Lighthouse => s.lighthouse_static(&mut base),
            Style::Horizon => s.horizon_static(&mut base),
        }
        s.base = base;
        s
    }

    /// Draw frame `f` onto `pix` (video size).
    pub fn draw(&self, f: usize, pix: &mut Pixmap) {
        pix.data_mut().copy_from_slice(self.base.data());
        let f = f.min(self.frames.saturating_sub(1));
        match self.style {
            Style::SongMap => self.map_overlay(f, pix),
            Style::Keys => self.keys_overlay(f, pix),
            Style::Stage => self.stage_overlay(f, pix),
            Style::Glyphs => self.glyphs_overlay(f, pix),
            Style::Schematic => self.schematic_overlay(f, pix),
            Style::Train => self.train_overlay(f, pix),
            Style::Lighthouse => self.lighthouse_overlay(f, pix),
            Style::Horizon => self.horizon_overlay(f, pix),
        }
    }

    // ---- time

    /// The song beat at the start of frame `f`.
    fn beat(&self, f: usize) -> f64 {
        let b = &self.song.levels.beats;
        if b.is_empty() {
            return self.song.from + f as f64 / self.fps * self.song.bpm / 60.0;
        }
        if f == 0 {
            self.song.from
        } else {
            b[(f - 1).min(b.len() - 1)]
        }
    }

    /// The frame playing `beat` (the last one that starts at or before it).
    fn frame_at(&self, beat: f64) -> usize {
        let b = &self.song.levels.beats;
        if b.is_empty() {
            return (((beat - self.song.from) * 60.0 / self.song.bpm.max(1.0)) * self.fps).max(0.0) as usize;
        }
        b.partition_point(|x| *x <= beat).min(self.frames.saturating_sub(1))
    }

    fn secs(&self, beats: f64) -> f64 {
        beats * 60.0 / self.song.bpm.max(1.0)
    }

    fn lv(&self, f: usize, insert: usize) -> f32 {
        let n = self.song.levels.inserts;
        if insert >= n {
            return 0.0;
        }
        self.lv.get(f * n + insert).copied().unwrap_or(0.0)
    }

    /// Indices of the clips sounding at `beat`.
    fn active(&self, beat: f64) -> impl Iterator<Item = usize> + '_ {
        let c = &self.song.clips;
        let hi = c.partition_point(|x| x.start <= beat);
        let lo = c[..hi].partition_point(|x| x.start < beat - self.max_clip);
        (lo..hi).filter(move |&i| c[i].end > beat)
    }

    /// Notes sounding at `beat`: `(key, velocity, colour)` of the loudest event per key.
    fn sounding(&self, beat: f64, pitched_only: bool) -> Vec<(u8, f32, [u8; 3])> {
        let hi = first_at(&self.ev, beat + 1e-9);
        let lo = first_at(&self.ev, beat - self.max_note);
        let mut out: Vec<(u8, f32, [u8; 3])> = vec![];
        for e in &self.ev[lo..hi] {
            if e.end <= beat || (pitched_only && !self.pitched(e.ch)) {
                continue;
            }
            let col = self.ch_color(e.ch);
            match out.iter_mut().find(|x| x.0 == e.key) {
                Some(x) if x.1 < e.vel => *x = (e.key, e.vel, col),
                Some(_) => {}
                None => out.push((e.key, e.vel, col)),
            }
        }
        out
    }

    fn pitched(&self, ch: usize) -> bool {
        self.song.channels.get(ch).is_some_and(|c| c.pitched)
    }

    fn ch_color(&self, ch: usize) -> [u8; 3] {
        self.pal.of(self.song.channels.get(ch).map_or(self.pal.accent, |c| c.color))
    }

    fn section(&self, beat: f64) -> Option<(f64, f64, &str)> {
        let m = &self.song.markers;
        let i = m.partition_point(|x| x.0 <= beat);
        if i == 0 {
            return None;
        }
        let end = m.get(i).map_or(self.song.len, |x| x.0);
        Some((m[i - 1].0, end, m[i - 1].1.as_str()))
    }

    fn bar_text(&self, beat: f64) -> String {
        let total = self.song.bars().max(1);
        let bar = self.song.bar_of(beat).0 + 1;
        format!("BAR {} / {total}", bar.clamp(1, total))
    }

    // ---- 1. Song map

    fn map_static(&mut self, pix: &mut Pixmap) {
        let (w, h, u) = (self.w, self.h, self.u);
        let portrait = h > w;
        let (x0, x1) = (w * 0.08, w * 0.92);
        let avail = if portrait { h * 0.4 } else { h * 0.46 };
        let mut used: Vec<u32> = self.song.clips.iter().map(|c| c.row).collect();
        used.sort_unstable();
        used.dedup();
        let max_row = used.last().copied().unwrap_or(0) as usize;
        let mut line = vec![None; max_row + 1];
        for (i, r) in used.iter().enumerate() {
            line[*r as usize] = Some(i);
        }
        let n = used.len().max(1);
        let row_h = (avail / n as f32).min(52.0 * u).max(2.0);
        // the title above, the section and position below: centre the whole block
        let top = ((h - (row_h * n as f32 + 166.0 * u)) / 2.0 + 70.0 * u).max(80.0 * u);
        self.map = MapGeom { x0, x1, top, row_h, line, bottom: top + row_h * n as f32 };
        let m = &self.map;
        let len = self.song.len.max(1.0);
        let x_of = |b: f64| x0 + ((b / len) as f32).clamp(0.0, 1.0) * (x1 - x0);
        // sections: a divider and the marker's name above the map
        for (at, name) in &self.song.markers {
            let x = x_of(*at);
            line_seg(pix, x, top - 30.0 * u, x, m.bottom, 1.0 * u, FG, 0.12);
            let next = self.song.markers.iter().find(|q| q.0 > *at).map_or(len, |q| q.0);
            let room = x_of(next) - x - 12.0 * u;
            let label = self.text.fit(&name.to_uppercase(), 15.0 * u, room);
            self.text.draw(pix, &label, x + 8.0 * u, top - 12.0 * u, 15.0 * u, FG5, 0.95, Align::Left, 1.2 * u);
        }
        line_seg(pix, x0, m.bottom + 0.5, x1, m.bottom + 0.5, 1.0 * u, FG, 0.1);
        for c in &self.song.clips {
            let Some(Some(l)) = m.line.get(c.row as usize) else { continue };
            let y = top + *l as f32 * m.row_h + m.row_h * 0.14;
            let (a, b) = (x_of(c.start), x_of(c.end));
            fill_rrect(pix, a + 0.5 * u, y, (b - a - 1.5 * u).max(1.0), (m.row_h * 0.72).max(1.0), 3.0 * u, self.pal.of(c.color), 0.28);
        }
        if !self.song.title.is_empty() {
            let t = self.text.fit(&self.song.title, 30.0 * u, x1 - x0);
            self.text.draw(pix, &t, x0, top - 70.0 * u, 30.0 * u, FG, 0.85, Align::Left, 0.0);
        }
    }

    fn map_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (u, m) = (self.u, &self.map);
        let beat = self.beat(f);
        let len = self.song.len.max(1.0);
        let x_of = |b: f64| m.x0 + ((b / len) as f32).clamp(0.0, 1.0) * (m.x1 - m.x0);
        let xp = x_of(beat);
        fill_rect(pix, m.x0, m.top, xp - m.x0, m.bottom - m.top, self.pal.accent, 0.07);
        let section = self.section(beat);
        if let Some((a, b, _)) = section {
            fill_rect(pix, x_of(a), m.top - 30.0 * u, x_of(b) - x_of(a), m.bottom - m.top + 30.0 * u, FG, 0.035);
        }
        for i in self.active(beat) {
            let c = &self.song.clips[i];
            let Some(Some(l)) = m.line.get(c.row as usize) else { continue };
            let y = m.top + *l as f32 * m.row_h + m.row_h * 0.14;
            let lv = c.insert.map_or(0.4, |k| self.lv(f, k));
            let (a, b) = (x_of(c.start), x_of(c.end));
            fill_rrect(
                pix,
                a + 0.5 * u,
                y,
                (b - a - 1.5 * u).max(1.0),
                (m.row_h * 0.72).max(1.0),
                3.0 * u,
                self.pal.of(c.color),
                0.5 + 0.45 * lv,
            );
        }
        line_seg(pix, xp, m.top - 34.0 * u, xp, m.bottom, 2.5 * u, self.pal.accent, 0.95);
        let tri = {
            let mut p = PathBuilder::new();
            p.move_to(xp - 7.0 * u, m.top - 40.0 * u);
            p.line_to(xp + 7.0 * u, m.top - 40.0 * u);
            p.line_to(xp, m.top - 30.0 * u);
            p.close();
            p.finish()
        };
        if let Some(p) = tri {
            pix.fill_path(&p, &paint(self.pal.accent, 0.95), FillRule::Winding, Transform::identity(), None);
        }
        let y = m.bottom + 96.0 * u;
        let name = section.map_or("", |s| s.2);
        let big = 54.0 * u;
        let name = self.text.fit(name, big, (m.x1 - m.x0) * 0.6);
        self.text.draw(pix, &name, m.x0, y, big, FG, 0.75, Align::Left, 0.0);
        let mut info = self.bar_text(beat);
        info.push_str(&format!("  ·  {} BPM", self.song.bpm.round()));
        if !self.song.key_name.is_empty() {
            info.push_str("  ·  ");
            info.push_str(&self.song.key_name);
        }
        let x = if name.is_empty() { m.x0 } else { m.x0 + self.text.width(&name, big) + 24.0 * u };
        self.text.draw(pix, &info, x, y, 20.0 * u, FG3, 0.9, Align::Left, 1.0 * u);
    }

    // ---- 2. Key & notes: the song falling onto a keyboard, its drums into pads beside it

    fn keys_static(&mut self, pix: &mut Pixmap) {
        let (w, h, u) = (self.w, self.h, self.u);
        // the drum channels that play, in Channel Rack order, a lane each (at most MAX_DRUMS)
        let mut lane = vec![None; self.song.channels.len()];
        let mut drums = vec![];
        for (ch, c) in self.song.channels.iter().enumerate() {
            if !c.pitched && drums.len() < MAX_DRUMS && self.ev.iter().any(|e| e.ch == ch) {
                lane[ch] = Some(drums.len());
                drums.push(ch);
            }
        }
        let nd = drums.len() as f32;
        let avail = w * 0.88;
        let min_kw = 16.0 * u;
        let max_whites = ((avail - nd * 1.4 * min_kw) / min_kw).floor().max(14.0) as i32;
        // the octaves the pitched notes use, three at least, as many as fit around their middle
        let keys: Vec<i32> = self.ev.iter().filter(|e| self.pitched(e.ch)).map(|e| i32::from(e.key)).collect();
        let (mut lo, mut hi) = match (keys.iter().min(), keys.iter().max()) {
            (Some(&a), Some(&b)) => (a.div_euclid(12) * 12, (b.div_euclid(12) + 1) * 12),
            _ => (48, 84),
        };
        let (plo, phi) = (keys.iter().min().copied().unwrap_or(48), keys.iter().max().copied().unwrap_or(84));
        while hi - lo < 36 {
            if lo >= 12 && (hi > 108 || (hi - lo) % 24 == 12) {
                lo -= 12;
            } else {
                hi += 12;
            }
        }
        while (hi - lo) / 12 * 7 + 1 > max_whites && hi - lo > 24 {
            if phi - lo > hi - plo {
                lo += 12;
            } else {
                hi -= 12;
            }
        }
        // MIDI ends at G9 (127): the octave above the top C stops there
        let hi = hi.min(127);
        let black = |n: i32| matches!(n.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
        let whites = (lo..=hi).filter(|n| !black(*n)).count() as f32;
        let units = whites + if drums.is_empty() { 0.0 } else { 0.8 + nd * 1.4 };
        let kw = (avail / units).min(56.0 * u);
        let kx0 = (w - kw * units) / 2.0;
        let ky = if h > w { h * 0.76 } else { h * 0.7 };
        let kh = (h * 0.17).min(kw * 4.4);
        let top = h * 0.06;
        let mut x = vec![-1f32; 128];
        let mut wi = 0.0;
        for n in lo..=hi {
            if black(n) {
                x[n as usize] = kx0 + wi * kw;
            } else {
                x[n as usize] = kx0 + wi * kw + kw / 2.0;
                wi += 1.0;
            }
        }
        let dw = kw * 1.4;
        let dx0 = kx0 + whites * kw + 0.8 * kw;
        let drum_x = (0..drums.len()).map(|i| dx0 + (i as f32 + 0.5) * dw).collect();
        self.keys = KeysGeom { lo: lo as u8, hi: hi as u8, kw, ky, kh, top, x, dw, drums, drum_x, lane };
        let k = &self.keys;
        // the lanes the notes fall down: a faint line at every C and between the drum lanes
        for n in lo..=hi {
            if n % 12 == 0 {
                let lx = k.x[n as usize] - kw / 2.0;
                line_seg(pix, lx, top, lx, ky, 1.0 * u, FG, 0.05);
            }
        }
        for i in 0..=k.drums.len() {
            if k.drums.is_empty() {
                break;
            }
            let lx = k.drum_x[0] - dw / 2.0 + i as f32 * dw;
            line_seg(pix, lx, top, lx, ky, 1.0 * u, FG, 0.05);
        }
        let (root, mask) = self.song.key.unwrap_or((0, 0));
        let in_key = |n: i32| mask != 0 && mask & (1 << ((n - i32::from(root)).rem_euclid(12))) != 0;
        let is_root = |n: i32| self.song.key.is_some() && (n - i32::from(root)).rem_euclid(12) == 0;
        for n in lo..=hi {
            if black(n) {
                continue;
            }
            let x0 = k.x[n as usize] - kw / 2.0;
            let (col, a) = if in_key(n) { (self.pal.accent, if is_root(n) { 0.26 } else { 0.12 }) } else { (FG, 0.06) };
            fill_rrect(pix, x0 + 1.0 * u, ky, kw - 2.0 * u, kh, 4.0 * u, col, a);
            stroke_rrect(pix, x0 + 1.0 * u, ky, kw - 2.0 * u, kh, 4.0 * u, FG, 0.14, 1.0 * u);
            if is_root(n) && kw >= 18.0 * u {
                let label = format!("{}{}", note_name((n % 12) as u8), n / 12 - 1);
                self.text.draw(pix, &label, k.x[n as usize], ky + kh - 12.0 * u, 13.0 * u, self.pal.warm(), 0.9, Align::Center, 0.0);
            }
        }
        for n in lo..=hi {
            if !black(n) {
                continue;
            }
            let x0 = k.x[n as usize] - kw * 0.32;
            fill_rrect(pix, x0, ky, kw * 0.64, kh * 0.6, 3.0 * u, DARK, 1.0);
            if in_key(n) {
                fill_rrect(pix, x0, ky, kw * 0.64, kh * 0.6, 3.0 * u, self.pal.accent, 0.34);
            }
            stroke_rrect(pix, x0, ky, kw * 0.64, kh * 0.6, 3.0 * u, FG, 0.14, 1.0 * u);
        }
        // a pad per drum channel, its name running down under it
        let (pw, ph) = (dw - 5.0 * u, (kh * 0.62).min((dw - 5.0 * u) * 1.2));
        for (i, &ch) in k.drums.iter().enumerate() {
            let px = k.drum_x[i] - pw / 2.0;
            fill_rrect(pix, px, ky, pw, ph, 4.0 * u, self.drum_color(ch), 0.12);
            stroke_rrect(pix, px, ky, pw, ph, 4.0 * u, FG, 0.14, 1.0 * u);
            let name = self.song.channels[ch].name.as_str();
            let size = (13.0 * u).min(pw * 0.6);
            let room = h - (ky + ph + 10.0 * u) - 8.0 * u;
            let name = self.text.fit(name, size, room);
            self.text.draw_down(pix, &name, k.drum_x[i], ky + ph + 10.0 * u, size, FG3, 0.85);
        }
    }

    /// A drum channel's colour: its own, or the accent's highlight.
    fn drum_color(&self, ch: usize) -> [u8; 3] {
        if self.pal.project {
            self.song.channels.get(ch).map_or(AMBER, |c| c.color)
        } else {
            self.pal.warm()
        }
    }

    fn keys_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (w, h, u, k) = (self.w, self.h, self.u, &self.keys);
        let beat = self.beat(f);
        let black = |n: u8| matches!(n % 12, 1 | 3 | 6 | 8 | 10);
        let sounding = self.sounding(beat, true);
        // the chord the sounding notes spell, faint behind the falling notes
        let mut mask = 0u16;
        let mut bass = None;
        let mut keys: Vec<u8> = sounding.iter().filter(|s| s.1 > 0.25).map(|s| s.0).collect();
        keys.sort_unstable();
        for &n in &keys {
            mask |= 1 << (n % 12);
            bass.get_or_insert(n);
        }
        let chord = match bass {
            Some(b) => {
                chord_name(mask, b % 12)
                    .unwrap_or_else(|| if mask.count_ones() == 1 { note_name(b % 12).to_owned() } else { String::new() })
            }
            None => String::new(),
        };
        let cy = h * 0.3;
        if !chord.is_empty() {
            self.text.draw(pix, &chord, w / 2.0, cy, 84.0 * u, FG, 0.22, Align::Center, 0.0);
        }
        if !self.song.key_name.is_empty() {
            self.text.draw(pix, &self.song.key_name, w / 2.0, cy + 40.0 * u, 20.0 * u, FG5, 0.75, Align::Center, 1.0 * u);
        }
        // every note within `win` beats falls to the keys at its length: it lands as it starts
        let fall = k.ky - k.top;
        let win = (FALL_S * self.song.bpm.max(20.0) / 60.0).clamp(1.5, 16.0);
        let (lo, hi) = (first_at(&self.ev, beat - self.max_note), first_at(&self.ev, beat + win));
        let fade = fall * 0.16;
        let mut pads = vec![0f32; k.drums.len()];
        for e in &self.ev[lo..hi] {
            if e.end <= beat {
                continue;
            }
            let pitched = self.pitched(e.ch);
            let (x, nw, col) = if pitched {
                if e.key < k.lo || e.key > k.hi {
                    continue;
                }
                (k.x[e.key as usize], if black(e.key) { k.kw * 0.5 } else { k.kw * 0.74 }, self.ch_color(e.ch))
            } else {
                let Some(i) = k.lane.get(e.ch).copied().flatten() else { continue };
                if e.at <= beat {
                    pads[i] = pads[i].max(e.vel.max(0.45));
                }
                (k.drum_x[i], k.dw * 0.62, self.drum_color(e.ch))
            };
            let y = |b: f64| k.ky - ((b - beat) / win) as f32 * fall;
            let yb = y(e.at).min(k.ky);
            let mut yt = y(e.end).max(k.top);
            let min_h = if pitched { 3.0 } else { 6.0 } * u;
            if yb - yt < min_h {
                yt = yb - min_h;
            }
            if yb <= k.top {
                continue;
            }
            let sounding_now = e.at <= beat;
            let a = ((yb - k.top) / fade).min(1.0) * if sounding_now { 0.95 } else { 0.45 + 0.35 * e.vel };
            fill_rrect(pix, x - nw / 2.0, yt, nw, yb - yt, (3.0 * u).min((yb - yt) / 2.0).min(nw / 2.0), col, a);
        }
        // what sounds now: lit keys with a short glow, lit pads
        let glow = (36.0 * u).min(fall * 0.12);
        for &(n, v, col) in &sounding {
            if n < k.lo || n > k.hi {
                continue;
            }
            let x = k.x[n as usize];
            let bw = if black(n) { k.kw * 0.64 } else { k.kw - 2.0 * u };
            fill_vgrad(pix, x - bw / 2.0, k.ky - glow, bw, glow, col, 0.0, 0.45 * v);
            if black(n) {
                fill_rrect(pix, x - k.kw * 0.32, k.ky, k.kw * 0.64, k.kh * 0.6, 3.0 * u, col, 0.4 + 0.5 * v);
            } else {
                fill_rect(pix, x - k.kw / 2.0 + 1.0 * u, k.ky + k.kh * 0.62, k.kw - 2.0 * u, k.kh * 0.38, col, 0.4 + 0.5 * v);
            }
        }
        let (pw, ph) = (k.dw - 5.0 * u, (k.kh * 0.62).min((k.dw - 5.0 * u) * 1.2));
        for (i, &v) in pads.iter().enumerate() {
            if v > 0.0 {
                fill_rrect(pix, k.drum_x[i] - pw / 2.0, k.ky, pw, ph, 4.0 * u, self.drum_color(k.drums[i]), 0.4 + 0.5 * v);
            }
        }
    }

    // ---- 3. Mix stage

    fn stage_geom(&self) -> (f32, f32, f32, f32) {
        let (w, h) = (self.w, self.h);
        let (by, top) = (h * 0.82, if h > w { h * 0.3 } else { h * 0.2 });
        let half = (w * 0.42).min((by - top) * 1.7);
        (w / 2.0, by, top, half)
    }

    fn stage_static(&mut self, pix: &mut Pixmap) {
        let (cx, by, top, half) = self.stage_geom();
        let u = self.u;
        for k in 0..=4 {
            let t = k as f32 / 4.0;
            let y = top + (by - top) * t;
            let hw = half * (0.45 + 0.55 * t);
            line_seg(pix, cx - hw, y, cx + hw, y, 1.0 * u, FG5, 0.3);
        }
        for k in -4..=4 {
            let a = if k == 0 { 0.45 } else { 0.18 };
            line_seg(pix, cx + k as f32 / 4.0 * half * 0.45, top, cx + k as f32 / 4.0 * half, by, 1.0 * u, FG5, a);
        }
        self.text.draw(pix, "L", cx - half - 18.0 * u, by + 6.0 * u, 15.0 * u, FG5, 0.9, Align::Right, 0.0);
        self.text.draw(pix, "R", cx + half + 18.0 * u, by + 6.0 * u, 15.0 * u, FG5, 0.9, Align::Left, 0.0);
    }

    fn stage_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (cx, by, top, half) = self.stage_geom();
        let u = self.u;
        let ins = &self.song.inserts;
        let n = ins.len().min(self.song.levels.inserts.max(ins.len()));
        let nl = self.song.levels.inserts;
        let depth = |i: usize| -> f32 {
            let v = if i < nl { self.loud[f * nl + i] } else { 0.0 };
            if v <= 0.004 {
                0.0
            } else {
                ((20.0 * v.log10() + 42.0) / 36.0).clamp(0.0, 1.0)
            }
        };
        // left to right by pan, the master (index 0) left out; inserts that share a pan line up
        let mut order: Vec<usize> = (1..n).filter(|&i| !ins[i].name.is_empty()).collect();
        order.sort_by(|&a, &b| ins[a].pan.total_cmp(&ins[b].pan).then(a.cmp(&b)));
        let m = order.len();
        if m == 0 {
            return;
        }
        let (left, right) = (cx - half, cx + half);
        let gap = (130.0 * u).min((right - left) / (m.max(2) - 1) as f32);
        let mut xs: Vec<f32> = order.iter().map(|&i| cx + ins[i].pan.clamp(-1.0, 1.0) * half).collect();
        let target: f32 = xs.iter().sum();
        for k in 1..m {
            if xs[k] < xs[k - 1] + gap {
                xs[k] = xs[k - 1] + gap;
            }
        }
        let shift = (target - xs.iter().sum::<f32>()) / m as f32;
        xs.iter_mut().for_each(|x| *x += shift);
        if xs[m - 1] > right {
            xs[m - 1] = right;
            for k in (0..m - 1).rev() {
                xs[k] = xs[k].min(xs[k + 1] - gap);
            }
        }
        if xs[0] < left {
            xs[0] = left;
            for k in 1..m {
                xs[k] = xs[k].max(xs[k - 1] + gap);
            }
        }
        let label_w = 110.0 * u;
        // a label is left out where it would overlap one already drawn
        let mut placed: Vec<(f32, f32)> = Vec::with_capacity(m);
        for (k, &i) in order.iter().enumerate() {
            let it = &ins[i];
            let d = depth(i);
            let lv = self.lv(f, i);
            let y = top + (by - top) * d;
            let x = cx + (xs[k] - cx) * (0.72 + 0.28 * d);
            let r = (13.0 + 24.0 * d) * u * (0.8 + lv * 0.6);
            let col = self.pal.of(it.color);
            let dim = if it.muted { 0.35 } else { 1.0 };
            line_seg(pix, x, y, x, by, 1.0 * u, col, 0.22 * dim);
            glow(pix, x, y, r * 2.4, col, (0.3 + lv * 0.6).min(1.0) * dim);
            fill_circle(pix, x, y, (r * 0.3).max(4.0 * u), col, 0.95 * dim);
            stroke_ellipse(pix, x, y, (r * (0.5 + 0.6 * it.width)).max(4.0 * u), (r * 0.26).max(2.0 * u), col, 0.4 * dim, 1.2 * u);
            let ly = y + (r * 0.42).max(8.0 * u) + 20.0 * u;
            if placed.iter().all(|&(px, py)| (x - px).abs() >= label_w || (ly - py).abs() >= 22.0 * u) {
                placed.push((x, ly));
                let name = self.text.fit(&it.name, 15.0 * u, gap.max(label_w) - 10.0 * u);
                self.text.draw(pix, &name, x, ly, 15.0 * u, FG3, 0.9 * dim, Align::Center, 0.0);
            }
        }
    }

    // ---- 4. Signal grid

    fn glyphs_static(&mut self, pix: &mut Pixmap) {
        let (w, h, u) = (self.w, self.h, self.u);
        let cell = (w.min(h) / 16.0).clamp(36.0 * u, 72.0 * u).round();
        let cols = (((w - cell) / cell).floor() as usize).max(4);
        let rows = (((h - cell) / cell).floor() as usize).max(4);
        self.grid = GridGeom { cols, rows, cell, x0: (w - (cols - 1) as f32 * cell) / 2.0, y0: (h - (rows - 1) as f32 * cell) / 2.0 };
        let g = &self.grid;
        for r in 0..rows {
            for c in 0..cols {
                let gl = GLYPHS[glyph_of(c, r)];
                let a = if gl == '·' { 0.45 } else { 0.36 };
                self.glyph(pix, gl, g.x0 + c as f32 * cell, g.y0 + r as f32 * cell, FG5, a);
            }
        }
    }

    fn glyphs_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (u, g) = (self.u, &self.grid);
        let beat = self.beat(f);
        let n = g.cols * g.rows;
        let mut e = vec![0f32; n];
        let mut col = vec![self.pal.accent; n];
        let window = GLOW_S * self.song.bpm / 60.0;
        let fade = |age_beats: f64| (1.0 - (self.secs(age_beats) / GLOW_S) as f32).max(0.0).powf(1.6);
        let mut light = |k: usize, v: f32, c: [u8; 3], e: &mut [f32]| {
            if v > e[k] {
                e[k] = v;
                col[k] = c;
            }
        };
        // notes light their row (pitches by pitch, drums by channel) in the column of their 16th
        let (lo, hi) = (first_at(&self.ev, beat - window), first_at(&self.ev, beat + 1e-9));
        for ev in &self.ev[lo..hi] {
            let step = (ev.at * 4.0).floor() as i64;
            let c = step.rem_euclid(g.cols as i64) as usize;
            let r = if self.pitched(ev.ch) { g.rows - 1 - ev.key as usize % g.rows } else { ev.ch % g.rows };
            let c_rgb = if self.pal.project {
                self.ch_color(ev.ch)
            } else if self.pitched(ev.ch) {
                self.pal.accent
            } else {
                self.pal.accent_hi
            };
            light(r * g.cols + c, ev.vel * fade(beat - ev.at), c_rgb, &mut e);
        }
        // each playing track lights its row by its insert's level, step by step
        let first = ((beat - window) * 4.0).floor().max(0.0) as i64;
        let last = (beat * 4.0).floor() as i64;
        for step in first..=last {
            let at = step as f64 / 4.0;
            let fr = self.frame_at(at);
            let c = step.rem_euclid(g.cols as i64) as usize;
            for i in self.active(at) {
                let clip = &self.song.clips[i];
                let lv = clip.insert.map_or(0.0, |k| self.lv(fr, k));
                if lv < 0.05 {
                    continue;
                }
                light((clip.row as usize % g.rows) * g.cols + c, lv * 0.8 * fade(beat - at), self.pal.of(clip.color), &mut e);
            }
        }
        // the head column flickers with the mix
        let head = (last.rem_euclid(g.cols as i64)) as usize;
        for r in 0..g.rows {
            light(r * g.cols + head, 0.3 * self.master[f], self.pal.accent_hi, &mut e);
        }
        let half = g.cell * 0.32;
        for r in 0..g.rows {
            for c in 0..g.cols {
                let k = r * g.cols + c;
                if e[k] < 0.04 {
                    continue;
                }
                let (x, y) = (g.x0 + c as f32 * g.cell, g.y0 + r as f32 * g.cell);
                let gl = GLYPHS[glyph_of(c, r)];
                let gl = if gl == '·' { '□' } else { gl };
                self.glyph(pix, gl, x, y, col[k], (0.2 + e[k]).min(1.0));
                if e[k] > 0.55 {
                    stroke_rect(pix, x - half, y - half, half * 2.0, half * 2.0, col[k], (e[k] - 0.4).min(1.0), 1.2 * u);
                }
            }
        }
        let (bar, start, _) = self.song.bar_of(last as f64 / 4.0);
        let (bar, b) = (bar + 1, ((last as f64 / 4.0 - start + 1e-9).floor() as i64) + 1);
        let label = format!("[{bar:02}.{b:02}]");
        self.text.draw(
            pix,
            &label,
            g.x0 + head as f32 * g.cell,
            g.y0 - g.cell * 0.55 + 6.0 * u,
            16.0 * u,
            self.pal.accent,
            0.9,
            Align::Center,
            0.0,
        );
    }

    /// One cell's glyph centred on `(x, y)`; the square is drawn (the font has none).
    fn glyph(&self, pix: &mut Pixmap, gl: char, x: f32, y: f32, rgb: [u8; 3], a: f32) {
        let u = self.u;
        if gl == '□' {
            let r = 6.0 * u;
            stroke_rect(pix, x - r, y - r, 2.0 * r, 2.0 * r, rgb, a, 1.6 * u);
        } else {
            let mut b = [0u8; 4];
            self.text.draw(pix, gl.encode_utf8(&mut b), x, y + 7.0 * u, 20.0 * u, rgb, a, Align::Center, 0.0);
        }
    }

    // ---- 0. Horizon

    /// `(centre x, line y, half width, amplitude)`.
    fn horizon_geom(&self) -> (f32, f32, f32, f32) {
        let (w, h, u) = (self.w, self.h, self.u);
        let half = (w * 0.42).min(1100.0 * u);
        (w / 2.0, (h * 0.5).round() + 0.5, half, (h * 0.22).min(240.0 * u))
    }

    /// A fade-in, fade-out shader across the ribbon in `rgb`.
    fn horizon_shader(&self, rgb: [u8; 3], a: f32) -> Option<Shader<'static>> {
        let (cx, _, half, _) = self.horizon_geom();
        let c = |al: f32| Color::from_rgba8(rgb[0], rgb[1], rgb[2], (al.clamp(0.0, 1.0) * 255.0) as u8);
        LinearGradient::new(
            Point::from_xy(cx - half, 0.0),
            Point::from_xy(cx + half, 0.0),
            vec![
                GradientStop::new(0.0, c(0.0)),
                GradientStop::new(0.28, c(a)),
                GradientStop::new(0.72, c(a)),
                GradientStop::new(1.0, c(0.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    }

    fn horizon_static(&mut self, pix: &mut Pixmap) {
        let (cx, cy, half, _) = self.horizon_geom();
        let u = self.u;
        if let (Some(shader), Some(r)) = (self.horizon_shader(FG3, 0.42), Rect::from_xywh(cx - half, cy - 0.75 * u, 2.0 * half, 1.5 * u)) {
            let p = Paint { shader, anti_alias: true, ..Default::default() };
            pix.fill_path(&PathBuilder::from_rect(r), &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// One edge of the envelope over the last five seconds (newest at the centre, older outward
    /// both ways), at `sign` (-1 above, +1 below) and `amp`; `rev` walks it right to left.
    fn horizon_edge(&self, pb: &mut PathBuilder, f: usize, vals: &dyn Fn(usize) -> f32, amp: f32, sign: f32, rev: bool, mv: bool) {
        let (cx, cy, half, _) = self.horizon_geom();
        let n = ((5.0 * self.fps) as usize).max(2);
        let last = n - 1;
        for j in 0..=2 * last {
            let k = if rev { 2 * last - j } else { j };
            let i = last.abs_diff(k);
            let t = i as f32 / last as f32;
            let v = if i > f { 0.0 } else { vals(f - i) };
            let y = cy + sign * v.max(0.0).powf(1.15) * amp * (0.5 + 0.5 * (PI * t).cos());
            let x = cx + if k <= last { -t } else { t } * half;
            if mv && j == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
    }

    fn horizon_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (cx, cy, half, amp) = self.horizon_geom();
        let u = self.u;
        // the colour: the accent, or the insert leading the mix now (project colours)
        let mut col = self.pal.accent;
        if self.pal.project {
            let mut best: Option<usize> = None;
            for i in 1..self.song.inserts.len().min(self.song.levels.inserts) {
                let v = self.lv(f, i);
                if v > 0.05 && best.is_none_or(|b| v > self.lv(f, b)) {
                    best = Some(i);
                }
            }
            if let Some(b) = best {
                col = self.song.inserts[b].color;
            }
        }
        let low = |k: usize| self.bands[k][0];
        let master = |k: usize| self.master[k];
        // the low end: a soft mass both sides of the line
        let mut pb = PathBuilder::new();
        self.horizon_edge(&mut pb, f, &low, amp * 0.8, -1.0, false, true);
        self.horizon_edge(&mut pb, f, &low, amp * 0.8, 1.0, true, false);
        pb.close();
        if let (Some(path), Some(shader)) = (pb.finish(), self.horizon_shader(col, 0.13)) {
            pix.fill_path(&path, &Paint { shader, anti_alias: true, ..Default::default() }, FillRule::Winding, Transform::identity(), None);
        }
        // the master: a contour above, its reflection below
        for (sign, scale, a, width) in [(-1.0, 1.0, 0.85, 1.6), (1.0, 0.62, 0.28, 1.1)] {
            let mut pb = PathBuilder::new();
            self.horizon_edge(&mut pb, f, &master, amp * scale, sign, false, true);
            if let (Some(path), Some(shader)) = (pb.finish(), self.horizon_shader(col, a)) {
                let p = Paint { shader, anti_alias: true, ..Default::default() };
                let st = Stroke { width: width * u.max(0.6), line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                pix.stroke_path(&path, &p, &st, Transform::identity(), None);
            }
        }
        // the now point
        let now = self.master[f];
        if now > 0.02 {
            glow(pix, cx, cy, (18.0 + now * 34.0) * u * 1.6, col, 0.25 + now * 0.5);
        }
        fill_circle(pix, cx, cy, 3.2 * u.max(0.5), FG, 0.55 + now * 0.45);
        // tempo and key at the left, time at the right
        if self.song.bpm > 0.0 {
            let px = 15.0 * u;
            let mut left = format!("{} BPM", self.song.bpm.round());
            if !self.song.key_name.is_empty() {
                left.push_str("  ·  ");
                left.push_str(&self.song.key_name);
            }
            let total = self.frames as f64 / self.fps;
            let right = format!("{} / {}", clock(f as f64 / self.fps), clock(total));
            let y = cy + 34.0 * u;
            self.text.draw(pix, &left, cx - half * 0.9, y, px, FG5, 0.9, Align::Left, 1.0 * u);
            self.text.draw(pix, &right, cx + half * 0.9, y, px, FG5, 0.9, Align::Right, 1.0 * u);
        }
    }

    // ---- 5. Schematic

    /// The schematic is laid out in a 1000×560 box, scaled to fit.
    fn fit(&self) -> (f32, f32, f32) {
        let k = (self.w / 1000.0).min(self.h / 560.0) * 0.94;
        (k, (self.w - 1000.0 * k) / 2.0, (self.h - 560.0 * k) / 2.0)
    }

    fn schematic_static(&mut self, pix: &mut Pixmap) {
        let (k, ox, oy) = self.fit();
        let p = |x: f32, y: f32| (ox + x * k, oy + y * k);
        let lw = 1.2 * self.u.max(k * 0.9);
        let ln = |pix: &mut Pixmap, a: (f32, f32), b: (f32, f32), alpha: f32| line_seg(pix, a.0, a.1, b.0, b.1, lw, FG, alpha);
        let circ = |pix: &mut Pixmap, c: (f32, f32), r: f32, alpha: f32, w: f32| stroke_circle(pix, c.0, c.1, r * k, FG, alpha, w);
        let (mx, my, mr) = (560.0, 285.0, 150.0);
        ln(pix, p(mx - 300.0, my), p(mx + 340.0, my), 0.16);
        ln(pix, p(mx, my - 230.0), p(mx, my + 230.0), 0.16);
        circ(pix, p(mx, my), mr, 0.55, lw * 1.4);
        circ(pix, p(mx, my), mr - 22.0, 0.3, lw);
        circ(pix, p(mx, my), mr * 0.62, 0.4, lw);
        ticks(pix, p(mx, my), (mr + 10.0) * k, (mr + 17.0) * k, 3.0, 10, FG, 0.3, lw);
        ln(pix, p(mx - 8.0, my), p(mx + 8.0, my), 0.5);
        ln(pix, p(mx, my - 8.0), p(mx, my + 8.0), 0.5);
        // dial A (beat), B (pattern), C (song)
        circ(pix, p(300.0, 128.0), 54.0, 0.45, lw);
        ticks(pix, p(300.0, 128.0), 45.0 * k, 50.0 * k, 15.0, 6, FG, 0.3, lw);
        dashed(pix, &[p(160.0, 128.0), p(240.0, 128.0)], lw, 0.2, 5.0 * k);
        dashed(pix, &[p(360.0, 128.0), p(400.0, 128.0), p(450.0, 175.0)], lw, 0.2, 5.0 * k);
        dashed(pix, &[p(225.0, 145.0), p(225.0, 211.0)], lw, 0.2, 5.0 * k);
        circ(pix, p(225.0, 285.0), 68.0, 0.6, lw);
        circ(pix, p(225.0, 285.0), 13.0, 0.4, lw);
        circ(pix, p(805.0, 420.0), 58.0 * 0.55, 0.45, lw);
        ticks(pix, p(805.0, 420.0), 66.0 * k, 72.0 * k, 6.0, 5, FG, 0.3, lw);
        ln(pix, p(805.0 - 88.0, 420.0), p(805.0 + 88.0, 420.0), 0.25);
        ln(pix, p(805.0, 420.0 - 88.0), p(805.0, 420.0 + 88.0), 0.25);
        ln(pix, p(mx + mr * 0.7, my + mr * 0.7), p(805.0 - 52.0, 420.0), 0.25);
        // boxes
        let rect = |pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, a: f32| {
            let (x0, y0) = p(x, y);
            stroke_rect(pix, x0, y0, w * k, h * k, FG, a, lw)
        };
        rect(pix, 120.0, 380.0, 112.0, 84.0, 0.4);
        ln(pix, p(154.0, 380.0), p(154.0, 464.0), 0.4);
        rect(pix, 300.0, 330.0, 140.0, 134.0, 0.4);
        rect(pix, 700.0, 70.0, 200.0, 150.0, 0.4);
        ln(pix, p(832.0, 70.0), p(832.0, 220.0), 0.25);
        ln(pix, p(700.0, 100.0), p(832.0, 100.0), 0.25);
        let px = 13.0 * k;
        let t =
            |pix: &mut Pixmap, s: &str, at: (f32, f32), al: Align| self.text.draw(pix, s, at.0, at.1 + px * 0.35, px, FG3, 0.8, al, 0.0);
        t(pix, "0°", p(mx, my - mr - 36.0), Align::Center);
        t(pix, "180°", p(mx, my + mr + 36.0), Align::Center);
        t(pix, "90°", p(mx + mr + 30.0, my), Align::Left);
        t(pix, "dB", p(129.0, 398.0), Align::Left);
        t(pix, "Hz", p(309.0, 450.0), Align::Left);
        let bpm = format!("{} BPM", self.song.bpm.round());
        t(pix, &bpm, p(300.0, 200.0), Align::Center);
        let trk = format!("TRK {:02}", self.song.tracks);
        t(pix, &trk, p(840.0, 236.0), Align::Left);
    }

    fn schematic_overlay(&self, f: usize, pix: &mut Pixmap) {
        let (k, ox, oy) = self.fit();
        let p = |x: f32, y: f32| (ox + x * k, oy + y * k);
        let beat = self.beat(f);
        let up = -PI / 2.0;
        let (mx, my, mr) = (560.0f32, 285.0f32, 150.0f32);
        let lw = 1.2 * self.u.max(k * 0.9);
        let master = self.master[f].min(1.0);
        // main: the bar as a clock (arm + marker), the master level as an arc
        let (bar, start, len) = self.song.bar_of(beat);
        let a = up + (((beat - start) / len).clamp(0.0, 1.0) as f32) * TAU;
        let at = |r: f32, a: f32| p(mx + a.cos() * r, my + a.sin() * r);
        let (a0, a1) = (at(mr * 0.62, a), at(mr - 22.0, a));
        line_seg(pix, a0.0, a0.1, a1.0, a1.1, lw, FG, 0.5);
        let m = at(mr - 11.0, a);
        fill_rect(pix, m.0 - 7.0 * k, m.1 - 7.0 * k, 14.0 * k, 14.0 * k, self.pal.warm(), 0.95);
        let c = p(mx, my);
        stroke_arc(
            pix,
            c.0,
            c.1,
            (mr * 0.62 + 10.0) * k,
            up,
            up + master.max(0.02) * TAU,
            self.pal.accent,
            (0.35 + master * 0.6).min(1.0),
            3.0 * k,
        );
        // A: the beat needle
        let ba = up + (beat.rem_euclid(1.0) as f32) * TAU;
        let ca = p(300.0, 128.0);
        line_seg(pix, ca.0, ca.1, ca.0 + ba.cos() * 42.0 * k, ca.1 + ba.sin() * 42.0 * k, lw, FG, 0.6);
        // B: the 4-bar phrase
        let cb = p(225.0, 285.0);
        let prog = ((bar.rem_euclid(4) as f64 + ((beat - start) / len).clamp(0.0, 1.0)) / 4.0) as f32;
        stroke_arc(pix, cb.0, cb.1, 54.0 * k, up, up + prog.max(0.005) * TAU, FG, 0.75, 2.0 * k);
        // C: where in the song
        let cc = p(805.0, 420.0);
        let sp = ((beat / self.song.len.max(1.0)) as f32).clamp(0.0, 1.0);
        let sa = up + sp * TAU;
        let r = 58.0 * 0.8 * k;
        fill_rect(pix, cc.0 + sa.cos() * r - 6.0 * k, cc.1 + sa.sin() * r - 6.0 * k, 12.0 * k, 12.0 * k, self.pal.accent, 0.9);
        stroke_arc(pix, cc.0, cc.1, r, up, sa.max(up + 0.01), self.pal.accent, 0.6, lw);
        // dB: master; Hz: low / mid / high
        let (bx, by) = p(164.0, 457.0);
        let dbh = 70.0 * k * master;
        fill_rect(pix, bx, by - dbh, 60.0 * k, dbh, FG, 0.18);
        let bw = (140.0 - 28.0) / 3.0;
        for (i, v) in self.bands[f].iter().enumerate() {
            let v = v.min(1.0);
            let bh = 94.0 * k * v;
            let (x, y) = p(310.0 + i as f32 * (bw + 4.0), 434.0);
            fill_rect(pix, x, y - bh, bw * k, bh, FG, 0.14 + v * 0.3);
        }
        // blocks: the six loudest inserts now
        let nl = self.song.levels.inserts;
        let mut loud: Vec<(usize, f32)> = (1..nl).map(|i| (i, self.lv(f, i))).filter(|x| x.1 > 0.01).collect();
        loud.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let (cw, ch) = ((200.0 * 0.66 - 8.0) / 3.0, (150.0 - 40.0) / 2.0);
        for (j, (i, v)) in loud.iter().take(6).enumerate() {
            let (x, y) = p(704.0 + (j % 3) as f32 * cw, 104.0 + (j / 3) as f32 * ch);
            let col = self.pal.of(self.song.inserts.get(*i).map_or(FG, |m| m.color));
            fill_rect(pix, x + 2.0 * k, y + 2.0 * k, (cw - 4.0) * k, (ch - 4.0) * k, col, 0.14 + v * 0.45);
        }
        let px = 13.0 * k;
        let t =
            |pix: &mut Pixmap, s: &str, at: (f32, f32), al: Align| self.text.draw(pix, s, at.0, at.1 + px * 0.35, px, FG3, 0.85, al, 0.0);
        let pat = self.active(beat).find_map(|i| self.song.clips[i].pattern).map(|i| format!("P.{:02}", i + 1)).unwrap_or_default();
        t(pix, &pat, p(147.0, 285.0), Align::Right);
        let now = f as f64 / self.fps;
        let total = self.frames as f64 / self.fps;
        t(pix, &format!("T {} / {}", clock(now), clock(total)), p(885.0, 484.0), Align::Left);
        t(pix, &format!("{:02}", self.song.bar_of(beat).0 + 1), p(910.0, 80.0), Align::Left);
    }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0).floor() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn glyph_of(c: usize, r: usize) -> usize {
    let mut x = (c as u32).wrapping_mul(374_761_393) ^ (r as u32).wrapping_mul(668_265_263);
    x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
    (x ^ (x >> 16)) as usize % GLYPHS.len()
}

// ---- drawing helpers

pub(crate) fn paint(color: [u8; 3], alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], (alpha.clamp(0.0, 1.0) * 255.0) as u8);
    p.anti_alias = true;
    p
}

fn fill(pix: &mut Pixmap, path: Option<Path>, rgb: [u8; 3], a: f32) {
    if a <= 0.003 {
        return;
    }
    if let Some(path) = path {
        pix.fill_path(&path, &paint(rgb, a), FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke(pix: &mut Pixmap, path: Option<Path>, rgb: [u8; 3], a: f32, width: f32) {
    if a <= 0.003 {
        return;
    }
    if let Some(path) = path {
        let s = Stroke { width, line_cap: LineCap::Round, ..Stroke::default() };
        pix.stroke_path(&path, &paint(rgb, a), &s, Transform::identity(), None);
    }
}

fn fill_rect(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], a: f32) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        fill(pix, Some(PathBuilder::from_rect(r)), rgb, a);
    }
}

fn stroke_rect(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], a: f32, width: f32) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        stroke(pix, Some(PathBuilder::from_rect(r)), rgb, a, width);
    }
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.quad_to(x + w, y, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.quad_to(x + w, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.quad_to(x, y + h, x, y + h - r);
    p.line_to(x, y + r);
    p.quad_to(x, y, x + r, y);
    p.close();
    p.finish()
}

fn fill_rrect(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: [u8; 3], a: f32) {
    fill(pix, rrect(x, y, w, h, r), rgb, a);
}

fn stroke_rrect(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: [u8; 3], a: f32, width: f32) {
    stroke(pix, rrect(x, y, w, h, r), rgb, a, width);
}

fn fill_circle(pix: &mut Pixmap, x: f32, y: f32, r: f32, rgb: [u8; 3], a: f32) {
    fill(pix, PathBuilder::from_circle(x, y, r), rgb, a);
}

fn stroke_circle(pix: &mut Pixmap, x: f32, y: f32, r: f32, rgb: [u8; 3], a: f32, width: f32) {
    stroke(pix, PathBuilder::from_circle(x, y, r), rgb, a, width);
}

fn stroke_ellipse(pix: &mut Pixmap, x: f32, y: f32, rx: f32, ry: f32, rgb: [u8; 3], a: f32, width: f32) {
    if let Some(r) = Rect::from_xywh(x - rx, y - ry, rx * 2.0, ry * 2.0) {
        stroke(pix, PathBuilder::from_oval(r), rgb, a, width);
    }
}

fn line_seg(pix: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, rgb: [u8; 3], a: f32) {
    let mut p = PathBuilder::new();
    p.move_to(x0, y0);
    p.line_to(x1, y1);
    stroke(pix, p.finish(), rgb, a, width);
}

fn dashed(pix: &mut Pixmap, pts: &[(f32, f32)], width: f32, a: f32, dash: f32) {
    let mut p = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(*x, *y);
        } else {
            p.line_to(*x, *y);
        }
    }
    if let Some(path) = p.finish() {
        let s = Stroke { width, dash: StrokeDash::new(vec![dash, dash], 0.0), ..Stroke::default() };
        pix.stroke_path(&path, &paint(FG, a), &s, Transform::identity(), None);
    }
}

fn stroke_arc(pix: &mut Pixmap, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, rgb: [u8; 3], a: f32, width: f32) {
    let steps = (((a1 - a0).abs() / TAU) * 96.0).ceil().max(2.0) as usize;
    let mut p = PathBuilder::new();
    for i in 0..=steps {
        let t = a0 + (a1 - a0) * i as f32 / steps as f32;
        let (x, y) = (cx + t.cos() * r, cy + t.sin() * r);
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    stroke(pix, p.finish(), rgb, a, width);
}

fn ticks(pix: &mut Pixmap, c: (f32, f32), r0: f32, r1: f32, step_deg: f32, long_every: usize, rgb: [u8; 3], a: f32, width: f32) {
    let mut p = PathBuilder::new();
    let n = (360.0 / step_deg).round() as usize;
    for i in 0..n {
        let ang = (i as f32 * step_deg).to_radians() - PI / 2.0;
        let rr = if i % long_every == 0 { r1 + (r1 - r0) * 0.6 } else { r1 };
        p.move_to(c.0 + ang.cos() * r0, c.1 + ang.sin() * r0);
        p.line_to(c.0 + ang.cos() * rr, c.1 + ang.sin() * rr);
    }
    stroke(pix, p.finish(), rgb, a, width);
}

/// A soft round light: `rgb` at `a` in the middle, fading out at radius `r`.
fn glow(pix: &mut Pixmap, x: f32, y: f32, r: f32, rgb: [u8; 3], a: f32) {
    if a <= 0.003 || r <= 0.5 {
        return;
    }
    let c = |al: f32| Color::from_rgba8(rgb[0], rgb[1], rgb[2], (al.clamp(0.0, 1.0) * 255.0) as u8);
    let stops = vec![GradientStop::new(0.0, c(a * 0.55)), GradientStop::new(0.4, c(a * 0.2)), GradientStop::new(1.0, c(0.0))];
    let Some(shader) = RadialGradient::new(Point::from_xy(x, y), Point::from_xy(x, y), r, stops, SpreadMode::Pad, Transform::identity())
    else {
        return;
    };
    let p = Paint { shader, anti_alias: true, ..Default::default() };
    if let Some(path) = PathBuilder::from_circle(x, y, r) {
        pix.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
    }
}

/// A vertical gradient from `a_top` at the top to `a_bottom` at the bottom.
fn fill_vgrad(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], a_top: f32, a_bottom: f32) {
    let Some(r) = Rect::from_xywh(x, y, w, h) else { return };
    let c = |al: f32| Color::from_rgba8(rgb[0], rgb[1], rgb[2], (al.clamp(0.0, 1.0) * 255.0) as u8);
    let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h),
        vec![GradientStop::new(0.0, c(a_top)), GradientStop::new(1.0, c(a_bottom))],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let p = Paint { shader, ..Default::default() };
    pix.fill_path(&PathBuilder::from_rect(r), &p, FillRule::Winding, Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_the_scenes_draw_is_in_the_font() {
        let missing: Vec<char> = GLYPHS.iter().copied().filter(|c| *c != '□' && !crate::text::has_glyph(*c)).collect();
        assert!(missing.is_empty(), "the bundled font lacks {missing:?}");
    }
}
