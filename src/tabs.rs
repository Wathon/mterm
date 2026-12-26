//! The tabs of the window, and where the panes in each of them go.

use std::cmp::Reverse;

/// Names one pane for as long as mterm runs.
pub type Id = usize;

/// How thick the line between two panes is, in pixels.
const LINE: u32 = 2;
/// How close to a line the mouse can take hold of it.
const REACH: f64 = 4.0;

/// A part of the window, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub fn contains(self, x: f64, y: f64) -> bool {
        self.near(x, y, (0.0, 0.0))
    }

    /// Whether a point is inside, or at most this far away from it.
    fn near(self, x: f64, y: f64, far: (f64, f64)) -> bool {
        let within = |at: f64, from: u32, length: u32, far: f64| at >= f64::from(from) - far && at < f64::from(from + length) + far;
        within(x, self.x, self.width, far.0) && within(y, self.y, self.height, far.1)
    }

    /// Cut in two, side by side or one above the other. The line between them is in the middle.
    fn cut(self, side_by_side: bool, share: f32) -> [Area; 3] {
        let length = if side_by_side { self.width } else { self.height };
        let line = LINE.min(length);
        let first = ((length - line) as f32 * share).round() as u32;
        let part = |from: u32, length: u32| {
            if side_by_side {
                Area { x: self.x + from, width: length, ..self }
            } else {
                Area { y: self.y + from, height: length, ..self }
            }
        };
        [part(0, first), part(first, line), part(first + line, length - line - first)]
    }

    /// Four lines along the inside of the edges.
    pub fn outline(self) -> [Area; 4] {
        let (thick, tall) = (LINE.min(self.width), LINE.min(self.height));
        let (right, bottom) = (self.x + self.width - thick, self.y + self.height - tall);
        let (across, down) = (Area { height: tall, ..self }, Area { width: thick, ..self });
        [across, Area { y: bottom, ..across }, down, Area { x: right, ..down }]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// The panes of a tab: a single one, or two parts with a line between them.
#[derive(Debug, PartialEq)]
enum Panes {
    One(Id),
    Two { side_by_side: bool, share: f32, parts: Box<[Panes; 2]> },
}

impl Panes {
    fn split(&mut self, at: Id, new: Id, side_by_side: bool) {
        match self {
            Panes::One(id) if *id == at => {
                *self = Panes::Two { side_by_side, share: 0.5, parts: Box::new([Panes::One(at), Panes::One(new)]) };
            }
            Panes::One(_) => {}
            Panes::Two { parts, .. } => parts.iter_mut().for_each(|part| part.split(at, new, side_by_side)),
        }
    }

    /// Take a pane away and give its room to what was next to it. The answer is the pane that is
    /// nearest now, or None if this pane is not here or is the only one.
    fn remove(&mut self, gone: Id) -> Option<Id> {
        let Panes::Two { parts, .. } = self else { return None };
        let [first, second] = &mut **parts;
        let (rest, nearest) = if *first == Panes::One(gone) {
            let nearest = *second.all().first()?;
            (second, nearest)
        } else if *second == Panes::One(gone) {
            let nearest = *first.all().last()?;
            (first, nearest)
        } else {
            return first.remove(gone).or_else(|| second.remove(gone));
        };
        *self = std::mem::replace(rest, Panes::One(gone));
        Some(nearest)
    }

    /// Every pane, from left to right and from top to bottom.
    fn all(&self) -> Vec<Id> {
        self.places(Area::default()).into_iter().map(|(id, _)| id).collect()
    }

    fn places(&self, area: Area) -> Vec<(Id, Area)> {
        match self {
            Panes::One(id) => vec![(*id, area)],
            Panes::Two { side_by_side, share, parts } => {
                let [first, _, second] = area.cut(*side_by_side, *share);
                let mut places = parts[0].places(first);
                places.extend(parts[1].places(second));
                places
            }
        }
    }

    /// The lines between panes, and whether the panes of each are side by side.
    fn lines(&self, area: Area) -> Vec<(Area, bool)> {
        let Panes::Two { side_by_side, share, parts } = self else { return Vec::new() };
        let [first, line, second] = area.cut(*side_by_side, *share);
        let mut lines = vec![(line, *side_by_side)];
        lines.extend(parts[0].lines(first));
        lines.extend(parts[1].lines(second));
        lines
    }

    /// Move a line to the mouse. `number` counts down to the line, in the order of `lines`.
    fn drag(&mut self, number: &mut usize, area: Area, mouse: (f64, f64)) -> bool {
        let Panes::Two { side_by_side, share, parts } = self else { return false };
        if *number == 0 {
            let (at, from, length) = if *side_by_side { (mouse.0, area.x, area.width) } else { (mouse.1, area.y, area.height) };
            *share = share_of((at - f64::from(from)) as f32, length);
            return true;
        }
        *number -= 1;
        let [first, _, second] = area.cut(*side_by_side, *share);
        parts[0].drag(number, first, mouse) || parts[1].drag(number, second, mouse)
    }

    /// Move the nearest line beside a pane by some pixels.
    fn push_line(&mut self, id: Id, to: Direction, area: Area, pixels: f32) -> bool {
        let Panes::Two { side_by_side, share, parts } = self else { return false };
        let [first, _, second] = area.cut(*side_by_side, *share);
        let (part, place) = if parts[0].all().contains(&id) { (0, first) } else { (1, second) };
        if parts[part].push_line(id, to, place, pixels) {
            return true;
        }
        if matches!(to, Direction::Left | Direction::Right) != *side_by_side {
            return false;
        }
        let length = if *side_by_side { area.width } else { area.height };
        let by = if matches!(to, Direction::Right | Direction::Down) { pixels } else { -pixels };
        *share = share_of(*share * length as f32 + by, length);
        true
    }

    /// The pane on one side of another. Of several, the one that shares the longest edge.
    fn towards(&self, id: Id, to: Direction, area: Area) -> Option<Id> {
        let places = self.places(area);
        let from = places.iter().find(|place| place.0 == id)?.1;
        let shared = |a: u32, a_length: u32, b: u32, b_length: u32| (a + a_length).min(b + b_length).saturating_sub(a.max(b));
        let edge = |other: Area| {
            let (gap, edge) = match to {
                Direction::Left => (from.x.checked_sub(other.x + other.width)?, shared(from.y, from.height, other.y, other.height)),
                Direction::Right => (other.x.checked_sub(from.x + from.width)?, shared(from.y, from.height, other.y, other.height)),
                Direction::Up => (from.y.checked_sub(other.y + other.height)?, shared(from.x, from.width, other.x, other.width)),
                Direction::Down => (other.y.checked_sub(from.y + from.height)?, shared(from.x, from.width, other.x, other.width)),
            };
            (gap <= LINE && edge > 0).then_some(edge)
        };
        let beside = places.iter().filter(|place| place.0 != id).filter_map(|&(id, area)| Some((id, edge(area)?)));
        beside.min_by_key(|&(_, edge)| Reverse(edge)).map(|(id, _)| id)
    }
}

/// How much of `length` comes before a line at `at`. Neither side may disappear.
fn share_of(at: f32, length: u32) -> f32 {
    (at / length.max(1) as f32).clamp(0.1, 0.9)
}

/// The number after this one, or before it. After the last comes the first.
fn step(at: usize, count: usize, forwards: bool) -> usize {
    (at + if forwards { 1 } else { count - 1 }) % count
}

struct Tab {
    panes: Panes,
    active: Id,
    /// Whether the active pane covers the others for now.
    covering: bool,
}

impl Tab {
    fn new(id: Id) -> Self {
        Tab { panes: Panes::One(id), active: id, covering: false }
    }

    fn places(&self, room: Area) -> Vec<(Id, Area)> {
        if self.covering { vec![(self.active, room)] } else { self.panes.places(room) }
    }
}

/// All tabs, and which one you see. There is always at least one tab, with at least one pane.
/// `room` is the part of the window that the panes share.
pub struct Tabs {
    tabs: Vec<Tab>,
    shown: usize,
}

impl Tabs {
    pub fn new(first: Id) -> Self {
        Tabs { tabs: vec![Tab::new(first)], shown: 0 }
    }

    pub fn count(&self) -> usize {
        self.tabs.len()
    }

    pub fn shown(&self) -> usize {
        self.shown
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.shown]
    }

    /// The pane that gets the keyboard.
    pub fn active(&self) -> Id {
        self.tab().active
    }

    /// The pane that each tab is named after.
    pub fn names(&self) -> impl Iterator<Item = Id> {
        self.tabs.iter().map(|tab| tab.active)
    }

    /// Every pane in a tab.
    pub fn panes_in(&self, tab: usize) -> Vec<Id> {
        self.tabs.get(tab).map_or(Vec::new(), |tab| tab.panes.all())
    }

    /// The tab that a pane is in.
    pub fn tab_of(&self, id: Id) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.panes.all().contains(&id))
    }

    /// Open a tab after the others and show it.
    pub fn add(&mut self, id: Id) {
        self.tabs.push(Tab::new(id));
        self.shown = self.tabs.len() - 1;
    }

    /// Show a tab, if there are that many.
    pub fn show(&mut self, tab: usize) {
        if tab < self.tabs.len() {
            self.shown = tab;
        }
    }

    pub fn next_tab(&mut self, forwards: bool) {
        self.shown = step(self.shown, self.tabs.len(), forwards);
    }

    /// Cut the active pane in two. The new one goes to its right, or below it.
    pub fn split(&mut self, new: Id, side_by_side: bool) {
        let tab = &mut self.tabs[self.shown];
        tab.panes.split(tab.active, new, side_by_side);
        self.select(new);
    }

    /// Give a pane the keyboard, and show its tab.
    pub fn select(&mut self, id: Id) {
        let Some(at) = self.tab_of(id) else { return };
        self.shown = at;
        let tab = &mut self.tabs[at];
        tab.covering &= tab.active == id;
        tab.active = id;
    }

    pub fn next_pane(&mut self, forwards: bool) {
        let panes = self.tab().panes.all();
        if let Some(at) = panes.iter().position(|&id| id == self.active()) {
            self.select(panes[step(at, panes.len(), forwards)]);
        }
    }

    /// Go to the pane on one side of the active one.
    pub fn go(&mut self, to: Direction, room: Area) {
        if let Some(id) = self.tab().panes.towards(self.active(), to, room) {
            self.select(id);
        }
    }

    /// Let the active pane cover the others in its tab, or show them again.
    pub fn cover(&mut self) {
        let tab = &mut self.tabs[self.shown];
        tab.covering = !tab.covering && matches!(tab.panes, Panes::Two { .. });
    }

    /// Whether other panes are hidden behind the active one.
    pub fn covering(&self) -> bool {
        self.tab().covering && matches!(self.tab().panes, Panes::Two { .. })
    }

    /// Take a pane away, and its tab if nothing else is in there. The very last pane stays.
    pub fn remove(&mut self, id: Id) {
        let Some(at) = self.tab_of(id) else { return };
        let tab = &mut self.tabs[at];
        if let Some(nearest) = tab.panes.remove(id) {
            if tab.active == id {
                tab.active = nearest;
                tab.covering = false;
            }
        } else if self.tabs.len() > 1 {
            self.tabs.remove(at);
            if self.shown > at || self.shown == self.tabs.len() {
                self.shown -= 1;
            }
        }
    }

    /// The panes you see, and where they are.
    pub fn places(&self, room: Area) -> Vec<(Id, Area)> {
        self.tab().places(room)
    }

    /// The same for all tabs, so that hidden programs also know how much room they have.
    pub fn all_places(&self, room: Area) -> Vec<(Id, Area)> {
        self.tabs.iter().flat_map(|tab| tab.places(room)).collect()
    }

    /// The names of the tabs share a row at the top.
    pub fn name_places(&self, row: Area) -> Vec<Area> {
        let count = self.tabs.len() as u32;
        let edge = |number: u32| row.x + row.width * number / count;
        (0..count).map(|number| Area { x: edge(number), width: edge(number + 1) - edge(number), ..row }).collect()
    }

    /// The lines between the panes you see, and whether the panes of each are side by side.
    pub fn lines(&self, room: Area) -> Vec<(Area, bool)> {
        if self.tab().covering { Vec::new() } else { self.tab().panes.lines(room) }
    }

    /// The number of the line under the mouse, and whether its panes are side by side.
    pub fn line_at(&self, x: f64, y: f64, room: Area) -> Option<(usize, bool)> {
        let far = |side_by_side: bool| if side_by_side { (REACH, 0.0) } else { (0.0, REACH) };
        self.lines(room).iter().enumerate().find(|(_, line)| line.0.near(x, y, far(line.1))).map(|(number, line)| (number, line.1))
    }

    /// Move a line to the mouse.
    pub fn drag_line(&mut self, mut number: usize, mouse: (f64, f64), room: Area) {
        self.tabs[self.shown].panes.drag(&mut number, room, mouse);
    }

    /// Move the line beside the active pane by some pixels.
    pub fn push_line(&mut self, to: Direction, room: Area, pixels: u32) {
        let tab = &mut self.tabs[self.shown];
        if !tab.covering {
            tab.panes.push_line(tab.active, to, room, pixels as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Area = Area { x: 0, y: 30, width: 1002, height: 602 };

    /// Pane 1 on the left. On the right, 2 above 3. Pane 3 is active.
    fn three() -> Tabs {
        let mut tabs = Tabs::new(1);
        tabs.split(2, true);
        tabs.split(3, false);
        tabs
    }
    fn place(tabs: &Tabs, id: Id) -> Area {
        tabs.places(ROOM).into_iter().find(|place| place.0 == id).unwrap().1
    }

    #[test]
    fn panes_and_lines_fill_the_room_exactly() {
        let tabs = three();
        assert_eq!(tabs.places(ROOM), [
            (1, Area { x: 0, y: 30, width: 500, height: 602 }),
            (2, Area { x: 502, y: 30, width: 500, height: 300 }),
            (3, Area { x: 502, y: 332, width: 500, height: 300 }),
        ]);
        let mut drawn = vec![0; (ROOM.width * (ROOM.y + ROOM.height)) as usize];
        for area in tabs.places(ROOM).iter().map(|p| p.1).chain(tabs.lines(ROOM).iter().map(|l| l.0)) {
            for y in area.y..area.y + area.height {
                (area.x..area.x + area.width).for_each(|x| drawn[(y * ROOM.width + x) as usize] += 1);
            }
        }
        let (above, room) = drawn.split_at((ROOM.y * ROOM.width) as usize);
        assert!(above.iter().all(|&times| times == 0) && room.iter().all(|&times| times == 1));
    }

    #[test]
    fn a_closed_pane_leaves_its_room_and_the_keyboard_to_its_neighbour() {
        let mut tabs = three();
        tabs.remove(3);
        assert_eq!((tabs.active(), place(&tabs, 2).height), (2, 602));
        tabs.remove(1);
        assert_eq!((tabs.active(), place(&tabs, 2)), (2, ROOM));
        tabs.remove(2);
        assert_eq!(tabs.places(ROOM), [(2, ROOM)], "the last pane stays, and the window closes");
    }

    #[test]
    fn a_pane_that_ends_elsewhere_changes_nothing_here() {
        let mut tabs = three();
        tabs.add(4);
        tabs.add(5);
        tabs.show(1);
        tabs.remove(2);
        assert_eq!((tabs.active(), tabs.count(), tabs.panes_in(0)), (4, 3, vec![1, 3]));
        tabs.remove(3);
        tabs.remove(1);
        assert_eq!((tabs.active(), tabs.count(), tabs.shown()), (4, 2, 0));
        tabs.remove(99);
        assert_eq!(tabs.names().collect::<Vec<_>>(), [4, 5]);
    }

    #[test]
    fn closing_a_tab_shows_the_one_after_it_or_else_the_last() {
        let mut tabs = Tabs::new(1);
        tabs.add(2);
        tabs.add(3);
        tabs.show(1);
        tabs.remove(2);
        assert_eq!(tabs.active(), 3);
        tabs.remove(3);
        assert_eq!(tabs.active(), 1);
    }

    #[test]
    fn tabs_go_round_and_numbers_past_the_end_do_nothing() {
        let mut tabs = Tabs::new(1);
        tabs.add(2);
        tabs.add(3);
        tabs.next_tab(true);
        assert_eq!(tabs.active(), 1);
        tabs.next_tab(false);
        assert_eq!(tabs.active(), 3);
        tabs.show(7);
        assert_eq!(tabs.active(), 3);
        let row = Area { x: 0, y: 0, width: 1000, height: 30 };
        assert_eq!(tabs.name_places(row).iter().map(|a| (a.x, a.width)).collect::<Vec<_>>(), [(0, 333), (333, 333), (666, 334)]);
    }

    #[test]
    fn finds_the_pane_on_each_side() {
        for (from, to, found) in [
            (1, Direction::Right, 2), (3, Direction::Left, 1), (3, Direction::Up, 2), (2, Direction::Down, 3), //
            (1, Direction::Left, 1), (1, Direction::Down, 1), (2, Direction::Up, 2),
        ] {
            let mut tabs = three();
            tabs.select(from);
            tabs.go(to, ROOM);
            assert_eq!(tabs.active(), found, "from {from} to {to:?}");
        }
        let mut tabs = three();
        tabs.next_pane(true);
        assert_eq!(tabs.active(), 1);
        tabs.next_pane(false);
        assert_eq!(tabs.active(), 3);
    }

    #[test]
    fn the_mouse_moves_lines() {
        let mut tabs = three();
        assert_eq!(tabs.line_at(497.0, 100.0, ROOM), Some((0, true)));
        assert_eq!(tabs.line_at(700.0, 334.0, ROOM), Some((1, false)));
        assert_eq!((tabs.line_at(490.0, 100.0, ROOM), tabs.line_at(400.0, 331.0, ROOM)), (None, None));
        tabs.drag_line(0, (250.0, 0.0), ROOM);
        tabs.drag_line(1, (0.0, 30.0 + 602.0 * 0.75), ROOM);
        assert_eq!((place(&tabs, 1).width, place(&tabs, 2).height, place(&tabs, 3).height), (250, 450, 150));
        tabs.drag_line(0, (-50.0, 0.0), ROOM);
        assert_eq!(place(&tabs, 1).width, 100, "a pane cannot disappear");
    }

    #[test]
    fn the_keyboard_moves_the_nearest_line() {
        let mut tabs = three();
        tabs.push_line(Direction::Up, ROOM, 60);
        tabs.push_line(Direction::Right, ROOM, 100);
        assert_eq!((place(&tabs, 1).width, place(&tabs, 3).height), (600, 360));
        tabs.select(1);
        tabs.push_line(Direction::Up, ROOM, 60);
        assert_eq!(place(&tabs, 3).height, 360, "pane 1 has no line above or below it");
    }

    #[test]
    fn one_pane_can_cover_the_others() {
        let mut tabs = three();
        tabs.cover();
        assert!(tabs.covering() && tabs.lines(ROOM).is_empty() && tabs.line_at(501.0, 100.0, ROOM).is_none());
        assert_eq!(tabs.places(ROOM), [(3, ROOM)]);
        tabs.remove(1);
        assert_eq!(tabs.places(ROOM), [(3, ROOM)], "it keeps covering when another one ends");
        tabs.next_pane(true);
        assert_eq!((tabs.active(), tabs.places(ROOM).len(), tabs.covering()), (2, 2, false));
        tabs.cover();
        tabs.remove(2);
        assert_eq!((tabs.active(), tabs.covering()), (3, false));
        tabs.cover();
        assert!(!tabs.covering(), "there is nothing to cover");
    }

    #[test]
    fn a_tiny_window_does_no_harm() {
        for (width, height) in [(0, 0), (1, 1), (3, 2)] {
            let room = Area { x: 0, y: 0, width, height };
            let mut tabs = three();
            tabs.go(Direction::Up, room);
            tabs.push_line(Direction::Up, room, 30);
            for area in tabs.places(room).iter().map(|p| p.1).chain(tabs.lines(room).iter().map(|l| l.0)).chain(room.outline()) {
                assert!(area.x + area.width <= width && area.y + area.height <= height, "{area:?} in {room:?}");
            }
        }
    }
}
