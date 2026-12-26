//! A terminal that draws Burmese properly and keeps columns lined up.
#![deny(unsafe_code)] // one exception, in clipboard.rs

mod burmese;
mod clipboard;
mod keys;
mod pane;
mod screen;
mod settings;
mod shell;
mod tabs;
mod text;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event;
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{ClipboardType, TermMode};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::platform::x11::ActiveEventLoopExtX11;
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

use crate::clipboard::Clipboard;
use crate::keys::{Action, Press, Shortcut};
use crate::pane::Pane;
use crate::screen::Canvas;
use crate::shell::{Listener, Size};
use crate::tabs::{Area, Direction, Id, Tabs};
use crate::text::{Metrics, Text};

/// Redraw at most this often, however fast a program prints.
const FRAME_TIME: Duration = Duration::from_millis(8);
/// How long the warning about closing stays, and how long you have to close again.
const CLOSE_AGAIN: Duration = Duration::from_secs(5);

struct Open {
    window: Rc<Window>,
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    /// The window in pixels.
    size: PhysicalSize<u32>,
    metrics: Metrics,
    text_size: f32,
    tabs: Tabs,
    /// The panes of all tabs.
    panes: BTreeMap<Id, Pane>,
    /// How many panes there have been. A number is never used again, because a closed shell can
    /// still send a last event.
    opened: Id,
}

/// What a mouse button took hold of, if it was not the text in a pane.
enum Grip {
    Tab,
    /// A line between panes, by its number.
    Line(usize),
}

struct App {
    /// How the shells reach us.
    proxy: EventLoopProxy<(Id, Event)>,
    text: Text,
    open: Option<Open>,
    clipboard: Clipboard,
    mods: ModifiersState,
    /// Keys that were already down when the window got the keyboard. X11 can report them as new,
    /// and then one long Ctrl+Shift+W would close window after window.
    held_before: Vec<PhysicalKey>,
    /// Whether any key has moved since the window got the keyboard.
    heard_keys: bool,
    mouse: PhysicalPosition<f64>,
    pointer: CursorIcon,
    grip: Option<Grip>,
    selecting: bool,
    /// The mouse button being held: 0, 1 or 2 for left, middle or right.
    held: Option<u8>,
    clicks: (u8, Option<Instant>, Point),
    wheel: f64,
    composing: String,
    focused: bool,
    /// The pane whose program was last told that it has the keyboard.
    told: Option<Id>,
    /// A short message for the user, and when to take it away.
    note: Option<(String, Instant)>,
    /// When the user was last warned that closing these panes would stop a program.
    warned: Option<(Vec<Id>, Instant)>,
    dirty: bool,
    drawn: Instant,
}

fn main() {
    let events = EventLoop::with_user_event().build().unwrap_or_else(|e| fail(&format!("Could not open a window: {e}")));
    let text = Text::new().unwrap_or_else(|e| fail(&e));
    let mut app = App {
        proxy: events.create_proxy(),
        text,
        open: None,
        clipboard: Clipboard::None,
        mods: ModifiersState::empty(),
        held_before: Vec::new(),
        heard_keys: false,
        mouse: PhysicalPosition::default(),
        pointer: CursorIcon::Default,
        grip: None,
        selecting: false,
        held: None,
        clicks: (0, None, Point::default()),
        wheel: 0.0,
        composing: String::new(),
        focused: false,
        told: None,
        note: None,
        warned: None,
        dirty: true,
        drawn: Instant::now(),
    };
    if let Err(e) = events.run_app(&mut app) {
        fail(&e.to_string());
    }
}

fn fail(message: &str) -> ! {
    eprintln!("mterm: {message}");
    std::process::exit(1);
}

impl Open {
    fn padding(&self) -> f32 {
        (settings::PADDING as f32 * self.window.scale_factor() as f32).round()
    }

    fn font_size(&self) -> f32 {
        self.text_size * self.window.scale_factor() as f32
    }

    /// Where the names of the tabs go, and the room below them for panes. One tab needs no name.
    fn areas(&self) -> (Area, Area) {
        let PhysicalSize { width, height } = self.size;
        let names = if self.tabs.count() > 1 { self.metrics.cell_height + self.padding() as u32 } else { 0 };
        let names = names.min(height);
        (Area { x: 0, y: 0, width, height: names }, Area { x: 0, y: names, width, height: height - names })
    }

    fn room(&self) -> Area {
        self.areas().1
    }

