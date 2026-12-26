//! Draws the terminal's contents into a window-sized block of pixels.

use swash::scale::image::Content;

use crate::burmese::{fit_scale, phrases};
use crate::settings;
use crate::text::{Metrics, Shaped, Text};

/// How a cell's text looks. Cells with the same look can be drawn together.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub colour: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// One cell, copied out of the terminal engine.
#[derive(Clone, Default)]
pub struct Cell {
    pub letter: char,
    pub marks: Vec<char>,
    pub look: Look,
    pub background: u32,
    pub wide: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
    Outline,
}

#[derive(Default)]
pub struct Frame {
    pub columns: usize,
    pub cells: Vec<Cell>,
    pub cursor: Option<(usize, usize, CursorShape)>, // column, row, shape
    /// Column and row of the cursor even when a program hides it, as Claude Code does.
    pub typing_at: Option<(usize, usize)>,
    /// Text still being composed by the keyboard's input method.
    pub composing: String,
    /// A short message from mterm itself, shown in the top right corner.
    pub note: Option<String>,
}

pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

fn mix(under: u32, over: u32, alpha: u32) -> u32 {
    let part = |shift: u32| {
        let (u, o) = ((under >> shift) & 255, (over >> shift) & 255);
        ((u * (255 - alpha) + o * alpha + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

impl Canvas<'_> {
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, colour: u32) {
        let clamp = |v: f32, max: usize| (v.round().max(0.0) as usize).min(max);
        let (x0, x1) = (clamp(x, self.width), clamp(x + w, self.width));
        for row in clamp(y, self.height)..clamp(y + h, self.height) {
            if x0 < x1 {
                self.pixels[row * self.width + x0..row * self.width + x1].fill(colour);
            }
        }
    }

    fn glyph(&mut self, image: &swash::scale::image::Image, x: i32, y: i32, colour: u32) {
        let place = image.placement;
        let step = if image.content == Content::Color { 4 } else { 1 };
        for row in 0..place.height as i32 {
            let py = y - place.top + row;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for col in 0..place.width as i32 {
                let px = x + place.left + col;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let from = (row as usize * place.width as usize + col as usize) * step;
                let to = &mut self.pixels[py as usize * self.width + px as usize];
                if step == 4 {
                    let [r, g, b, a] = [0, 1, 2, 3].map(|i| u32::from(image.data[from + i]));
                    *to = mix(*to, r << 16 | g << 8 | b, a);
                } else if image.data[from] > 0 {
                    *to = mix(*to, colour, u32::from(image.data[from]));
                }
            }
        }
    }
}

struct Painter<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    text: &'a mut Text,
    size: f32,
}

impl Painter<'_, '_> {
    /// Draw shaped text starting at `x`, scaled by `scale`.
    fn run(&mut self, shaped: &Shaped, x: f32, baseline: f32, size: f32, scale: (f32, f32), look: Look) {
        for g in &shaped.glyphs {
            let gx = x + g.x * size * scale.0;
            let quarter = (gx * 4.0).round() as i32;
            let shift = quarter.rem_euclid(4) as u8;
            if let Some(image) = self.text.pixels(shaped.face, g.id, size, scale, shift, look.bold, look.italic) {
                let y = (baseline - g.y * size * scale.1).round() as i32;
                self.canvas.glyph(&image, quarter.div_euclid(4), y, look.colour);
            }
        }
    }

    fn lines(&mut self, x: f32, baseline: f32, width: f32, look: Look) {
        let thick = (self.size / 14.0).round().max(1.0);
        if look.underline {
            self.canvas.fill(x, baseline + thick * 2.0, width, thick, look.colour);
        }
        if look.strike {
            self.canvas.fill(x, baseline - self.size * 0.28, width, thick, look.colour);
        }
    }
}

fn is_line_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}')
}

