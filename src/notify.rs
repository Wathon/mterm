//! Notifications on the desktop.
//!
//! Desktops show them for programs that ask over D-Bus, a line between programs on the same
//! computer. This speaks just enough of it to show one notification and take it away again:
//! https://dbus.freedesktop.org/doc/dbus-specification.html
//! https://specifications.freedesktop.org/notification-spec/latest/

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use winit::event_loop::EventLoopProxy;

use crate::Signal;
use crate::tabs::Id;

/// A click on a notification does two things: it closes, and the window comes forward. We hear
/// of them one after the other, in any order, but never this far apart.
pub const CLICK: Duration = Duration::from_secs(1);

const DESKTOP: (&str, &str) = ("org.freedesktop.Notifications", "/org/freedesktop/Notifications");
const BUS: (&str, &str) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");

/// What the desktop tells us.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// It shows what we asked for in this request, and gave it a number.
    Shown { request: u32, number: u32 },
    /// The user closed this notification, or clicked on it.
    Closed { number: u32 },
}

/// The notification of this window. There is never more than one.
pub struct Notice {
    to: EventLoopProxy<Signal>,
    line: Option<UnixStream>,
    requests: u32,
    shown: Option<Shown>,
}

struct Shown {
    pane: Id,
    title: String,
    text: String,
    request: u32,
    /// None until the desktop tells us.
    number: Option<u32>,
    closed: Option<Instant>,
}

impl Notice {
    pub fn new(to: EventLoopProxy<Signal>) -> Self {
        Notice { to, line: None, requests: 0, shown: None }
    }

    /// The pane it is about, also after you closed it.
    pub fn pane(&self) -> Option<Id> {
        self.shown.as_ref().map(|shown| shown.pane)
    }

    /// Whether this is what it says, also after you closed it.
    pub fn shows(&self, pane: Id, title: &str, text: &str) -> bool {
        self.shown.as_ref().is_some_and(|shown| (shown.pane, &*shown.title, &*shown.text) == (pane, title, text))
    }

    /// Show something new. If the desktop has no notifications, nothing happens.
    pub fn show(&mut self, pane: Id, title: String, text: String) {
        let number = self.shown.as_ref().filter(|shown| shown.closed.is_none()).and_then(|shown| shown.number);
        self.ask(DESKTOP, "Notify", "susssasa{sv}i", &notification(number, &title, &text));
        self.shown = Some(Shown { pane, title, text, request: self.requests, number, closed: None });
    }

    pub fn remove(&mut self) {
        if let Some(Shown { number: Some(number), closed: None, .. }) = self.shown.take() {
            self.close(number);
        }
    }

    fn close(&mut self, number: u32) {
        self.ask(DESKTOP, "CloseNotification", "u", &number.to_le_bytes());
    }

    pub fn hear(&mut self, reply: Reply) {
        match (reply, &mut self.shown) {
            (Reply::Shown { request, number }, Some(shown)) if shown.request == request => shown.number = Some(number),
            // We took it away before we knew its number.
            (Reply::Shown { number, .. }, shown) if shown.as_ref().is_none_or(|shown| shown.number != Some(number)) => self.close(number),
            (Reply::Closed { number }, Some(shown)) if shown.number == Some(number) => shown.closed = Some(Instant::now()),
            _ => {}
        }
    }

    /// The pane of a notification that you closed or clicked on just now.
    pub fn just_closed(&self) -> Option<Id> {
        self.shown.as_ref().filter(|shown| shown.closed.is_some_and(|at| at.elapsed() < CLICK)).map(|shown| shown.pane)
    }

    /// Send a request. The answer comes later, from a thread that waits for it.
    fn ask(&mut self, to: (&str, &str), what: &str, types: &str, values: &[u8]) {
        let mut bytes = Vec::new();
        if self.line.is_none() {
            let (Ok(user), Some(line)) = (fs::metadata("/proc/self").map(|own| own.uid()), connect()) else { return };
            let Ok(ear) = line.try_clone() else { return };
            let to = self.to.clone();
            thread::spawn(move || listen(ear, |reply| _ = to.send_event(Signal::Desktop(reply))));
            _ = line.set_write_timeout(Some(Duration::from_millis(100)));
            self.line = Some(line);
            // Say who we are. The bus checks this with the system.
            let user: String = user.to_string().bytes().map(|digit| format!("{digit:02x}")).collect();
            bytes = format!("\0AUTH EXTERNAL {user}\r\nBEGIN\r\n").into_bytes();
            self.requests += 1;
            bytes.extend(request(self.requests, BUS, "Hello", "", &[]));
        }
        self.requests += 1;
        bytes.extend(request(self.requests, to, what, types, values));
        // After a mistake, start again with a new line next time.
        self.line.take_if(|line| line.write_all(&bytes).is_err());
    }
}

