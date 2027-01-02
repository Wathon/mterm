//! Finds text in what a pane shows and in its history.

use std::ops::RangeInclusive;
use std::time::Instant;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};

use crate::burmese::mark_order;
use crate::tabs::{Area, Id};

/// The longest text to search for, in letters.
const LONGEST: usize = 200;

/// The first and the last cell of a text that was found.
pub type Place = (Point, Point);

/// Where to go from the place that is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Stay if the text is still there, or else go up.
    Here,
    /// To older text. In iTerm2 this is "Find Next".
    Up,
    Down,
}

/// The search field. Its text stays when it closes, for the next time.
pub struct Search {
    pub text: String,
    /// The pane to search, while the field is open.
    pub pane: Option<Id>,
    /// The text is from the last time, so typing replaces it.
    pub old: bool,
    /// Where the field was last drawn.
    pub area: Area,
    /// How many places there are, in words.
    pub count: String,
    /// Whether that was right when the window was last drawn.
    counted: bool,
    /// Do not count again before this time.
    count_at: Instant,
}

impl Search {
    pub fn new() -> Self {
        Search { text: String::new(), pane: None, old: false, area: Area::default(), count: String::new(), counted: false, count_at: Instant::now() }
    }

    pub fn open(&mut self, pane: Id) {
        self.pane = Some(pane);
        self.old = true;
        self.count_soon();
    }

    /// Count the places when the window is drawn next.
    pub fn count_soon(&mut self) {
        self.count_at = Instant::now();
    }

    /// Count the places. With a long history this takes longer than drawing the window. So while a
    /// program prints a lot, do it only now and then.
    pub fn count<L>(&mut self, term: &Term<L>) {
        let start = Instant::now();
        self.counted = start >= self.count_at;
        if self.counted {
            self.count = count(term, &self.text);
            self.count_at = Instant::now() + start.elapsed() * 10;
        }
    }

    /// When to draw the window again, only because the places have to be counted.
    pub fn next_count(&self) -> Option<Instant> {
        self.pane.filter(|_| !self.counted).map(|_| self.count_at)
    }

    /// Add something to the text, and say whether there was anything to add.
    pub fn add(&mut self, text: &str) -> bool {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() && std::mem::take(&mut self.old) {
            self.text.clear();
        }
        let room = LONGEST.saturating_sub(self.text.chars().count());
        self.text.extend(text.chars().take(room));
        !text.is_empty()
    }

    /// Take away the last letter or mark, or all of an old text.
    pub fn erase(&mut self) {
        if std::mem::take(&mut self.old) {
            self.text.clear();
        }
        self.text.pop();
    }
}

type Letter = (char, Point);

/// Add a letter to a line in a form that makes things the same that people do not tell apart when
/// they search.
fn add(line: &mut Vec<Letter>, letter: char, at: Point, exact: bool) {
    match letter {
        _ if letter.is_ascii_graphic() => line.push((if exact { letter } else { letter.to_ascii_lowercase() }, at)),
        _ if letter.is_whitespace() => line.push((' ', at)),
        // You cannot see these. Web pages have them between Burmese words.
        '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' | '\u{fe00}'..='\u{fe0f}' => {}
        // The same letter can also be written as two.
        'ဦ' => line.extend([('ဥ', at), ('ီ', at)]),
        _ if exact => line.push((letter, at)),
        _ => line.push((letter.to_lowercase().next().unwrap_or(letter), at)),
    }
}

/// Sort the marks of each Burmese syllable. People type them in different orders, for example in
/// "နှင့်", and it looks the same.
fn sort_marks(letters: &[Letter]) -> Vec<Letter> {
    let mut sorted = letters.to_vec();
    for marks in sorted.chunk_by_mut(|a, b| mark_order(a.0).is_some() && mark_order(b.0).is_some()) {
        marks.sort_by_key(|mark| mark_order(mark.0));
    }
    sorted
}

/// Whether the line in a row is too long for it and goes on in the next one.
pub fn goes_on(grid: &Grid<Cell>, row: Line) -> bool {
    row < grid.bottommost_line() && grid[row][grid.last_column()].flags.contains(Flags::WRAPLINE)
}