    /// How many letters fit in an area.
    fn grid(&self, area: Area) -> Size {
        let pad = self.padding() as u32 * 2;
        Size {
            columns: (area.width.saturating_sub(pad) / self.metrics.cell_width).clamp(2, 1000) as usize,
            rows: (area.height.saturating_sub(pad) / self.metrics.cell_height).clamp(1, 1000) as usize,
        }
    }

    /// Tell every shell how much room it has now.
    fn fit(&mut self, new_metrics: bool) {
        self.size = self.window.inner_size();
        for (id, area) in self.tabs.all_places(self.room()) {
            let size = self.grid(area);
            if let Some(pane) = self.panes.get_mut(&id).filter(|pane| new_metrics || pane.size != size) {
                pane.resize(size, &self.metrics);
            }
        }
    }

    fn active(&self) -> &Pane {
        &self.panes[&self.tabs.active()]
    }
}

impl App {
    fn paste(&mut self) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        if let Some(text) = self.clipboard.get() {
            pane.engine.lock().scroll_display(Scroll::Bottom);
            pane.send(keys::clean_paste(&text, pane.mode().contains(TermMode::BRACKETED_PASTE)));
        }
    }

    fn copy(&mut self) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        let text = pane.engine.lock().selection_to_string();
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            self.clipboard.set(text);
        }
    }

    /// Show a short message in the corner of the window.
    fn show_note(&mut self, note: String, time: Duration) {
        self.note = Some((note, Instant::now() + time));
        self.dirty = true;
    }

    /// Bring everything in line after a change to the window, its tabs or its panes.
    fn arrange(&mut self) {
        let Some(open) = &mut self.open else { return };
        open.fit(false);
        open.window.set_title(open.active().title.as_deref().unwrap_or("mterm"));
        let now = self.focused.then_some(open.tabs.active());
        if now != self.told {
            for (id, code) in [(self.told, "\x1b[O"), (now, "\x1b[I")] {
                if let Some(pane) = id.and_then(|id| open.panes.get(&id)).filter(|pane| pane.mode().contains(TermMode::FOCUS_IN_OUT)) {
                    pane.send(code.as_bytes());
                }
            }
            self.told = now;
        }
        self.dirty = true;
    }

    /// Start a shell in a tab of its own, or in one half of the active pane.
    fn open_pane(&mut self, split: Option<bool>) {
        let Some(open) = &mut self.open else { return };
        let folder = shell::folder(open.active().shell_id);
        let id = open.opened;
        open.opened += 1;
        match split {
            Some(side_by_side) => open.tabs.split(id, side_by_side),
            None => open.tabs.add(id),
        }
        let area = open.tabs.places(open.room()).into_iter().find(|place| place.0 == id).map_or(open.room(), |place| place.1);
        let size = open.grid(area);
        let started = if size.columns < 10 || size.rows < 2 {
            Err("There is no room for another pane.".to_owned())
        } else {
            let listener = Listener { pane: id, to: self.proxy.clone() };
            Pane::start(listener, size, &open.metrics, folder).map_err(|e| format!("Could not start your shell: {e}"))
        };
        match started {
            Ok(pane) => _ = open.panes.insert(id, pane),
            Err(note) => {
                open.tabs.remove(id);
                self.show_note(note, Duration::from_secs(5));
            }
        }
        self.arrange();
    }

    /// Close panes. If that would stop a program, warn first and wait for a second try.
    fn close(&mut self, ids: Vec<Id>, events: &ActiveEventLoop) {
        let Some(open) = &self.open else { return };
        let running: Vec<String> = ids.iter().filter_map(|id| shell::running(open.panes.get(id)?.shell_id)).collect();
        let warned = self.warned.as_ref().is_some_and(|(before, at)| *before == ids && at.elapsed() <= CLOSE_AGAIN);
        let warning = match &running[..] {
            [name] if !warned => format!("{name} is still running. Close again to stop it."),
            [_, _, ..] if !warned => format!("{} programs are still running. Close again to stop them.", running.len()),
            _ => return self.remove(&ids, events),
        };
        self.warned = Some((ids, Instant::now()));
        self.show_note(warning, CLOSE_AGAIN);
    }

    fn close_window(&mut self, events: &ActiveEventLoop) {
        if let Some(open) = &self.open {
            self.close(open.panes.keys().copied().collect(), events);
        }
    }

    /// Take panes away. The window closes with the last one.
    fn remove(&mut self, ids: &[Id], events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        if open.panes.keys().all(|id| ids.contains(id)) {
            return events.exit();
        }
        for id in ids {
            open.tabs.remove(*id);
            if let Some(pane) = open.panes.remove(id) {
                pane.stop();
            }
        }
        self.arrange();
    }

    fn type_text(&mut self, bytes: Vec<u8>) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        {
            let mut term = pane.engine.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        pane.send(bytes);
        self.dirty = true;
    }

    /// Change the size of the text. The window stays as it is, so the columns change.
    fn set_text_size(&mut self, size: f32) {
        let Some(open) = &mut self.open else { return };
        open.text_size = size.clamp(6.0, 72.0);
        open.metrics = self.text.metrics(open.font_size());
        open.fit(true);
        self.dirty = true;
    }

    fn run(&mut self, shortcut: Shortcut, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        let text_size = open.text_size;
        match shortcut {
            Shortcut::Copy => self.copy(),
            Shortcut::Paste => self.paste(),
            Shortcut::SelectAll => shell::select_all(&mut open.active().engine.lock()),
            Shortcut::Clear => shell::clear(&mut open.active().engine.lock()),
            Shortcut::NewWindow => {
                if let Ok(program) = std::env::current_exe() {
                    let mut window = std::process::Command::new(program);
                    if let Some(folder) = shell::folder(open.active().shell_id) {
                        window.current_dir(folder);
                    }
                    let _ = window.spawn();
                }
            }
            Shortcut::NewTab => self.open_pane(None),
            Shortcut::Split { side_by_side } => self.open_pane(Some(side_by_side)),
            Shortcut::ClosePane => {
                let pane = open.tabs.active();
                self.close(vec![pane], events);
            }
            Shortcut::CloseTab => {
                let panes = open.tabs.panes_in(open.tabs.shown());
                self.close(panes, events);
            }
            Shortcut::CloseWindow => self.close_window(events),
            Shortcut::NextTab { forwards } => open.tabs.next_tab(forwards),
            Shortcut::Tab(number) => open.tabs.show(number),
            Shortcut::NextPane { forwards } => open.tabs.next_pane(forwards),
            Shortcut::Pane(side) => open.tabs.go(side, open.room()),
            Shortcut::MoveLine(side) => {
                let across = matches!(side, Direction::Left | Direction::Right);
                let step = if across { open.metrics.cell_width } else { open.metrics.cell_height };
                open.tabs.push_line(side, open.room(), step);
            }
            Shortcut::CoverPanes => open.tabs.cover(),
            Shortcut::FullScreen => {
                let full = open.window.fullscreen().is_some();
                open.window.set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
            }
            Shortcut::BiggerText => self.set_text_size(text_size + 1.0),
            Shortcut::SmallerText => self.set_text_size(text_size - 1.0),
            Shortcut::NormalText => self.set_text_size(settings::FONT_SIZE),
            Shortcut::Scroll(by) => open.active().engine.lock().scroll_display(by),
        }
        self.arrange();
    }

    fn key(&mut self, event: &KeyEvent, events: &ActiveEventLoop) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        if !self.composing.is_empty() {
            return;
        }
        let action = match event.state {
            ElementState::Released => Action::Release,
            ElementState::Pressed if event.repeat || self.held_before.contains(&event.physical_key) => Action::Repeat,
            ElementState::Pressed => Action::Press,
        };
        let press = Press {
            key: &event.logical_key,
            unshifted: event.key_without_modifiers(),
            physical: event.physical_key,
            text: event.text.as_deref(),
            mods: self.mods,
            action,
        };
        let (mode, selected) = {
            let term = pane.engine.lock();
            (*term.mode(), term.selection.as_ref().is_some_and(|s| !s.is_empty()))
        };
        if let Some(shortcut) = keys::shortcut(&press, mode, selected) {
            if action == Action::Press || action == Action::Repeat && shortcut.repeats() {
                self.run(shortcut, events);
            }
            return;
        }
        match keys::encode(&press, mode) {
            Some(bytes) if action == Action::Release => pane.send(bytes),
            Some(bytes) => self.type_text(bytes),
            None => {}
        }
    }

    /// Holding Shift, or Alt as in iTerm2, keeps the mouse for mterm while a program uses it.
    fn own_mouse(&self) -> bool {
        self.mods.shift_key() || self.mods.alt_key()
    }

    /// The pane under the mouse, and the cell in it: its place on screen, its place in the
    /// history, and which half.
    fn under_mouse(&self) -> Option<(Id, Point<usize>, Point, Side)> {
        let open = self.open.as_ref()?;
        // While a button is down, the mouse belongs to the pane in which it was pressed.
        let busy = self.selecting || self.held.is_some();
        let under = |&(id, area): &(Id, Area)| if busy { id == open.tabs.active() } else { area.contains(self.mouse.x, self.mouse.y) };
        let (id, area) = open.tabs.places(open.room()).into_iter().find(under)?;
        let pad = f64::from(open.padding());
        let (view, point, side) = open.panes[&id].cell_at(self.mouse.x - f64::from(area.x) - pad, self.mouse.y - f64::from(area.y) - pad, &open.metrics);
        Some((id, view, point, side))
    }

    /// Tell a program such as vim or htop about the mouse.
    fn report_mouse(&self, button: u8, pressed: bool) -> bool {
        let (Some(open), Some((id, view, ..))) = (&self.open, self.under_mouse()) else { return false };
        let mode = open.panes[&id].mode();
        if !mode.intersects(TermMode::MOUSE_MODE) || !mode.contains(TermMode::SGR_MOUSE) || self.own_mouse() {
            return false;
        }
        open.panes[&id].send(keys::mouse(button, pressed, self.mods, view.column.0, view.line));
        true
    }

    /// Use a button on what is not text: the tabs, and the lines between panes. Pressing it in
    /// a pane gives that pane the keyboard, and the pane then uses the button as well.
    fn take_hold(&mut self, button: MouseButton, events: &ActiveEventLoop) {
        let under = self.under_mouse();
        let Some(open) = &mut self.open else { return };
        let (names, room) = open.areas();
        let (x, y) = (self.mouse.x, self.mouse.y);
        if let Some(tab) = open.tabs.name_places(names).iter().position(|area| area.contains(x, y)) {
            self.grip = Some(Grip::Tab);
            if button == MouseButton::Middle {
                let panes = open.tabs.panes_in(tab);
                return self.close(panes, events);
            }
            open.tabs.show(tab);
        } else if let Some((line, _)) = open.tabs.line_at(x, y, room) {
            self.grip = Some(Grip::Line(line));
            return;
        } else if let Some((id, ..)) = under.filter(|under| under.0 != open.tabs.active()) {
            open.tabs.select(id);
            self.clicks.1 = None;
        } else {
            return;
        }
        self.arrange();
    }

    fn mouse_button(&mut self, state: ElementState, button: MouseButton, events: &ActiveEventLoop) {
        let pressed = state == ElementState::Pressed;
        let number = match button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        if pressed && self.held.is_none() && !self.selecting {
            self.take_hold(button, events);
        }
        if self.grip.is_some() {
            self.grip = self.grip.take().filter(|_| pressed);
            return;
        }
        if pressed {
            self.held = Some(number);
        }
        let used = !self.selecting && self.report_mouse(number, pressed);
        if !pressed {
            self.held = None;
        }
        if used || button != MouseButton::Left {
            return;
        }
        self.selecting = pressed;
        let (Some(open), Some((id, _, point, side)), true) = (&self.open, self.under_mouse(), pressed) else { return };
        let (count, last, at) = self.clicks;
        let again = at == point && last.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        let count = if again { count % 3 + 1 } else { 1 };
        self.clicks = (count, Some(Instant::now()), point);
        let kind = [SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][usize::from(count - 1)];
        open.panes[&id].engine.lock().selection = Some(Selection::new(kind, point, side));
        self.dirty = true;
    }

    fn mouse_moved(&mut self, to: PhysicalPosition<f64>) {
        let before = self.under_mouse();
        self.mouse = to;
        let under = self.under_mouse();
        let Some(open) = &mut self.open else { return };
        let room = open.room();
        if let Some(Grip::Line(line)) = self.grip {
            open.tabs.drag_line(line, (to.x, to.y), room);
            return self.arrange();
        }
        let pointer = match open.tabs.line_at(to.x, to.y, room) {
            Some((_, true)) => CursorIcon::ColResize,
            Some((_, false)) => CursorIcon::RowResize,
            None => CursorIcon::Default,
        };
        if pointer != std::mem::replace(&mut self.pointer, pointer) {
            open.window.set_cursor(pointer);
        }
        let Some((id, view, point, side)) = under else { return };
        if self.selecting {
            if let Some(selection) = &mut open.panes[&id].engine.lock().selection {
                selection.update(point, side);
            }
            self.dirty = true;
        } else if before.is_none_or(|before| (before.0, before.1) != (id, view)) {
            let mode = open.panes[&id].mode();
            // Some programs also want to hear about the mouse while no button is held.
            if mode.contains(TermMode::MOUSE_MOTION) || self.held.is_some() && mode.contains(TermMode::MOUSE_DRAG) {
                self.report_mouse(32 + self.held.unwrap_or(3), true);
            }
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let (Some(open), Some((id, ..))) = (&self.open, self.under_mouse()) else { return };
        let pane = &open.panes[&id];
        let mode = pane.mode();
        let reporting = mode.intersects(TermMode::MOUSE_MODE) && !self.own_mouse();
        self.wheel += match delta {
            // Programs choose for themselves how far one step of the wheel goes.
            MouseScrollDelta::LineDelta(_, y) if reporting => f64::from(y),
            MouseScrollDelta::LineDelta(_, y) => f64::from(y) * 3.0,
            MouseScrollDelta::PixelDelta(p) => p.y / f64::from(open.metrics.cell_height),
        };
        let lines = self.wheel.trunc() as i32;
        self.wheel -= f64::from(lines);
        if lines == 0 {
            return;
        }
        if reporting {
            for _ in 0..lines.unsigned_abs() {
                self.report_mouse(if lines > 0 { 64 } else { 65 }, true);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
            pane.send(key.repeat(lines.unsigned_abs() as usize));
        } else {
            pane.engine.lock().scroll_display(Scroll::Delta(lines));
            self.dirty = true;
        }
    }

    fn draw(&mut self) {
        let Some(open) = &mut self.open else { return };
        self.dirty = false;
        self.drawn = Instant::now();
        let (names, room) = open.areas();
        let (Some(w), Some(h)) = (NonZeroU32::new(open.size.width), NonZeroU32::new(open.size.height)) else { return };
        let (pad, size, active) = (open.padding(), open.font_size(), open.tabs.active());
        let mut frames = Vec::new();
        for (id, area) in open.tabs.places(room) {
            let frame = open.panes[&id].frame(id == active, self.focused, if id == active { &self.composing } else { "" });
            if let Some((col, row)) = frame.typing_at.filter(|_| id == active) {
                let (width, height) = (open.metrics.cell_width, open.metrics.cell_height);
                let at = PhysicalPosition::new(area.x + pad as u32 + col as u32 * width, area.y + pad as u32 + row as u32 * height);
                open.window.set_ime_cursor_area(at, PhysicalSize::new(width, height));
            }
            frames.push((area, frame));
        }
        let edges = if open.tabs.covering() { room.outline().to_vec() } else { open.tabs.lines(room).into_iter().map(|line| line.0).collect() };
        let tabs: Vec<(Area, Id)> = open.tabs.name_places(names).into_iter().zip(open.tabs.names()).collect();

        if open.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = open.surface.buffer_mut() else { return };
        let mut canvas = Canvas { pixels: &mut buffer, window_width: open.size.width as usize, area: room };
        for (area, frame) in &frames {
            canvas.area = *area;
            canvas.clear(settings::BACKGROUND);
            screen::draw(&mut canvas, &mut self.text, &open.metrics, size, (pad, pad), frame);
        }
        for edge in edges {
            canvas.area = edge;
            canvas.clear(settings::LINE);
        }
        if names.height > 0 {
            for (number, (area, id)) in tabs.into_iter().enumerate() {
                canvas.area = area;
                let name = format!("{} {}", number + 1, open.panes[&id].name());
                screen::draw_tab(&mut canvas, &mut self.text, &open.metrics, size, pad, &name, number == open.tabs.shown());
            }
        }
        if let Some((note, _)) = &self.note {
            canvas.area = room;
            screen::draw_note(&mut canvas, &mut self.text, &open.metrics, size, pad, note);
        }
        open.window.pre_present_notify();
        let _ = buffer.present();
    }

    fn open_window(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let look = Window::default_attributes()
            .with_title("mterm")
            // The desktop uses this name to find mterm.desktop, and with it the icon.
            .with_name("mterm", "mterm")
            .with_inner_size(LogicalSize::new(settings::WINDOW.0, settings::WINDOW.1));
        let window = Rc::new(events.create_window(look).map_err(|e| e.to_string())?);
        window.set_ime_allowed(true);
        let context = softbuffer::Context::new(events.owned_display_handle()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        self.clipboard = Clipboard::new(&window);
        let metrics = self.text.metrics(settings::FONT_SIZE * window.scale_factor() as f32);
        let (size, text_size) = (window.inner_size(), settings::FONT_SIZE);
        let mut open = Open { window, surface, size, metrics, text_size, tabs: Tabs::new(0), panes: BTreeMap::new(), opened: 1 };
        let listener = Listener { pane: 0, to: self.proxy.clone() };
        let pane = Pane::start(listener, open.grid(open.room()), &open.metrics, None).map_err(|e| format!("Could not start your shell: {e}"))?;
        open.panes.insert(0, pane);
        self.open = Some(open);
        Ok(())
    }
}

impl ApplicationHandler<(Id, Event)> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() {
            if let Err(e) = self.open_window(events) {
                fail(&e);
            }
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, (id, event): (Id, Event)) {
        let Some(open) = &mut self.open else { return };
        // A pane that was just closed can still have something to say.
        let Some(pane) = open.panes.get_mut(&id) else { return };
        match event {
            Event::Wakeup => self.dirty |= open.tabs.places(Area::default()).iter().any(|place| place.0 == id),
            Event::PtyWrite(text) => pane.send(text.into_bytes()),
            Event::ColorRequest(i, reply) => pane.send(reply(pane.colour(i)).into_bytes()),
            Event::TextAreaSizeRequest(reply) => pane.send(reply(pane::window_size(pane.size, &open.metrics)).into_bytes()),
            Event::Title(title) => {
                let title: String = title.chars().filter(|c| !c.is_control()).take(200).collect();
                pane.title = Some(title).filter(|title| !title.trim().is_empty());
                self.arrange();
            }
            Event::ResetTitle => {
                pane.title = None;
                self.arrange();
            }
            // Only where you are typing, and with a note, so that a program cannot do this
            // without you noticing.
            Event::ClipboardStore(ClipboardType::Clipboard, text) if self.focused && id == open.tabs.active() && !text.is_empty() => {
                let count = text.chars().count();
                self.clipboard.set(text);
                self.show_note(format!("Copied {count} character{}", if count == 1 { "" } else { "s" }), Duration::from_secs(2));
            }
            Event::Exit | Event::ChildExit(_) => self.remove(&[id], events),
            _ => {}
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close_window(events),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) => self.arrange(),
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(size) = self.open.as_ref().map(|open| open.text_size) {
                    self.set_text_size(size);
                }
            }
            WindowEvent::Focused(on) => {
                self.focused = on;
                self.held_before.clear();
                self.heard_keys = false;
                self.arrange();
            }
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let (key, pressed) = (event.physical_key, event.state.is_pressed());
                // X11 usually lists the keys that were already down. If it did not, the first key
                // we hear of comes with Ctrl or Shift down that we never saw being pressed.
                let first = !std::mem::replace(&mut self.heard_keys, true);
                let unexplained = first && events.is_x11() && !self.mods.is_empty();
                if pressed && (is_synthetic || unexplained) {
                    self.held_before.push(key);
                }
                if !(pressed && is_synthetic) {
                    self.key(&event, events);
                }
                if !pressed {
                    self.held_before.retain(|held| *held != key);
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                // GNOME also sends this, empty, after everything we draw. Drawing again because
                // of that would go on forever.
                self.dirty |= text != self.composing;
                self.composing = text;
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.composing.clear();
                self.type_text(text.into_bytes());
            }
            WindowEvent::CursorMoved { position, .. } => self.mouse_moved(position),
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button, events),
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let next = self.drawn + FRAME_TIME;
        self.dirty |= self.note.take_if(|note| Instant::now() >= note.1).is_some();
        let idle = self.note.as_ref().map_or(ControlFlow::Wait, |note| ControlFlow::WaitUntil(note.1));
        if !self.dirty {
            events.set_control_flow(idle);
        } else if Instant::now() >= next {
            if let Some(open) = &self.open {
                open.window.request_redraw();
            }
            events.set_control_flow(idle);
        } else {
            events.set_control_flow(ControlFlow::WaitUntil(next));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.clipboard = Clipboard::None;
        if let Some(open) = &self.open {
            open.panes.values().for_each(Pane::stop);
        }
    }
}