/// Call the bus of this desktop session.
fn connect() -> Option<UnixStream> {
    let address = env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
    let places = address.split(';').filter_map(|place| place.strip_prefix("unix:")).flat_map(|place| place.split(','));
    places.filter_map(|place| place.split_once('=')).find_map(|place| match place {
        ("path", path) => UnixStream::connect(path).ok(),
        ("abstract", name) => UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).ok()?).ok(),
        _ => None,
    })
}

/// Numbers and texts start at a multiple of 4 bytes, and some other things at a multiple of 8.
fn align(bytes: &mut Vec<u8>, to: usize) {
    bytes.resize(bytes.len().next_multiple_of(to), 0);
}

fn add_number(bytes: &mut Vec<u8>, number: u32) {
    align(bytes, 4);
    bytes.extend(number.to_le_bytes());
}

fn add_text(bytes: &mut Vec<u8>, text: &str) {
    add_number(bytes, text.len() as u32);
    bytes.extend(text.as_bytes());
    bytes.push(0);
}

/// A request in the format of D-Bus: who it is for, what to do, and the values for that.
fn request(number: u32, (name, path): (&str, &str), what: &str, types: &str, values: &[u8]) -> Vec<u8> {
    let mut to = Vec::new();
    for (field, kind, text) in [(1, b'o', path), (2, b's', name), (3, b's', what), (6, b's', name)] {
        align(&mut to, 8);
        to.extend([field, 1, kind, 0]);
        add_text(&mut to, text);
    }
    if !types.is_empty() {
        align(&mut to, 8);
        to.extend([8, 1, b'g', 0, types.len() as u8]);
        to.extend(types.as_bytes());
        to.push(0);
    }
    let mut bytes = vec![b'l', 1, 0, 1]; // low bytes first, a request, no special wishes, version 1
    add_number(&mut bytes, values.len() as u32);
    add_number(&mut bytes, number);
    add_number(&mut bytes, to.len() as u32);
    bytes.extend(to);
    align(&mut bytes, 8);
    bytes.extend(values);
    bytes
}

/// The values for a notification. It takes the place of the one with this number, if there is one.
fn notification(number: Option<u32>, title: &str, text: &str) -> Vec<u8> {
    // Desktops read the text as a kind of HTML. A program must not get to use that.
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut bytes = Vec::new();
    add_text(&mut bytes, "mterm");
    add_number(&mut bytes, number.unwrap_or(0));
    add_text(&mut bytes, ""); // the desktop knows the icon
    add_text(&mut bytes, title);
    add_text(&mut bytes, &text);
    add_number(&mut bytes, 0); // no buttons
    let mut extra = Vec::new();
    add_text(&mut extra, "desktop-entry"); // the name of mterm.desktop
    extra.extend([1, b's', 0]);
    add_text(&mut extra, "mterm");
    add_number(&mut bytes, extra.len() as u32);
    align(&mut bytes, 8);
    bytes.extend(extra);
    add_number(&mut bytes, u32::MAX); // -1: the desktop decides how long to show it
    bytes
}

/// Wait for what the desktop says, until the line is closed.
fn listen(line: UnixStream, tell: impl Fn(Reply)) -> io::Result<()> {
    let mut line = BufReader::new(line);
    let mut welcome = String::new();
    line.by_ref().take(4096).read_line(&mut welcome)?;
    if !welcome.starts_with("OK ") {
        return Ok(());
    }
    loop {
        let mut start = [0; 16];
        line.read_exact(&mut start)?;
        let (Some(values), Some(about)) = (number_at(&start, 4), number_at(&start, 12)) else { return Ok(()) };
        let (values, about) = (values as usize, about as usize);
        // The bus answers in our own format. Everything for us is short.
        if start[0] != b'l' || values > 1 << 20 || about > 1 << 20 {
            return Ok(());
        }
        let mut rest = vec![0; about.next_multiple_of(8) + values];
        line.read_exact(&mut rest)?;
        let (about, values) = (&rest[..about], &rest[rest.len() - values..]);
        if let Some(reply) = understand(start[1], about, values) {
            tell(reply);
        }
    }
}