/// How much to shrink a symbol that is wider than its cells, as those borrowed from other fonts
/// often are. It may use half of a blank cell after it, to stay easy to read.
fn symbol_fit(c: char, columns: f32, wide: bool, blank_after: bool) -> f32 {
    // Letters all keep one size, so that words look even. Unicode counts a few signs, such as
    // ℹ, as letters.
    if c.is_alphanumeric() && !('\u{2000}'..'\u{2C00}').contains(&c) {
        return 1.0;
    }
    let room = match (wide, blank_after) {
        (true, _) => 2.0,
        (false, true) => 1.5,
        (false, false) => 1.0,
    };
    // Signs in the main font can be a hair wider than a cell. Leave those alone.
    if columns > room + 0.1 { room / columns } else { 1.0 }
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, padding: f32, frame: &Frame) {
    canvas.pixels.fill(settings::BACKGROUND);
    if frame.columns == 0 {
        return;
    }
    let (cw, ch) = (m.cell_width as f32, m.cell_height as f32);
    let burmese_size = size * settings::BURMESE_SIZE;

    for (row, cells) in frame.cells.chunks(frame.columns).enumerate() {
        let top = padding + row as f32 * ch;
        let x_of = |col: usize| padding + col as f32 * cw;
        for (col, cell) in cells.iter().enumerate().filter(|(_, c)| c.background != settings::BACKGROUND) {
            canvas.fill(x_of(col), top, cw, ch, cell.background);
        }

        let mut cursor = frame.cursor.filter(|c| c.1 == row).map(|c| (c.0, c.2));
        let found = phrases(cells.len(), |i| (cells[i].letter, cells[i].look));
        let mut in_phrase = vec![false; cells.len()];
        let baseline = top + m.baseline;

        for p in &found {
            let mut letters = String::new();
            let mut cursor_byte = None;
            for col in p.start..p.start + p.columns {
                in_phrase[col] = true;
                if cursor.is_some_and(|c| c.0 == col) {
                    cursor_byte = Some(letters.len());
                }
                letters.push(cells[col].letter);
                letters.extend(&cells[col].marks);
            }
            let look = cells[p.start].look;
            let space = p.columns as f32 * cw;
            let shaped = text.shape(&letters, look.bold);
            let scale = fit_scale(shaped.width * burmese_size, space, settings::MAX_STRETCH);

            // The cursor marks the whole syllable, without breaking the phrase up.
            if let Some(byte) = cursor_byte
                && let Some((_, shape)) = cursor.take()
            {
                let (from, to) = shaped.syllable_at(byte);
                let (left, right) = (from * burmese_size * scale, to * burmese_size * scale);
                draw_cursor(canvas, x_of(p.start) + left, top, (right - left).max(2.0), ch, shape, true);
            }
            let mut painter = Painter { canvas: &mut *canvas, text: &mut *text, size };
            painter.run(&shaped, x_of(p.start), baseline, burmese_size, (scale, 1.0), look);
            painter.lines(x_of(p.start), baseline, space, look);
        }

        if let Some((col, shape)) = cursor {
            let wide = cells.get(col).is_some_and(|c| c.wide);
            draw_cursor(canvas, x_of(col), top, if wide { cw * 2.0 } else { cw }, ch, shape, false);
        }

        let mut painter = Painter { canvas: &mut *canvas, text: &mut *text, size };
        for (col, cell) in cells.iter().enumerate().filter(|(i, _)| !in_phrase[*i]) {
            let mut look = cell.look;
            if cursor == Some((col, CursorShape::Block)) {
                look.colour = settings::BACKGROUND;
            }
            painter.lines(x_of(col), baseline, cw, look);
            if cell.letter == ' ' || cell.letter == '\0' {
                continue;
            }
            let mut letters = String::from(cell.letter);
            letters.extend(&cell.marks);
            let shaped = painter.text.shape(&letters, look.bold);
            if is_line_drawing(cell.letter) {
                painter.run(&shaped, x_of(col), top + m.box_baseline, size, m.box_scale, look);
            } else {
                let blank_after = cells.get(col + 1).is_some_and(|c| c.letter == ' ');
                let fit = symbol_fit(cell.letter, shaped.width * size / cw, cell.wide, blank_after);
                // Shrink towards the middle of the line instead of its foot.
                painter.run(&shaped, x_of(col), baseline - (1.0 - fit) * size * 0.35, size * fit, (1.0, 1.0), look);
            }
        }

        if let Some((col, _)) = frame.typing_at.filter(|t| t.1 == row && !frame.composing.is_empty()) {
            let look = Look { colour: settings::FOREGROUND, underline: true, ..Look::default() };
            let shaped = painter.text.shape(&frame.composing, false);
            let width = shaped.width * burmese_size;
            painter.canvas.fill(x_of(col), top, width + 2.0, ch, settings::SELECTION);
            painter.run(&shaped, x_of(col), baseline, burmese_size, (1.0, 1.0), look);
            painter.lines(x_of(col), baseline, width, look);
        }
    }

    if let Some(note) = &frame.note {
        let look = Look { colour: settings::BACKGROUND, ..Look::default() };
        let shaped = text.shape(note, false);
        let width = shaped.width * size + cw * 2.0;
        let x = canvas.width as f32 - padding - width;
        canvas.fill(x, padding, width, ch, settings::NOTE);
        Painter { canvas, text, size }.run(&shaped, x + cw, padding + m.baseline, size, (1.0, 1.0), look);
    }
}

