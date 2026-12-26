//! Copy and paste, on both Wayland and X11.

use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

pub enum Clipboard {
    Wayland(smithay_clipboard::Clipboard),
    X11(arboard::Clipboard),
    None,
}

impl Clipboard {
    /// The result must be dropped before the event loop ends. `App::exiting` does this.
    pub fn new(window: &Window) -> Self {
        if let Ok(RawDisplayHandle::Wayland(display)) = window.display_handle().map(|h| h.as_raw()) {
            return Clipboard::Wayland(wayland(display.display.as_ptr()));
        }
        arboard::Clipboard::new().map_or(Clipboard::None, Clipboard::X11)
    }

    pub fn get(&mut self) -> Option<String> {
        match self {
            Clipboard::Wayland(c) => c.load().ok(),
            Clipboard::X11(c) => c.get_text().ok(),
            Clipboard::None => None,
        }
    }

    pub fn set(&mut self, text: String) {
        match self {
            Clipboard::Wayland(c) => c.store(text),
            Clipboard::X11(c) => _ = c.set_text(text),
            Clipboard::None => {}
        }
    }
}

/// One of the two places with unsafe code in this project. This one hands the
/// window's own Wayland connection to the clipboard library.
#[allow(unsafe_code)]
fn wayland(display: *mut std::ffi::c_void) -> smithay_clipboard::Clipboard {
    // SAFETY: the pointer comes from winit and stays valid while its event loop
    // runs. The clipboard is dropped in `App::exiting`, before the loop ends.
    unsafe { smithay_clipboard::Clipboard::new(display) }
}
