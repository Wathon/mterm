//! The menu behind the button in the title bar. It looks like the one in Ubuntu's terminal.

use crate::keys::Shortcut;
use crate::screen::{Canvas, Frame, draw, line, mix, name_cells, round_box};
use crate::settings;
use crate::tabs::Area;
use crate::text::Text;

/// What is in the menu: its name, its keys, and what it does.
type Item = (&'static str, &'static str, Shortcut);

/// The parts of the menu, with a line between them. The first is one row, for the text size.
const PARTS: [&[Item]; 7] = [
    &[("-", "Win+-", Shortcut::SmallerText), ("100%", "Win+0", Shortcut::NormalText), ("+", "Win++", Shortcut::BiggerText)],
    &[("New Tab", "Win+T", Shortcut::NewTab), ("New Window", "Win+N", Shortcut::NewWindow)],
    &[
        ("Split Vertically", "Win+D", Shortcut::Split { side_by_side: true }),
        ("Split Horizontally", "Win+Shift+D", Shortcut::Split { side_by_side: false }),
        ("Maximize Pane", "Win+Shift+Enter", Shortcut::CoverPanes),
    ],
    &[
        ("Copy", "Win+C", Shortcut::Copy),
        ("Paste", "Win+V", Shortcut::Paste),
        ("Find", "Win+F", Shortcut::Find),
        ("Clear", "Win+K", Shortcut::Clear),
    ],
    &[("Full Screen", "Win+Enter", Shortcut::FullScreen)],
    &[("Close Pane", "Win+W", Shortcut::ClosePane), ("Close Tab", "Win+Alt+W", Shortcut::CloseTab)],
    &[("Keyboard Shortcuts", "Win+/", Shortcut::Help), ("About mterm", "", Shortcut::About)],
];
/// How many of the items are in the row for the text size.
const SIZES: usize = PARTS[0].len();

// Sizes in the menu, on a screen with normal scaling.
const LETTERS: f32 = 14.5;
const ROW: f32 = 30.0;
const SIZES_ROW: f32 = 42.0;
const BETWEEN: f32 = 11.0;
const MARGIN: f32 = 7.0;
const SIDE: f32 = 18.0;

/// What there is to work with now. The menu shows in grey what would have no effect.
#[derive(Clone, Copy, Default)]
pub struct Now {
    pub selected: bool,
    pub panes: bool,
    /// The size of the text, in percent.
    pub size: u32,
}

impl Now {
    fn can(self, shortcut: Shortcut) -> bool {
        match shortcut {
            Shortcut::Copy => self.selected,
            Shortcut::CoverPanes => self.panes,
            _ => true,
        }
    }
}

fn items() -> impl Iterator<Item = Item> {
    PARTS.into_iter().flatten().copied()
}

/// Where each item is from the top left corner, in the sizes above, and the height of the menu.
/// `lines` hears where the lines between the parts are.
fn places(width: f32, mut lines: impl FnMut(f32)) -> (Vec<[f32; 4]>, f32) {
    let third = width / SIZES as f32;
    let mut places: Vec<_> = (0..SIZES).map(|i| [third * i as f32, MARGIN, third, SIZES_ROW]).collect();
    let mut y = MARGIN + SIZES_ROW;
    for part in &PARTS[1..] {
        lines(y + BETWEEN / 2.0);
        y += BETWEEN;
        for _ in *part {
            places.push([0.0, y, width, ROW]);
            y += ROW;
        }
    }
    (places, y + MARGIN)
}

/// The open menu.
#[derive(Default)]
pub struct Menu {
    /// The item under the mouse, or the one you went to with the arrow keys.
    chosen: Option<usize>,
    /// Where it was last drawn, and how big one of its units was in pixels.
    area: Area,
    unit: f32,
}

