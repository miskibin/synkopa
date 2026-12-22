//! The editor's page without a window: what it draws and what the mouse does to the parameters.
//! `AMBER_SHOTS=DIR` saves the pictures.

use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use wave_demo_synth::dsp::{id, norm, preset_of, N, PARAMS, PRESETS};
use wave_demo_synth::editor::ui::{Edit, Input, Ui, HEIGHT, WIDTH};

struct Page {
    ui: Ui,
    v: [f64; N],
    now: Instant,
}

impl Page {
    fn new() -> Self {
        Self { ui: Ui::new(), v: PRESETS[0].values(), now: Instant::now() }
    }

    fn send(&mut self, input: Input) -> Vec<Edit> {
        let edits = self.ui.input(input, &self.v, self.now);
        for e in &edits {
            if let Edit::Set(id, v) = *e {
                self.v[id as usize] = v;
            }
        }
        edits
    }

    /// Presses at `from`, moves to `to`, lets go; returns every edit.
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) -> Vec<Edit> {
        self.now += Duration::from_secs(1);
        let mut out = self.send(Input::Move { x: from.0, y: from.1, fine: false });
        out.extend(self.send(Input::Down));
        out.extend(self.send(Input::Move { x: to.0, y: to.1, fine: false }));
        out.extend(self.send(Input::Up));
        out
    }

    fn click(&mut self, at: (f32, f32)) -> Vec<Edit> {
        self.drag(at, at)
    }

    fn shot(&mut self, name: &str, scale: f32) -> Pixmap {
        let mut pix = Pixmap::new((WIDTH * scale) as u32, (HEIGHT * scale) as u32).unwrap();
        self.ui.draw(&mut pix, scale, &self.v);
        if let Some(dir) = std::env::var_os("AMBER_SHOTS") {
            pix.save_png(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
        }
        pix
    }
}

/// The centre of the first knob under each picture.
const OSC2: (f32, f32) = (58.0, 246.0);
const CUTOFF: (f32, f32) = (303.0, 246.0);
const PRESET_NAME: (f32, f32) = (380.0, 29.0);

#[test]
fn a_knob_drag_is_one_begin_and_one_end_and_a_double_click_resets_it() {
    let mut p = Page::new();
    let before = p.v[id::OSC2 as usize];
    let edits = p.drag(OSC2, (OSC2.0, OSC2.1 - 30.0));
    assert_eq!(edits.first(), Some(&Edit::Begin(id::OSC2)));
    assert_eq!(edits.last(), Some(&Edit::End(id::OSC2)));
    assert_eq!(edits.iter().filter(|e| matches!(e, Edit::Set(..))).count(), 1);
    assert!((p.v[id::OSC2 as usize] - before - 30.0 / 180.0).abs() < 1e-6, "up is more");
    p.click(OSC2);
    p.send(Input::Down);
    p.send(Input::Up);
    assert_eq!(p.v[id::OSC2 as usize], PARAMS[id::OSC2 as usize].def);
}

#[test]
fn the_wheel_turns_what_is_under_the_pointer() {
    let mut p = Page::new();
    p.send(Input::Move { x: CUTOFF.0, y: CUTOFF.1, fine: false });
    let before = p.v;
    let edits = p.send(Input::Wheel { lines: 1.0, fine: false });
    assert!(matches!(edits[..], [Edit::Begin(id::CUTOFF), Edit::Set(id::CUTOFF, _), Edit::End(id::CUTOFF)]));
    assert!(p.v[id::CUTOFF as usize] > before[id::CUTOFF as usize]);
    p.send(Input::Move { x: 5.0, y: 400.0, fine: false });
    assert!(p.send(Input::Wheel { lines: 1.0, fine: false }).is_empty());
}

#[test]
fn the_filter_curve_is_dragged_across_and_up() {
    let mut p = Page::new();
    let (c, r) = (p.v[id::CUTOFF as usize], p.v[id::RESONANCE as usize]);
    p.drag((380.0, 150.0), (420.0, 130.0));
    assert!(p.v[id::CUTOFF as usize] > c && p.v[id::RESONANCE as usize] > r);
}

#[test]
fn the_list_loads_a_whole_sound_and_the_arrows_step_through_them() {
    let mut p = Page::new();
    p.v[id::MOD_WHEEL as usize] = 0.3;
    assert!(p.click(PRESET_NAME).is_empty(), "the name only opens the list");
    let edits = p.click((380.0, 53.0 + 25.0 * 6.5)); // the seventh row
    assert_eq!(preset_of(&p.v), Some(6), "{}", PRESETS[6].name);
    assert_eq!(p.v[id::MOD_WHEEL as usize], 0.3, "the wheel is the player's");
    assert!(edits.iter().all(|e| !matches!(e, Edit::Set(id::MOD_WHEEL | id::BEND | id::PEDAL, _))));
    // the list is closed again: the same place is a picture now
    p.click((480.0, 29.0));
    assert_eq!(preset_of(&p.v), Some(7));
    p.click((280.0, 29.0));
    p.click((280.0, 29.0));
    assert_eq!(preset_of(&p.v), Some(5));
}

#[test]
fn the_window_closing_in_the_middle_of_a_drag_lets_go_of_the_knob() {
    let mut p = Page::new();
    p.send(Input::Move { x: OSC2.0, y: OSC2.1, fine: false });
    p.send(Input::Down);
    assert_eq!(p.ui.release(), vec![Edit::End(id::OSC2)]);
    assert!(p.ui.release().is_empty());
}

#[test]
fn it_draws_at_every_scale_and_shows_the_values() {
    let mut p = Page::new();
    let first = p.shot("keys", 2.0);
    p.v[id::CUTOFF as usize] = norm(id::CUTOFF, 5000.0);
    assert_ne!(first.data(), p.shot("edited", 2.0).data(), "a changed value is seen");
    for scale in [1.0, 1.25, 3.0] {
        p.shot("scaled", scale);
    }
    for (i, name) in [(3, "pluck"), (5, "bells"), (7, "acid"), (11, "wind")] {
        p.v = PRESETS[i].values();
        p.shot(name, 2.0);
    }
    p.v = PRESETS[0].values();
    (0..9).for_each(|_| _ = p.ui.heat(0.35));
    p.shot("playing", 2.0);
    p.click(PRESET_NAME);
    p.send(Input::Move { x: 380.0, y: 180.0, fine: false });
    p.shot("list", 2.0);
    // values from anywhere a host may put them
    for v in [0.0, 1.0] {
        p.v = [v; N];
        p.shot("corner", 1.0);
    }
}

/// Every note redraws the page up to 30 times a second on the host's UI thread.
#[test]
fn a_redraw_is_quick() {
    let mut p = Page::new();
    let t = Instant::now();
    p.shot("first", 2.0);
    let first = t.elapsed();
    let t = Instant::now();
    for i in 0..20 {
        p.ui.heat(i as f32 / 20.0);
        let mut pix = Pixmap::new((WIDTH * 2.0) as u32, (HEIGHT * 2.0) as u32).unwrap();
        p.ui.draw(&mut pix, 2.0, &p.v);
    }
    let each = t.elapsed() / 20;
    println!("first {first:?}, then {each:?} at 2x");
    assert!(each < Duration::from_millis(100), "{each:?}");
}
