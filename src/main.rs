//! A terminal that draws Burmese properly and keeps columns lined up.
#![deny(unsafe_code)] // three exceptions, in clipboard.rs, front.rs and shell.rs

mod burmese;
mod clipboard;
mod find;
mod front;
mod header;
mod keys;
mod links;
mod menu;
mod notify;
mod pane;
mod screen;
mod settings;
mod shell;
mod status;
mod tabs;
mod text;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::thread;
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
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::platform::x11::ActiveEventLoopExtX11;
use winit::window::{CursorIcon, Fullscreen, ResizeDirection, Window, WindowId};

use crate::clipboard::Clipboard;
use crate::find::{Search, Way};
use crate::header::Button;
use crate::keys::{Action, Press, Shortcut};
use crate::links::Link;
use crate::menu::{Menu, Now};
use crate::notify::{Notice, Reply};
use crate::pane::Pane;
use crate::screen::{Canvas, Frame, Label};
use crate::shell::{Listener, Size};
use crate::status::{State, visible};
use crate::tabs::{Area, Direction, Id, Tabs};
use crate::text::{Metrics, Text};

/// Redraw at most this often, however fast a program prints.
const FRAME_TIME: Duration = Duration::from_millis(8);
/// How long the warning about closing stays, and how long you have to close again.
const CLOSE_AGAIN: Duration = Duration::from_secs(5);
/// Wait this long before telling you that a program needs you. It may go on by itself. And if it
/// happens in front of you, you need about as long to see it.
const SETTLE: Duration = Duration::from_secs(1);
/// Tell you such things at most this often, however fast a program changes its mind.
const TELL_AGAIN: Duration = Duration::from_secs(5);
/// When a program may have ended, look this much later. A shell is also in front for a moment
/// between two commands.
const LOOK_LATER: Duration = Duration::from_millis(250);

/// After you opened a link, do not open another one for this long. Some people double-click.
const OPEN_AGAIN: Duration = Duration::from_millis(500);

/// What other threads tell the main loop.
enum Signal {
    /// Something happened in the terminal engine of a pane.
    Engine(Id, Event),
    /// The programs in a pane said something new about their work.
    Status(Id),
    Desktop(Reply),
}

struct Open {
    window: Rc<Window>,
    /// What the window is called now.
    title: String,
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    /// The window in pixels.
    size: PhysicalSize<u32>,
    /// Whether the window fills the screen, without and with its title bar.
    full: bool,
    maximized: bool,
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
    /// Something that needs nothing more than the press, such as a tab.
    Done,
    /// A line between panes, by its number.
    Line(usize),
    /// A button in the title bar. It works when you let go.
    Button(Button),
    /// The title bar, and where. It moves the window.
    Title(PhysicalPosition<f64>),
    /// The desktop moves the window or changes its size. We may not hear when you let go.
    Desktop,
}

struct App {
    /// How the shells reach us.
    proxy: EventLoopProxy<Signal>,
    /// The file of this program. After an update the system does not know its name any more.
    program: PathBuf,
    text: Text,
    open: Option<Open>,
    clipboard: Clipboard,
    /// What a program wants to put on the clipboard.
    copied: Option<String>,
    /// When something that a program wanted last went to the desktop.
    told_desktop: Instant,
    mods: ModifiersState,
    /// Keys that were already down when the window got the keyboard. X11 can report them as new,
    /// and then one long Ctrl+Shift+W would close window after window.
    held_before: Vec<PhysicalKey>,
    /// The last key that mterm used itself, until it is let go.
    own_key: Option<PhysicalKey>,
    /// Whether any key has moved since the window got the keyboard.
    heard_keys: bool,
    mouse: PhysicalPosition<f64>,
    /// Whether the mouse is in the window.
    mouse_inside: bool,
    pointer: CursorIcon,
    /// The link that a click would open, and its pane.
    link: Option<(Id, Link)>,
    /// When you last opened a link.
    opened_link: Option<Instant>,
    grip: Option<Grip>,
    selecting: bool,
    /// The mouse button being held: 0, 1 or 2 for left, middle or right.
    held: Option<u8>,
    /// How often the left button was pressed in one place, when, and where.
    clicks: (u8, Option<Instant>, Point),
    /// The pane in which you just selected something that belongs to its program.
    marked: Option<Id>,
    wheel: f64,
    composing: String,
    focused: bool,
    /// When the window last got the keyboard, or lost it.
    focus_changed: Instant,
    /// The pane whose program was last told that it has the keyboard.
    told: Option<Id>,
    search: Search,
    /// Whether the shortcuts are shown.
    help: bool,
    menu: Option<Menu>,
    /// When you last clicked on the title.
    title_click: Option<Instant>,
    /// A short message for the user, and when to take it away.
    note: Option<(String, Instant)>,
    /// When the user was last warned that closing these panes would stop a program.
    warned: Option<(Vec<Id>, Instant)>,
    notice: Notice,
    /// When you were last told that a program needs you.
    told_news: Option<Instant>,
    /// When to look for programs that ended without saying so.
    look_at: Option<Instant>,
    dirty: bool,
    drawn: Instant,
}

