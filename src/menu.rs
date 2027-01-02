//! The menu bar at the top of the window: what mterm can do, in iTerm2's menus and with its
//! names.

use crate::keys::Shortcut;
use crate::screen::{Canvas, Cell, Frame, blank, draw, draw_box, mix, name_cells};
use crate::settings;
use crate::tabs::Area;
use crate::text::{Metrics, Text};

/// A line of a menu: its name, its keys, and what it does.
type Item = (&'static str, &'static str, Shortcut);

/// The menus. Between the parts of a menu there is a line.
const MENUS: [(&str, &[&[Item]]); 5] = [
    ("Shell", &[
        &[("New window", "Win+N", Shortcut::NewWindow), ("New tab", "Win+T", Shortcut::NewTab)],
        &[
            ("Split vertically", "Win+D", Shortcut::Split { side_by_side: true }),
            ("Split horizontally", "Win+Shift+D", Shortcut::Split { side_by_side: false }),
        ],
        &[
            ("Close pane", "Win+W", Shortcut::ClosePane),
            ("Close tab", "Win+Alt+W", Shortcut::CloseTab),
            ("Close window", "Win+Shift+W", Shortcut::CloseWindow),
        ],
    ]),
    ("Edit", &[
        &[("Copy", "Win+C", Shortcut::Copy), ("Paste", "Win+V", Shortcut::Paste), ("Select all", "Win+A", Shortcut::SelectAll)],
        &[("Clear buffer", "Win+K", Shortcut::Clear)],
        &[
            ("Find", "Win+F", Shortcut::Find),
            ("Find next", "Win+G", Shortcut::FindNext { up: true }),
            ("Find previous", "Win+Shift+G", Shortcut::FindNext { up: false }),
            ("Use selection for find", "Win+E", Shortcut::FindSelected),
        ],
    ]),
    ("View", &[
        &[("Full screen", "Win+Enter", Shortcut::FullScreen), ("Maximize active pane", "Win+Shift+Enter", Shortcut::CoverPanes)],
        &[
            ("Make text bigger", "Win++", Shortcut::BiggerText),
            ("Make text normal size", "Win+0", Shortcut::NormalText),
            ("Make text smaller", "Win+-", Shortcut::SmallerText),
        ],
    ]),
    ("Window", &[
        &[
            ("Select next tab", "Win+Shift+]", Shortcut::NextTab { forwards: true }),
            ("Select previous tab", "Win+Shift+[", Shortcut::NextTab { forwards: false }),
        ],
        &[
            ("Select next pane", "Win+]", Shortcut::NextPane { forwards: true }),
            ("Select previous pane", "Win+[", Shortcut::NextPane { forwards: false }),
        ],
    ]),
    ("Help", &[&[("Shortcuts", "Win+/", Shortcut::Help)]]),
];

/// What there is to work with now. The menus show in grey what would have no effect.
#[derive(Clone, Copy, Default)]
pub struct Now {
    pub selected: bool,
    pub tabs: bool,
    pub panes: bool,
}

impl Now {
    fn can(self, shortcut: Shortcut) -> bool {
        match shortcut {
            Shortcut::Copy | Shortcut::FindSelected => self.selected,
            Shortcut::NextTab { .. } => self.tabs,
            Shortcut::NextPane { .. } | Shortcut::CoverPanes => self.panes,
            _ => true,
        }
    }
}

/// Where the names of the menus are in the bar. Each has a blank cell on both sides.
fn places(bar: Area, cell: u32) -> impl Iterator<Item = Area> {
    MENUS.iter().scan(0, move |from, menu| {
        let (x, width) = (*from, (menu.0.len() as u32 + 2) * cell);
        *from += width;
        Some(Area { x: bar.x + x.min(bar.width), width: width.min(bar.width.saturating_sub(x)), ..bar })
    })
}

/// The menu whose name is at a place in the window.
pub fn name_at(bar: Area, cell: u32, x: f64, y: f64) -> Option<usize> {
    places(bar, cell).position(|area| area.contains(x, y))
}

