//! Draws panes, tabs and messages into a window-sized block of pixels.

use swash::scale::image::Content;
use unicode_width::UnicodeWidthChar;

use crate::burmese::{fit_scale, phrases};
use crate::keys::{HELP, HELP_NOTES};
use crate::settings;
use crate::tabs::Area;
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
    /// The colour of a selection or a search, over the background.
    pub selected: Option<u32>,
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
}

/// A part of the window to draw in. Nothing can be drawn outside it.
pub struct Canvas<'a> {
    /// The pixels of the whole window.
    pub pixels: &'a mut [u32],
    pub window_width: usize,
    pub area: Area,
}

pub fn mix(under: u32, over: u32, alpha: u32) -> u32 {
    let part = |shift: u32| {
        let (u, o) = ((under >> shift) & 255, (over >> shift) & 255);
        ((u * (255 - alpha) + o * alpha + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

impl Canvas<'_> {
    /// One row of pixels in the area.
    fn row(&mut self, y: usize) -> &mut [u32] {
        let start = (self.area.y as usize + y) * self.window_width + self.area.x as usize;
        &mut self.pixels[start..start + self.area.width as usize]
    }

    pub fn clear(&mut self, colour: u32) {
        (0..self.area.height as usize).for_each(|y| self.row(y).fill(colour));
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, colour: u32) {
        let clamp = |v: f32, max: u32| (v.round().max(0.0) as usize).min(max as usize);
        let (x0, x1) = (clamp(x, self.area.width), clamp(x + w, self.area.width));
        for row in clamp(y, self.area.height)..clamp(y + h, self.area.height) {
            if x0 < x1 {
                self.row(row)[x0..x1].fill(colour);
            }
        }
    }

    /// Fill a shape with smooth edges. `away` says how far a point is outside of it, and below
    /// zero inside. `strength` goes from 0 to 255.
    pub fn shape(&mut self, colour: u32, strength: u32, away: impl Fn(f32, f32) -> f32) {
        for y in 0..self.area.height as usize {
            for (x, pixel) in self.row(y).iter_mut().enumerate() {
                let cover = (0.5 - away(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    *pixel = mix(*pixel, colour, (cover * strength as f32) as u32);
                }
            }
        }
    }

    fn glyph(&mut self, image: &swash::scale::image::Image, x: i32, y: i32, colour: u32) {
        let place = image.placement;
        let step = if image.content == Content::Color { 4 } else { 1 };
        for row in 0..place.height as i32 {
            let py = y - place.top + row;
            if py < 0 || py >= self.area.height as i32 {
                continue;
            }
            let line = self.row(py as usize);
            for col in 0..place.width as i32 {
                let px = x + place.left + col;
                if px < 0 || px >= line.len() as i32 {
                    continue;
                }
                let from = (row as usize * place.width as usize + col as usize) * step;
                let to = &mut line[px as usize];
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

/// A box with round corners, for `Canvas::shape`.
pub fn round_box(corner: (f32, f32), size: (f32, f32), round: f32) -> impl Fn(f32, f32) -> f32 {
    let half = (size.0 / 2.0, size.1 / 2.0);
    let round = round.min(half.0).min(half.1).max(0.0);
    move |x, y| {
        let across = (x - corner.0 - half.0).abs() - half.0 + round;
        let down = (y - corner.1 - half.1).abs() - half.1 + round;
        across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0) - round
    }
}

/// A line with round ends, for `Canvas::shape`.
pub fn line(from: (f32, f32), to: (f32, f32), thick: f32) -> impl Fn(f32, f32) -> f32 {
    let along = (to.0 - from.0, to.1 - from.1);
    let length = (along.0 * along.0 + along.1 * along.1).max(f32::MIN_POSITIVE);
    move |x, y| {
        let at = (((x - from.0) * along.0 + (y - from.1) * along.1) / length).clamp(0.0, 1.0);
        (x - from.0 - along.0 * at).hypot(y - from.1 - along.1 * at) - thick / 2.0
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
            if let Some(image) = self.text.pixels(shaped.face, g.id, size, scale, shift, look.italic) {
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

/// Draw letters over what is there. The first one goes to `corner`.
pub fn draw(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, corner: (f32, f32), frame: &Frame) {
    if frame.columns == 0 {
        return;
    }
    let (cw, ch) = (m.cell_width as f32, m.cell_height as f32);
    let burmese_size = size * settings::BURMESE_SIZE;

    for (row, cells) in frame.cells.chunks(frame.columns).enumerate() {
        let top = corner.1 + row as f32 * ch;
        let x_of = |col: usize| corner.0 + col as f32 * cw;
        let baseline = top + m.baseline;

        // Where each cell starts and ends. In a phrase, that is where its syllable is drawn.
        let mut places: Vec<_> = (0..cells.len()).map(|col| (x_of(col), x_of(col + 1))).collect();
        let mut in_phrase = vec![false; cells.len()];
        let mut shaped_phrases = Vec::new();
        for p in phrases(cells.len(), |i| (cells[i].letter, cells[i].look)) {
            let columns = p.start..p.start + p.columns;
            let (mut letters, mut starts) = (String::new(), Vec::new());
            for cell in &cells[columns.clone()] {
                starts.push(letters.len());
                letters.push(cell.letter);
                letters.extend(&cell.marks);
            }
            let shaped = text.shape(&letters, cells[p.start].look.bold);
            let scale = fit_scale(shaped.width * burmese_size, p.columns as f32 * cw, settings::MAX_STRETCH);
            for (col, start) in columns.zip(starts) {
                let (from, to) = shaped.syllable_at(start);
                places[col] = (x_of(p.start) + from * burmese_size * scale, x_of(p.start) + to * burmese_size * scale);
                in_phrase[col] = true;
            }
            shaped_phrases.push((p, shaped, scale));
        }

        let mut paint = |col: usize, colour: u32| {
            // A short phrase can end before its last column does.
            let ends = shaped_phrases.iter().any(|(p, ..)| p.start + p.columns == col + 1);
            let (left, right) = (places[col].0, if ends { x_of(col + 1) } else { places[col].1 });
            canvas.fill(left, top, right - left, ch, colour);
        };
        for (col, cell) in cells.iter().enumerate().filter(|(_, c)| c.background != settings::BACKGROUND) {
            paint(col, cell.background);
        }
        // Later, because a cell that is not selected can share its syllable.
        for (col, colour) in cells.iter().enumerate().filter_map(|(col, cell)| Some((col, cell.selected?))) {
            paint(col, colour);
        }

        let mut cursor = frame.cursor.filter(|c| c.1 == row).map(|c| (c.0, c.2));
        for (p, shaped, scale) in &shaped_phrases {
            // The cursor marks the whole syllable, without breaking the phrase up.
            if let Some((col, shape)) = cursor.take_if(|c| (p.start..p.start + p.columns).contains(&c.0)) {
                let (left, right) = places[col];
                draw_cursor(canvas, left, top, (right - left).max(2.0), ch, shape, true);
            }
            let look = cells[p.start].look;
            let mut painter = Painter { canvas: &mut *canvas, text: &mut *text, size };
            painter.run(shaped, x_of(p.start), baseline, burmese_size, (*scale, 1.0), look);
            painter.lines(x_of(p.start), baseline, p.columns as f32 * cw, look);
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
            // Bold lines and blocks would not fit the ones next to them.
            let shaped = painter.text.shape(&letters, look.bold && !is_line_drawing(cell.letter));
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
}

/// What a tab says: its name, and what a program in it says about its work.
pub struct Label {
    pub name: String,
    /// A word, and its colour.
    pub status: Option<(String, u32)>,
}

/// Draw the label of a tab. The tab you see has the colour of the panes below it.
pub fn draw_tab(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, padding: f32, label: &Label, shown: bool) {
    let (width, height, cw) = (canvas.area.width as f32, canvas.area.height as f32, m.cell_width as f32);
    canvas.clear(if shown { settings::BACKGROUND } else { settings::TABS });
    if canvas.area.x > 0 {
        canvas.fill(0.0, 0.0, 1.0, height, settings::LINE);
    }
    let colour = if shown { settings::FOREGROUND } else { mix(settings::FOREGROUND, settings::BACKGROUND, settings::FADE) };
    let cells = label_cells(label, ((width - padding * 2.0) / cw) as usize, colour);
    let corner = ((width - cells.len() as f32 * cw) / 2.0, (height - m.cell_height as f32) / 2.0);
    draw(canvas, text, m, size, (corner.0.round(), corner.1.round()), &Frame { columns: cells.len(), cells, ..Frame::default() });
}

/// After the name comes a dot and then the word. In a narrow tab the word goes first, and then
/// the end of the name. The dot always stays.
fn label_cells(label: &Label, room: usize, colour: u32) -> Vec<Cell> {
    let Some((word, status)) = &label.status else { return name_cells(&label.name, room, colour) };
    // The dot is wider than a cell, so it also needs the blank after it.
    let mut end = name_cells(&format!(" ●  {word}"), usize::MAX, *status);
    if name_cells(&label.name, usize::MAX, colour).len() + end.len() > room {
        end.truncate(3);
    }
    let mut cells = name_cells(&label.name, room.saturating_sub(end.len()), colour);
    cells.extend(end);
    cells
}

/// Put a name into cells, as the terminal engine does with text. A long one ends in "…".
pub fn name_cells(name: &str, room: usize, colour: u32) -> Vec<Cell> {
    let cell = |letter, wide| Cell { letter, wide, look: Look { colour, ..Look::default() }, background: settings::BACKGROUND, ..Cell::default() };
    let mut cells: Vec<Cell> = Vec::new();
    for letter in name.chars().filter(|c| !c.is_control()) {
        match (letter.width(), cells.last_mut()) {
            (Some(0), Some(before)) => before.marks.push(letter),
            (Some(2), _) => cells.extend([cell(letter, true), cell(' ', false)]),
            _ => cells.push(cell(letter, false)),
        }
    }
    if cells.len() > room {
        cells.truncate(room.saturating_sub(1));
        cells.pop_if(|last| last.wide); // its other half is gone
        cells.push(cell('…', false));
    }
    cells
}

pub fn blank() -> Cell {
    Cell { letter: ' ', background: settings::BACKGROUND, ..Cell::default() }
}

/// The search field: what you type, and at the end how many places there are.
pub fn search_frame(columns: usize, text: &str, old: bool, count: &str, focused: bool, composing: &str) -> Frame {
    let faded = mix(settings::FOREGROUND, settings::BACKGROUND, settings::FADE);
    let count = name_cells(count, columns, faded);
    let end = columns - count.len();
    // You type at the end, so that is the part to show. Leave a blank after the cursor.
    let mut cells = name_cells(text, usize::MAX, settings::FOREGROUND);
    cells.drain(..(cells.len() + 2).saturating_sub(end).min(cells.len()));
    let cursor = cells.len();
    if old {
        cells.iter_mut().for_each(|cell| cell.selected = Some(settings::SELECTION));
    }
    if text.is_empty() {
        cells = name_cells("Find in this pane", end, faded);
    }
    cells.resize(end, blank());
    cells.extend(count);
    let shape = if focused { CursorShape::Bar } else { CursorShape::Outline };
    Frame { columns, cells, cursor: Some((cursor, 0, shape)), typing_at: Some((cursor, 0)), composing: composing.to_owned() }
}

/// The shortcuts in two columns, with notes below them.
fn help_frame() -> Frame {
    let heading = |text: &str| {
        let mut cells = name_cells(text, usize::MAX, settings::FOREGROUND);
        cells.iter_mut().for_each(|cell| cell.look.underline = true);
        cells
    };
    let part = |(name, lines): &(&str, &[(&str, &str)])| {
        let keys = lines.iter().map(|line| line.0.chars().count()).max().unwrap_or(0) + 2;
        let line = |line: &(&str, &str)| {
            let mut cells = name_cells(line.0, usize::MAX, settings::NOTE);
            cells.resize(keys, blank());
            cells.extend(name_cells(line.1, usize::MAX, settings::FOREGROUND));
            cells
        };
        [heading(name), Vec::new()].into_iter().chain(lines.iter().map(line)).collect::<Vec<_>>()
    };
    let [mut rows, right] = HELP.each_ref().map(part);
    let middle = rows.iter().map(Vec::len).max().unwrap_or(0) + 4;
    rows.resize(rows.len().max(right.len()), Vec::new());
    for (row, right) in rows.iter_mut().zip(right) {
        row.resize(middle, blank());
        row.extend(right);
    }
    rows.push(Vec::new());
    rows.extend(HELP_NOTES.map(|note| name_cells(note, usize::MAX, mix(settings::FOREGROUND, settings::BACKGROUND, settings::FADE))));
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    rows.iter_mut().for_each(|row| row.resize(columns, blank()));
    Frame { columns, cells: rows.concat(), ..Frame::default() }
}

/// Show the shortcuts in the middle of the window. If there is little room, the letters are smaller.
pub fn draw_help(canvas: &mut Canvas, text: &mut Text, mut size: f32) {
    let frame = help_frame();
    let (columns, rows) = (frame.columns as u32 + 4, (frame.cells.len() / frame.columns) as u32 + 2);
    let room = canvas.area;
    let mut m = text.metrics(size);
    while size > 4.0 && (columns * m.cell_width > room.width || rows * m.cell_height > room.height) {
        size -= 0.5;
        m = text.metrics(size);
    }
    let (width, height) = ((columns * m.cell_width).min(room.width), (rows * m.cell_height).min(room.height));
    let area = Area { x: room.x + (room.width - width) / 2, y: room.y + (room.height - height) / 2, width, height };
    draw_box(canvas, area);
    draw(canvas, text, &m, size, (m.cell_width as f32 * 2.0, m.cell_height as f32), &frame);
}

/// Draw an empty box with a line around it, for something that covers a part of the panes.
pub fn draw_box(canvas: &mut Canvas, area: Area) {
    canvas.area = area;
    canvas.clear(settings::TABS);
    for edge in area.outline() {
        canvas.area = edge;
        canvas.clear(settings::LINE);
    }
    canvas.area = area;
}

/// Show a short message from mterm itself in the top right corner.
pub fn draw_note(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, padding: f32, note: &str) {
    let (cw, ch) = (m.cell_width as f32, m.cell_height as f32);
    let look = Look { colour: settings::BACKGROUND, ..Look::default() };
    let shaped = text.shape(note, false);
    let width = shaped.width * size + cw * 2.0;
    // If there is not enough room, show the start.
    let x = (canvas.area.width as f32 - padding - width).max(0.0);
    canvas.fill(x, padding, width, ch, settings::NOTE);
    Painter { canvas, text, size }.run(&shaped, x + cw, padding + m.baseline, size, (1.0, 1.0), look);
}

/// Say where a link goes, in the bottom left corner as browsers do, or else at the top.
pub fn draw_address(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, padding: f32, address: &str, down: bool) {
    let room = canvas.area;
    let columns = (room.width as f32 - padding * 2.0) / m.cell_width as f32;
    let cells = name_cells(address, columns as usize, settings::FOREGROUND);
    let width = (cells.len() as u32 * m.cell_width + padding as u32 * 2).min(room.width);
    let height = (m.cell_height + padding as u32).min(room.height);
    draw_box(canvas, Area { x: room.x, y: if down { room.y + room.height - height } else { room.y }, width, height });
    draw(canvas, text, m, size, (padding, (padding / 2.0).floor()), &Frame { columns: cells.len(), cells, ..Frame::default() });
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
        let area = Area { x: 0, y: 0, width: 10 * m.cell_width, height: m.cell_height };
        let mut pixels = vec![settings::BACKGROUND; (area.width * area.height) as usize];
        draw(&mut Canvas { pixels: &mut pixels, window_width: area.width as usize, area }, text, &m, SIZE, (0.0, 0.0), &frame);
        (pixels, m.cell_width as usize)
    }

    #[test]
    fn a_pane_never_draws_outside_its_area() {
        let Ok(mut text) = Text::new() else { return };
        let m = text.metrics(SIZE);
        let area = Area { x: 20, y: 10, width: 3 * m.cell_width, height: m.cell_height };
        let (width, height) = (area.width as usize + 40, area.height as usize + 20);
        let mut pixels = vec![1; width * height];
        let mut canvas = Canvas { pixels: &mut pixels, window_width: width, area };
        let look = Look { colour: 0xffffff, underline: true, ..Look::default() };
        let cells = "ကျောင်း⚠Wj…".chars().map(|letter| Cell { letter, look, background: 0xff0000, ..Cell::default() }).collect::<Vec<_>>();
        let columns = cells.len();
        let frame = Frame { columns, cells, cursor: Some((8, 0, CursorShape::Block)), typing_at: Some((2, 0)), composing: "မင်္ဂလာပါ".into() };
        for corner in [(-7.0, -5.0), (0.0, 0.0), (9.0, 12.0)] {
            draw(&mut canvas, &mut text, &m, SIZE, corner, &frame);
        }
        draw_note(&mut canvas, &mut text, &m, SIZE, 8.0, "This message is too long for such a small pane.");
        for down in [true, false] {
            canvas.area = area;
            draw_address(&mut canvas, &mut text, &m, SIZE, 8.0, "https://example.com/a/long/address", down);
        }
        let inside = |i: usize| area.contains((i % width) as f64, (i / width) as f64);
        assert!(pixels.iter().enumerate().all(|(i, &p)| inside(i) || p == 1));
        assert!(pixels.iter().enumerate().any(|(i, &p)| inside(i) && p != 1));
    }

    #[test]
    fn colours_follow_the_syllables() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        // The first and the last column of pixels with a colour behind these cells.
        let coloured = |text: &mut Text, letters: &str, marked: std::ops::Range<usize>| {
            let mut cells = name_cells(letters, 10, settings::FOREGROUND);
            cells.iter_mut().for_each(|cell| cell.background = settings::TABS);
            cells[marked].iter_mut().for_each(|cell| cell.selected = Some(settings::FOUND));
            let (pixels, width) = picture(text, Frame { cells, ..Frame::default() });
            let line: Vec<_> = (0..width * 10).filter(|x| pixels.chunks(width * 10).any(|row| row[*x] == settings::FOUND)).collect();
            assert_eq!(line.last().unwrap() - line[0] + 1, line.len(), "no gaps in {letters}");
            (line[0], line.last().unwrap() + 1, width)
        };
        for letters in ["abc", "မြန်မာ စာ", "ကျောင်းသား", "း", "ခွင့် နှင့်"] {
            let columns = name_cells(letters, 10, 0).len();
            let (start, end, width) = coloured(&mut text, letters, 0..columns);
            assert_eq!((start, end), (0, columns * width), "all of {letters}");
            let mut before = (0, 0);
            for col in 0..columns {
                let (start, end, _) = coloured(&mut text, letters, col..col + 1);
                // A cell of the same syllable, or the next one. The last cell can have a blank after it.
                assert!(start == before.0 && end >= before.1 || start == before.1, "{letters} {col}: {start} to {end} after {before:?}");
                before = (start, end);
            }
            assert_eq!(before.1, columns * width);
        }
        let (start, end, width) = coloured(&mut text, "ခွင့် နှင့်", 3..5);
        let (shaped, size) = (text.shape("ခွင့် နှင့်", false), SIZE * settings::BURMESE_SIZE);
        let scale = fit_scale(shaped.width * size, 5.0 * width as f32, settings::MAX_STRETCH);
        let second = shaped.syllable_at("ခွင့် ".len()).0 * size * scale;
        assert!((start as f32 - second).abs() <= 1.0 && end == 5 * width, "the second word: {start} to {end}, drawn at {second}");
    }

    #[test]
    fn frames_are_the_same_in_bold() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        let mut drawn = |letters: &str, bold: bool| {
            let mut cells = name_cells(letters, 10, settings::FOREGROUND);
            cells.iter_mut().for_each(|cell| cell.look.bold = bold);
            picture(&mut text, Frame { cells, ..Frame::default() }).0
        };
        assert!(drawn("─│┼═║╭╯█▒▄", true) == drawn("─│┼═║╭╯█▒▄", false));
        assert!(drawn("frame", true) != drawn("frame", false));
    }

    #[test]
    fn names_of_tabs_fit_their_room() {
        let name = |name, room| {
            let cells = name_cells(name, room, 0);
            assert!(cells.len() <= room.max(1), "{name}");
            cells.iter().map(|c| std::iter::once(c.letter).chain(c.marks.iter().copied()).collect::<String>()).collect::<Vec<_>>().join("|")
        };
        assert_eq!(name("zsh", 5), "z|s|h");
        assert_eq!(name("a long name", 5), "a| |l|o|…");
        assert_eq!(name("ab\x1b\ncd", 9), "a|b|c|d");
        assert_eq!(name("ကို", 9), "ကို");
        assert_eq!(name("a中b", 9), "a|中| |b");
        assert_eq!(name("a中文", 4), "a|中| |…");
        assert_eq!(name("中文字", 4), "中| |…", "half a letter is not left over");
        assert_eq!(name("zsh", 0), "…");
    }

    #[test]
    fn the_dot_in_a_tab_always_stays() {
        let label = |name: &str, room| {
            let label = Label { name: name.into(), status: Some(("waiting".into(), 5)) };
            let cells = label_cells(&label, room, 1);
            assert!(cells.len() <= room.max(4), "{name}");
            let dot = cells.iter().position(|c| c.letter == '●').unwrap();
            assert!(cells[0].look.colour == 1 && cells[dot..].iter().all(|c| c.look.colour == 5));
            cells.iter().map(|c| c.letter).collect::<String>()
        };
        assert_eq!(label("2 zsh", 16), "2 zsh ●  waiting");
        assert_eq!(label("2 zsh", 15), "2 zsh ● ");
        assert_eq!(label("2 zsh", 8), "2 zsh ● ");
        assert_eq!(label("2 zsh", 7), "2 z… ● ");
        assert_eq!(label("2 zsh", 0), "… ● ");
    }

    #[test]
    fn the_search_field_shows_the_end_of_what_you_type() {
        let field = |columns, text: &str, count: &str| {
            let frame = search_frame(columns, text, false, count, true, "");
            assert_eq!((frame.cells.len(), frame.typing_at), (columns, frame.cursor.map(|cursor| (cursor.0, 0))));
            let letters: String = frame.cells.iter().flat_map(|cell| std::iter::once(cell.letter).chain(cell.marks.iter().copied())).collect();
            (letters, frame.cursor.unwrap().0)
        };
        assert_eq!(field(16, "ab", "1 of 3"), ("ab        1 of 3".into(), 2));
        assert_eq!(field(16, "abcdefghijk", "1 of 3"), ("defghijk  1 of 3".into(), 8));
        assert_eq!(field(16, "ကို", ""), ("ကို               ".into(), 1));
        assert_eq!(field(20, "", ""), ("Find in this pane   ".into(), 0));
        for columns in 1..9 {
            field(columns, "abcdef", "12 of 345");
            field(columns, "", "");
        }
    }

    #[test]
    fn the_help_fits_in_any_window() {
        let frame = help_frame();
        let (columns, rows) = (frame.columns + 4, frame.cells.len() / frame.columns + 2);
        assert!(columns * 9 <= 1000 && rows * 26 <= 640, "a new window shows it in normal letters");
        let Ok(mut text) = Text::new() else { return };
        for (width, height) in [(1000, 640), (500, 300), (90, 40), (1, 1)] {
            let area = Area { x: 3, y: 2, width, height };
            let (wide, high) = (width as usize + 5, height as usize + 5);
            let mut pixels = vec![1; wide * high];
            draw_help(&mut Canvas { pixels: &mut pixels, window_width: wide, area }, &mut text, SIZE);
            assert!(pixels.iter().enumerate().all(|(i, &p)| area.contains((i % wide) as f64, (i / wide) as f64) || p == 1));
        }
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