fn main() {
    let events = EventLoop::with_user_event().build().unwrap_or_else(|e| fail(&format!("Could not open a window: {e}")));
    let text = Text::new().unwrap_or_else(|e| fail(&e));
    let mut app = App {
        proxy: events.create_proxy(),
        program: std::env::current_exe().unwrap_or_else(|_| "mterm".into()),
        text,
        open: None,
        clipboard: Clipboard::None,
        copied: None,
        told_desktop: Instant::now(),
        mods: ModifiersState::empty(),
        held_before: Vec::new(),
        own_key: None,
        heard_keys: false,
        mouse: PhysicalPosition::default(),
        mouse_inside: false,
        pointer: CursorIcon::Default,
        link: None,
        opened_link: None,
        grip: None,
        selecting: false,
        held: None,
        clicks: (0, None, Point::default()),
        marked: None,
        wheel: 0.0,
        composing: String::new(),
        focused: false,
        focus_changed: Instant::now(),
        told: None,
        search: Search::new(),
        help: false,
        menu: None,
        title_click: None,
        note: None,
        warned: None,
        notice: Notice::new(events.create_proxy()),
        told_news: None,
        look_at: None,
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

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    /// Where the title bar goes. A full screen has none.
    fn bar(&self) -> Area {
        let PhysicalSize { width, height } = self.size;
        Area { x: 0, y: 0, width, height: if self.full { 0 } else { (header::HEIGHT * self.scale()) as u32 }.min(height) }
    }

    /// The edge of the window at a point, to change its size with.
    fn edge_at(&self, x: f64, y: f64) -> Option<ResizeDirection> {
        if self.full || self.maximized {
            return None;
        }
        let (near, corner) = (4.0 * f64::from(self.scale()), 14.0 * f64::from(self.scale()));
        let (right, bottom) = (f64::from(self.size.width) - x, f64::from(self.size.height) - y);
        if x.min(y).min(right).min(bottom) >= near {
            return None;
        }
        Some(match (y < corner, bottom <= corner, x < corner, right <= corner) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (true, _, _, true) => ResizeDirection::NorthEast,
            (_, true, true, _) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::North,
            (_, true, ..) => ResizeDirection::South,
            (_, _, true, _) => ResizeDirection::West,
            _ => ResizeDirection::East,
        })
    }

    /// Where the names of the tabs go, and the room below them for panes. One tab needs no name.
    fn areas(&self) -> (Area, Area) {
        let bar = self.bar();
        let height = self.size.height - bar.height;
        let names = if self.tabs.count() > 1 { self.metrics.cell_height + self.padding() as u32 } else { 0 };
        let names = names.min(height);
        (Area { y: bar.height, height: names, ..bar }, Area { y: bar.height + names, height: height - names, ..bar })
    }

    /// What the menu can work with.
    fn now(&self) -> Now {
        let selected = self.active().engine.lock().selection.as_ref().is_some_and(|s| !s.is_empty());
        Now { selected, size: (self.text_size / settings::FONT_SIZE * 100.0).round() as u32, panes: self.tabs.panes_in(self.tabs.shown()).len() > 1 }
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
        self.full = self.window.fullscreen().is_some();
        self.maximized = self.window.is_maximized();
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

    /// Tell the keyboard's input method where you type, for its own window. `corner` is where the
    /// text starts in that area.
    fn show_input_method(&self, area: Area, corner: (f32, f32), frame: &Frame) {
        if let Some((col, row)) = frame.typing_at {
            let (width, height) = (self.metrics.cell_width, self.metrics.cell_height);
            let at = PhysicalPosition::new(area.x + corner.0 as u32 + col as u32 * width, area.y + corner.1 as u32 + row as u32 * height);
            self.window.set_ime_cursor_area(at, PhysicalSize::new(width, height));
        }
    }

    /// Where the search field goes: over the first row of the active pane, at the right. If that
    /// would hide the place that was found, it goes over the last row.
    fn search_area(&self) -> Area {
        let id = self.tabs.active();
        let pane = self.tabs.places(self.room()).into_iter().find(|place| place.0 == id).map_or(self.room(), |place| place.1);
        let width = (44 * self.metrics.cell_width).min(pane.width);
        let height = (self.metrics.cell_height + self.padding() as u32).min(pane.height);
        let down = if find::on_top(&self.panes[&id].engine.lock()) { pane.height - height } else { 0 };
        Area { x: pane.x + pane.width - width, y: pane.y + down, width, height }
    }

    /// What the programs in a tab say about their work: the most urgent word, and its colour.
    fn status(&self, tab: usize) -> Option<(String, u32)> {
        let panes = self.tabs.panes_in(tab).into_iter().filter_map(|id| self.panes.get(&id));
        let records = panes.filter_map(|pane| pane.status.lock().urgent().cloned());
        let record = records.max_by_key(|record| record.state)?;
        let colour = match record.state {
            State::Idle => return None,
            State::Working => settings::WORKING,
            State::Done => settings::DONE,
            State::Error => settings::ERROR,
            State::Waiting => settings::WAITING,
        };
        Some((record.word(), colour))
    }

    /// The window is named after the active pane. With one tab, this is also the only place that
    /// says what a program is doing.
    fn wanted_title(&self) -> String {
        let title = self.active().title.as_deref().unwrap_or("mterm");
        self.status(self.tabs.shown()).map_or_else(|| title.to_owned(), |(word, _)| format!("{word}: {title}"))
    }

    /// What to tell you about a program that needs you: one line, and what else there is to know.
    fn news(&self, id: Id) -> Option<(String, String)> {
        let pane = self.panes.get(&id)?;
        let status = pane.status.lock();
        let record = status.urgent()?;
        let name: String = status.program(record).unwrap_or_else(|| visible(&pane.name())).chars().take(40).collect();
        // First say where it is, so that a program cannot pretend to be one in another tab.
        let tab = self.tabs.tab_of(id).filter(|_| self.tabs.count() > 1).map(|tab| format!("Tab {}", tab + 1));
        let place = tab.into_iter().chain(pane.folder().map(|folder| visible(&folder))).collect::<Vec<_>>().join(" · ");
        let text = Some(place).filter(|place| !place.is_empty()).into_iter().chain(record.details()).collect::<Vec<_>>().join(": ");
        Some((format!("{name} {}", record.sentence()), text))
    }
}

impl App {
    fn paste(&mut self) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        if let Some(text) = self.clipboard.get() {
            if self.search.pane.is_some() {
                return self.search_for(text.trim().lines().next().unwrap_or_default());
            }
            pane.engine.lock().scroll_display(Scroll::Bottom);
            pane.send(keys::clean_paste(&text, pane.mode().contains(TermMode::BRACKETED_PASTE)));
            pane.status.lock().seen();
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
        self.menu.take_if(|_| open.full);
        // The search belongs to one pane.
        self.search.pane.take_if(|pane| *pane != open.tabs.active());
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

    /// Add to the text that you search for.
    fn search_for(&mut self, text: &str) {
        self.help = false;
        if self.search.add(text) {
            self.go(Way::Here);
        }
    }

    /// Go to a place with that text.
    fn go(&mut self, way: Way) {
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        let found = find::go(&mut pane.engine.lock(), &self.search.text, way);
        self.search.count_soon();
        self.dirty = true;
        if !found && self.search.pane.is_none() {
            self.show_note(format!("Not found: {}", self.search.text), Duration::from_secs(2));
        }
    }

    /// Use a key in the search field.
    fn search_key(&mut self, press: &Press) {
        match press.key {
            Key::Named(NamedKey::Escape) => self.search.pane = None,
            Key::Named(NamedKey::Enter) if press.mods.shift_key() => self.go(Way::Down),
            Key::Named(NamedKey::Enter | NamedKey::ArrowUp) => self.go(Way::Up),
            Key::Named(NamedKey::ArrowDown) => self.go(Way::Down),
            Key::Named(NamedKey::ArrowRight | NamedKey::End) => self.search.old = false,
            Key::Named(NamedKey::Backspace) => {
                self.search.erase();
                self.go(Way::Here);
            }
            _ if (press.mods - ModifiersState::SHIFT).is_empty() => self.search_for(press.text.unwrap_or_default()),
            _ => {}
        }
        self.dirty = true;
    }

    fn type_text(&mut self, bytes: Vec<u8>) {
        self.help = false;
        self.menu = None;
        self.marked = None;
        let Some(pane) = self.open.as_ref().map(Open::active) else { return };
        {
            let mut term = pane.engine.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        pane.send(bytes);
        self.dirty = true;
        if pane.status.lock().seen() {
            self.arrange();
        }
    }

    /// Forget what programs said that have ended since, if it is time to look for them.
    fn forget_programs(&mut self) {
        if self.look_at.take_if(|at| Instant::now() >= *at).is_none() {
            return;
        }
        let Some(open) = &self.open else { return };
        if open.panes.values().filter(|pane| pane.forget_programs()).count() > 0 {
            self.arrange();
        }
    }

    /// Pass on what programs want from the desktop: a title for the window, and text for the
    /// clipboard. They can ask much faster than a desktop can follow, and then it would end mterm.
    /// The answer is when to look again.
    fn tell_desktop(&mut self) -> Option<Instant> {
        let open = self.open.as_mut()?;
        let title = open.wanted_title();
        if title == open.title && self.copied.is_none() {
            return None;
        }
        let next = self.told_desktop + FRAME_TIME;
        if Instant::now() < next {
            return Some(next);
        }
        self.told_desktop = Instant::now();
        if title != open.title {
            open.window.set_title(&title);
            open.title = title;
        }
        if let Some(text) = self.copied.take() {
            self.copy_text(text);
        }
        None
    }

    /// Put a text on the clipboard, and say so.
    fn copy_text(&mut self, text: String) {
        let count = text.chars().count();
        self.clipboard.set(text);
        self.show_note(format!("Copied {count} character{}", if count == 1 { "" } else { "s" }), Duration::from_secs(2));
    }

    /// Tell you about programs that need you: with a note while you use this window, or else with
    /// a notification. The answer is when to look again.
    fn tell_news(&mut self) -> Option<Instant> {
        let open = self.open.as_ref()?;
        let now = Instant::now();
        let in_view: Vec<Id> = if self.focused { open.tabs.places(open.room()).iter().map(|place| place.0).collect() } else { Vec::new() };
        let (mut news, mut later) = (Vec::new(), None);
        let sooner = |at: Instant, later: Option<Instant>| Some(later.map_or(at, |later| later.min(at)));
        for (id, pane) in &open.panes {
            let mut status = pane.status.lock();
            let Some(since) = status.news else { continue };
            let urgent = status.urgent().filter(|record| record.needs_you()).map(|record| record.state);
            let in_view = in_view.contains(id);
            if urgent.is_none() || in_view && now >= since + SETTLE {
                status.news = None;
            } else if in_view {
                later = sooner(since + SETTLE, later);
            } else {
                news.push((urgent, since, *id));
            }
        }
        let old = self.notice.pane().filter(|id| !news.iter().any(|news| news.2 == *id));
        if old.is_some() {
            // Give a click the time to arrive.
            let click = self.focus_changed + notify::CLICK;
            if self.focused && now < click {
                return sooner(click, later);
            }
            self.notice.remove();
        }
        let Some((_, since, id)) = news.into_iter().max() else { return later };
        let (title, text) = open.news(id)?;
        if self.notice.shows(id, &title, &text) {
            return later;
        }
        let due = self.told_news.map_or(since + SETTLE, |told| (since + SETTLE).max(told + TELL_AGAIN));
        if now < due {
            return sooner(due, later);
        }
        self.told_news = Some(now);
        if self.focused {
            open.panes[&id].status.lock().news = None;
            let tab = open.tabs.tab_of(id).map_or(0, |tab| tab + 1);
            self.show_note(format!("{title} in tab {tab}"), TELL_AGAIN);
        } else {
            self.notice.show(id, title, text);
        }
        // There may be more to tell.
        sooner(now + TELL_AGAIN, later)
    }

    /// After a click on the notification, show the pane it was about.
    fn follow_click(&mut self) {
        let came_back = self.focused && self.focus_changed.elapsed() < notify::CLICK;
        let (Some(open), Some(id), true) = (&mut self.open, self.notice.just_closed(), came_back) else { return };
        open.tabs.select(id);
        self.notice.remove();
        self.arrange();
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
        self.menu = None;
        let Some(open) = &mut self.open else { return };
        let text_size = open.text_size;
        let help = std::mem::take(&mut self.help);
        match shortcut {
            Shortcut::Copy => self.copy(),
            Shortcut::Paste => self.paste(),
            Shortcut::SelectAll if self.search.pane.is_some() => self.search.old = true,
            Shortcut::SelectAll => shell::select_all(&mut open.active().engine.lock()),
            Shortcut::Clear => shell::clear(&mut open.active().engine.lock()),
            Shortcut::NewWindow => {
                let mut window = std::process::Command::new(&self.program);
                if let Some(folder) = shell::folder(open.active().shell_id) {
                    window.current_dir(folder);
                }
                match window.spawn() {
                    // Wait until it ends, or an empty entry stays in the list of processes.
                    Ok(mut window) => _ = thread::spawn(move || window.wait()),
                    Err(e) => self.show_note(format!("Could not open a window: {e}"), Duration::from_secs(4)),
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
            Shortcut::FindSelected => {
                let text = open.active().engine.lock().selection_to_string().unwrap_or_default();
                if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
                    self.search.old = true;
                    self.search.add(line);
                }
                self.search.open(open.tabs.active());
            }
            Shortcut::Find => self.search.open(open.tabs.active()),
            Shortcut::FindNext { .. } if self.search.text.is_empty() => self.search.open(open.tabs.active()),
            Shortcut::FindNext { up } => self.go(if up { Way::Up } else { Way::Down }),
            Shortcut::Help => self.help = !help,
            Shortcut::About => self.show_note(concat!("mterm ", env!("CARGO_PKG_VERSION"), " · github.com/Wathon/mterm").to_owned(), Duration::from_secs(6)),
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
        // While you hold a key that mterm used itself, and when you let go, it does nothing else.
        let own = action != Action::Press && self.own_key == Some(event.physical_key);
        if action == Action::Release && own {
            self.own_key = None;
            return;
        }
        if let Some(shortcut) = keys::shortcut(&press, mode, selected) {
            if action == Action::Press || action == Action::Repeat && shortcut.repeats() {
                self.own_key = Some(event.physical_key);
                self.run(shortcut, events);
            }
            return;
        }
        let searching = self.search.pane.is_some();
        match keys::encode(&press, mode) {
            Some(bytes) if action == Action::Release && !searching => pane.send(bytes),
            _ if action == Action::Release => {}
            _ if self.menu.is_some() && !own => self.menu_key(&event.logical_key, event.physical_key, events),
            Some(_) if self.help && !own => {
                // Only close it. It may hide a question that this key would answer.
                self.help = false;
                self.own_key = Some(event.physical_key);
                self.dirty = true;
            }
            _ if searching && !own => {
                self.search_key(&press);
                // Did it close the field?
                self.own_key = self.search.pane.is_none().then_some(event.physical_key);
            }
            Some(bytes) if !own => self.type_text(bytes),
            _ => {}
        }
    }

    /// The button of the title bar under the mouse.
    fn button_under_mouse(&self) -> Option<Button> {
        let open = self.open.as_ref().filter(|_| self.mouse_inside)?;
        header::button_at(open.bar(), open.scale(), self.mouse.x, self.mouse.y)
    }

    /// The edge of the window under the mouse, if you are not busy with something else.
    fn edge_under_mouse(&self) -> Option<ResizeDirection> {
        let free = self.grip.is_none() && self.held.is_none() && !self.selecting && self.menu.is_none() && self.mouse_inside;
        self.open.as_ref().filter(|_| free)?.edge_at(self.mouse.x, self.mouse.y)
    }

    /// A key while the menu is open. One that the menu does not know closes it, and no more.
    fn menu_key(&mut self, key: &Key, physical: PhysicalKey, events: &ActiveEventLoop) {
        let (Some(menu), Some(open)) = (&mut self.menu, &self.open) else { return };
        match key {
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight) => menu.step(true, open.now()),
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => menu.step(false, open.now()),
            Key::Named(NamedKey::Enter) => {
                self.own_key = Some(physical);
                return self.choose(events);
            }
            // Not a key that only changes others, such as Ctrl for a shortcut.
            Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::AltGraph | NamedKey::Super | NamedKey::Meta | NamedKey::CapsLock) => return,
            _ => (self.menu, self.own_key) = (None, Some(physical)),
        }
        self.dirty = true;
    }

    /// Do what the chosen item of the menu says, if it is of use now.
    fn choose(&mut self, events: &ActiveEventLoop) {
        let (Some(menu), Some(open)) = (&self.menu, &self.open) else { return };
        if let Some(action) = menu.action(open.now()) {
            // The menu stays for the size of the text, so that you can go on.
            let stays = matches!(action, Shortcut::BiggerText | Shortcut::SmallerText | Shortcut::NormalText);
            let menu = self.menu.take().filter(|_| stays);
            self.run(action, events);
            self.menu = menu;
        }
    }

    /// Press a button on the title bar or an edge of the window, or while the menu is open. The
    /// answer is whether that was all it was for.
    fn press_frame(&mut self, button: MouseButton) -> bool {
        // The desktop may have kept the end of the last press.
        self.grip.take_if(|grip| matches!(grip, Grip::Desktop));
        let (x, y, left) = (self.mouse.x, self.mouse.y, button == MouseButton::Left);
        let (edge, on) = (self.edge_under_mouse().filter(|_| left), self.button_under_mouse());
        let Some(open) = &self.open else { return false };
        if let Some(menu) = &self.menu {
            // In the menu, letting go of the button is what counts.
            if !menu.contains(x, y) {
                self.menu = None;
            }
            self.grip = Some(Grip::Done);
        } else if let Some(edge) = edge {
            _ = open.window.drag_resize_window(edge);
            self.grip = Some(Grip::Desktop);
        } else if !open.bar().contains(x, y) {
            return false;
        } else {
            self.grip = Some(Grip::Done);
            match on {
                Some(Button::Menu) if left => self.menu = Some(Menu::default()),
                Some(on) if left => self.grip = Some(Grip::Button(on)),
                Some(_) => {}
                None if button == MouseButton::Right => {
                    open.window.show_window_menu(self.mouse);
                    self.grip = Some(Grip::Desktop);
                }
                None if left && self.title_click.take().is_some_and(|last| last.elapsed() < Duration::from_millis(400)) => open.window.set_maximized(!open.maximized),
                None if left => {
                    self.title_click = Some(Instant::now());
                    self.grip = Some(Grip::Title(self.mouse));
                }
                None => {}
            }
            self.help = false;
        }
        self.dirty = true;
        true
    }

    /// You let go of a button in the title bar.
    fn use_button(&mut self, button: Button, events: &ActiveEventLoop) {
        let Some(open) = &self.open else { return };
        match button {
            Button::NewTab => self.run(Shortcut::NewTab, events),
            Button::Menu => {}
            Button::Minimize => open.window.set_minimized(true),
            Button::Maximize => open.window.set_maximized(!open.maximized),
            Button::Close => self.close_window(events),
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

    /// The link under the mouse, while you hold Ctrl. Nothing that a click would do first may be in
    /// the way.
    fn link_under_mouse(&self) -> Option<(Id, Link)> {
        let open = self.open.as_ref()?;
        let (x, y) = (self.mouse.x, self.mouse.y);
        let ready = self.focused && self.mouse_inside && self.mods.control_key() && self.grip.is_none() && self.held.is_none() && !self.selecting;
        let covered = self.help || self.menu.is_some() || open.edge_at(x, y).is_some() || self.search.pane.is_some() && self.search.area.contains(x, y) || open.tabs.line_at(x, y, open.room()).is_some();
        if !ready || covered {
            return None;
        }
        let (id, view, ..) = self.under_mouse()?;
        Some((id, links::at(&open.panes[&id].engine.lock(), view)?))
    }

    /// Show what the mouse would do here: open a link, or move a line between panes.
    fn look_under_mouse(&mut self) {
        let link = self.link_under_mouse();
        self.dirty |= link != self.link;
        self.link = link;
        let edge = self.edge_under_mouse();
        let Some(open) = &self.open else { return };
        let pointer = match open.tabs.line_at(self.mouse.x, self.mouse.y, open.room()) {
            _ if self.link.is_some() => CursorIcon::Pointer,
            _ if self.menu.is_some() => CursorIcon::Default,
            _ if edge.is_some() => edge.map_or(CursorIcon::Default, CursorIcon::from),
            Some((_, true)) => CursorIcon::ColResize,
            Some((_, false)) => CursorIcon::RowResize,
            None => CursorIcon::Default,
        };
        if pointer != std::mem::replace(&mut self.pointer, pointer) {
            open.window.set_cursor(pointer);
        }
    }

    /// Open the link that is shown under the mouse. The answer is whether there is one.
    fn open_link(&mut self) -> bool {
        let (Some(open), Some((_, link))) = (&self.open, &self.link) else { return false };
        if self.opened_link.is_none_or(|at| at.elapsed() > OPEN_AGAIN) {
            self.opened_link = Some(Instant::now());
            if let Err(e) = links::open(&link.address, front::token(&open.window)) {
                self.show_note(format!("Could not open the link: {e}"), Duration::from_secs(4));
            }
        }
        true
    }

    /// Tell a program such as vim or htop about the mouse.
    fn report_mouse(&self, button: u8, pressed: bool) -> bool {
        let (Some(open), Some((id, view, ..))) = (&self.open, self.under_mouse()) else { return false };
        let mode = open.panes[&id].mode();
        if !mode.intersects(TermMode::MOUSE_MODE) || !mode.contains(TermMode::SGR_MOUSE) || self.own_mouse() {
            return false;
        }
        // With the right button, Ctrl only says that the click is for the program.
        let mods = if matches!(button, 2 | 34) { self.mods - ModifiersState::CONTROL } else { self.mods };
        open.panes[&id].send(keys::mouse(button, pressed, mods, view.column.0, view.line));
        true
    }

    /// Copy the text that you see selected, and take the selection away. If there is none, paste.
    /// The answer is no if the click is for the program in the pane.
    fn right_click(&mut self) -> bool {
        let (Some(open), Some((id, ..))) = (&self.open, self.under_mouse()) else { return false };
        let selected = {
            let mut term = open.panes[&id].engine.lock();
            let text = term.selection_to_string().filter(|text| !text.is_empty() && find::in_sight(&term));
            term.selection = None;
            text
        };
        self.dirty = true;
        if let Some(text) = selected {
            self.copy_text(text);
            return true;
        }
        // What you selected in a program, such as Claude Code, is not known here. So that this
        // does not paste when you want to copy, the program gets the first click after that.
        let marked = self.marked.take() == Some(id);
        let uses_mouse = open.panes[&id].mode().intersects(TermMode::MOUSE_MODE);
        if uses_mouse && !self.own_mouse() && (marked || self.mods.control_key()) {
            return false;
        }
        self.paste();
        true
    }

    /// Use a button on what is not text: the tabs, and the lines between panes. Pressing it in
    /// a pane gives that pane the keyboard, and the pane then uses the button as well.
    fn take_hold(&mut self, button: MouseButton, events: &ActiveEventLoop) {
        if self.press_frame(button) {
            return;
        }
        let under = self.under_mouse();
        let Some(open) = &mut self.open else { return };
        let (names, room) = open.areas();
        let (x, y) = (self.mouse.x, self.mouse.y);
        // A click closes the help. It also closes the search, unless it is on the field.
        let help = std::mem::take(&mut self.help);
        if help || self.search.pane.is_some() && self.search.area.contains(x, y) {
            self.grip = Some(Grip::Done);
            self.dirty = true;
            if !help && button == MouseButton::Right {
                self.paste();
            }
            return;
        }
        self.search.pane = None;
        if let Some(tab) = open.tabs.name_places(names).iter().position(|area| area.contains(x, y)) {
            self.grip = Some(Grip::Done);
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
        if let (Some(Grip::Button(on)), false, MouseButton::Left) = (&self.grip, pressed, button) {
            let on = *on;
            self.grip = None;
            if self.button_under_mouse() == Some(on) {
                self.use_button(on, events);
            }
            self.look_under_mouse();
            return;
        }
        // You can also press on the button for the menu, go to an item and let go there.
        if let (Some(menu), false, MouseButton::Left) = (&mut self.menu, pressed, button) {
            if menu.contains(self.mouse.x, self.mouse.y) {
                menu.point(self.mouse.x, self.mouse.y);
                self.choose(events);
            }
        }
        if self.grip.is_some() {
            self.grip = self.grip.take().filter(|_| pressed);
            return;
        }
        let free = pressed && self.held.is_none() && !self.selecting;
        if free && (button == MouseButton::Right && self.right_click() || button == MouseButton::Left && self.open_link()) {
            self.grip = Some(Grip::Done);
            return;
        }
        if pressed {
            self.held = Some(number);
        }
        let under = self.under_mouse();
        if let (true, MouseButton::Left, Some((.., point, _))) = (pressed, button, under) {
            let (count, last, at) = self.clicks;
            let again = at == point && last.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
            self.clicks = (if again { count % 3 + 1 } else { 1 }, Some(Instant::now()), point);
        }
        let used = !self.selecting && self.report_mouse(number, pressed);
        if !pressed {
            self.held = None;
        }
        if button != MouseButton::Left {
            return;
        }
        if used {
            // Dragging or a double click selects something in most programs.
            self.marked = under.filter(|under| self.clicks.0 > 1 || self.clicks.2 != under.2).map(|under| under.0);
            return;
        }
        self.selecting = pressed;
        let (Some(open), Some((id, _, point, side)), true) = (&self.open, under, pressed) else { return };
        let kind = [SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][usize::from(self.clicks.0 - 1)];
        open.panes[&id].engine.lock().selection = Some(Selection::new(kind, point, side));
        self.dirty = true;
    }

    fn mouse_moved(&mut self, to: PhysicalPosition<f64>) {
        let (before, button_before) = (self.under_mouse(), self.button_under_mouse());
        (self.mouse, self.mouse_inside) = (to, true);
        self.look_under_mouse();
        self.dirty |= self.button_under_mouse() != button_before;
        if let Some(menu) = &mut self.menu {
            self.dirty |= menu.point(to.x, to.y);
            return;
        }
        if let (Some(Grip::Title(from)), Some(open)) = (&self.grip, &self.open) {
            if (to.x - from.x).hypot(to.y - from.y) > 4.0 * f64::from(open.scale()) {
                _ = open.window.drag_window();
                (self.grip, self.title_click) = (Some(Grip::Desktop), None);
            }
            return;
        }
        let under = self.under_mouse();
        let Some(open) = &mut self.open else { return };
        let room = open.room();
        if let Some(Grip::Line(line)) = self.grip {
            open.tabs.drag_line(line, (to.x, to.y), room);
            return self.arrange();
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
        let (Some(open), Some((id, ..)), None) = (&self.open, self.under_mouse(), &self.menu) else { return };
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
        // What is under the mouse may have changed without the mouse.
        self.look_under_mouse();
        let lit = if self.menu.is_some() { Some(Button::Menu) } else { self.button_under_mouse() };
        let Some(open) = &mut self.open else { return };
        self.dirty = false;
        self.drawn = Instant::now();
        let (names, room) = open.areas();
        let (Some(w), Some(h)) = (NonZeroU32::new(open.size.width), NonZeroU32::new(open.size.height)) else { return };
        let (pad, size, active) = (open.padding(), open.font_size(), open.tabs.active());
        let searching = self.search.pane.is_some();
        let mut frames = Vec::new();
        for (id, area) in open.tabs.places(room) {
            let typing = id == active && !searching;
            let search = (id == active && searching).then_some(&*self.search.text);
            let link = self.link.as_ref().filter(|link| link.0 == id).map_or(&[][..], |link| &link.1.places);
            let frame = open.panes[&id].frame(id == active, self.focused && !searching, if typing { &self.composing } else { "" }, search, link);
            if typing {
                open.show_input_method(area, (pad, pad), &frame);
            }
            frames.push((area, frame));
        }
        // The search field is one line of text, in the middle of its height.
        let middle = (pad, (pad / 2.0).floor());
        let field = searching.then(|| {
            self.search.area = open.search_area();
            self.search.count(&open.active().engine.lock());
            let columns = open.grid(self.search.area).columns;
            let frame = screen::search_frame(columns, &self.search.text, self.search.old, &self.search.count, self.focused, &self.composing);
            open.show_input_method(self.search.area, middle, &frame);
            frame
        });
        let edges = if open.tabs.covering() { room.outline().to_vec() } else { open.tabs.lines(room).into_iter().map(|line| line.0).collect() };
        let mut labels = Vec::new();
        if names.height > 0 {
            for (tab, (area, id)) in open.tabs.name_places(names).into_iter().zip(open.tabs.names()).enumerate() {
                let name = format!("{} {}", tab + 1, open.panes[&id].name());
                labels.push((area, Label { name, status: open.status(tab) }));
            }
        }

        let (bar, now, scale) = (open.bar(), open.now(), open.scale());
        let folder = open.active().path().map(|path| visible(&path)).unwrap_or_default();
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
        for (tab, (area, label)) in labels.iter().enumerate() {
            canvas.area = *area;
            screen::draw_tab(&mut canvas, &mut self.text, &open.metrics, size, pad, label, tab == open.tabs.shown());
        }
        if let Some((_, link)) = &self.link {
            canvas.area = room;
            let down = self.mouse.y < f64::from(room.y + room.height) - 3.0 * f64::from(open.metrics.cell_height);
            screen::draw_address(&mut canvas, &mut self.text, &open.metrics, size, pad, &link.address, down);
        }
        if let Some(field) = &field {
            screen::draw_box(&mut canvas, self.search.area);
            screen::draw(&mut canvas, &mut self.text, &open.metrics, size, middle, field);
        }
        if let Some((note, _)) = &self.note {
            // Leave the search field free.
            let down = if searching { self.search.area.height } else { 0 };
            canvas.area = Area { y: room.y + down, height: room.height.saturating_sub(down), ..room };
            screen::draw_note(&mut canvas, &mut self.text, &open.metrics, size, pad, note);
        }
        if self.help {
            canvas.area = room;
            screen::draw_help(&mut canvas, &mut self.text, size);
        }
        if bar.height > 0 {
            let look = header::Look { title: &open.title, folder: &folder, lit, focused: self.focused, maximized: open.maximized };
            header::draw_bar(&mut canvas, &mut self.text, bar, scale, &look);
        }
        if !open.full && !open.maximized {
            for edge in (Area { height: open.size.height, ..bar }).outline() {
                canvas.area = edge;
                canvas.clear(settings::LINE);
            }
        }
        if let Some(menu) = &mut self.menu {
            canvas.area = Area { y: bar.height, height: open.size.height - bar.height, ..bar };
            let button = header::places(bar, scale).into_iter().find(|place| place.0 == Button::Menu).map_or(bar, |place| place.1);
            menu.draw(&mut canvas, &mut self.text, scale, button.x + button.width / 2, now);
        }
        open.window.pre_present_notify();
        let _ = buffer.present();
    }

    fn open_window(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let look = Window::default_attributes()
            .with_title("mterm")
            // The desktop uses this name to find mterm.desktop, and with it the icon.
            .with_name("mterm", "mterm")
            .with_inner_size(LogicalSize::new(settings::WINDOW.0, settings::WINDOW.1))
            .with_min_inner_size(LogicalSize::new(settings::SMALLEST.0, settings::SMALLEST.1))
            // mterm has its own title bar.
            .with_decorations(false);
        self.clipboard = Clipboard::new(events);
        let window = Rc::new(events.create_window(look).map_err(|e| e.to_string())?);
        self.clipboard.wait();
        window.set_ime_allowed(true);
        let context = softbuffer::Context::new(events.owned_display_handle()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let metrics = self.text.metrics(settings::FONT_SIZE * window.scale_factor() as f32);
        let (size, text_size) = (window.inner_size(), settings::FONT_SIZE);
        let mut open = Open { window, title: "mterm".into(), surface, size, full: false, maximized: false, metrics, text_size, tabs: Tabs::new(0), panes: BTreeMap::new(), opened: 1 };
        let listener = Listener { pane: 0, to: self.proxy.clone() };
        let pane = Pane::start(listener, open.grid(open.room()), &open.metrics, None).map_err(|e| format!("Could not start your shell: {e}"))?;
        open.panes.insert(0, pane);
        self.open = Some(open);
        Ok(())
    }
}

impl ApplicationHandler<Signal> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() {
            if let Err(e) = self.open_window(events) {
                fail(&e);
            }
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, signal: Signal) {
        let Some(open) = &mut self.open else { return };
        let (id, event) = match signal {
            Signal::Engine(id, event) => (id, event),
            Signal::Status(id) => {
                if let Some(pane) = open.panes.get(&id) {
                    pane.status.lock().changed = false;
                    self.arrange();
                }
                return;
            }
            Signal::Desktop(reply) => {
                self.notice.hear(reply);
                return self.follow_click();
            }
        };
        // A pane that was just closed can still have something to say.
        let Some(pane) = open.panes.get_mut(&id) else { return };
        match event {
            Event::Wakeup => {
                self.dirty |= open.tabs.places(Area::default()).iter().any(|place| place.0 == id);
                if self.look_at.is_none() && !pane.status.lock().is_empty() {
                    self.look_at = Some(Instant::now() + LOOK_LATER);
                }
            }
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
                self.copied = Some(text);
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
                self.focus_changed = Instant::now();
                self.menu = None;
                if let Some(open) = self.open.as_ref().filter(|_| on) {
                    // The tabs show you what is new.
                    open.panes.values().for_each(|pane| pane.status.lock().news = None);
                }
                self.follow_click();
                self.held_before.clear();
                self.own_key = None;
                self.heard_keys = false;
                self.arrange();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.mods = mods.state();
                self.look_under_mouse();
            }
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
                if self.search.pane.is_some() {
                    self.search_for(&text);
                } else {
                    self.type_text(text.into_bytes());
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.mouse_moved(position),
            // The desktop is done with moving the window.
            WindowEvent::CursorEntered { .. } => _ = self.grip.take_if(|grip| matches!(grip, Grip::Desktop)),
            WindowEvent::CursorLeft { .. } => {
                self.dirty |= self.button_under_mouse().is_some();
                self.mouse_inside = false;
                self.look_under_mouse();
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button, events),
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let next = self.drawn + FRAME_TIME;
        self.dirty |= self.note.take_if(|note| Instant::now() >= note.1).is_some();
        self.dirty |= self.search.next_count().is_some_and(|at| Instant::now() >= at);
        self.forget_programs();
        // The next drawing counts anyway. A hidden window may not draw for a long time.
        let count = self.search.next_count().filter(|_| !self.dirty);
        let later = [self.tell_desktop(), self.tell_news(), self.look_at, self.note.as_ref().map(|note| note.1), count];
        let idle = later.into_iter().flatten().min().map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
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
        self.notice.remove();
        if let Some(open) = &self.open {
            open.panes.values().for_each(Pane::stop);
        }
    }
}
