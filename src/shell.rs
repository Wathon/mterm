//! Starts the shell and connects it to the terminal engine.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs, io};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, Term};
use alacritty_terminal::tty;
use winit::event_loop::EventLoopProxy;

use crate::settings;

#[derive(Clone)]
pub struct Listener(pub EventLoopProxy<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.send_event(event);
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

/// Start the shell in the folder mterm was started from. The number is the shell's process id.
pub fn start(listener: Listener, size: Size, window: WindowSize) -> io::Result<(Engine, Notifier, u32)> {
    let config = Config {
        scrolling_history: settings::SCROLLBACK,
        // Programs, including ones on servers you connect to, may put text on the clipboard but
        // not read it. `App::user_event` allows this only while the window is focused.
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
        working_directory: env::current_dir().ok().or_else(env::home_dir),
        env: vars,
        ..tty::Options::default()
    };
    let pty = tty::new(&options, window, 0)?;
    let shell = pty.child().id();
    let events = EventLoop::new(engine.clone(), listener, pty, false, false)?;
    let notifier = Notifier(events.channel());
    events.spawn();
    Ok((engine, notifier, shell))
}
