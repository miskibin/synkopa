//! The native child window: `baseview` opens it and brings the mouse, `softbuffer` shows the
//! pixels. It is painted only when something changed.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Instant;

use baseview::dpi::{LogicalSize, PhysicalSize, Size};
use baseview::{
    Event, EventStatus, HandlerError, MouseButton, MouseCursor, MouseEvent, ScrollDelta, WindowContext, WindowHandler, WindowSettings,
    WindowSize,
};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use tiny_skia::Pixmap;

use super::ui::{Edit, Input, Ui, HEIGHT, WIDTH};
use super::Link;

/// The window the host gave us.
struct Parent(RawWindowHandle);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the host keeps its window alive until `removed`, which closes ours first.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

fn parent(handle: *mut c_void) -> Option<Parent> {
    #[cfg(windows)]
    let raw = RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(std::num::NonZeroIsize::new(handle as isize)?));
    #[cfg(target_os = "macos")]
    let raw = RawWindowHandle::AppKit(raw_window_handle::AppKitWindowHandle::new(std::ptr::NonNull::new(handle)?));
    #[cfg(not(any(windows, target_os = "macos")))]
    let raw = RawWindowHandle::Xcb(raw_window_handle::XcbWindowHandle::new(NonZeroU32::new(handle as usize as u32)?));
    Some(Parent(raw))
}

/// The page's size: in points on macOS (it is scaled there), in pixels elsewhere.
fn size(scale: f32) -> Size {
    if cfg!(target_os = "macos") {
        LogicalSize::new(f64::from(WIDTH), f64::from(HEIGHT)).into()
    } else {
        PhysicalSize::new((WIDTH * scale).round() as u32, (HEIGHT * scale).round() as u32).into()
    }
}

pub struct Window(baseview::Window);

impl Window {
    /// Opens the page inside `handle`. `direct`: this window's thread is the host's UI thread, so
    /// edits go to the host as they happen.
    pub fn open(handle: *mut c_void, link: Arc<Link>, scale: f32, direct: bool) -> Option<Self> {
        let settings = WindowSettings::new()
            .with_title("Synkopa Amber")
            .with_size(size(scale))
            .with_parent(&parent(handle)?)
            .with_resizable(false)
            .with_fallback_scale_factor(f64::from(scale));
        let window = baseview::Window::create(settings, move |ctx| Page::new(ctx, link, direct)).ok()?;
        window.show().ok()?;
        Some(Self(window))
    }

    pub fn rescale(&self, scale: f32) {
        let _ = self.0.suggest_fallback_scale_factor(f64::from(scale));
        let _ = self.0.resize(size(scale));
    }
}

type Surface = softbuffer::Surface<WindowContext, WindowContext>;

struct Page {
    ctx: WindowContext,
    link: Arc<Link>,
    direct: bool,
    ui: RefCell<Ui>,
    surface: RefCell<Surface>,
    pixels: RefCell<Option<Pixmap>>,
    /// The parameter version last painted, and whether the page itself changed since.
    seen: Cell<u32>,
    dirty: Cell<bool>,
    fine: Cell<bool>,
}

impl Page {
    fn new(ctx: WindowContext, link: Arc<Link>, direct: bool) -> Result<Self, HandlerError> {
        let screen = softbuffer::Context::new(ctx.clone()).map_err(|e| HandlerError::from_boxed(e.to_string().into()))?;
        let surface = Surface::new(&screen, ctx.clone()).map_err(|e| HandlerError::from_boxed(e.to_string().into()))?;
        ctx.request_redraw();
        // the host moves parameters too (automation, undo), and notes light the stone: looked at 30 times a second
        ctx.create_timer(std::time::Duration::from_millis(33))?;
        Ok(Self {
            ctx,
            link,
            direct,
            ui: RefCell::new(Ui::new()),
            surface: RefCell::new(surface),
            pixels: RefCell::new(None),
            seen: Cell::new(0),
            dirty: Cell::new(true),
            fine: Cell::new(false),
        })
    }

    fn pass(&self, edits: Vec<Edit>) {
        if !edits.is_empty() {
            self.link.edit(edits);
            if self.direct {
                self.link.flush();
            }
        }
    }

    fn input(&self, input: Input) {
        let edits = self.ui.borrow_mut().input(input, &self.link.all(), Instant::now());
        self.pass(edits);
        let _ = self.ctx.set_mouse_cursor(if self.ui.borrow().pointing() { MouseCursor::Hand } else { MouseCursor::Default });
        self.dirty.set(true);
        self.ctx.request_redraw();
    }

    fn paint(&self) -> Result<(), Box<dyn std::error::Error>> {
        let size = self.ctx.size().physical;
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        let mut pixels = self.pixels.borrow_mut();
        let fits = pixels.as_ref().is_some_and(|p| (p.width(), p.height()) == (size.width, size.height));
        let version = self.link.version();
        if !fits {
            *pixels = Pixmap::new(size.width, size.height);
        }
        let Some(pix) = pixels.as_mut() else { return Ok(()) };
        if !fits || self.dirty.replace(false) || self.seen.replace(version) != version {
            self.ui.borrow_mut().draw(pix, size.width as f32 / WIDTH, &self.link.all());
            self.seen.set(version);
            self.dirty.set(false);
        }
        let mut surface = self.surface.borrow_mut();
        surface.resize(w, h)?;
        let mut buffer = surface.buffer_mut()?;
        for (out, p) in buffer.iter_mut().zip(pix.pixels()) {
            *out = u32::from(p.red()) << 16 | u32::from(p.green()) << 8 | u32::from(p.blue());
        }
        buffer.present()?;
        Ok(())
    }
}

impl WindowHandler for Page {
    fn draw(&self) -> Result<(), HandlerError> {
        self.paint().map_err(|e| HandlerError::from_boxed(e.to_string().into()))
    }

    fn resized(&self, _new_size: WindowSize) -> Result<(), HandlerError> {
        self.dirty.set(true);
        self.ctx.request_redraw();
        Ok(())
    }

    fn on_timer(&self, _timer: &baseview::TimerHandle) {
        let lit = self.ui.borrow_mut().heat(self.link.peak());
        if lit {
            self.dirty.set(true);
        }
        if lit || self.seen.get() != self.link.version() {
            self.ctx.request_redraw();
        }
    }

    fn on_event(&self, event: Event) -> EventStatus {
        let scale = f64::from(WIDTH) / f64::from(self.ctx.size().physical.width.max(1));
        let shift = |m: keyboard_types::Modifiers| m.contains(keyboard_types::Modifiers::SHIFT);
        match event {
            Event::Mouse(MouseEvent::CursorMoved { position, modifiers }) => {
                self.fine.set(shift(modifiers));
                self.input(Input::Move { x: (position.x * scale) as f32, y: (position.y * scale) as f32, fine: self.fine.get() });
            }
            Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. }) => self.input(Input::Down),
            Event::Mouse(MouseEvent::ButtonReleased { button: MouseButton::Left, .. }) => self.input(Input::Up),
            Event::Mouse(MouseEvent::WheelScrolled { delta, modifiers }) => {
                let lines = match delta {
                    ScrollDelta::Lines { y, .. } => y,
                    ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                if lines != 0.0 {
                    self.input(Input::Wheel { lines, fine: shift(modifiers) });
                }
            }
            Event::Mouse(MouseEvent::CursorLeft) => self.input(Input::Leave),
            // keys stay with the host: the computer keyboard plays notes there
            _ => return EventStatus::Ignored,
        }
        EventStatus::Captured
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let edits = self.ui.borrow_mut().release();
        self.pass(edits);
    }
}
