//! Starts the shell and connects it to the terminal engine.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs, io};

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite, Pty};
use alacritty_terminal::vte::ansi::{ClearMode, Handler};
use polling::{PollMode, Poller};
use winit::event_loop::EventLoopProxy;

use crate::status::{self, Ear, Message, Status};
use crate::tabs::Id;
use crate::{Signal, settings};

/// Passes on what happens in one pane.
#[derive(Clone)]
pub struct Listener {
    pub pane: Id,
    pub to: EventLoopProxy<Signal>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.to.send_event(Signal::Engine(self.pane, event));
    }
}

/// The connection to a shell, for the engine. The engine knows nothing of what programs say about
/// their work, so we listen to everything first.
struct Connection {
    pty: Pty,
    ear: ListeningReader,
}

struct ListeningReader {
    file: File,
    ear: Ear,
    status: Arc<FairMutex<Status>>,
    /// The shell's process id.
    shell: u32,
    listener: Listener,
}

impl Read for ListeningReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        let (mut asked, mut changed) = (false, false);
        self.ear.listen(&buffer[..count], |message| {
            asked |= message == Message::Question;
            changed |= self.status.lock().hear(message, || front(self.shell));
        });
        if asked {
            self.listener.send_event(Event::PtyWrite(status::ANSWER.to_owned()));
        }
        if changed {
            let _ = self.listener.to.send_event(Signal::Status(self.listener.pane));
        }
        Ok(count)
    }
}

impl EventedReadWrite for Connection {
    type Reader = ListeningReader;
    type Writer = File;

    /// One of the three places with unsafe code in this project. The engine asks for a function
    /// like this, and this one only calls the engine's own.
    #[allow(unsafe_code)]
    unsafe fn register(&mut self, poller: &Arc<Poller>, interest: polling::Event, mode: PollMode) -> io::Result<()> {
        // SAFETY: the engine promises us what its own function needs: `self` and what is in it
        // stay until it calls `deregister`.
        unsafe { self.pty.register(poller, interest, mode) }
    }
    fn reregister(&mut self, poller: &Arc<Poller>, interest: polling::Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poller, interest, mode)
    }
    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poller)
    }
    fn reader(&mut self) -> &mut ListeningReader {
        &mut self.ear
    }
    fn writer(&mut self) -> &mut File {
        self.pty.writer()
    }
}

