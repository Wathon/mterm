//! A terminal that draws Burmese properly and keeps columns lined up.
#![deny(unsafe_code)] // one exception, in clipboard.rs

mod burmese;
mod clipboard;
mod keys;
mod screen;
mod settings;
mod shell;
mod text;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{Msg, Notifier};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{ClipboardType, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape as EngineCursor, NamedColor, Rgb};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::platform::x11::ActiveEventLoopExtX11;
use winit::window::{Fullscreen, Window, WindowId};

use crate::clipboard::Clipboard;
use crate::keys::{Action, Press, Shortcut};
use crate::screen::{Canvas, Cell, CursorShape, Frame, Look};
use crate::shell::{Engine, Listener, Size};
use crate::text::{Metrics, Text};

/// Redraw at most this often, however fast a program prints.
const FRAME_TIME: Duration = Duration::from_millis(8);
/// How long the warning about closing stays, and how long you have to close again.
const CLOSE_AGAIN: Duration = Duration::from_secs(5);

struct Open {
    window: Rc<Window>,
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    engine: Engine,
    shell: Notifier,
    shell_id: u32,
    metrics: Metrics,
    size: Size,
    text_size: f32,
}

struct App {
    listener: Listener,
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
    selecting: bool,
    /// The mouse button being held: 0, 1 or 2 for left, middle or right.
    held: Option<u8>,
    clicks: (u8, Option<Instant>, Point),
    wheel: f64,
    composing: String,
    focused: bool,
    /// A short message for the user, and when to take it away.
    note: Option<(String, Instant)>,
    /// When the user was last warned that closing would stop a program.
    warned: Option<Instant>,
    dirty: bool,
    drawn: Instant,
}