fn number_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Read a message from the bus, if it is one that we wait for.
fn understand(kind: u8, about: &[u8], values: &[u8]) -> Option<Reply> {
    let (mut request, mut name, mut at) = (None, None, 0);
    while at < about.len() {
        let (field, kind) = (*about.get(at)?, *about.get(at + 2)?);
        let length = match kind {
            b'u' => 4,
            b'g' => usize::from(*about.get(at + 4)?) + 2,
            b's' | b'o' => number_at(about, at + 4)? as usize + 5,
            _ => return None,
        };
        let value = about.get(at + 4..at + 4 + length)?;
        match (field, kind) {
            (5, b'u') => request = number_at(value, 0),
            (3, b's') => name = Some(&value[4..length - 1]),
            _ => {}
        }
        at = (at + 4 + length).next_multiple_of(8);
    }
    match (kind, values.len()) {
        // An answer. Only the one about a new notification is a single number.
        (2, 4) => Some(Reply::Shown { request: request?, number: number_at(values, 0)? }),
        // News, with a reason. 2 means that the user did it.
        (4, 8) if name? == b"NotificationClosed" && number_at(values, 4)? == 2 => Some(Reply::Closed { number: number_at(values, 0)? }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Write down bytes the way they are easy to check: text as it is, zeros as dots, and other
    /// numbers in brackets.
    fn readable(bytes: &[u8]) -> String {
        bytes.iter().map(|b| match b { 0 => ".".into(), b' '..=b'~' => char::from(*b).to_string(), b => format!("[{b}]") }).collect()
    }

    #[test]
    fn asks_in_the_format_of_d_bus() {
        let hello = "l[1].[1]....[1]...m...\
            [1][1]o.[21].../org/freedesktop/DBus...[2][1]s.[20]...org.freedesktop.DBus....\
            [3][1]s.[5]...Hello...[6][1]s.[20]...org.freedesktop.DBus....";
        assert_eq!(readable(&request(1, BUS, "Hello", "", &[])), hello);
        let close = request(3, DESKTOP, "CloseNotification", "u", &7u32.to_le_bytes());
        assert!(readable(&close).ends_with("[8][1]g.[1]u..[7]..."));
        assert_eq!(close.len() % 8, 4, "the values start at a multiple of 8");
    }

    #[test]
    fn a_notification_cannot_hold_markup() {
        let bytes = notification(Some(7), "A & b", "<b>1 & 2</b>");
        let expected = "[5]...mterm...[7]...........[5]...A & b...[28]...&lt;b&gt;1 &amp; 2&lt;/b&gt;....\
            ....\"...[13]...desktop-entry.[1]s....[5]...mterm...[255][255][255][255]";
        assert_eq!(readable(&bytes), expected);
    }

    /// A message from the bus: its kind, what it is about, and its values.
    fn from_bus(kind: u8, fields: &[(u8, u8, &[u8])], values: &[u32]) -> Vec<u8> {
        let mut about = Vec::new();
        for (field, kind, value) in fields {
            align(&mut about, 8);
            about.extend([*field, 1, *kind, 0]);
            match kind {
                b'g' => about.extend([value.len() as u8]),
                b's' | b'o' => about.extend((value.len() as u32).to_le_bytes()),
                _ => {}
            }
            about.extend(*value);
            about.extend((*kind != b'u').then_some(0));
        }
        let mut bytes = vec![b'l', kind, 1, 1];
        add_number(&mut bytes, values.len() as u32 * 4);
        add_number(&mut bytes, 9);
        add_number(&mut bytes, about.len() as u32);
        bytes.extend(about);
        align(&mut bytes, 8);
        values.iter().for_each(|value| add_number(&mut bytes, *value));
        bytes
    }

    #[test]
    fn hears_what_the_desktop_says() {
        let (ours, mut bus) = UnixStream::pair().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let thread = thread::spawn(move || listen(ours, |reply| sender.send(reply).unwrap()));
        let closed = |reason| from_bus(4, &[(1, b'o', b"/org"), (3, b's', b"NotificationClosed"), (8, b'g', b"uu")], &[7, reason]);
        bus.write_all(b"OK 1234deadbeef\r\n").unwrap();
        for message in [
            from_bus(4, &[(3, b's', b"NameAcquired"), (8, b'g', b"s")], &[1, 2]),
            from_bus(2, &[(5, b'u', &2u32.to_le_bytes()), (8, b'g', b"u"), (6, b's', b":1.42")], &[7]),
            from_bus(3, &[(4, b's', b"org.example.Error"), (5, b'u', &3u32.to_le_bytes())], &[5]),
            from_bus(2, &[(5, b'u', &4u32.to_le_bytes())], &[]),
            closed(1),
            closed(2),
            closed(3),
        ] {
            bus.write_all(&message).unwrap();
        }
        drop(bus);
        assert_eq!(receiver.iter().collect::<Vec<_>>(), [Reply::Shown { request: 2, number: 7 }, Reply::Closed { number: 7 }]);
        assert!(thread.join().unwrap().is_err(), "the thread ends with the line");
    }

    #[test]
    fn gives_up_on_nonsense() {
        for nonsense in [&b"REJECTED EXTERNAL\r\n"[..], b"OK 1\r\nBxxxxxxxxxxxxxxx", b"OK 1\r\nl\x04\x01\x01\xff\xff\xff\xff\x01\0\0\0\xff\xff\xff\xff", b"OK 1\r\nl"] {
            let (ours, mut bus) = UnixStream::pair().unwrap();
            bus.write_all(nonsense).unwrap();
            drop(bus);
            _ = listen(ours, |reply| panic!("{reply:?}"));
        }
        let about = from_bus(4, &[(3, b's', b"NotificationClosed")], &[7, 2])[16..48].to_vec();
        for (at, byte) in (0..about.len()).flat_map(|at| [0, 4, 255].map(|byte| (at, byte))) {
            let mut broken = about.clone();
            broken[at] = byte;
            _ = understand(4, &broken, &[7, 0, 0, 0, 2, 0, 0, 0]);
            _ = understand(2, &broken[..at], &[7, 0, 0, 0]);
        }
    }
}