/// Every letter and mark in a row, with its cell.
pub fn letters(grid: &Grid<Cell>, row: Line, mut each: impl FnMut(char, Point)) {
    let cells = &grid[row];
    for (column, cell) in cells[..cells.line_length()].iter().enumerate() {
        if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            let at = Point::new(row, Column(column));
            each(cell.c, at);
            cell.zerowidth().unwrap_or_default().iter().for_each(|mark| each(*mark, at));
        }
    }
}

/// The same place up to the end of its last letter, which can be two cells wide.
pub fn whole(grid: &Grid<Cell>, (first, mut last): Place) -> Place {
    last.column += usize::from(grid[last].flags.contains(Flags::WIDE_CHAR));
    (first, last)
}

/// Every place with a text in these rows, and in the rest of the long lines that they are a part
/// of. Capital letters count only if the text has one, as in iTerm2.
fn places(grid: &Grid<Cell>, text: &str, rows: RangeInclusive<Line>) -> Vec<Place> {
    let exact = text.contains(char::is_uppercase);
    let (mut places, mut line, mut wanted) = (Vec::new(), Vec::new(), Vec::new());
    text.chars().for_each(|letter| add(&mut wanted, letter, Point::default(), exact));
    if wanted.is_empty() {
        return places;
    }
    let mut row = *rows.start();
    while row > grid.topmost_line() && goes_on(grid, row - 1) {
        row -= 1;
    }
    while row <= *rows.end() || !line.is_empty() {
        letters(grid, row, |letter, at| add(&mut line, letter, at, exact));
        if !goes_on(grid, row) {
            places.extend(places_in(&line, &wanted).into_iter().map(|place| whole(grid, place)));
            line.clear();
        }
        row += 1;
    }
    places
}

/// Every place in the history and on the screen.
fn all_places<L>(term: &Term<L>, text: &str) -> Vec<Place> {
    places(term.grid(), text, term.topmost_line()..=term.bottommost_line())
}

/// Every place in the rows that you see.
pub fn in_view<L>(term: &Term<L>, text: &str) -> Vec<Place> {
    let top = Line(-(term.grid().display_offset() as i32));
    places(term.grid(), text, top..=top + (term.screen_lines() - 1))
}

/// The place that is selected.
pub fn selected<L>(term: &Term<L>) -> Option<Place> {
    let range = term.selection.as_ref()?.to_range(term)?;
    Some((range.start, range.end))
}

/// Whether the selected place starts in the first row that you see.
pub fn on_top<L>(term: &Term<L>) -> bool {
    selected(term).is_some_and(|place| place.0.line.0 == -(term.grid().display_offset() as i32))
}

/// Whether you can see some of the selected text.
pub fn in_sight<L>(term: &Term<L>) -> bool {
    let top = -(term.grid().display_offset() as i32);
    selected(term).is_some_and(|(first, last)| last.line.0 >= top && first.line.0 < top + term.screen_lines() as i32)
}

fn places_in(line: &[Letter], wanted: &[Letter]) -> Vec<Place> {
    let same = |a: &[Letter], b: &[Letter]| a.iter().map(|letter| letter.0).eq(b.iter().map(|letter| letter.0));
    let sorted = wanted.iter().any(|letter| mark_order(letter.0).is_some()).then(|| (sort_marks(line), sort_marks(wanted)));
    let (mut places, mut at) = (Vec::new(), 0);
    while at + wanted.len() <= line.len() {
        let end = at + wanted.len();
        let found = same(&line[at..end], wanted) || sorted.as_ref().is_some_and(|(line, wanted)| same(&line[at..end], wanted));
        if found {
            places.push((line[at].1, line[end - 1].1));
        }
        at = if found { end } else { at + 1 };
    }
    places
}