/// Draw the bar with the names. `lit` is the menu that is open or under the mouse.
pub fn draw_bar(canvas: &mut Canvas, text: &mut Text, m: &Metrics, size: f32, bar: Area, lit: Option<usize>) {
    canvas.area = bar;
    canvas.clear(settings::TABS);
    for (menu, area) in places(bar, m.cell_width).enumerate() {
        canvas.area = area;
        if lit == Some(menu) {
            canvas.clear(settings::SELECTION);
        }
        let cells = name_cells(MENUS[menu].0, usize::MAX, settings::FOREGROUND);
        let down = (bar.height.saturating_sub(m.cell_height) / 2) as f32;
        draw(canvas, text, m, size, (m.cell_width as f32, down), &Frame { columns: cells.len(), cells, ..Frame::default() });
    }
    canvas.area = bar.outline()[1];
    canvas.clear(settings::LINE);
}

/// An open menu.
pub struct Menu {
    /// Which one it is.
    pub open: usize,
    /// The row under the mouse, or the one you went to with the arrow keys.
    chosen: Option<usize>,
    /// Where it was last drawn, and how high a row was.
    area: Area,
    row: u32,
}

/// The rows of a menu. None is a line between two parts.
fn rows(menu: usize) -> Vec<Option<Item>> {
    MENUS[menu].1.iter().flat_map(|part| std::iter::once(None).chain(part.iter().copied().map(Some))).skip(1).collect()
}

impl Menu {
    pub fn new(open: usize) -> Self {
        Self { open, chosen: None, area: Area::default(), row: 0 }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.area.contains(x, y)
    }

    /// The mouse moved. The answer is whether the menu looks different now.
    pub fn point(&mut self, x: f64, y: f64) -> bool {
        // There is half a row of room above the first.
        let down = (y - f64::from(self.area.y)) / f64::from(self.row.max(1)) - 0.5;
        let chosen = (self.contains(x, y) && down >= 0.0).then_some(down as usize).filter(|row| matches!(rows(self.open).get(*row), Some(Some(_))));
        chosen != std::mem::replace(&mut self.chosen, chosen)
    }

    /// Go to the next row that is of use, as with the arrow keys.
    pub fn step(&mut self, down: bool, now: Now) {
        let rows = rows(self.open);
        let useful: Vec<usize> = (0..rows.len()).filter(|row| rows[*row].is_some_and(|item| now.can(item.2))).collect();
        let next = match self.chosen {
            Some(row) if down => useful.iter().find(|other| **other > row),
            Some(row) => useful.iter().rfind(|other| **other < row),
            None => None,
        };
        self.chosen = next.or(if down { useful.first() } else { useful.last() }).copied();
    }

    /// Go to the menu beside this one, and to its first row.
    pub fn turn(&mut self, right: bool, now: Now) {
        *self = Self::new((self.open + if right { 1 } else { MENUS.len() - 1 }) % MENUS.len());
        self.step(true, now);
    }

    /// What the chosen row does, if that is of use now.
    pub fn action(&self, now: Now) -> Option<Shortcut> {
        let item = (*rows(self.open).get(self.chosen?)?)?;
        Some(item.2).filter(|does| now.can(*does))
    }

    /// Draw the menu below its name. If there is little room, the letters are smaller.
    pub fn draw(&mut self, canvas: &mut Canvas, text: &mut Text, mut size: f32, bar: Area, now: Now) {
        let room = canvas.area;
        let frame = frame(self.open, self.chosen, now);
        let columns = frame.columns as u32;
        let high = (frame.cells.len() / frame.columns) as u32 + 1;
        let mut m: Metrics = text.metrics(size);
        let x = places(bar, m.cell_width).nth(self.open).map_or(0, |area| area.x);
        while size > 4.0 && (columns * m.cell_width > room.width || high * m.cell_height > room.height) {
            size -= 0.5;
            m = text.metrics(size);
        }
        let (width, height) = ((columns * m.cell_width).min(room.width), (high * m.cell_height).min(room.height));
        self.row = m.cell_height;
        self.area = Area { x: x.min(room.x + room.width - width), y: room.y, width, height };
        draw_box(canvas, self.area);
        let top = m.cell_height / 2;
        draw(canvas, text, &m, size, (0.0, top as f32), &frame);
        for (row, _) in rows(self.open).iter().enumerate().filter(|row| row.1.is_none()) {
            let down = top + row as u32 * m.cell_height + m.cell_height / 2;
            if down < height {
                canvas.area = Area { y: self.area.y + down, height: 1, ..self.area };
                canvas.clear(settings::LINE);
            }
        }
    }
}