impl Menu {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.area.contains(x, y)
    }

    /// The mouse moved. The answer is whether the menu looks different now.
    pub fn point(&mut self, x: f64, y: f64) -> bool {
        let chosen = self.contains(x, y).then(|| {
            let (x, y) = ((x as f32 - self.area.x as f32) / self.unit, (y as f32 - self.area.y as f32) / self.unit);
            let (places, _) = places(self.area.width as f32 / self.unit, |_| ());
            places.iter().position(|[left, top, width, height]| (*left..left + width).contains(&x) && (*top..top + height).contains(&y))
        });
        let chosen = chosen.flatten();
        chosen != std::mem::replace(&mut self.chosen, chosen)
    }

    /// Go to the next item that is of use, as with the arrow keys.
    pub fn step(&mut self, forwards: bool, now: Now) {
        let useful: Vec<usize> = items().enumerate().filter(|(_, item)| now.can(item.2)).map(|(i, _)| i).collect();
        let next = match self.chosen {
            Some(i) if forwards => useful.iter().find(|other| **other > i),
            Some(i) => useful.iter().rfind(|other| **other < i),
            // First comes what you most often want, not the size of the text.
            None if forwards => useful.iter().find(|i| **i >= SIZES),
            None => None,
        };
        self.chosen = next.or(if forwards { useful.first() } else { useful.last() }).copied();
    }

    /// What the chosen item does, if that is of use now.
    pub fn action(&self, now: Now) -> Option<Shortcut> {
        items().nth(self.chosen?).map(|item| item.2).filter(|does| now.can(*does))
    }

    /// Draw the menu at the top of the canvas, below a button whose middle is at `middle`. If
    /// there is little room, all of it is smaller.
    pub fn draw(&mut self, canvas: &mut Canvas, text: &mut Text, scale: f32, middle: u32, now: Now) {
        let room = canvas.area;
        let longest = |part: fn(&Item) -> usize| items().skip(SIZES).map(|item| part(&item)).max().unwrap_or(0) as u32;
        let (names, keys) = (longest(|item| item.0.len()), longest(|item| item.1.len()));
        let (mut unit, mut m, mut width, mut height);
        let mut share = 1.0;
        loop {
            unit = scale * share;
            m = text.metrics(LETTERS * unit);
            width = ((names + 3 + keys) * m.cell_width) as f32 + SIDE * 2.0 * unit;
            height = places(1.0, |_| ()).1 * unit;
            if share < 0.25 || width <= room.width as f32 && height <= room.height as f32 {
                break;
            }
            share -= 0.02;
        }
        let (wide, high) = ((width as u32).min(room.width), (height.ceil() as u32).min(room.height));
        let edge = ((6.0 * scale) as u32).min(room.width - wide);
        let x = middle.saturating_sub(wide / 2).min(room.x + room.width - wide - edge).max(room.x);
        (self.area, self.unit) = (Area { x, y: room.y, width: wide, height: high }, unit);

        canvas.area = self.area;
        let (wide, high, round) = (wide as f32, high as f32, 12.0 * unit);
        canvas.shape(settings::LINE, 255, round_box((0.0, 0.0), (wide, high), round));
        canvas.shape(settings::MENU, 255, round_box((1.0, 1.0), (wide - 2.0, high - 2.0), round - 1.0));
        let mut lines = Vec::new();
        let (places, _) = places(wide / unit, |y| lines.push((y * unit).round()));
        for y in lines {
            canvas.fill(6.0 * unit, y, wide - 12.0 * unit, 1.0, settings::LINE);
        }

        let faded = mix(settings::FOREGROUND, settings::MENU, 150);
        for (i, (item, place)) in items().zip(places).enumerate() {
            let [left, top, width, height] = place.map(|part| part * unit);
            let on = now.can(item.2);
            let middle = (left + width / 2.0, top + height / 2.0);
            let lit = on && self.chosen == Some(i);
            let mut write = |canvas: &mut Canvas, words: &str, colour: u32, at: &dyn Fn(f32) -> f32| {
                let cells = name_cells(words, usize::MAX, colour);
                let corner = (at((cells.len() as u32 * m.cell_width) as f32).round(), (middle.1 - m.cell_height as f32 / 2.0).round());
                draw(canvas, text, &m, LETTERS * unit, corner, &Frame { columns: cells.len(), cells, ..Frame::default() });
            };
            if i >= SIZES {
                if lit {
                    canvas.shape(settings::FOREGROUND, 30, round_box((left + 6.0 * unit, top), (width - 12.0 * unit, height), 7.0 * unit));
                }
                write(canvas, item.0, if on { settings::FOREGROUND } else { faded }, &|_| SIDE * unit);
                write(canvas, item.1, mix(settings::FOREGROUND, settings::MENU, if on { 100 } else { 170 }), &|wide| width - SIDE * unit - wide);
                continue;
            }
            if lit {
                let (half, high) = (if i == 1 { 30.0 * unit } else { 16.0 * unit }, 16.0 * unit);
                canvas.shape(settings::FOREGROUND, 30, round_box((middle.0 - half, middle.1 - high), (half * 2.0, high * 2.0), 8.0 * unit));
            }
            if i == 1 {
                let colour = if now.size == 100 { faded } else { settings::FOREGROUND };
                write(canvas, &format!("{}%", now.size), colour, &|wide| middle.0 - wide / 2.0);
                continue;
            }
            // A plus or a minus.
            let mut stroke = |x: f32, y: f32| canvas.shape(settings::FOREGROUND, 255, line((middle.0 - x * unit, middle.1 - y * unit), (middle.0 + x * unit, middle.1 + y * unit), 1.5 * unit));
            stroke(5.0, 0.0);
            if i == 2 {
                stroke(0.0, 5.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(menu: &Menu) -> &'static str {
        items().nth(menu.chosen.unwrap()).unwrap().0
    }

    #[test]
    fn the_keys_in_the_menu_do_the_same() {
        for (name, keys, does) in items().filter(|item| !item.1.is_empty()) {
            assert_eq!(crate::keys::tests::does(keys), [format!("{does:?}")], "{name}");
        }
    }

    #[test]
    fn the_menu_stays_in_the_window_and_finds_its_items() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        for (width, height, scale) in [(1000, 640, 1.0), (1200, 700, 2.0), (260, 200, 1.0), (30, 9, 1.0), (1, 1, 1.0)] {
            let room = Area { x: 0, y: 46, width, height };
            let (wide, high) = (width as usize + 5, height as usize + 50);
            let mut pixels = vec![1; wide * high];
            let mut menu = Menu::default();
            menu.draw(&mut Canvas { pixels: &mut pixels, window_width: wide, area: room }, &mut text, scale, width * 9 / 10, Now::default());
            assert!(pixels.iter().enumerate().all(|(i, &p)| room.contains((i % wide) as f64, (i / wide) as f64) || p == 1));
            if height == 640 {
                assert_eq!(menu.unit, 1.0, "a new window shows it in its normal size");
            }
            if height >= 200 {
                for (i, [x, y, w, h]) in places(menu.area.width as f32 / menu.unit, |_| ()).0.into_iter().enumerate() {
                    menu.point(f64::from(menu.area.x as f32 + (x + w / 2.0) * menu.unit), f64::from(menu.area.y as f32 + (y + h / 2.0) * menu.unit));
                    assert_eq!(menu.chosen, Some(i));
                }
                menu.point(f64::from(menu.area.x + 5), f64::from(menu.area.y));
                assert_eq!(menu.chosen, None);
            }
        }
    }

    #[test]
    fn the_arrow_keys_pass_what_is_of_no_use() {
        let (mut menu, now) = (Menu::default(), Now::default());
        let mut steps = Vec::new();
        for forwards in [true, false, false, false, false, true] {
            menu.step(forwards, now);
            steps.push(name(&menu));
        }
        assert_eq!(steps, ["New Tab", "+", "100%", "-", "About mterm", "-"]);
        menu.chosen = Some(6);
        menu.step(true, now);
        assert_eq!(name(&menu), "Paste");
        menu.chosen = Some(8);
        assert!(menu.action(now).is_none() && menu.action(Now { selected: true, ..now }).is_some());
    }
}