/// Select a place with this text and bring it into view. The answer is whether there is one.
pub fn go<L: EventListener>(term: &mut Term<L>, text: &str, way: Way) -> bool {
    let places = all_places(term, text);
    let (offset, rows) = (term.grid().display_offset() as i32, term.screen_lines() as i32);
    // If nothing is selected, start at the bottom of what you see.
    let from = selected(term).map_or(Point::new(Line(rows - offset), Column(0)), |place| place.0);
    // After the last one comes the first one again.
    let place = match way {
        Way::Here => places.iter().rfind(|place| place.0 <= from).or(places.last()),
        Way::Up => places.iter().rfind(|place| place.0 < from).or(places.last()),
        Way::Down => places.iter().find(|place| place.0 > from).or(places.first()),
    };
    let Some(&(first, last)) = place else {
        term.selection = None;
        return false;
    };
    let mut selection = Selection::new(SelectionType::Simple, first, Side::Left);
    selection.update(last, Side::Right);
    term.selection = Some(selection);
    // The first row does not count as in view, because the search field covers it.
    let (top, bottom) = (first.line.0 + offset, last.line.0 + offset);
    if top < 1 || bottom >= rows {
        term.scroll_display(Scroll::Delta(rows / 2 - top));
    }
    true
}

/// Say how many places there are, and which one is selected. The newest one is number 1.
pub fn count<L>(term: &Term<L>, text: &str) -> String {
    let places = all_places(term, text);
    let number = selected(term).and_then(|selected| places.iter().rev().position(|place| *place == selected));
    match (places.len(), number) {
        _ if text.is_empty() => String::new(),
        (0, _) => "Not found".to_owned(),
        (count, Some(number)) => format!("{} of {count}", number + 1),
        (count, None) => format!("{count} found"),
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;
    use crate::shell::Size;

    /// A terminal with 4 rows of 10 columns, after a program has printed something.
    fn printed(text: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &Size { columns: 10, rows: 4 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    /// Where a text is: line, first column and last column. Another line only for the end of a
    /// place that covers several rows.
    fn find(printed_text: &str, text: &str) -> Vec<String> {
        let place = |(first, last): Place| match (first.line.0, last.line.0) {
            (line, end) if line == end => format!("{line}:{}-{}", first.column.0, last.column.0),
            (line, end) => format!("{line}:{}-{end}:{}", first.column.0, last.column.0),
        };
        all_places(&printed(printed_text), text).into_iter().map(place).collect()
    }

    #[test]
    fn finds_every_place_with_the_history() {
        assert_eq!(find("one two\r\ntwo\r\n\r\n\r\ntwotwo", "two"), ["-1:4-6", "0:0-2", "3:0-2", "3:3-5"]);
        assert_eq!(find("aaaa", "aa"), ["0:0-1", "0:2-3"], "they do not overlap");
        assert_eq!(find("one", ""), [""; 0]);
        assert_eq!(find("one", "one more"), [""; 0]);
    }

    #[test]
    fn capital_letters_count_only_if_you_type_one() {
        assert_eq!(find("Error\r\nerror\r\nERROR", "error"), ["0:0-4", "1:0-4", "2:0-4"]);
        assert_eq!(find("Error\r\nerror\r\nERROR", "Error"), ["0:0-4"]);
    }

    #[test]
    fn follows_a_long_line_into_the_next_row() {
        assert_eq!(find("12345678needle", "needle"), ["0:8-1:3"]);
        assert_eq!(find("12345678ne\r\nedle", "needle"), [""; 0], "these are two lines");
        assert_eq!(find("123456789中", "9中"), ["0:8-1:1"]);
    }

    #[test]
    fn knows_whether_you_see_the_selected_text() {
        let mut term = printed("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");
        assert!(!in_sight(&term), "nothing is selected");
        go(&mut term, "six", Way::Here);
        assert!(in_sight(&term));
        term.scroll_display(Scroll::Top);
        assert!(!in_sight(&term));
        go(&mut term, "two", Way::Here);
        assert!(in_sight(&term));
        term.scroll_display(Scroll::Bottom);
        assert!(!in_sight(&term));
        term.scroll_display(Scroll::Delta(1));
        assert!(in_sight(&term), "the first row");
    }

    #[test]
    fn a_blank_is_a_blank() {
        assert_eq!(find("a\tb", "a "), ["0:0-1"]);
        assert_eq!(find("a\u{a0}b", "a b"), ["0:0-2"]);
        assert_eq!(find("a\r\nb", "a "), [""; 0], "the rest of a row is empty");
    }

    #[test]
    fn wide_letters_are_two_cells() {
        assert_eq!(find("a中文b", "中"), ["0:1-2"]);
        assert_eq!(find("a中文b", "中文b"), ["0:1-5"]);
    }

    #[test]
    fn finds_burmese() {
        assert_eq!(find("a မြန်မာ", "မြန်").len(), 1);
        assert_eq!(find("a မြန်မာ", "မာ").len(), 1);
        assert_eq!(find("ကို ကု", "ကု").len(), 1, "a vowel in between makes it another word");
        assert_eq!(find("ကော ကာ", "ကာ").len(), 1);
        assert_eq!(find("ကျွန်ုပ်", "ကျွန်").len(), 1, "a part of a syllable");
        assert_eq!(find("ကြောင်း", "ကြ").len(), 1);
        assert_eq!(find("အင်္ဂလိပ်", "အင်္ဂ").len(), 1, "letters on top of each other");
        assert_eq!(find("မြန်\u{200b}မာ", "မြန်မာ").len(), 1, "with something invisible in between");
        assert_eq!(find("မြန်မာ", "မြန်\u{200b}မာ").len(), 1);
    }

    #[test]
    fn finds_burmese_in_any_order_of_marks() {
        let (one, other) = ("န\u{103e}င\u{1037}\u{103a}", "န\u{103e}င\u{103a}\u{1037}");
        let (short, long) = ("\u{1026}\u{1038}", "\u{1025}\u{102e}\u{1038}");
        let (first, second) = ("က\u{102d}\u{102f}", "က\u{102f}\u{102d}");
        for (a, b) in [(one, other), (short, long), (first, second)] {
            for (printed, wanted) in [(a, a), (a, b), (b, a), (b, b)] {
                assert_eq!(find(printed, wanted).len(), 1, "{printed:?} {wanted:?}");
                assert_eq!(find(&format!("{printed}မ"), &format!("{wanted}မ")).len(), 1, "{printed:?} {wanted:?}");
            }
        }
        assert_eq!(find("က\u{102f}\u{102d}\u{1037}", "က\u{102d}\u{102f}").len(), 1, "also in a part of a syllable");
    }

    /// The text that is selected after some steps, with its line, and how far the view is up.
    fn steps(term: &mut Term<VoidListener>, text: &str, ways: &[Way]) -> Vec<(i32, usize)> {
        let step = |way: &Way| {
            assert!(go(term, text, *way));
            let line = term.selection.as_ref().unwrap().to_range(term).unwrap().start.line.0;
            (line, term.grid().display_offset())
        };
        ways.iter().map(step).collect()
    }

    #[test]
    fn goes_up_from_the_bottom_and_around() {
        use Way::*;
        let mut term = printed("a1\r\n2\r\na3\r\n4\r\n5\r\n6\r\na7\r\n8");
        assert_eq!(steps(&mut term, "a", &[Here, Here, Up, Up, Up]), [(2, 0), (2, 0), (-2, 4), (-4, 4), (2, 0)]);
        assert_eq!(steps(&mut term, "a", &[Down, Down, Down, Up]), [(-4, 4), (-2, 4), (2, 0), (-2, 4)]);
        assert_eq!(term.selection_to_string().as_deref(), Some("a"));
        assert!(steps(&mut term, "a3", &[Here]) == [(-2, 4)] && steps(&mut term, "a", &[Here]) == [(-2, 4)], "stays while you type");
        assert!(!go(&mut term, "a9", Here) && term.selection.is_none());
        assert_eq!(steps(&mut term, "a", &[Here]), [(-2, 4)], "starts from what you see");
    }

    #[test]
    fn searches_what_a_full_screen_program_shows() {
        let mut term = printed("old\r\n2\r\n3\r\n4\r\n5\x1b[?1049h\x1b[Hold");
        assert_eq!(count(&term, "old"), "1 found");
        assert_eq!(steps(&mut term, "old", &[Way::Here, Way::Up]), [(0, 0), (0, 0)]);
    }

    #[test]
    fn says_which_one_it_is() {
        let mut term = printed("a1\r\na2\r\na3");
        assert_eq!(count(&term, "a"), "3 found");
        steps(&mut term, "a", &[Way::Here]);
        assert_eq!(count(&term, "a"), "1 of 3", "the newest is the first");
        steps(&mut term, "a", &[Way::Up, Way::Up]);
        assert_eq!(count(&term, "a"), "3 of 3");
        assert_eq!(count(&term, "a1"), "1 found", "something else is selected");
        assert_eq!((count(&term, "b"), count(&term, "")), ("Not found".into(), String::new()));
        for text in ["漢字", "နှင့်", "abcdefghijkl"] {
            let mut term = printed(&format!("{text} {text}"));
            steps(&mut term, text, &[Way::Up, Way::Up]);
            assert_eq!(count(&term, text), "2 of 2", "wide letters, marks and long lines too");
        }
    }

    #[test]
    fn knows_what_you_see() {
        let mut term = printed("a\r\na\r\na\r\na\r\na\r\na");
        let seen = |term: &Term<VoidListener>| in_view(term, "a").iter().map(|place| place.0.line.0).collect::<Vec<_>>();
        assert_eq!((seen(&term), on_top(&term)), (vec![0, 1, 2, 3], false));
        term.scroll_display(Scroll::Delta(1));
        assert_eq!(seen(&term), [-1, 0, 1, 2]);
        steps(&mut term, "a", &[Way::Down, Way::Down]);
        assert!(!on_top(&term));
        term.scroll_display(Scroll::Top);
        assert_eq!((seen(&term), on_top(&term)), (vec![-2, -1, 0, 1], false));
        steps(&mut term, "a", &[Way::Up]);
        assert!(on_top(&term), "above the oldest text there is nothing to show");
    }

    #[test]
    fn looks_only_at_some_rows_but_at_whole_lines() {
        let term = printed("abcdefghijabcde\r\nabc\r\nabcdefghijabcde\r\nabc");
        let rows = |first, last| places(term.grid(), "abc", Line(first)..=Line(last)).iter().map(|place| place.0.line.0).collect::<Vec<_>>();
        assert_eq!(rows(-2, 3), [-2, -1, 0, 1, 2, 3]);
        assert_eq!(rows(0, 0), [0]);
        assert_eq!(rows(1, 1), [1, 2], "with the end of the line in the next row");
        assert_eq!(rows(2, 2), [1, 2], "with its start in the row before");
        assert_eq!(rows(3, 3), [3]);
    }

    #[test]
    fn counts_now_and_then_but_never_forgets_to() {
        let mut search = Search::new();
        let term = printed("a a");
        search.add("a");
        assert_eq!(search.next_count(), None, "the field is closed");
        search.open(7);
        search.count(&term);
        assert_eq!((search.count.as_str(), search.next_count()), ("2 found", None));
        search.count_at = Instant::now() + std::time::Duration::from_secs(9);
        search.count(&printed("a a a"));
        assert_eq!((search.count.as_str(), search.next_count()), ("2 found", Some(search.count_at)), "too early");
        search.count_soon();
        search.count(&printed("a a a"));
        assert_eq!((search.count.as_str(), search.next_count()), ("3 found", None));
    }

    #[test]
    fn typing_replaces_an_old_text() {
        let mut search = Search::new();
        search.add("က\u{1b}ို\n");
        search.erase();
        assert_eq!(search.text, "ကိ", "one mark at a time, and no control characters");
        search.old = true;
        search.add("\t");
        assert_eq!((search.text.as_str(), search.old), ("ကိ", true), "nothing was typed");
        search.add("ab");
        search.add("c");
        assert_eq!(search.text, "abc");
        search.old = true;
        search.erase();
        assert_eq!(search.text, "");
        search.erase();
        search.add(&"x".repeat(999));
        assert_eq!(search.text.len(), LONGEST);
    }
}
