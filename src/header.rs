//! The title bar. mterm draws it itself, to have its menu in it as GNOME's own programs do.

use crate::screen::{Canvas, Frame, draw, line, mix, name_cells, round_box};
use crate::settings;
use crate::tabs::Area;
use crate::text::Text;

/// The height of the bar, on a screen with normal scaling. So are the other sizes here.
pub const HEIGHT: f32 = 46.0;
const SLOT: f32 = 38.0;
const SIDE: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    NewTab,
    Menu,
    Minimize,
    Maximize,
    Close,
}

/// The buttons that fit, and the room that each has.
pub fn places(bar: Area, scale: f32) -> Vec<(Button, Area)> {
    let (slot, side) = ((SLOT * scale) as u32, (SIDE * scale) as u32);
    let from_right = [Button::Close, Button::Maximize, Button::Minimize, Button::Menu];
    let right = (1..).zip(from_right).filter_map(|(count, button)| Some((button, (bar.x + bar.width).checked_sub(side + slot * count)?)));
    let mut places: Vec<_> = right.map(|(button, x)| (button, Area { x, width: slot, ..bar })).collect();
    if bar.width > side * 2 + slot * 5 {
        places.push((Button::NewTab, Area { x: bar.x + side, width: slot, ..bar }));
    }
    places
}

pub fn button_at(bar: Area, scale: f32, x: f64, y: f64) -> Option<Button> {
    places(bar, scale).into_iter().find(|place| place.1.contains(x, y)).map(|place| place.0)
}

/// What the bar shows.
pub struct Look<'a> {
    pub title: &'a str,
    pub folder: &'a str,
    /// The button under the mouse, or the one whose menu is open.
    pub lit: Option<Button>,
    pub focused: bool,
    pub maximized: bool,
}

pub fn draw_bar(canvas: &mut Canvas, text: &mut Text, bar: Area, scale: f32, look: &Look) {
    canvas.area = bar;
    canvas.clear(settings::TABS);
    let colour = if look.focused { settings::FOREGROUND } else { mix(settings::FOREGROUND, settings::TABS, 120) };
    let places = places(bar, scale);
    for (button, area) in &places {
        draw_button(canvas, *area, scale, *button, look, colour);
    }

    // The title is in the middle of the window, or of what the buttons leave free.
    let gap = (8.0 * scale) as u32;
    let left = places.iter().find(|place| place.0 == Button::NewTab).map_or(bar.x, |place| place.1.x + place.1.width) + gap;
    let right = places.iter().filter(|place| place.0 != Button::NewTab).map(|place| place.1.x).min().unwrap_or(bar.x + bar.width).saturating_sub(gap);
    if right <= left {
        return;
    }
    let free = Area { x: left, width: right - left, ..bar };
    let folder = Some(look.folder).filter(|folder| !folder.is_empty() && *folder != look.title);
    let faded = mix(colour, settings::TABS, 110);
    let lines = [(Some(look.title), 16.0, true, colour, if folder.is_some() { 17.0 } else { HEIGHT / 2.0 }), (folder, 12.0, false, faded, 34.0)];
    for (words, size, bold, colour, middle) in lines {
        let Some(words) = words else { continue };
        let m = text.metrics(size * scale);
        let mut cells = name_cells(words, (free.width / m.cell_width) as usize, colour);
        cells.iter_mut().for_each(|cell| cell.look.bold = bold);
        let width = cells.len() as u32 * m.cell_width;
        let x = (bar.x + bar.width.saturating_sub(width) / 2).min(right.saturating_sub(width)).max(left);
        canvas.area = free;
        let corner = ((x - left) as f32, (middle * scale - m.cell_height as f32 / 2.0).round());
        draw(canvas, text, &m, size * scale, corner, &Frame { columns: cells.len(), cells, ..Frame::default() });
    }
}