fn draw_cursor(canvas: &mut Canvas, x: f32, y: f32, w: f32, h: f32, shape: CursorShape, see_through: bool) {
    let colour = settings::CURSOR;
    match shape {
        CursorShape::Block if see_through => canvas.fill(x, y, w, h, mix(settings::BACKGROUND, colour, 110)),
        CursorShape::Block => canvas.fill(x, y, w, h, colour),
        CursorShape::Bar => canvas.fill(x, y, 2.0, h, colour),
        CursorShape::Underline => canvas.fill(x, y + h - 2.0, w, 2.0, colour),
        CursorShape::Outline => {
            canvas.fill(x, y, w, 1.0, colour);
            canvas.fill(x, y + h - 1.0, w, 1.0, colour);
            canvas.fill(x, y, 1.0, h, colour);
            canvas.fill(x + w - 1.0, y, 1.0, h, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: f32 = 16.0;

    /// Draw one line, ten cells wide, and return its pixels and the width of a cell.
    fn picture(text: &mut Text, mut frame: Frame) -> (Vec<u32>, usize) {
        let m = text.metrics(SIZE);
        frame.columns = 10;
        frame.cells.resize(10, Cell { letter: ' ', background: settings::BACKGROUND, ..Cell::default() });
        let (width, height) = (10 * m.cell_width as usize, m.cell_height as usize);
        let mut pixels = vec![0; width * height];
        draw(&mut Canvas { pixels: &mut pixels, width, height }, text, &m, SIZE, 0.0, &frame);
        (pixels, m.cell_width as usize)
    }

    #[test]
    fn composing_text_shows_when_the_cursor_is_hidden() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        let (empty, _) = picture(&mut text, Frame::default());
        let composing = Frame { typing_at: Some((2, 0)), composing: "ကျ".into(), ..Frame::default() };
        assert!(picture(&mut text, composing).0 != empty);
    }

    #[test]
    fn symbols_leave_the_next_letter_alone() {
        let Ok(mut text) = Text::new() else { return };
        for symbol in ['⚠', '✔', '⏸', 'ℹ', '●'] {
            for (blanks, room) in [(0, 1.0), (1, 1.5)] {
                // The letter after the symbol is invisible, so any ink there is the symbol's.
                let hidden = Look { colour: settings::BACKGROUND, ..Look::default() };
                let cell = |letter, look| Cell { letter, look, background: settings::BACKGROUND, ..Cell::default() };
                let mut cells = vec![cell(symbol, Look { colour: 0xffffff, ..Look::default() })];
                cells.resize(1 + blanks, cell(' ', hidden));
                cells.push(cell('x', hidden));
                let (pixels, cw) = picture(&mut text, Frame { cells, ..Frame::default() });
                let end = (cw as f32 * room).ceil() as usize + 1; // one pixel for soft edges
                let spilled = pixels.chunks(10 * cw).any(|line| line[end..].iter().any(|&p| p != settings::BACKGROUND));
                assert!(!spilled, "{symbol} with {blanks} blanks after it");
            }
        }
    }

    #[test]
    fn only_wide_symbols_shrink() {
        assert_eq!(symbol_fit('⚠', 1.05, false, false), 1.0);
        assert_eq!(symbol_fit('⚠', 2.0, false, false), 0.5);
        assert_eq!(symbol_fit('⚠', 1.5, false, true), 1.0);
        assert_eq!(symbol_fit('⚠', 2.0, true, false), 1.0);
        assert_eq!(symbol_fit('ℹ', 2.0, false, false), 0.5);
        assert_eq!(symbol_fit('म', 1.5, false, false), 1.0);
    }
}
