//! What the editor shows and what the mouse does to it, without any window: [`Ui::draw`] paints
//! the parameter values into a pixmap, [`Ui::input`] turns the mouse into parameter edits. All
//! positions are in logical pixels of a [`WIDTH`] × [`HEIGHT`] page.

use std::time::{Duration, Instant};

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, SpreadMode, Stroke,
    Transform,
};

use super::stone::{self, Look, Stone};
use super::text::{Align, Text};
use crate::dsp::{self, id, in_preset, plain, PARAMS, PRESETS};

pub const WIDTH: f32 = 760.0;
pub const HEIGHT: f32 = 412.0;

type Values = [f64; dsp::N];

// a dark, warm table; light through amber; everything drawn in the stone is light itself
const PAGE: [u8; 3] = [0x18, 0x13, 0x10];
const WELL: [u8; 3] = [0x0e, 0x0a, 0x08];
const KNOB: [u8; 3] = [0x3b, 0x31, 0x2a];
const TRACK: [u8; 3] = [0x35, 0x2a, 0x22];
const TEXT: [u8; 3] = [0xf4, 0xec, 0xdf];
const DIM: [u8; 3] = [0xab, 0x9c, 0x8b];
const AMBER: [u8; 3] = [0xee, 0x9a, 0x2c];
const LIGHT: [u8; 3] = [0xff, 0xf1, 0xd2];

/// Something the mouse can be on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ctl {
    Knob(u32),
    /// A waveform button.
    Wave(u8),
    /// The Poly | Mono switch's half.
    Voices(bool),
    /// The dot on the filter curve: cutoff across, resonance up.
    Filter,
    /// The dots on the envelope: attack, decay + sustain, release.
    Env(u8),
    Prev,
    Next,
    Menu,
    /// A row of the open preset list.
    Item(usize),
}

/// A change for the host, in order: every `Set` lies between its `Begin` and `End`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edit {
    Begin(u32),
    Set(u32, f64),
    End(u32),
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Move {
        x: f32,
        y: f32,
        fine: bool,
    },
    /// The left button, where the pointer last moved to.
    Down,
    Up,
    /// Lines, up is positive.
    Wheel {
        lines: f32,
        fine: bool,
    },
    Leave,
}

struct Drag {
    ctl: Ctl,
    /// Where the pointer was at the last move.
    x: f32,
    y: f32,
    /// The value being dragged before it is rounded to a step.
    raw: f64,
}

struct Click {
    at: Instant,
    ctl: Ctl,
}

#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Area {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

const PAD: f32 = 20.0;
const GAP: f32 = 16.0;
const COL: f32 = (WIDTH - 2.0 * PAD - 2.0 * GAP) / 3.0;
/// The three pictures, side by side in the stone.
const fn panel(i: usize) -> Area {
    Area { x: PAD + (COL + GAP) * i as f32, y: 60.0, w: COL, h: 152.0 }
}
/// The curve's part of a picture, under its title.
const fn plot(i: usize) -> Area {
    let p = panel(i);
    Area { x: p.x + 22.0, y: p.y + 40.0, w: p.w - 44.0, h: p.h - 62.0 }
}
const STONE: Area = Area { x: PAD, y: 58.0, w: WIDTH - 2.0 * PAD, h: 156.0 };
const PRESET: Area = Area { x: WIDTH / 2.0 - 110.0, y: 13.0, w: 220.0, h: 32.0 };
const ARROW: f32 = 32.0;
const ROW: f32 = 25.0;
const LIST: Area = Area { x: PRESET.x, y: PRESET.y + PRESET.h + 4.0, w: PRESET.w, h: ROW * PRESETS.len() as f32 + 8.0 };
const VOICES: Area = Area { x: WIDTH - PAD - 110.0, y: 13.0, w: 110.0, h: 32.0 };

const KNOB_R: f32 = 19.0;
/// The knobs under each picture, two rows of them.
const KNOBS: [[&[u32]; 2]; 3] = [
    [&[id::OSC2, id::OSC2_PITCH, id::DETUNE], &[id::SUB, id::NOISE, id::GLIDE]],
    [&[id::CUTOFF, id::RESONANCE, id::FILTER_ENV], &[id::FILTER_DECAY, id::WOBBLE, id::LFO_RATE]],
    [&[id::ATTACK, id::DECAY, id::SUSTAIN, id::RELEASE], &[id::VIBRATO, id::DRIVE, id::CHORUS, id::VOLUME]],
];