fn draw_button(canvas: &mut Canvas, area: Area, scale: f32, button: Button, look: &Look, colour: u32) {
    canvas.area = area;
    let (x, y) = (area.width as f32 / 2.0, area.height as f32 / 2.0);
    let lit = look.lit == Some(button);
    let around = |half: f32, round: f32| round_box((x - half * scale, y - half * scale), (half * 2.0 * scale, half * 2.0 * scale), round * scale);
    // The buttons for the window are always round, as GNOME's are.
    match button {
        Button::NewTab | Button::Menu if lit => canvas.shape(settings::FOREGROUND, 35, around(16.0, 8.0)),
        Button::NewTab | Button::Menu => {}
        _ => canvas.shape(settings::FOREGROUND, if lit { 55 } else { 25 }, around(12.0, 12.0)),
    }
    let thick = 1.5 * scale;
    let mut stroke = |from: (f32, f32), to: (f32, f32)| {
        canvas.shape(colour, 255, line((x + from.0 * scale, y + from.1 * scale), (x + to.0 * scale, y + to.1 * scale), thick));
    };
    match button {
        Button::NewTab => {
            stroke((-6.0, 0.0), (6.0, 0.0));
            stroke((0.0, -6.0), (0.0, 6.0));
        }
        Button::Menu => [-5.0, 0.0, 5.0].into_iter().for_each(|down| stroke((-6.0, down), (6.0, down))),
        Button::Minimize => stroke((-4.0, 3.5), (4.0, 3.5)),
        Button::Close => {
            stroke((-3.5, -3.5), (3.5, 3.5));
            stroke((-3.5, 3.5), (3.5, -3.5));
        }
        Button::Maximize => {
            let mut square = |left: f32, top: f32, side: f32| {
                let (right, bottom) = (left + side, top + side);
                [((left, top), (right, top)), ((right, top), (right, bottom)), ((right, bottom), (left, bottom)), ((left, bottom), (left, top))].into_iter().for_each(|(from, to)| stroke(from, to));
            };
            if look.maximized {
                square(-4.5, -1.5, 6.0);
                stroke((-1.5, -4.5), (4.5, -4.5));
                stroke((4.5, -4.5), (4.5, 1.5));
            } else {
                square(-4.0, -4.0, 8.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_found_and_stay_apart() {
        let bar = Area { x: 0, y: 0, width: 1000, height: 46 };
        let found = |x| button_at(bar, 1.0, x, 20.0);
        assert_eq!([found(20.0), found(500.0), found(860.0), found(900.0), found(940.0), found(975.0)], [Some(Button::NewTab), None, Some(Button::Menu), Some(Button::Minimize), Some(Button::Maximize), Some(Button::Close)]);
        assert_eq!(button_at(bar, 1.0, 975.0, 46.0), None);
        for width in 0..400 {
            let mut places = places(Area { width, ..bar }, 1.0);
            places.sort_by_key(|place| place.1.x);
            assert!(places.windows(2).all(|two| two[0].1.x + two[0].1.width <= two[1].1.x));
            assert!(places.iter().all(|place| place.1.x + place.1.width <= width));
        }
    }

    #[test]
    fn a_bar_of_any_size_can_be_drawn() {
        let Ok(mut text) = Text::new() else { return }; // no fonts on this computer
        for (width, height, scale) in [(1000, 46, 1.0), (260, 46, 1.0), (100, 20, 1.0), (1, 1, 1.0), (900, 92, 2.0)] {
            let mut pixels = vec![1; width as usize * (height as usize + 1)];
            let look = Look { title: "a title that is long, ကျောင်း", folder: "~/some/folder", lit: Some(Button::Menu), focused: true, maximized: true };
            draw_bar(&mut Canvas { pixels: &mut pixels, window_width: width as usize, area: Area::default() }, &mut text, Area { x: 0, y: 0, width, height }, scale, &look);
            assert!(pixels[width as usize * height as usize..].iter().all(|&p| p == 1));
        }
    }
}