/// The rows of a menu as cells, with a blank cell on both sides.
fn frame(menu: usize, chosen: Option<usize>, now: Now) -> Frame {
    let rows = rows(menu);
    let longest = |part: fn(&Item) -> usize| rows.iter().flatten().map(part).max().unwrap_or(0);
    let names = 1 + longest(|item| item.0.len()) + 3;
    let columns = names + longest(|item| item.1.len()) + 1;
    let faded = mix(settings::FOREGROUND, settings::TABS, 150);
    let mut cells: Vec<Cell> = Vec::new();
    for (row, item) in rows.iter().enumerate() {
        let mut line = vec![blank()];
        if let Some((name, keys, does)) = item {
            let on = now.can(*does);
            line.extend(name_cells(name, columns, if on { settings::FOREGROUND } else { faded }));
            line.resize(names, blank());
            line.extend(name_cells(keys, columns, if on { settings::NOTE } else { faded }));
            line.resize(columns, blank());
            if on && chosen == Some(row) {
                line.iter_mut().for_each(|cell| cell.selected = Some(settings::SELECTION));
            }
        }
        line.resize(columns, blank());
        cells.extend(line);
    }
    Frame { columns, cells, ..Frame::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(menu: &Menu) -> &'static str {
        rows(menu.open)[menu.chosen.unwrap()].unwrap().0
    }

    #[test]
    fn the_keys_in_the_menus_do_the_same() {
        for (name, keys, does) in MENUS.iter().flat_map(|menu| menu.1).copied().flatten() {
            assert_eq!(crate::keys::tests::does(keys), [format!("{does:?}")], "{name}");
        }
    }

    #[test]
    fn the_names_in_the_bar_are_found() {
        let bar = Area { x: 0, y: 0, width: 200, height: 30 };
        let found = |x, y| name_at(bar, 10, x, y);
        assert_eq!([found(0.0, 0.0), found(69.0, 29.0), found(70.0, 5.0), found(150.0, 5.0)], [Some(0), Some(0), Some(1), Some(2)]);
        // The window ends in the fourth.
        assert_eq!([found(199.0, 5.0), found(200.0, 5.0), found(5.0, 30.0)], [Some(3), None, None]);
    }

    #[test]
    fn the_menus_stay_in_the_window_and_find_their_rows() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        for (width, height) in [(1000, 600), (300, 200), (90, 40), (1, 1)] {
            for open in 0..MENUS.len() {
                let bar = Area { x: 0, y: 0, width, height: 30 };
                let room = Area { y: 30, height, ..bar };
                let (wide, high) = (width as usize + 5, height as usize + 35);
                let mut pixels = vec![1; wide * high];
                let mut menu = Menu::new(open);
                let mut canvas = Canvas { pixels: &mut pixels, window_width: wide, area: room };
                menu.draw(&mut canvas, &mut text, 16.0, bar, Now::default());
                assert!(pixels.iter().enumerate().all(|(i, &p)| room.contains((i % wide) as f64, (i / wide) as f64) || p == 1));
                if width >= 300 {
                    for (row, item) in rows(open).iter().enumerate() {
                        menu.point(f64::from(menu.area.x + 5), f64::from(menu.area.y + menu.row * (row as u32 + 1)));
                        assert_eq!(menu.chosen, item.map(|_| row));
                    }
                    menu.point(f64::from(menu.area.x + 5), f64::from(menu.area.y + 1));
                    assert_eq!(menu.chosen, None);
                }
            }
        }
    }

    #[test]
    fn the_arrow_keys_pass_what_is_of_no_use() {
        let (mut menu, now) = (Menu::new(1), Now::default());
        let mut steps = Vec::new();
        for down in [true, true, false, false, true] {
            menu.step(down, now);
            steps.push(name(&menu));
        }
        assert_eq!(steps, ["Paste", "Select all", "Paste", "Find previous", "Paste"]);
        menu.turn(false, now);
        assert_eq!(name(&menu), "New window");
        menu.turn(false, now);
        assert_eq!(name(&menu), "Shortcuts");
        // Nothing in this menu is of use now.
        menu.turn(false, now);
        assert!(menu.chosen.is_none() && menu.action(now).is_none());
        menu.chosen = Some(0);
        assert!(menu.action(now).is_none() && menu.action(Now { tabs: true, ..now }).is_some());
    }
}
