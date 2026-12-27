//! Finds Burmese phrases in a line and works out how to fit them.
//!
//! A terminal is a grid, and Burmese letters have very different widths. Placing
//! each syllable in the grid separately makes wide letters overlap and narrow
//! ones leave gaps. So we take a whole phrase, let the font shape it in one
//! piece, and scale it sideways to fill exactly the columns it owns.

pub fn is_burmese(c: char) -> bool {
    matches!(c, '\u{1000}'..='\u{109F}' | '\u{A9E0}'..='\u{A9FF}' | '\u{AA60}'..='\u{AA7F}')
}

/// The marks on a letter, such as vowels. People type them in different orders. Sorted like this,
/// the same syllables are always equal.
const MARKS: &str = "\u{103B}\u{103C}\u{103D}\u{103E}\u{1031}\u{102D}\u{102E}\u{1032}\u{102F}\u{1030}\u{102B}\u{102C}\u{103A}\u{1036}\u{1037}\u{1038}";

/// The place of a mark in this order, or None for everything else.
pub fn mark_order(c: char) -> Option<usize> {
    if matches!(c, '\u{102B}'..='\u{103E}') { MARKS.find(c) } else { None }
}

/// A run of Burmese that is drawn in one piece.
#[derive(Debug, PartialEq, Eq)]
pub struct Phrase {
    pub start: usize,
    pub columns: usize,
}

/// Find the phrases in a line. `at(column)` gives each cell's letter and look.
///
/// Cells join when they look the same. A single space between two Burmese words
/// joins too, so a sentence is scaled evenly instead of word by word.
pub fn phrases<S: PartialEq>(columns: usize, at: impl Fn(usize) -> (char, S)) -> Vec<Phrase> {
    let mut out: Vec<Phrase> = Vec::new();
    let mut col = 0;
    while col < columns {
        let (c, look) = at(col);
        if !is_burmese(c) {
            col += 1;
            continue;
        }
        let start = col;
        let same = |i: usize| {
            i < columns && {
                let (c, l) = at(i);
                is_burmese(c) && l == look
            }
        };
        col += 1;
        loop {
            if same(col) {
                col += 1;
            } else if col < columns && at(col).0 == ' ' && at(col).1 == look && same(col + 1) {
                col += 2;
            } else {
                break;
            }
        }
        out.push(Phrase { start, columns: col - start });
    }
    out
}

/// Sideways scale that fits text of width `natural` into `space`.
pub fn fit_scale(natural: f32, space: f32, max_stretch: f32) -> f32 {
    if natural <= 0.0 || space <= 0.0 { 1.0 } else { (space / natural).min(max_stretch) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthChar;

    /// Lay text out in cells the way the terminal engine does.
    fn cells(text: &str) -> Vec<char> {
        text.chars().filter(|c| c.width() != Some(0)).collect()
    }
    fn find(text: &str) -> Vec<(usize, usize)> {
        let c = cells(text);
        phrases(c.len(), |i| (c[i], ())).iter().map(|p| (p.start, p.columns)).collect()
    }

    #[test]
    fn counts_columns_the_way_linux_does() {
        assert_eq!(cells("မြန်မာ").len(), 5);
        assert_eq!(cells("ကြောင်း").len(), 6);
        assert_eq!(cells("ကျွန်တော်").len(), 6);
    }

    #[test]
    fn finds_burmese_between_english() {
        assert_eq!(find("ls မြန်မာ -la"), [(3, 5)]);
        assert_eq!(find("hello"), []);
    }

    #[test]
    fn joins_across_one_space_but_not_a_table_gap() {
        assert_eq!(find("မြန်မာ စာ"), [(0, 8)]);
        assert_eq!(find("မြန်မာ  စာ"), [(0, 5), (7, 2)]);
        assert_eq!(find("မြန်မာ "), [(0, 5)]);
    }

    #[test]
    fn a_colour_change_splits_a_phrase() {
        let c = cells("မာစာ");
        assert_eq!(phrases(4, |i| (c[i], i < 2)).len(), 2);
    }

    #[test]
    fn fits_phrases_to_their_columns() {
        assert_eq!(fit_scale(200.0, 100.0, 1.15), 0.5);
        assert_eq!(fit_scale(50.0, 100.0, 1.15), 1.15);
        assert_eq!(fit_scale(0.0, 100.0, 1.15), 1.0);
    }
}
