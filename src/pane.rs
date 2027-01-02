//! One pane: a shell, and the terminal engine that keeps what it shows.

use std::borrow::Cow;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{Msg, Notifier};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape as EngineCursor, NamedColor, Rgb};

use crate::find::{self, Place};
use crate::screen::{Cell, CursorShape, Frame, Look, mix};
use crate::settings;
use crate::shell::{self, Engine, Listener, Size};
use crate::status::Status;
use crate::text::Metrics;

pub struct Pane {
    pub engine: Engine,
    shell: Notifier,
    /// The shell's process id.
    pub shell_id: u32,
    pub size: Size,
    /// What the shell, or a program in it, calls itself.
    pub title: Option<String>,
    /// What the programs in here say about their work.
    pub status: Arc<FairMutex<Status>>,
}

pub fn window_size(size: Size, m: &Metrics) -> WindowSize {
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

impl Pane {
    pub fn start(listener: Listener, size: Size, m: &Metrics, folder: Option<PathBuf>) -> io::Result<Self> {
        let status = Arc::new(FairMutex::new(Status::default()));
        let (engine, shell, shell_id) = shell::start(listener, size, window_size(size, m), folder, Arc::clone(&status))?;
        Ok(Pane { engine, shell, shell_id, size, title: None, status })
    }

    /// End the shell. The programs in it end too, as when a window closes.
    pub fn stop(&self) {
        let _ = self.shell.0.send(Msg::Shutdown);
    }

    pub fn resize(&mut self, size: Size, m: &Metrics) {
        self.size = size;
        self.engine.lock().resize(size);
        self.shell.on_resize(window_size(size, m));
    }

    pub fn mode(&self) -> TermMode {
        *self.engine.lock().mode()
    }

    pub fn send(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.shell.notify(bytes);
    }

    /// The name for its tab: the title, or else the folder it is in.
    pub fn name(&self) -> String {
        self.title.clone().or_else(|| self.folder()).unwrap_or_else(|| "mterm".to_owned())
    }

    /// The last part of the folder it is in.
    pub fn folder(&self) -> Option<String> {
        let folder = shell::folder(self.shell_id)?;
        let home = std::env::home_dir().is_some_and(|home| home == folder);
        let last = folder.file_name().unwrap_or(folder.as_os_str());
        Some(if home { "~".to_owned() } else { last.to_string_lossy().into_owned() })
    }

    /// The folder it is in, from your home on.
    pub fn path(&self) -> Option<String> {
        let folder = shell::folder(self.shell_id)?;
        let inside = std::env::home_dir().and_then(|home| folder.strip_prefix(home).ok().map(|inside| std::path::Path::new("~").join(inside)));
        // Without the "/" that joining nothing leaves at the end.
        Some(inside.unwrap_or(folder).to_string_lossy().trim_end_matches('/').to_owned()).map(|path| if path.is_empty() { "/".to_owned() } else { path })
    }

    /// Forget what programs said that have ended since. The answer is whether there were any.
    pub fn forget_programs(&self) -> bool {
        let mut status = self.status.lock();
        !status.is_empty() && status.check(shell::front(self.shell_id))
    }

    /// A colour that a program asks about.
    pub fn colour(&self, i: usize) -> Rgb {
        let c = self.engine.lock().colors()[i].map_or_else(|| numbered_colour(i), pack);
        Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }
    }

    /// The cell at some pixels from the first letter: its place on screen, its place in the
    /// history, and which half.
    pub fn cell_at(&self, x: f64, y: f64, m: &Metrics) -> (Point<usize>, Point, Side) {
        let (x, y, cw) = (x.max(0.0), y.max(0.0), f64::from(m.cell_width));
        let col = ((x / cw) as usize).min(self.size.columns - 1);
        let row = ((y / f64::from(m.cell_height)) as usize).min(self.size.rows - 1);
        let side = if x - col as f64 * cw > cw / 2.0 { Side::Right } else { Side::Left };
        let view = Point::new(row, Column(col));
        let offset = self.engine.lock().grid().display_offset();
        (view, viewport_to_point(offset, view), side)
    }

    /// Copy what is on screen out of the engine, so the shell is not held up while we draw.
    /// Text fades in every pane but the active one, to show where your typing goes. `search` is
    /// a text to mark in all places, and `link` is the text of a link to underline.
    pub fn frame(&self, active: bool, focused: bool, composing: &str, search: Option<&str>, link: &[Place]) -> Frame {
        let term = self.engine.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let mut found = search.map_or(Vec::new(), |text| find::in_view(&term, text)).into_iter().peekable();
        let here = find::selected(&term);
        let mut link = link.iter().peekable();
        let faded = |c: u32| if active { c } else { mix(c, settings::BACKGROUND, settings::FADE) };
        let mut frame = Frame {
            columns: self.size.columns,
            cells: Vec::with_capacity(self.size.columns * self.size.rows),
            cursor: None,
            typing_at: None,
            composing: composing.to_owned(),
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
            while found.next_if(|place| place.1 < item.point).is_some() {}
            let selected = if let Some(place) = found.peek().filter(|place| place.0 <= item.point) {
                // Mixed, so that you can read dark and light letters on it.
                Some(mix(bg, settings::FOUND, if here == Some(*place) { settings::FOUND_HERE } else { settings::FOUND_ELSEWHERE }))
            } else {
                content.selection.filter(|s| s.contains(item.point)).map(|_| settings::SELECTION)
            };
            while link.next_if(|place| place.1 < item.point).is_some() {}
            let linked = link.peek().is_some_and(|place| place.0 <= item.point);
            let hidden = flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN);
            frame.cells.push(Cell {
                letter: if hidden { ' ' } else { cell.c },
                marks: if hidden { Vec::new() } else { cell.zerowidth().unwrap_or_default().to_vec() },
                look: Look {
                    colour: faded(fg),
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: linked || flags.intersects(Flags::ALL_UNDERLINES),
                    strike: flags.contains(Flags::STRIKEOUT),
                },
                background: faded(bg),
                selected: selected.map(faded),
                wide: flags.contains(Flags::WIDE_CHAR),
            });
        }
        let row = content.cursor.point.line.0 + offset;
        let shape = match content.cursor.shape {
            EngineCursor::Hidden => None,
            _ if !(active && focused) => Some(CursorShape::Outline),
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
}
