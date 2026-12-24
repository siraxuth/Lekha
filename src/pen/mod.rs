//! Stylus input, independent of tablet brand.
//!
//! Every backend talks to the operating system's own pen API, so any tablet the
//! OS driver supports works: VEIKK, Wacom, Huion, XP-Pen, Gaomon, Surface Pen...
//!
//! * Wayland: `zwp_tablet_manager_v2`, bound on the window's own connection
//! * X11:     XInput2 valuators
//! * Windows: `WM_POINTER`, already delivered by winit as touch with force
//! * macOS:   `NSEvent` pressure

use std::sync::{Arc, Mutex};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

/// One stylus report. `pos` is in logical window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenSample {
    pub pos: [f32; 2],
    pub pressure: f32,
    pub tilt: [f32; 2],
    pub down: bool,
    pub eraser: bool,
    /// Bit 0: lower barrel button, bit 1: upper barrel button.
    pub buttons: u8,
    pub time_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PenEvent {
    Sample(PenSample),
    /// The pen left the tablet's range or the window.
    Leave,
}

#[derive(Default)]
pub struct Shared {
    pub events: Vec<PenEvent>,
    /// Pressure for backends whose position arrives through the normal pointer.
    pub ambient_pressure: Option<f32>,
    pub ambient_eraser: bool,
    pub devices: Vec<String>,
    pub backend: &'static str,
}

#[derive(Clone)]
pub struct PenHub {
    shared: Arc<Mutex<Shared>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl PenHub {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::default(),
            wake: Arc::new(wake),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        f(&mut self.shared.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn push(&self, ev: PenEvent) {
        self.with(|s| s.events.push(ev));
        (self.wake)();
    }

    pub fn drain(&self) -> Vec<PenEvent> {
        self.with(|s| std::mem::take(&mut s.events))
    }

    /// Start the backend that matches the window's display server.
    pub fn attach(
        &self,
        display: Option<raw_window_handle::RawDisplayHandle>,
        window: Option<raw_window_handle::RawWindowHandle>,
    ) {
        self.with(|s| s.backend = "mouse");
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{RawDisplayHandle as D, RawWindowHandle as W};
            match (display, window) {
                (Some(D::Wayland(d)), _) => wayland::spawn(self.clone(), d.display.as_ptr().cast()),
                (_, Some(W::Xlib(w))) => x11::spawn(self.clone(), w.window as u32),
                (_, Some(W::Xcb(w))) => x11::spawn(self.clone(), w.window.get()),
                _ => log::warn!("no pen backend for this display server"),
            }
        }
        #[cfg(target_os = "windows")]
        {
            let _ = (display, window);
            self.with(|s| s.backend = "Windows Ink (WM_POINTER)");
        }
        #[cfg(target_os = "macos")]
        {
            let _ = (display, window);
            macos::install(self.clone());
        }
    }
}
