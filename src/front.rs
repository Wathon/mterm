//! Lets a browser come to the front when you open a link. A Wayland desktop allows that only to a
//! program with a token, and it gives tokens only to the window that has the keyboard.

use std::ffi::c_void;

use wayland_client::backend::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{self, XdgActivationTokenV1};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

/// Ask for a token for a program that you start now. X11 has no such thing.
pub fn token(window: &Window) -> Option<String> {
    let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else { return None };
    let connection = connect(display.display.as_ptr());
    let (globals, mut queue) = registry_queue_init(&connection).ok()?;
    let mut asking = Asking { activation: globals.bind(&queue.handle(), 1..=1, ()).ok()?, token: None };
    let seat: WlSeat = globals.bind(&queue.handle(), 5..=5, ()).ok()?;
    // Each answer leads to the next question: is there a keyboard, since when do we have it, and
    // may we have a token?
    for _ in 0..3 {
        queue.roundtrip(&mut asking).ok()?;
    }
    seat.release();
    asking.activation.destroy();
    globals.destroy();
    asking.token
}

/// One of the three places with unsafe code in this project. It lets us use the window's own
/// connection to the desktop.
#[allow(unsafe_code)]
fn connect(display: *mut c_void) -> Connection {
    // SAFETY: the pointer comes from winit and stays valid while its event loop runs. Only `token`
    // uses this, and it is done with it before it returns to that loop.
    Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) })
}

struct Asking {
    activation: XdgActivationV1,
    token: Option<String>,
}

impl Dispatch<WlSeat, ()> for Asking {
    fn event(_: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event
            && has.contains(Capability::Keyboard)
        {
            seat.get_keyboard(queue, seat.clone());
        }
    }
}

impl Dispatch<WlKeyboard, WlSeat> for Asking {
    fn event(asking: &mut Self, keyboard: &WlKeyboard, event: wl_keyboard::Event, seat: &WlSeat, _: &Connection, queue: &QueueHandle<Self>) {
        // The desktop tells every new listener which window has the keyboard, and the number of the
        // event that gave it. With this number it accepts the next request.
        if let wl_keyboard::Event::Enter { serial, surface, .. } = event {
            let token = asking.activation.get_activation_token(queue, ());
            token.set_serial(serial, seat);
            token.set_surface(&surface);
            token.commit();
            keyboard.release();
        }
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for Asking {
    fn event(asking: &mut Self, request: &XdgActivationTokenV1, event: xdg_activation_token_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            asking.token = Some(token);
            request.destroy();
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Asking {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(Asking: XdgActivationV1);