/// The name under a knob: short, its place says the rest.
fn label(id: u32) -> &'static str {
    match id {
        id::OSC2_PITCH => "Pitch",
        id::FILTER_ENV => "Envelope",
        id::FILTER_DECAY => "Env decay",
        id::WOBBLE => "LFO",
        id::LFO_RATE => "LFO rate",
        _ => PARAMS[id as usize].name,
    }
}

/// Every knob with its centre.
fn knobs() -> impl Iterator<Item = (u32, f32, f32)> {
    (0..3).flat_map(|c| {
        (0..2).flat_map(move |r| {
            let ids = KNOBS[c][r];
            let cell = COL / ids.len() as f32;
            ids.iter().enumerate().map(move |(i, &id)| (id, panel(c).x + cell * (i as f32 + 0.5), 246.0 + 86.0 * r as f32))
        })
    })
}

fn wave_button(i: u8) -> Area {
    let p = panel(0);
    Area { x: p.x + p.w - 18.0 - 30.0 * (3 - i) as f32, y: p.y + 9.0, w: 30.0, h: 24.0 }
}

const F_LO: f64 = 20.0;
const F_HI: f64 = 20_000.0;
const DB_TOP: f64 = 24.0;
const DB_LOW: f64 = -36.0;

/// The low-pass's gain (dB) at `f`.
fn response(f: f64, cutoff: f64, res: f64) -> f64 {
    let (w, k) = (f / cutoff, 2.0 - 1.9 * res);
    -10.0 * ((1.0 - w * w).powi(2) + (k * w).powi(2)).log10()
}

/// The envelope's corners in its plot: attack's top, the end of decay (y = sustain), the release's
/// start and its end.
fn env_points(v: &Values) -> [(f32, f32); 4] {
    let a = plot(2);
    let seg = a.w * 0.28;
    let n = |id: u32| v[id as usize] as f32;
    let (x1, bottom) = (a.x + seg * n(id::ATTACK), a.y + a.h);
    let x2 = x1 + seg * n(id::DECAY);
    let y2 = bottom - a.h * n(id::SUSTAIN);
    let x3 = x2 + a.w * 0.16;
    [(x1, a.y), (x2, y2), (x3, y2), (x3 + seg * n(id::RELEASE), bottom)]
}

fn filter_point(v: &Values) -> (f32, f32) {
    let a = plot(1);
    (a.x + a.w * v[id::CUTOFF as usize] as f32, a.y + a.h * (1.0 - v[id::RESONANCE as usize] as f32) * 0.62)
}

/// All that decides how the page looks over the stone.
#[derive(PartialEq)]
struct Shows {
    values: Values,
    lit: Option<Ctl>,
    menu: bool,
}

pub struct Ui {
    text: Text,
    hover: Option<Ctl>,
    drag: Option<Drag>,
    menu: bool,
    click: Option<Click>,
    /// Pointer position, for the wheel.
    at: (f32, f32),
    /// The preset last chosen: named, with a mark, once a knob was turned.
    preset: Option<usize>,
    /// What was last drawn over the stone, and what it showed.
    front: Option<(Shows, Pixmap)>,
    /// The stone for the scale it was cut at.
    stone: Option<(f32, Stone)>,
    /// How loud the synth plays, 0..1, falling slowly.
    glow: f32,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Self {
        Self {
            text: Text::new(),
            hover: None,
            drag: None,
            menu: false,
            click: None,
            at: (-1.0, -1.0),
            preset: None,
            front: None,
            stone: None,
            glow: 0.0,
        }
    }

    /// The loudest sample since the last call lights the stone; it cools over a few tenths of a
    /// second. `true`: it looks different now.
    pub fn heat(&mut self, peak: f32) -> bool {
        let was = self.glow;
        // -40 dB and below is dark
        let level = (1.0 + 20.0 * peak.max(1e-6).log10() / 40.0).clamp(0.0, 1.0);
        self.glow = if level > was { was + (level - was) * 0.6 } else { (was - 0.05).max(level) };
        (self.glow * 80.0) as u8 != (was * 80.0) as u8
    }

    /// Whether the pointer is on something that can be used.
    pub fn pointing(&self) -> bool {
        self.hover.is_some()
    }

