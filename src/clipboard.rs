//! Copy and paste, on both Wayland and X11.

use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

pub enum Clipboard {
    Wayland(smithay_clipboard::Clipboard),
    X11(arboard::Clipboard),
    None,
}

impl Clipboard {
    /// Do this before you open a window, and call `wait` after it. The result must be dropped
    /// before the event loop ends. `App::exiting` does this.
    pub fn new(events: &ActiveEventLoop) -> Self {
        if let Ok(RawDisplayHandle::Wayland(display)) = events.display_handle().map(|h| h.as_raw()) {
            let clipboard = Clipboard::Wayland(wayland(display.display.as_ptr()));
            clipboard.wait();
            return clipboard;
        }
        arboard::Clipboard::new().map_or(Clipboard::None, Clipboard::X11)
    }

    /// Wait for the Wayland library, which works in its own thread. It has to register before the
    /// window shows and gets the keyboard. If it is late, GNOME does not tell it what was copied,
    /// and pasting does nothing. Its answer to any question means that it has done its work.
    pub fn wait(&self) {
        if let Clipboard::Wayland(c) = self {
            let _ = c.load();
        }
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

/// One of the three places with unsafe code in this project. This one hands the
/// window's own Wayland connection to the clipboard library.
#[allow(unsafe_code)]
fn wayland(display: *mut std::ffi::c_void) -> smithay_clipboard::Clipboard {
    // SAFETY: the pointer comes from winit and stays valid while its event loop
    // runs. The clipboard is dropped in `App::exiting`, before the loop ends.
    unsafe { smithay_clipboard::Clipboard::new(display) }
}
