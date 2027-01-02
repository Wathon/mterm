//! Finds web addresses in what a pane shows, and opens them in your browser.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::{io, thread};

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::{Term, viewport_to_point};
use unicode_width::UnicodeWidthChar;

use crate::find::{self, Place};
use crate::status::hidden;

/// Only these. Other kinds of addresses open files or start programs on your computer.
const SCHEMES: [&str; 2] = ["https://", "http://"];
/// Look about this many letters up and down from the mouse. A line can be as long as the history.
const REACH: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub address: String,
    /// The cells with its text.
    pub places: Vec<Place>,
}

/// The link at a place on the screen. A program can put one behind any text, as web pages do.
/// Otherwise it is an address that you can read.
pub fn at<L>(term: &Term<L>, view: Point<usize>) -> Option<Link> {
    let grid = term.grid();
    let at = viewport_to_point(grid.display_offset(), view);
    if let Some(link) = grid[at].hyperlink().filter(|link| is_address(link.uri())) {
        let cells = grid.display_iter().filter(|cell| cell.hyperlink().as_ref() == Some(&link));
        return Some(Link { address: link.uri().to_owned(), places: cells.map(|cell| (cell.point, cell.point)).collect() });
    }

    let rows = (REACH / grid.columns()) as i32;
    let (mut row, mut end) = (at.line, at.line);
    while row > grid.topmost_line() && row > at.line - rows && find::goes_on(grid, row - 1) {
        row -= 1;
    }
    while end < at.line + rows && find::goes_on(grid, end) {
        end += 1;
    }
    let (mut text, mut cells) = (Vec::new(), Vec::new());
    while row <= end {
        find::letters(grid, row, |letter, cell| {
            text.push(letter);
            cells.push(cell);
        });
        row += 1;
    }
    (0..text.len()).find_map(|start| {
        let address = &text[start..start + length(&text[start..])];
        let place = find::whole(grid, (cells[start], cells[start + address.len().checked_sub(1)?]));
        (place.0..=place.1).contains(&at).then(|| Link { address: address.iter().collect(), places: vec![place] })
    })
}

/// Whether this is a web address, and you can see all of it.
fn is_address(text: &str) -> bool {
    let scheme = |scheme: &&str| text.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
    SCHEMES.iter().find(|one| scheme(one)).is_some_and(|scheme| text.len() > scheme.len()) && !text.contains(|c: char| c.is_whitespace() || hidden(c))
}

/// How long the address is that a text starts with, or 0.
fn length(text: &[char]) -> usize {
    let starts = |scheme: &&str| scheme.chars().enumerate().all(|(i, letter)| text.get(i).is_some_and(|c| c.to_ascii_lowercase() == letter));
    let Some(scheme) = SCHEMES.iter().find(|one| starts(one)).map(|scheme| scheme.len()) else { return 0 };
    let (mut end, mut open) = (scheme, Vec::new());
    while let Some(&letter) = text.get(end) {
        let goes_on = match letter {
            // A bracket that closes an earlier one is not a part of the address.
            ')' => open.pop() == Some('('),
            ']' => open.pop() == Some('['),
            _ => goes_on(text[end - 1], letter),
        };
        if !goes_on {
            break;
        }
        if matches!(letter, '(' | '[') {
            open.push(letter);
        }
        end += 1;
    }
    // These belong to the sentence around it.
    while matches!(text[end - 1], '.' | ',' | ':' | ';' | '!' | '?' | '*' | '(' | '[') {
        end -= 1;
    }
    if text[scheme..end].first().is_some_and(|first| first.is_alphanumeric() || *first == '[') { end } else { 0 }
}

/// Whether an address goes on with this letter.
fn goes_on(before: char, letter: char) -> bool {
    match letter {
        '"' | '\'' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' => false,
        _ if letter.is_ascii() => letter.is_ascii_graphic(),
        _ if !letter.is_alphanumeric() && (letter.width() != Some(0) || hidden(letter)) => false,
        // Latin letters, as in "café".
        '\u{80}'..='\u{24f}' | '\u{300}'..='\u{36f}' | '\u{1e00}'..='\u{1eff}' => true,
        // Burmese has no blanks between words, so a sentence can go on right after an address.
        // But an address can have Burmese in it, as in Wikipedia's "/wiki/မြန်မာ".
        _ => !before.is_ascii_alphanumeric(),
    }
}