    fn hit(&self, v: &Values, x: f32, y: f32) -> Option<Ctl> {
        if self.menu {
            let row = ((y - LIST.y - 4.0) / ROW).floor();
            if LIST.has(x, y) && row >= 0.0 && (row as usize) < PRESETS.len() {
                return Some(Ctl::Item(row as usize));
            }
        }
        if PRESET.has(x, y) {
            return Some(if x < PRESET.x + ARROW {
                Ctl::Prev
            } else if x >= PRESET.x + PRESET.w - ARROW {
                Ctl::Next
            } else {
                Ctl::Menu
            });
        }
        if self.menu {
            return None;
        }
        if VOICES.has(x, y) {
            return Some(Ctl::Voices(x >= VOICES.x + VOICES.w / 2.0));
        }
        if let Some(i) = (0..3).find(|&i| wave_button(i).has(x, y)) {
            return Some(Ctl::Wave(i));
        }
        let near = |p: (f32, f32)| (p.0 - x).hypot(p.1 - y) < 13.0;
        let e = env_points(v);
        // the later dot wins where two lie on each other: it can always be pulled away
        if let Some(i) = [(2, e[3]), (1, e[1]), (0, e[0])].into_iter().find(|(_, p)| near(*p)).map(|(i, _)| i) {
            return Some(Ctl::Env(i));
        }
        if panel(1).has(x, y) && y > plot(1).y - 8.0 {
            return Some(Ctl::Filter);
        }
        knobs().find(|(_, cx, cy)| (x - cx).abs() < 28.0 && y > cy - KNOB_R - 4.0 && y < cy + 50.0).map(|(id, ..)| Ctl::Knob(id))
    }

