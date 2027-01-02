//! Change these to make the terminal your own.

/// English and code. The first font that is installed is used.
pub const FONTS: &[&str] = &["JetBrains Mono", "Ubuntu Mono", "DejaVu Sans Mono", "Liberation Mono"];
/// Burmese. The first font that is installed is used.
pub const BURMESE_FONTS: &[&str] = &["Noto Sans Myanmar", "Padauk", "Pyidaungsu"];

pub const FONT_SIZE: f32 = 16.0;
/// Burmese stacks marks above and below, so it needs the room.
pub const LINE_HEIGHT: f32 = 1.6;
/// Burmese size compared with the English font.
pub const BURMESE_SIZE: f32 = 1.0;
/// How far a short Burmese phrase may widen to fill its columns.
pub const MAX_STRETCH: f32 = 1.15;

pub const SCROLLBACK: usize = 5000;
pub const PADDING: u32 = 8;
pub const WINDOW: (f64, f64) = (1000.0, 686.0);
/// It cannot be made smaller than this.
pub const SMALLEST: (f64, f64) = (240.0, 140.0);

pub const BACKGROUND: u32 = 0x282c34;
pub const FOREGROUND: u32 = 0xffffff;
pub const CURSOR: u32 = 0xffffff;
pub const SELECTION: u32 = 0x4b5263;
/// Over text that you searched for. From 0 to 255 it is this strong at the place where you are,
/// and at the other places.
pub const FOUND: u32 = 0xffb000;
pub const FOUND_HERE: u32 = 130;
pub const FOUND_ELSEWHERE: u32 = 60;
/// Behind the title, and the names of the tabs you do not see.
pub const TABS: u32 = 0x1d2026;
/// Behind the menu.
pub const MENU: u32 = 0x23272e;
/// Around the window and the menu, between panes, and between tabs.
pub const LINE: u32 = 0x4b5263;
/// In the tabs, for what programs say about their work.
pub const WORKING: u32 = 0xde935f;
pub const DONE: u32 = 0xb5bd68;
pub const ERROR: u32 = 0xe06c75;
pub const WAITING: u32 = 0x61afef;
/// How much text fades in the panes you are not typing in, from 0 to 255.
pub const FADE: u32 = 90;
/// Behind short messages from mterm, such as "Copied 12 characters".
pub const NOTE: u32 = 0xf0c674;
/// Black, red, green, yellow, blue, magenta, cyan, white, then the bright ones.
pub const PALETTE: [u32; 16] = [
    0x1d1f21, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6, //
    0x666666, 0xd54e53, 0xb9ca4a, 0xe7c547, 0x7aa6da, 0xc397d8, 0x70c0b1, 0xeaeaea,
];