fn main() {
    let events = EventLoop::with_user_event().build().unwrap_or_else(|e| fail(&format!("Could not open a window: {e}")));
    let text = Text::new().unwrap_or_else(|e| fail(&e));
    let mut app = App {
        listener: Listener(events.create_proxy()),
        text,
        open: None,
        clipboard: Clipboard::None,
        mods: ModifiersState::empty(),
        held_before: Vec::new(),
        heard_keys: false,
        mouse: PhysicalPosition::default(),
        selecting: false,
        held: None,
        clicks: (0, None, Point::default()),
        wheel: 0.0,
        composing: String::new(),
        focused: false,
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

fn padding(window: &Window) -> f32 {
    (settings::PADDING as f32 * window.scale_factor() as f32).round()
}

fn font_size(window: &Window, text_size: f32) -> f32 {
    text_size * window.scale_factor() as f32
}

fn grid_size(window: &Window, m: &Metrics, area: PhysicalSize<u32>) -> Size {
    let pad = padding(window) as u32 * 2;
    Size {
        columns: (area.width.saturating_sub(pad) / m.cell_width).clamp(2, 1000) as usize,
        rows: (area.height.saturating_sub(pad) / m.cell_height).clamp(1, 1000) as usize,
    }
}

fn window_size(size: Size, m: &Metrics) -> WindowSize {
    WindowSize {
        num_cols: size.columns as u16,
        num_lines: size.rows as u16,
        cell_width: m.cell_width as u16,
        cell_height: m.cell_height as u16,
    }
}

fn numbered_colour(i: usize) -> u32 {
    match i {
        0..16 => settings::PALETTE[i],
        16..232 => {
            let level = |v: usize| if v == 0 { 0 } else { 55 + 40 * v as u32 };
            let i = i - 16;
            level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
        }
        232..256 => (8 + 10 * (i as u32 - 232)) * 0x01_0101,
        i if i == NamedColor::Background as usize => settings::BACKGROUND,
        i if i == NamedColor::Cursor as usize => settings::CURSOR,
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            dim(settings::PALETTE[i - NamedColor::DimBlack as usize])
        }
        i if i == NamedColor::DimForeground as usize => dim(settings::FOREGROUND),
        _ => settings::FOREGROUND,
    }
}

fn dim(c: u32) -> u32 {
    (c >> 1 & 0x7f7f7f) + (c >> 2 & 0x3f3f3f)
}

fn pack(c: Rgb) -> u32 {
    u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
}

fn colour(c: Color, set: &Colors) -> u32 {
    let i = match c {
        Color::Spec(rgb) => return pack(rgb),
        Color::Named(n) => n as usize,
        Color::Indexed(i) => usize::from(i),
    };
    set[i].map_or_else(|| numbered_colour(i), pack)
}

impl Open {
    /// Copy what is on screen out of the engine, so the shell is not held up while we draw.
    fn frame(&self, focused: bool, composing: &str, note: Option<&str>) -> Frame {
        let term = self.engine.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let mut frame = Frame {
            columns: self.size.columns,
            cells: Vec::with_capacity(self.size.columns * self.size.rows),
            cursor: None,
            typing_at: None,
            composing: composing.to_owned(),
            note: note.map(str::to_owned),
        };
        for item in content.display_iter {
            let (cell, flags) = (item.cell, item.cell.flags);
            let mut fg = colour(cell.fg, content.colors);
            let mut bg = colour(cell.bg, content.colors);
            if flags.contains(Flags::DIM) {
                fg = dim(fg);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if content.selection.is_some_and(|s| s.contains(item.point)) {
                bg = settings::SELECTION;
            }
            let hidden = flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN);
            frame.cells.push(Cell {
                letter: if hidden { ' ' } else { cell.c },
                marks: if hidden { Vec::new() } else { cell.zerowidth().unwrap_or_default().to_vec() },
                look: Look {
                    colour: fg,
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    strike: flags.contains(Flags::STRIKEOUT),
                },
                background: bg,
                wide: flags.contains(Flags::WIDE_CHAR),
            });
        }
        let row = content.cursor.point.line.0 + offset;
        let shape = match content.cursor.shape {
            EngineCursor::Hidden => None,
            _ if !focused => Some(CursorShape::Outline),
            EngineCursor::Beam => Some(CursorShape::Bar),
            EngineCursor::Underline => Some(CursorShape::Underline),
            EngineCursor::HollowBlock => Some(CursorShape::Outline),
            EngineCursor::Block => Some(CursorShape::Block),
        };
        if (0..self.size.rows as i32).contains(&row) {
            let (col, row) = (content.cursor.point.column.0, row as usize);
            frame.typing_at = Some((col, row));
            frame.cursor = shape.map(|shape| (col, row, shape));
        }
        frame
    }

    fn mode(&self) -> TermMode {
        *self.engine.lock().mode()
    }

    fn send(&self, bytes: impl Into<std::borrow::Cow<'static, [u8]>>) {
        self.shell.notify(bytes);
    }

    /// The cell under the mouse: its place on screen, its place in the history, and which half.
    fn cell_at(&self, mouse: PhysicalPosition<f64>) -> (Point<usize>, Point, Side) {
        let pad = f64::from(padding(&self.window));
        let (x, y) = ((mouse.x - pad).max(0.0), (mouse.y - pad).max(0.0));
        let cw = f64::from(self.metrics.cell_width);
        let col = ((x / cw) as usize).min(self.size.columns - 1);
        let row = ((y / f64::from(self.metrics.cell_height)) as usize).min(self.size.rows - 1);
        let side = if x - col as f64 * cw > cw / 2.0 { Side::Right } else { Side::Left };
        let view = Point::new(row, Column(col));
        let offset = self.engine.lock().grid().display_offset();
        (view, viewport_to_point(offset, view), side)
    }
}

impl App {
    fn paste(&mut self) {
        let Some(open) = &self.open else { return };
        if let Some(text) = self.clipboard.get() {
            open.engine.lock().scroll_display(Scroll::Bottom);
            open.send(keys::clean_paste(&text, open.mode().contains(TermMode::BRACKETED_PASTE)));
        }
    }

    fn copy(&mut self) {
        let Some(open) = &self.open else { return };
        let text = open.engine.lock().selection_to_string();
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            self.clipboard.set(text);
        }
    }

    /// Show a short message in the corner of the window.
    fn show_note(&mut self, note: String, time: Duration) {
        self.note = Some((note, Instant::now() + time));
        self.dirty = true;
    }

    /// Close the window. If that would stop a program, warn first and wait for a second try.
    fn close(&mut self, events: &ActiveEventLoop) {
        let running = self.open.as_ref().and_then(|open| shell::running(open.shell_id));
        match running {
            Some(name) if self.warned.is_none_or(|at| at.elapsed() > CLOSE_AGAIN) => {
                self.warned = Some(Instant::now());
                self.show_note(format!("{name} is still running. Close again to stop it."), CLOSE_AGAIN);
            }
            _ => events.exit(),
        }
    }

    fn type_text(&mut self, bytes: Vec<u8>) {
        let Some(open) = &self.open else { return };
        {
            let mut term = open.engine.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        open.send(bytes);
        self.dirty = true;
    }

    /// Change the size of the text. The window stays as it is, so the columns change.
    fn set_text_size(&mut self, size: f32) {
        let Some(open) = &mut self.open else { return };
        open.text_size = size.clamp(6.0, 72.0);
        let area = open.window.inner_size();
        self.resize(area, true);
    }

    fn run(&mut self, shortcut: Shortcut, events: &ActiveEventLoop) {
        let Some(open) = &self.open else { return };
        self.dirty = true;
        match shortcut {
            Shortcut::Copy => self.copy(),
            Shortcut::Paste => self.paste(),
            Shortcut::SelectAll => shell::select_all(&mut open.engine.lock()),
            Shortcut::Clear => shell::clear(&mut open.engine.lock()),
            Shortcut::NewWindow => {
                if let Ok(program) = std::env::current_exe() {
                    let mut window = std::process::Command::new(program);
                    if let Some(folder) = shell::folder(open.shell_id) {
                        window.current_dir(folder);
                    }
                    let _ = window.spawn();
                }
            }
            Shortcut::Close => self.close(events),
            Shortcut::FullScreen => {
                let full = open.window.fullscreen().is_some();
                open.window.set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
            }
            Shortcut::BiggerText => self.set_text_size(open.text_size + 1.0),
            Shortcut::SmallerText => self.set_text_size(open.text_size - 1.0),
            Shortcut::NormalText => self.set_text_size(settings::FONT_SIZE),
            Shortcut::Scroll(by) => open.engine.lock().scroll_display(by),
        }
    }

    fn key(&mut self, event: &KeyEvent, events: &ActiveEventLoop) {
        let Some(open) = &self.open else { return };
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
            let term = open.engine.lock();
            (*term.mode(), term.selection.as_ref().is_some_and(|s| !s.is_empty()))
        };
        if let Some(shortcut) = keys::shortcut(&press, mode, selected) {
            if action == Action::Press || action == Action::Repeat && shortcut.repeats() {
                self.run(shortcut, events);
            }
            return;
        }
        match keys::encode(&press, mode) {
            Some(bytes) if action == Action::Release => open.send(bytes),
            Some(bytes) => self.type_text(bytes),
            None => {}
        }
    }

    /// Holding Shift, or Alt as in iTerm2, keeps the mouse for mterm while a program uses it.
    fn own_mouse(&self) -> bool {
        self.mods.shift_key() || self.mods.alt_key()
    }

    /// Tell a program such as vim or htop about the mouse.
    fn report_mouse(&self, button: u8, pressed: bool) -> bool {
        let Some(open) = &self.open else { return false };
        let mode = open.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) || !mode.contains(TermMode::SGR_MOUSE) || self.own_mouse() {
            return false;
        }
        let (view, _, _) = open.cell_at(self.mouse);
        open.send(keys::mouse(button, pressed, self.mods, view.column.0, view.line));
        true
    }

    fn mouse_button(&mut self, state: ElementState, button: MouseButton) {
        let pressed = state == ElementState::Pressed;
        let number = match button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        self.held = pressed.then_some(number);
        if !self.selecting && self.report_mouse(number, pressed) {
            return;
        }
        if button != MouseButton::Left {
            return;
        }
        self.selecting = pressed;
        let Some(open) = self.open.as_ref().filter(|_| pressed) else { return };
        let (_, point, side) = open.cell_at(self.mouse);
        let (count, last, at) = self.clicks;
        let again = at == point && last.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        let count = if again { count % 3 + 1 } else { 1 };
        self.clicks = (count, Some(Instant::now()), point);
        let kind = [SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][usize::from(count - 1)];
        open.engine.lock().selection = Some(Selection::new(kind, point, side));
        self.dirty = true;
    }

    fn mouse_moved(&mut self, to: PhysicalPosition<f64>) {
        let Some(open) = &self.open else { return };
        let before = open.cell_at(self.mouse);
        self.mouse = to;
        let (view, point, side) = open.cell_at(to);
        if self.selecting {
            if let Some(selection) = &mut open.engine.lock().selection {
                selection.update(point, side);
            }
            self.dirty = true;
        } else if before.0 != view {
            let mode = open.mode();
            // Some programs also want to hear about the mouse while no button is held.
            if mode.contains(TermMode::MOUSE_MOTION) || self.held.is_some() && mode.contains(TermMode::MOUSE_DRAG) {
                self.report_mouse(32 + self.held.unwrap_or(3), true);
            }
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let Some(open) = &self.open else { return };
        let mode = open.mode();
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
            open.send(key.repeat(lines.unsigned_abs() as usize));
        } else {
            open.engine.lock().scroll_display(Scroll::Delta(lines));
            self.dirty = true;
        }
    }

    fn resize(&mut self, area: PhysicalSize<u32>, new_metrics: bool) {
        let Some(open) = &mut self.open else { return };
        if new_metrics {
            open.metrics = self.text.metrics(font_size(&open.window, open.text_size));
        }
        let size = grid_size(&open.window, &open.metrics, area);
        if size != open.size || new_metrics {
            open.size = size;
            open.engine.lock().resize(size);
            open.shell.on_resize(window_size(size, &open.metrics));
        }
        self.dirty = true;
    }

    fn draw(&mut self) {
        let Some(open) = &mut self.open else { return };
        self.dirty = false;
        self.drawn = Instant::now();
        let area = open.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(area.width), NonZeroU32::new(area.height)) else { return };
        let frame = open.frame(self.focused, &self.composing, self.note.as_ref().map(|n| n.0.as_str()));
        if let Some((col, row)) = frame.typing_at {
            let pad = padding(&open.window) as u32;
            let at = PhysicalPosition::new(pad + col as u32 * open.metrics.cell_width, pad + row as u32 * open.metrics.cell_height);
            open.window.set_ime_cursor_area(at, PhysicalSize::new(open.metrics.cell_width, open.metrics.cell_height));
        }
        if open.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = open.surface.buffer_mut() else { return };
        let mut canvas = Canvas { pixels: &mut buffer, width: area.width as usize, height: area.height as usize };
        screen::draw(&mut canvas, &mut self.text, &open.metrics, font_size(&open.window, open.text_size), padding(&open.window), &frame);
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
        let metrics = self.text.metrics(font_size(&window, settings::FONT_SIZE));
        let size = grid_size(&window, &metrics, window.inner_size());
        let (engine, shell, shell_id) = shell::start(self.listener.clone(), size, window_size(size, &metrics))
            .map_err(|e| format!("Could not start your shell: {e}"))?;
        self.clipboard = Clipboard::new(&window);
        self.open = Some(Open { window, surface, engine, shell, shell_id, metrics, size, text_size: settings::FONT_SIZE });
        Ok(())
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() {
            if let Err(e) = self.open_window(events) {
                fail(&e);
            }
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        let Some(open) = &self.open else { return };
        match event {
            Event::Wakeup => self.dirty = true,
            Event::PtyWrite(text) => open.send(text.into_bytes()),
            Event::ColorRequest(i, reply) => {
                let c = open.engine.lock().colors()[i].map_or_else(|| numbered_colour(i), pack);
                open.send(reply(Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }).into_bytes());
            }
            Event::TextAreaSizeRequest(reply) => open.send(reply(window_size(open.size, &open.metrics)).into_bytes()),
            Event::Title(title) => {
                let title: String = title.chars().filter(|c| !c.is_control()).take(200).collect();
                open.window.set_title(&title);
            }
            Event::ResetTitle => open.window.set_title("mterm"),
            // The note is there so that a program cannot do this without you noticing.
            Event::ClipboardStore(ClipboardType::Clipboard, text) if self.focused && !text.is_empty() => {
                let count = text.chars().count();
                self.clipboard.set(text);
                self.show_note(format!("Copied {count} character{}", if count == 1 { "" } else { "s" }), Duration::from_secs(2));
            }
            Event::Exit | Event::ChildExit(_) => events.exit(),
            _ => {}
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close(events),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(area) => self.resize(area, false),
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(area) = self.open.as_ref().map(|o| o.window.inner_size()) {
                    self.resize(area, true);
                }
            }
            WindowEvent::Focused(on) => {
                self.focused = on;
                self.held_before.clear();
                self.heard_keys = false;
                self.dirty = true;
                if let Some(open) = self.open.as_ref().filter(|o| o.mode().contains(TermMode::FOCUS_IN_OUT)) {
                    open.send(if on { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
                }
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
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button),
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
            let _ = open.shell.0.send(Msg::Shutdown);
        }
    }
}