    /// The parameters a control changes.
    fn ids(ctl: Ctl) -> &'static [u32] {
        const ALL: [u32; dsp::N] = {
            let mut a = [0; dsp::N];
            let mut i = 0;
            while i < dsp::N {
                a[i] = i as u32;
                i += 1;
            }
            a
        };
        match ctl {
            Ctl::Knob(id) => std::slice::from_ref(&ALL[id as usize]),
            Ctl::Filter => &[id::CUTOFF, id::RESONANCE],
            Ctl::Env(0) => &[id::ATTACK],
            Ctl::Env(1) => &[id::DECAY, id::SUSTAIN],
            Ctl::Env(_) => &[id::RELEASE],
            _ => &[],
        }
    }

    fn choose(&mut self, i: usize, out: &mut Vec<Edit>) {
        self.preset = Some(i);
        for (id, v) in PRESETS[i].values().into_iter().enumerate().filter(|(i, _)| in_preset(*i as u32)) {
            Self::set(id as u32, v, out);
        }
    }

    fn set(id: u32, v: f64, out: &mut Vec<Edit>) {
        out.extend([Edit::Begin(id), Edit::Set(id, v), Edit::End(id)]);
    }

    /// The mouse did something; `v` are the values now. Returns what changes.
    pub fn input(&mut self, input: Input, v: &Values, now: Instant) -> Vec<Edit> {
        let mut out = vec![];
        match input {
            Input::Move { x, y, fine } => {
                self.at = (x, y);
                if let Some(d) = &mut self.drag {
                    let (dx, dy) = (f64::from(x - d.x), f64::from(d.y - y));
                    (d.x, d.y) = (x, y);
                    let mut go = |id: u32, by: f64| {
                        out.push(Edit::Set(id, (v[id as usize] + if fine { by * 0.2 } else { by }).clamp(0.0, 1.0)));
                    };
                    let seg = f64::from(plot(2).w * 0.28);
                    match d.ctl {
                        Ctl::Knob(id) => {
                            d.raw = (d.raw + (dy + dx * 0.5) / if fine { 900.0 } else { 180.0 }).clamp(0.0, 1.0);
                            let steps = f64::from(PARAMS[id as usize].steps);
                            out.push(Edit::Set(id, if steps > 0.0 { (d.raw * steps).round() / steps } else { d.raw }));
                        }
                        Ctl::Filter => {
                            go(id::CUTOFF, dx / f64::from(plot(1).w));
                            go(id::RESONANCE, dy / f64::from(plot(1).h * 0.62));
                        }
                        Ctl::Env(0) => go(id::ATTACK, dx / seg),
                        Ctl::Env(1) => {
                            go(id::DECAY, dx / seg);
                            go(id::SUSTAIN, dy / f64::from(plot(2).h));
                        }
                        Ctl::Env(_) => go(id::RELEASE, dx / seg),
                        _ => {}
                    }
                } else {
                    self.hover = self.hit(v, x, y);
                }
            }
            Input::Down => {
                let (x, y) = self.at;
                let ctl = self.hit(v, x, y);
                self.hover = ctl;
                let double = ctl.is_some()
                    && self.click.as_ref().is_some_and(|c| Some(c.ctl) == ctl && now.duration_since(c.at) < Duration::from_millis(350));
                self.click = ctl.filter(|_| !double).map(|ctl| Click { at: now, ctl });
                let open = std::mem::take(&mut self.menu);
                match ctl {
                    None => {}
                    Some(Ctl::Menu) => self.menu = !open,
                    Some(Ctl::Item(i)) => self.choose(i, &mut out),
                    Some(c @ (Ctl::Prev | Ctl::Next)) => {
                        let n = PRESETS.len();
                        let i = dsp::preset_of(v).or(self.preset);
                        let next = match (i, c == Ctl::Next) {
                            (None, _) => 0,
                            (Some(i), true) => (i + 1) % n,
                            (Some(i), false) => (i + n - 1) % n,
                        };
                        self.choose(next, &mut out);
                    }
                    Some(Ctl::Wave(i)) => Self::set(id::WAVE, f64::from(i) / 2.0, &mut out),
                    Some(Ctl::Voices(mono)) => Self::set(id::MONO, mono as u8 as f64, &mut out),
                    Some(ctl) if double => {
                        for &id in Self::ids(ctl) {
                            Self::set(id, PARAMS[id as usize].def, &mut out);
                        }
                    }
                    Some(ctl) => {
                        let raw = Self::ids(ctl).first().map_or(0.0, |&id| v[id as usize]);
                        out.extend(Self::ids(ctl).iter().map(|&id| Edit::Begin(id)));
                        self.drag = Some(Drag { ctl, x, y, raw });
                    }
                }
            }
            Input::Up => {
                if let Some(d) = self.drag.take() {
                    out.extend(Self::ids(d.ctl).iter().map(|&id| Edit::End(id)));
                }
                self.hover = self.hit(v, self.at.0, self.at.1);
            }
            Input::Wheel { lines, fine } => {
                if self.drag.is_none() {
                    if let Some(ctl @ (Ctl::Knob(_) | Ctl::Filter)) = self.hit(v, self.at.0, self.at.1) {
                        let id = Self::ids(ctl)[0];
                        let steps = f64::from(PARAMS[id as usize].steps);
                        let by = if steps > 0.0 {
                            f64::from(lines.signum()) / steps
                        } else {
                            f64::from(lines) * if fine { 0.005 } else { 0.03 }
                        };
                        Self::set(id, (v[id as usize] + by).clamp(0.0, 1.0), &mut out);
                    }
                }
            }
            Input::Leave => {
                if self.drag.is_none() {
                    self.hover = None;
                }
            }
        }
        out
    }

    /// Lets go of whatever is held (the window is closing).
    pub fn release(&mut self) -> Vec<Edit> {
        self.drag.take().map_or(vec![], |d| Self::ids(d.ctl).iter().map(|&id| Edit::End(id)).collect())
    }

    fn lit(&self, ctl: Ctl) -> bool {
        self.drag.as_ref().map_or(self.hover == Some(ctl), |d| d.ctl == ctl)
    }

    // ---- drawing

    /// Paints the whole page at `scale` device pixels per logical one.
    pub fn draw(&mut self, pix: &mut Pixmap, scale: f32, v: &Values) {
        pix.fill(rgb(PAGE));
        if self.stone.as_ref().is_none_or(|(at, _)| *at != scale) {
            self.stone = Some((scale, Stone::new(STONE.x, STONE.y, STONE.w, STONE.h, scale)));
        }
        if let Some((_, stone)) = &self.stone {
            stone.draw(pix, Look { open: v[id::CUTOFF as usize] as f32, glow: self.glow });
        }
        // while notes only light the stone, what lies on it stays as it is
        let shows = Shows { values: *v, lit: self.drag.as_ref().map(|d| d.ctl).or(self.hover), menu: self.menu };
        let front = match self.front.take() {
            Some((was, front)) if was == shows && (front.width(), front.height()) == (pix.width(), pix.height()) => Some(front),
            _ => Pixmap::new(pix.width(), pix.height()).map(|mut front| {
                self.front(&mut Canvas { pix: &mut front, scale }, v);
                front
            }),
        };
        if let Some(front) = front {
            lay(pix, &front);
            self.front = Some((shows, front));
        }
    }

    /// Everything but the table and the stone.
    fn front(&mut self, g: &mut Canvas, v: &Values) {
        for (x, y, r) in stone::bubbles(plain(id::NOISE, v[id::NOISE as usize]) as f32) {
            g.bubble(STONE.x + 12.0 + (STONE.w - 24.0) * x, STONE.y + STONE.h * y, r);
        }
        g.wordmark(PAD + 1.0, 38.0);
        self.header(g, v);
        for (i, title) in ["Oscillators", "Filter", "Envelope"].into_iter().enumerate() {
            let p = panel(i);
            self.text.put(g, title, p.x + 22.0, p.y + 25.0, 12.0, LIGHT, Align::Left);
        }
        self.osc(g, v);
        self.filter(g, v);
        self.envelope(g, v);
        for (id, x, y) in knobs() {
            self.knob(g, v, id, x, y);
        }
        if self.menu {
            self.list(g, v);
        }
    }

    fn header(&mut self, g: &mut Canvas, v: &Values) {
        let p = PRESET;
        g.round(p.x, p.y, p.w, p.h, 6.0, WELL, 1.0);
        let exact = dsp::preset_of(v);
        if exact.is_some() {
            self.preset = exact;
        }
        let name = match (exact, self.preset) {
            (Some(i), _) => PRESETS[i].name.to_owned(),
            (None, Some(i)) => format!("{} *", PRESETS[i].name),
            _ => "Own sound".to_owned(),
        };
        let lit = self.lit(Ctl::Menu) || self.menu;
        self.text.put(g, &name, p.x + p.w / 2.0, p.y + 21.0, 13.0, if lit { AMBER } else { TEXT }, Align::Center);
        for (ctl, x, d) in [(Ctl::Prev, p.x + ARROW / 2.0, -1.0), (Ctl::Next, p.x + p.w - ARROW / 2.0, 1.0)] {
            let y = p.y + p.h / 2.0;
            g.line(&[(x - 2.5 * d, y - 5.0), (x + 2.5 * d, y), (x - 2.5 * d, y + 5.0)], if self.lit(ctl) { TEXT } else { DIM }, 1.0, 1.6);
        }
        let mono = plain(id::MONO, v[id::MONO as usize]) > 0.5;
        g.round(VOICES.x, VOICES.y, VOICES.w, VOICES.h, 6.0, WELL, 1.0);
        for (half, name) in [(false, "Poly"), (true, "Mono")] {
            let x = VOICES.x + if half { VOICES.w / 2.0 } else { 0.0 };
            if half == mono {
                g.round(x + 3.0, VOICES.y + 3.0, VOICES.w / 2.0 - 6.0, VOICES.h - 6.0, 4.0, KNOB, 1.0);
            }
            let color = if half == mono || self.lit(Ctl::Voices(half)) { TEXT } else { DIM };
            self.text.put(g, name, x + VOICES.w / 4.0, VOICES.y + 21.0, 12.0, color, Align::Center);
        }
    }

    fn list(&mut self, g: &mut Canvas, v: &Values) {
        g.round(LIST.x - 1.0, LIST.y - 1.0, LIST.w + 2.0, LIST.h + 2.0, 7.0, TRACK, 1.0);
        g.round(LIST.x, LIST.y, LIST.w, LIST.h, 6.0, WELL, 1.0);
        let now = dsp::preset_of(v);
        for (i, p) in PRESETS.iter().enumerate() {
            let y = LIST.y + 4.0 + ROW * i as f32;
            if self.lit(Ctl::Item(i)) {
                g.round(LIST.x + 4.0, y, LIST.w - 8.0, ROW, 4.0, KNOB, 1.0);
            }
            self.text.put(g, p.name, LIST.x + 16.0, y + 17.0, 12.5, if now == Some(i) { AMBER } else { TEXT }, Align::Left);
        }
    }

    /// Two periods of what the oscillators add up to.
    fn osc(&mut self, g: &mut Canvas, v: &Values) {
        let a = plot(0);
        let wave = plain(id::WAVE, v[id::WAVE as usize]) as u8;
        for i in 0..3u8 {
            let b = wave_button(i);
            if i == wave {
                g.round(b.x + 1.0, b.y, b.w - 2.0, b.h, 6.0, WELL, 0.45);
            }
            let alpha = if i == wave || self.lit(Ctl::Wave(i)) { 1.0 } else { 0.6 };
            let (x, y) = (b.x + 7.0, b.y + 12.0);
            let icon: &[(f32, f32)] = match i {
                0 => &[(0.0, 4.0), (8.0, -4.0), (8.0, 4.0), (16.0, -4.0)],
                1 => &[(0.0, 4.0), (0.0, -4.0), (8.0, -4.0), (8.0, 4.0), (16.0, 4.0), (16.0, -4.0)],
                _ => &[(0.0, 4.0), (4.0, -4.0), (12.0, 4.0), (16.0, -4.0)],
            };
            g.line(&icon.iter().map(|p| (x + p.0, y + p.1)).collect::<Vec<_>>(), LIGHT, alpha, 1.5);
        }
        let p = |id: u32| plain(id, v[id as usize]);
        let (osc2, sub, noise) = (p(id::OSC2), p(id::SUB), p(id::NOISE));
        let ratio = 2f64.powf((p(id::OSC2_PITCH) + p(id::DETUNE) / 100.0) / 12.0);
        let level = 1.0 / (1.0 + osc2 + sub + noise * 0.5);
        let n = (a.w * 1.5) as usize;
        let dt = 2.0 / n as f64;
        let mut rng = 0x2545_f491u32;
        let curve: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let t = i as f64 * dt;
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let y = dsp::osc(wave, (t + 0.25).fract(), dt)
                    + dsp::osc(wave, (t * ratio + 0.25).fract(), (dt * ratio).min(0.4)) * osc2
                    + (t * 0.5 * std::f64::consts::TAU).sin() * sub
                    + f64::from(rng as i32) / f64::from(i32::MAX) * noise * 0.5;
                (a.x + a.w * i as f32 / n as f32, a.y + a.h * (0.5 - 0.46 * (y * level) as f32))
            })
            .collect();
        g.line(&[(a.x, a.y + a.h / 2.0), (a.x + a.w, a.y + a.h / 2.0)], LIGHT, 0.14, 1.0);
        g.curve(&curve, a.y + a.h / 2.0, a);
    }

    fn filter(&mut self, g: &mut Canvas, v: &Values) {
        let a = plot(1);
        for f in [100.0, 1000.0, 10_000.0f64] {
            let x = a.x + a.w * ((f / F_LO).ln() / (F_HI / F_LO).ln()) as f32;
            g.line(&[(x, a.y), (x, a.y + a.h)], LIGHT, 0.14, 1.0);
        }
        let p = |id: u32| plain(id, v[id as usize]);
        let line = |cutoff: f64| -> Vec<(f32, f32)> {
            let mut out = vec![];
            for i in 0..=220 {
                let t = f64::from(i) / 220.0;
                let db = response(F_LO * (F_HI / F_LO).powf(t), cutoff, p(id::RESONANCE));
                out.push((a.x + a.w * t as f32, a.y + a.h * ((DB_TOP - db.clamp(DB_LOW, DB_TOP)) / (DB_TOP - DB_LOW)) as f32));
                // the curve ends where it leaves the picture
                if db < DB_LOW {
                    break;
                }
            }
            out
        };
        g.line(&[(a.x, a.y + a.h), (a.x + a.w, a.y + a.h)], LIGHT, 0.14, 1.0);
        // where the filter's envelope starts from
        let env = p(id::FILTER_ENV);
        if env.abs() > 0.01 {
            g.line(&line((p(id::CUTOFF) * 2f64.powf(env * dsp::ENV_OCT)).clamp(F_LO, 21_600.0)), LIGHT, 0.4, 1.2);
        }
        g.curve(&line(p(id::CUTOFF)), a.y + a.h, a);
        let at = filter_point(v);
        g.dot(at, self.lit(Ctl::Filter));
    }

    fn envelope(&mut self, g: &mut Canvas, v: &Values) {
        let a = plot(2);
        let bottom = a.y + a.h;
        let [p1, p2, p3, p4] = env_points(v);
        let mut c = vec![(a.x, bottom), p1];
        // the falling parts bend as they sound
        let fall = |c: &mut Vec<(f32, f32)>, from: (f32, f32), to: (f32, f32)| {
            for i in 1..=24 {
                let t = i as f32 / 24.0;
                let k = ((-4.0 * t).exp() - (-4f32).exp()) / (1.0 - (-4f32).exp());
                c.push((from.0 + (to.0 - from.0) * t, to.1 + (from.1 - to.1) * k));
            }
        };
        fall(&mut c, p1, p2);
        c.push(p3);
        fall(&mut c, p3, p4);
        g.line(&[(a.x, bottom), (a.x + a.w, bottom)], LIGHT, 0.14, 1.0);
        g.curve(&c, bottom, a);
        for (i, p) in [(0, p1), (1, p2), (2, p4)] {
            g.dot(p, self.lit(Ctl::Env(i)));
        }
    }

    fn knob(&mut self, g: &mut Canvas, v: &Values, id: u32, x: f32, y: f32) {
        let (value, lit) = (v[id as usize] as f32, self.lit(Ctl::Knob(id)));
        const FROM: f32 = 135.0;
        const SWEEP: f32 = 270.0;
        g.arc(x, y, KNOB_R, FROM, FROM + SWEEP, TRACK, 3.0);
        // both ways from the middle where the middle is "none"
        let zero = if matches!(id, id::OSC2_PITCH | id::FILTER_ENV) { 0.5 } else { 0.0 };
        let (a, b) = (value.min(zero), value.max(zero));
        if b - a > 0.004 {
            g.arc(x, y, KNOB_R, FROM + SWEEP * a, FROM + SWEEP * b, AMBER, 3.0);
        }
        g.circle(x, y + 1.5, KNOB_R - 5.5, WELL, 0.7);
        g.circle(x, y, KNOB_R - 6.0, KNOB, 1.0);
        g.arc(x, y, KNOB_R - 6.6, 200.0, 340.0, DIM, 0.8);
        let t = (FROM + SWEEP * value).to_radians();
        let (s, c) = t.sin_cos();
        g.line(&[(x + c * 4.0, y + s * 4.0), (x + c * 10.0, y + s * 10.0)], TEXT, 1.0, 2.0);
        self.text.put(g, &dsp::display(id, v[id as usize]), x, y + 34.0, 11.5, if lit { AMBER } else { TEXT }, Align::Center);
        self.text.put(g, label(id), x, y + 49.0, 11.0, DIM, Align::Center);
    }
}

fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], 255)
}

/// Shapes in logical pixels on a scaled pixmap.
pub struct Canvas<'a> {
    pub pix: &'a mut Pixmap,
    pub scale: f32,
}

impl Canvas<'_> {
    fn paint(color: [u8; 3], alpha: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color_rgba8(color[0], color[1], color[2], (alpha.clamp(0.0, 1.0) * 255.0) as u8);
        p.anti_alias = true;
        p
    }

    fn fill(&mut self, path: Option<Path>, paint: &Paint) {
        if let Some(path) = path {
            self.pix.fill_path(&path, paint, FillRule::Winding, Transform::from_scale(self.scale, self.scale), None);
        }
    }

    fn stroke(&mut self, path: Option<Path>, color: [u8; 3], alpha: f32, width: f32) {
        if let Some(path) = path {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.pix.stroke_path(&path, &Self::paint(color, alpha), &stroke, Transform::from_scale(self.scale, self.scale), None);
        }
    }

    #[allow(clippy::too_many_arguments)] // a rectangle and how it looks
    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: [u8; 3], alpha: f32) {
        let k = r * 0.448; // a circle's corner as a cubic
        let mut b = PathBuilder::new();
        b.move_to(x + r, y);
        b.line_to(x + w - r, y);
        b.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
        b.line_to(x + w, y + h - r);
        b.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
        b.line_to(x + r, y + h);
        b.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
        b.line_to(x, y + r);
        b.cubic_to(x, y + k, x + k, y, x + r, y);
        b.close();
        self.fill(b.finish(), &Self::paint(color, alpha));
    }

    fn circle(&mut self, x: f32, y: f32, r: f32, color: [u8; 3], alpha: f32) {
        self.fill(PathBuilder::from_circle(x, y, r), &Self::paint(color, alpha));
    }

    /// Clockwise from `from` to `to` degrees (0 = right).
    #[allow(clippy::too_many_arguments)]
    fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, to: f32, color: [u8; 3], width: f32) {
        let n = ((to - from) / 6.0).ceil().max(1.0) as usize;
        let pts: Vec<_> = (0..=n)
            .map(|i| {
                let (s, c) = (from + (to - from) * i as f32 / n as f32).to_radians().sin_cos();
                (x + c * r, y + s * r)
            })
            .collect();
        self.line(&pts, color, 1.0, width);
    }

    fn line(&mut self, pts: &[(f32, f32)], color: [u8; 3], alpha: f32, width: f32) {
        self.stroke(poly(pts, None), color, alpha, width);
    }

    /// A curve of light with a soft fill down (or up) to `base`.
    fn curve(&mut self, pts: &[(f32, f32)], base: f32, a: Area) {
        let tint = |alpha: f32| Color::from_rgba(1.0, 0.80, 0.42, alpha).unwrap_or(Color::TRANSPARENT);
        let middle = base < a.y + a.h - 1.0;
        let stops = if middle {
            vec![GradientStop::new(0.0, tint(0.2)), GradientStop::new(0.5, tint(0.03)), GradientStop::new(1.0, tint(0.2))]
        } else {
            vec![GradientStop::new(0.0, tint(0.24)), GradientStop::new(1.0, tint(0.02))]
        };
        if let Some(shader) =
            LinearGradient::new(Point::from_xy(0.0, a.y), Point::from_xy(0.0, a.y + a.h), stops, SpreadMode::Pad, Transform::identity())
        {
            let paint = Paint { shader, anti_alias: true, ..Paint::default() };
            self.fill(poly(pts, Some(base)), &paint);
        }
        // light in resin has no hard edge
        self.line(pts, AMBER, 0.20, 7.0);
        self.line(pts, LIGHT, 0.13, 4.0);
        self.line(pts, LIGHT, 1.0, 1.7);
    }

    /// A drop of air in the resin: dark where it bends the light away, a point of it on top.
    fn bubble(&mut self, x: f32, y: f32, r: f32) {
        self.circle(x, y, r + 0.4, WELL, 0.28);
        self.circle(x + r * 0.15, y + r * 0.2, r * 0.75, AMBER, 0.45);
        self.circle(x - r * 0.3, y - r * 0.35, r * 0.32, LIGHT, 0.85);
    }

    /// "amber" in one bent line, its counters round as drops. (`x`, `y`): left end of the baseline.
    fn wordmark(&mut self, x: f32, y: f32) {
        const R: f32 = 5.7;
        const W: f32 = 2.5;
        let c = y - R;
        let mut stem = |x: f32, from: f32, to: f32| self.line(&[(x, from), (x, to)], AMBER, 1.0, W);
        let (a, m, b, e, r) = (x + R, x + 18.0, x + 42.0, x + 64.8, x + 77.2);
        stem(a + R, c - R, y);
        stem(m, c - R, y);
        stem(m + 8.6, c - R + 4.3, y);
        stem(m + 17.2, c - R + 4.3, y);
        stem(b, y - 19.0, y);
        stem(r, c - R, y);
        self.line(&[(e - R, c), (e + R, c)], AMBER, 1.0, W);
        self.arc(a, c, R, 0.0, 360.0, AMBER, W);
        self.arc(m + 4.3, c - R + 4.3, 4.3, 180.0, 360.0, AMBER, W);
        self.arc(m + 12.9, c - R + 4.3, 4.3, 180.0, 360.0, AMBER, W);
        self.arc(b + R, c, R, 0.0, 360.0, AMBER, W);
        self.arc(e, c, R, 45.0, 360.0, AMBER, W);
        self.arc(r + 5.0, c - R + 5.0, 5.0, 180.0, 285.0, AMBER, W);
    }

    /// A handle: what can be dragged is a white dot.
    fn dot(&mut self, (x, y): (f32, f32), lit: bool) {
        let r = if lit { 6.5 } else { 5.0 };
        self.circle(x, y, r + 1.5, WELL, 0.8);
        self.circle(x, y, r, [255; 3], 1.0);
    }

    /// One glyph's coverage at device pixel (`x`, `y`).
    pub fn glyph(&mut self, coverage: &[u8], w: usize, x: i32, y: i32, color: [u8; 3]) {
        let (pw, ph) = (self.pix.width() as i32, self.pix.height() as i32);
        let data = self.pix.data_mut();
        for (i, &c) in coverage.iter().enumerate().filter(|(_, c)| **c > 0) {
            let (px, py) = (x + (i % w) as i32, y + (i / w) as i32);
            if px < 0 || py < 0 || px >= pw || py >= ph {
                continue;
            }
            let at = ((py * pw + px) * 4) as usize;
            // the last one is the pixel's own coverage
            for (k, s) in [color[0], color[1], color[2], 255].into_iter().enumerate() {
                let (d, s, c) = (u32::from(data[at + k]), u32::from(s), u32::from(c));
                data[at + k] = ((s * c + d * (255 - c) + 127) / 255) as u8;
            }
        }
    }
}

/// Puts `front` (premultiplied) over `pix`; most of it is empty or solid.
fn lay(pix: &mut Pixmap, front: &Pixmap) {
    for (to, from) in pix.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(front.data().as_chunks::<4>().0) {
        match from[3] {
            0 => {}
            255 => to.copy_from_slice(from),
            a => {
                let rest = 255 - u32::from(a);
                for k in 0..4 {
                    to[k] = (u32::from(from[k]) + (u32::from(to[k]) * rest + 127) / 255).min(255) as u8;
                }
            }
        }
    }
}

fn poly(pts: &[(f32, f32)], base: Option<f32>) -> Option<Path> {
    let (&(x0, y0), rest) = pts.split_first()?;
    let mut b = PathBuilder::new();
    if let Some(base) = base {
        b.move_to(x0, base);
        b.line_to(x0, y0);
    } else {
        b.move_to(x0, y0);
    }
    for &(x, y) in rest {
        b.line_to(x, y);
    }
    if let Some(base) = base {
        b.line_to(pts.last()?.0, base);
        b.close();
    }
    b.finish()
}