impl EventedPty for Connection {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for Connection {
    fn on_resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

pub type Engine = Arc<FairMutex<Term<Listener>>>;

/// Select everything on the screen and in the history.
pub fn select_all<L: EventListener>(term: &mut Term<L>) {
    let grid = term.grid();
    let (first, mut last) = (grid.topmost_line(), grid.bottommost_line());
    while last > first && grid[last].is_clear() {
        last -= 1;
    }
    let mut all = Selection::new(SelectionType::Simple, Point::new(first, Column(0)), Side::Left);
    all.update(Point::new(last, grid.last_column()), Side::Right);
    term.selection = Some(all);
}

/// Clear the screen and the history. The line you are typing on stays, and moves to the top.
pub fn clear<L: EventListener>(term: &mut Term<L>) {
    // Programs that fill the screen, such as vim, draw all of it themselves.
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return;
    }
    let grid = term.grid();
    let mut above = grid.cursor.point.line.0;
    // A long line covers several rows. Keep all of them.
    while above > 0 && grid[Line(above - 1)][grid.last_column()].flags.contains(Flags::WRAPLINE) {
        above -= 1;
    }
    term.scroll_up(above as usize);
    term.grid_mut().cursor.point.line -= above;
    term.clear_screen(ClearMode::Saved);
}

/// Your saved default shell. $SHELL can be out of date until you log in again.
fn saved_shell() -> Option<String> {
    let user = env::var("USER").ok()?;
    let accounts = fs::read_to_string("/etc/passwd").ok()?;
    let line = accounts.lines().find(|l| l.split(':').next() == Some(&user))?;
    line.rsplit(':').next().filter(|s| s.starts_with('/')).map(str::to_owned)
}

/// The folder a shell is in now.
pub fn folder(shell: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{shell}/cwd")).ok().filter(|folder| folder.is_dir())
}

/// The number of the program running in front of a shell, if there is one.
pub fn front(shell: u32) -> Option<u32> {
    front_group(&fs::read_to_string(format!("/proc/{shell}/stat")).ok()?)
}

/// The name of the program running in front of a shell, if there is one.
pub fn running(shell: u32) -> Option<String> {
    let name = fs::read_to_string(format!("/proc/{}/comm", front(shell)?)).unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    Some(if name.is_empty() { "A program".to_owned() } else { name })
}

/// Find what is in front of a shell from its line in /proc. None means the shell itself.
fn front_group(stat: &str) -> Option<u32> {
    // The shell's name comes first, in brackets, and may hold spaces and brackets of its own.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let (own, front) = (*fields.get(2)?, *fields.get(5)?);
    // Without a program to wait for, the last number is the shell's own, or -1.
    front.parse().ok().filter(|_| front != own)
}

/// Start the shell in a folder, or else where mterm was started. The number is the shell's
/// process id. `status` keeps what the programs in it say about their work.
pub fn start(listener: Listener, size: Size, window: WindowSize, folder: Option<PathBuf>, status: Arc<FairMutex<Status>>) -> io::Result<(Engine, Notifier, u32)> {
    let config = Config {
        scrolling_history: settings::SCROLLBACK,
        // Programs, including ones on servers you connect to, may put text on the clipboard but
        // not read it. `App::user_event` allows this only in the pane that has the keyboard.
        osc52: Osc52::OnlyCopy,
        kitty_keyboard: true,
        ..Config::default()
    };
    let engine = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));

    let mut vars = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "mterm".to_owned()),
        // The engine can hold back half-drawn screens, but Claude Code does not detect that here.
        ("CLAUDE_CODE_FORCE_SYNC_OUTPUT".to_owned(), "1".to_owned()),
    ]);
    let language = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| env::var(k).ok().filter(|v| !v.is_empty()));
    if !language.is_some_and(|l| l.to_lowercase().replace('-', "").contains("utf8")) {
        vars.insert("LC_ALL".into(), "C.UTF-8".into());
    }
    let options = tty::Options {
        shell: saved_shell().map(|s| tty::Shell::new(s, Vec::new())),
        working_directory: folder.or_else(|| env::current_dir().ok()).or_else(env::home_dir),
        env: vars,
        ..tty::Options::default()
    };
    let pty = tty::new(&options, window, 0)?;
    let shell = pty.child().id();
    let ear = ListeningReader { file: pty.file().try_clone()?, ear: Ear::default(), status, shell, listener: listener.clone() };
    let events = EventLoop::new(engine.clone(), listener, Connection { pty, ear }, false, false)?;
    let notifier = Notifier(events.channel());
    events.spawn();
    Ok((engine, notifier, shell))
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;

    /// A terminal with 4 rows of 10 columns, after a program has printed something.
    fn printed(text: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &Size { columns: 10, rows: 4 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }
    fn everything(term: &mut Term<VoidListener>) -> String {
        select_all(term);
        term.selection_to_string().unwrap_or_default()
    }

    #[test]
    fn selects_the_history_too_but_not_the_empty_rows() {
        assert_eq!(everything(&mut printed("1\r\n2\r\n3\r\n4\r\n5\r\n6")), "1\n2\n3\n4\n5\n6");
        assert_eq!(everything(&mut printed("မာ\r\n\r\nb")), "မာ\n\nb");
        assert_eq!(everything(&mut printed("")).trim(), "");
    }

    #[test]
    fn clearing_keeps_the_line_you_are_typing_on() {
        let mut term = printed("1\r\n2\r\n3\r\n4\r\n5\r\n$ a long command");
        term.scroll_display(alacritty_terminal::grid::Scroll::Top);
        clear(&mut term);
        assert_eq!(everything(&mut term), "$ a long command");
        assert_eq!(term.grid().cursor.point, Point::new(Line(1), Column(6)));
        assert_eq!((term.grid().history_size(), term.grid().display_offset()), (0, 0));
        clear(&mut term);
        assert_eq!(everything(&mut term), "$ a long command");
    }

    #[test]
    fn clearing_leaves_full_screen_programs_alone() {
        let mut term = printed("1\r\n2\x1b[?1049h\x1b[Hvim\r\n~\r\n~");
        clear(&mut term);
        assert_eq!(everything(&mut term), "vim\n~\n~");
    }

    #[test]
    fn knows_when_a_program_is_running() {
        assert_eq!(front_group("410 (bash) S 400 410 410 34817 410 4194304"), None);
        assert_eq!(front_group("410 (bash) S 400 410 410 34817 522 4194304"), Some(522));
        assert_eq!(front_group("410 (a) b (c) S 400 410 410 34817 522 4194304"), Some(522));
        assert_eq!(front_group("410 (bash) S 400 410 410 0 -1 4194304"), None);
        assert_eq!(front_group(""), None);
    }
}