/// Open an address in the browser. `token` lets it come to the front.
pub fn open(address: &str, token: Option<String>) -> io::Result<()> {
    let mut opener = Command::new("xdg-open");
    opener.arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        // mterm may still have the one with which it was started itself. That is of no use now.
        match &token {
            Some(token) => opener.env(name, token),
            None => opener.env_remove(name),
        };
    }
    // If mterm runs in another terminal, closing that one must not close the browser too.
    let mut opener = opener.process_group(0).spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => io::Error::other("the program xdg-open is not installed"),
        _ => e,
    })?;
    // Wait until it ends, or an empty entry stays in the list of processes.
    thread::spawn(move || opener.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Scroll;
    use alacritty_terminal::index::Column;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;
    use crate::shell::Size;

    /// The first address in a text.
    fn first(text: &str) -> String {
        let text: Vec<char> = text.chars().collect();
        (0..text.len()).map(|start| &text[start..start + length(&text[start..])]).find(|address| !address.is_empty()).unwrap_or_default().iter().collect()
    }

    /// A terminal with 4 rows of 20 columns, after a program has printed something.
    fn printed(text: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &Size { columns: 20, rows: 4 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    /// The address under the mouse, or "".
    fn under(term: &Term<VoidListener>, row: usize, column: usize) -> String {
        at(term, Point::new(row, Column(column))).map_or(String::new(), |link| link.address)
    }

    /// The cells to underline: in each row of the screen, a line for each of them.
    fn underlined(term: &Term<VoidListener>, row: usize, column: usize) -> Vec<String> {
        let link = at(term, Point::new(row, Column(column))).expect("a link");
        let marked = |point| link.places.iter().any(|place| (place.0..=place.1).contains(&point));
        let cells: Vec<char> = term.grid().display_iter().map(|cell| if marked(cell.point) { '_' } else { ' ' }).collect();
        cells.chunks(20).map(|row| row.iter().collect::<String>().trim_end().to_owned()).collect()
    }

    #[test]
    fn finds_an_address_in_a_text() {
        for (text, address) in [
            ("see https://example.com/a-b_c?x=1&y=%20#top now", "https://example.com/a-b_c?x=1&y=%20#top"),
            ("HTTP://Example.com", "HTTP://Example.com"),
            ("http://localhost:3000/", "http://localhost:3000/"),
            ("http://[::1]:8080/x", "http://[::1]:8080/x"),
            ("git+https://github.com/a/b.git", "https://github.com/a/b.git"),
            (r"Error:\nhttps://example.com\n", "https://example.com"),
            ("https://example.com/~me/", "https://example.com/~me/"),
            ("https://example.org/https://example.com", "https://example.org/https://example.com"),
        ] {
            assert_eq!(first(text), address);
        }
        for text in ["https://", "https:// a", "https://...", "https://<name>", "https://$", "ftp://example.com", "file:///etc/passwd", "javascript:alert(1)", "example.com", "https", ""] {
            assert_eq!(first(text), "", "{text}");
        }
    }

    #[test]
    fn leaves_out_what_is_around_it() {
        for (text, address) in [
            ("It is https://example.com.", "https://example.com"),
            ("(https://example.com/a).", "https://example.com/a"),
            ("https://example.com/a_(b)", "https://example.com/a_(b)"),
            ("(see https://example.com/a_(b))", "https://example.com/a_(b)"),
            ("[one](https://example.com)[two](https://example.org)", "https://example.com"),
            ("<https://example.com>", "https://example.com"),
            ("{\"url\":\"https://example.com/a\",", "https://example.com/a"),
            ("'https://example.com','https://example.org'", "https://example.com"),
            ("**https://example.com**", "https://example.com"),
            ("`https://example.com`", "https://example.com"),
            ("|https://example.com|", "https://example.com"),
            ("Is it https://example.com/a?", "https://example.com/a"),
            ("https://example.com/a…", "https://example.com/a"),
        ] {
            assert_eq!(first(text), address, "{text}");
        }
    }

    #[test]
    fn knows_where_a_burmese_sentence_goes_on() {
        for (text, address) in [
            ("https://example.com/docs ကို ဖွင့်ပါ", "https://example.com/docs"),
            ("https://example.com/docsကို ဖွင့်ပါ", "https://example.com/docs"),
            ("https://example.comမှာ ကြည့်ပါ", "https://example.com"),
            ("ဒီမှာhttps://example.com/2၊ ပြီးတော့", "https://example.com/2"),
            ("https://my.wikipedia.org/wiki/မြန်မာနိုင်ငံ။", "https://my.wikipedia.org/wiki/မြန်မာနိုင်ငံ"),
            ("https://example.com/?q=မင်္ဂလာပါ&lang=my ", "https://example.com/?q=မင်္ဂလာပါ&lang=my"),
            ("https://example.com/\u{200b}ကို", "https://example.com/"),
            ("https://example.com/docs然后", "https://example.com/docs"),
            ("https://example.com/Münster/cafe\u{301}/Việt", "https://example.com/Münster/cafe\u{301}/Việt"),
        ] {
            assert_eq!(first(text), address, "{text}");
        }
    }

    #[test]
    fn finds_it_under_the_mouse() {
        let term = printed("go https://example.com/long/path ok\r\nno link");
        for (row, column, there) in [(0, 2, false), (0, 3, true), (0, 19, true), (1, 0, true), (1, 11, true), (1, 12, false), (2, 0, false), (3, 5, false)] {
            assert_eq!(under(&term, row, column), if there { "https://example.com/long/path" } else { "" }, "{row} {column}");
        }
        assert_eq!(underlined(&term, 1, 3), ["   _________________", "____________", "", ""]);
        let term = printed("http://a.b/1 http://a.b/2");
        assert_eq!((under(&term, 0, 5), under(&term, 1, 4)), ("http://a.b/1".into(), "http://a.b/2".into()));
        let term = printed("http://a.b/中 x");
        assert_eq!(underlined(&term, 0, 12), ["_____________", "", "", ""], "a wide letter has two cells");
        assert_eq!(under(&printed("http://a.b/\r\nc"), 1, 0), "", "the next line is another one");
    }

    #[test]
    fn finds_it_in_the_history() {
        let mut term = printed("http://a.b/1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_eq!(under(&term, 0, 5), "");
        term.scroll_display(Scroll::Top);
        assert_eq!(under(&term, 0, 5), "http://a.b/1");
    }

    #[test]
    fn knows_the_links_that_programs_hide() {
        let link = |address: &str, text: &str| format!("\x1b]8;id=7;{address}\x07{text}\x1b]8;;\x07");
        let there = "https://example.com/?a=1;b=2";
        let term = printed(&format!("See {} now\r\n{} {}", link(there, "the guide"), link(there, "here"), link("http://a.b", "or here")));
        assert_eq!((under(&term, 0, 3), under(&term, 0, 7), under(&term, 0, 13)), (String::new(), there.into(), String::new()));
        assert_eq!(underlined(&term, 0, 5), ["    _________", "____", "", ""], "all parts of it");
        assert_eq!(underlined(&term, 1, 6), ["", "     _______", "", ""]);
        for address in ["file:///etc/passwd", "javascript:alert(1)", "ssh://a.b", "https://", "https://a.b/ c", "https://a.b/\u{202e}c", "xhttps://a.b"] {
            assert_eq!(under(&printed(&link(address, "here")), 0, 1), "", "{address}");
        }
        assert_eq!(under(&printed(&link("file:///etc/passwd", "http://a.b")), 0, 1), "http://a.b", "it opens what you read");
        assert_eq!(under(&printed(&link("http://c.d", "http://a.b")), 0, 1), "http://c.d", "and mterm shows this address");
    }

    #[test]
    fn a_very_long_line_has_an_end() {
        let term = printed(&format!("{}https://example.com/{}", "x".repeat(9000), "y".repeat(9000)));
        assert_eq!(under(&term, 3, 0), "", "its start is too far away");
        let term = printed(&format!("https://example.com/{}", "y".repeat(40)));
        assert_eq!(under(&term, 2, 19).len(), 60);
    }
}
