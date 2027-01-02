//! Turns key presses into the bytes a shell expects.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

use crate::tabs::Direction;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press,
    Repeat,
    Release,
}

/// Something that happened to a key.
pub struct Press<'a> {
    pub key: &'a Key,
    /// The same key without Shift, such as `1` for `!`.
    pub unshifted: Key,
    pub physical: PhysicalKey,
    pub text: Option<&'a str>,
    pub mods: ModifiersState,
    pub action: Action,
}

/// Something mterm does itself when you press a key.
#[derive(Clone, Copy, Debug)]
pub enum Shortcut {
    Copy,
    Paste,
    SelectAll,
    Clear,
    NewWindow,
    NewTab,
    /// Cut the pane in two. The new one goes beside it, or below it.
    Split { side_by_side: bool },
    ClosePane,
    CloseTab,
    CloseWindow,
    NextTab { forwards: bool },
    /// Go to a tab by its number. The first is 0.
    Tab(usize),
    NextPane { forwards: bool },
    /// Go to the pane on that side.
    Pane(Direction),
    /// Move the line beside the pane.
    MoveLine(Direction),
    /// Let the pane cover the others in its tab, or show them again.
    CoverPanes,
    FullScreen,
    BiggerText,
    SmallerText,
    NormalText,
    Scroll(Scroll),
    Find,
    /// Search for the text that is selected.
    FindSelected,
    /// Go to the next place that was found. As in iTerm2 that is further up, in older text.
    FindNext { up: bool },
    /// Show the shortcuts, or hide them again.
    Help,
    /// Say which version this is. Only the menu has it.
    About,
}

/// The shortcuts, for the help in mterm. README.md says more about them.
pub const HELP: [(&str, &[(&str, &str)]); 2] = [
    ("Tabs and panes", &[
        ("Win+T", "New tab"),
        ("Win+D", "New pane on the right"),
        ("Win+Shift+D", "New pane below"),
        ("Win+Shift+] / [", "Next / previous tab"),
        ("Win+1 to 9", "Go to that tab"),
        ("Win+] / [", "Next / previous pane"),
        ("Win+Alt+arrows", "Go to the pane on that side"),
        ("Win+Ctrl+arrows", "Move the line between panes"),
        ("Win+Shift+Enter", "Show only this pane, or all"),
        ("Win+W", "Close the pane"),
        ("Win+Alt+W", "Close the tab"),
        ("Win+Shift+W", "Close the window"),
        ("Win+N", "New window"),
    ]),
    ("Text", &[
        ("Win+F", "Find text"),
        ("Win+G / Win+Shift+G", "Find the next one up / down"),
        ("Win+E", "Find the selected text"),
        ("Win+C / Win+V", "Copy / paste"),
        ("Win+A", "Select everything"),
        ("Win+K", "Clear screen and history"),
        ("Win+Enter", "Full screen, and back"),
        ("Win++ / Win+-", "Bigger / smaller text"),
        ("Win+0", "Normal text"),
        ("Ctrl+Shift+↑ / ↓", "Scroll one line"),
        ("Shift+PageUp / PageDown", "Scroll one page"),
        ("Ctrl+Shift+Home / End", "Go to the top / bottom"),
        ("Alt + drag", "Select text in vim and similar"),
        ("Right click", "Copy selected text, or paste"),
        ("Ctrl + click", "Open a link"),
        ("Win+/", "Show or hide this help"),
    ]),
];
/// What to say below them.
pub const HELP_NOTES: [&str; 3] = [
    "Ctrl+Shift does the same as Win alone, except with - and with 1 to 9.",
    "GNOME keeps some of the Win keys. The script gnome-keys.sh gives them to mterm.",
    "Press any key to close this help.",
];

impl Shortcut {
    /// Whether to do it again and again while the key is held. Closing must not repeat: it
    /// would answer its own warning about a running program.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Paste | Self::BiggerText | Self::SmallerText | Self::Scroll(_) | Self::MoveLine(_) | Self::FindNext { .. })
    }
}

/// mterm's own shortcuts. They are iTerm2's, with the Win key in place of the Mac's Command key.
/// Desktops keep some Win keys for themselves, so Ctrl+Shift does the same where it can.
/// `selected` says whether any text is selected in mterm.
pub fn shortcut(press: &Press, mode: TermMode, selected: bool) -> Option<Shortcut> {
    let ctrl = press.mods == ModifiersState::CONTROL;
    let shift = press.mods == ModifiersState::SHIFT;
    let ctrl_shift = press.mods == ModifiersState::CONTROL | ModifiersState::SHIFT;
    let win = press.mods == ModifiersState::SUPER;
    let win_shift = press.mods == ModifiersState::SUPER | ModifiersState::SHIFT;
    let win_alt = press.mods == ModifiersState::SUPER | ModifiersState::ALT;
    let win_ctrl = press.mods == ModifiersState::SUPER | ModifiersState::CONTROL;
    let command = win || ctrl_shift;

    if let Key::Named(named) = press.key {
        let side = match named {
            NamedKey::ArrowLeft => Some(Direction::Left),
            NamedKey::ArrowRight => Some(Direction::Right),
            NamedKey::ArrowUp => Some(Direction::Up),
            NamedKey::ArrowDown => Some(Direction::Down),
            _ => None,
        };
        let scroll = match named {
            _ if win_alt && side.is_some() => return side.map(Shortcut::Pane),
            _ if win_ctrl && side.is_some() => return side.map(Shortcut::MoveLine),
            NamedKey::Tab if ctrl || ctrl_shift => return Some(Shortcut::NextTab { forwards: ctrl }),
            NamedKey::Enter if win_shift => return Some(Shortcut::CoverPanes),
            NamedKey::Enter if command => return Some(Shortcut::FullScreen),
            NamedKey::PageUp if command || shift => Scroll::PageUp,
            NamedKey::PageDown if command || shift => Scroll::PageDown,
            NamedKey::ArrowUp if command => Scroll::Delta(1),
            NamedKey::ArrowDown if command => Scroll::Delta(-1),
            NamedKey::Home if command => Scroll::Top,
            NamedKey::End if command => Scroll::Bottom,
            _ => return None,
        };
        // Programs that fill the screen, such as vim, have no history here. They get these keys.
        return (!mode.contains(TermMode::ALT_SCREEN)).then_some(Shortcut::Scroll(scroll));
    }

    Some(match latin(&press.unshifted, press.physical)? {
        // Claude Code can copy its own selection with this key. A program that uses the older
        // codes must never get it, because there it means Ctrl+C and would stop the program.
        'c' if command && (selected || !newer(mode)) => Shortcut::Copy,
        'v' if command => Shortcut::Paste,
        'a' if command => Shortcut::SelectAll,
        'k' if command => Shortcut::Clear,
        'f' if command => Shortcut::Find,
        'e' if command => Shortcut::FindSelected,
        'g' if command || win_shift => Shortcut::FindNext { up: command },
        // With Shift it is a question mark, the key for help in iTerm2 and in GNOME.
        '/' if command || win_shift => Shortcut::Help,
        'n' if command => Shortcut::NewWindow,
        't' if command => Shortcut::NewTab,
        'd' if command || win_shift => Shortcut::Split { side_by_side: command },
        'w' if command => Shortcut::ClosePane,
        'w' if win_alt => Shortcut::CloseTab,
        'w' if win_shift => Shortcut::CloseWindow,
        c @ ('[' | ']') if win_shift => Shortcut::NextTab { forwards: c == ']' },
        c @ ('[' | ']') if command => Shortcut::NextPane { forwards: c == ']' },
        // Not Ctrl+Shift, because vim uses Ctrl+Shift+6.
        c @ '1'..='9' if win => Shortcut::Tab(c as usize - '1' as usize),
        // Win+Shift too, because most keyboards need Shift to type a plus.
        '=' | '+' if command || ctrl || win_shift => Shortcut::BiggerText,
        // Not Ctrl+Shift+-, which is "undo" in Claude Code and in shells.
        '-' if win || ctrl => Shortcut::SmallerText,
        '0' if command || ctrl => Shortcut::NormalText,
        _ => return None,
    })
}

/// The English letter printed on a key, whatever layout is active. Without this
/// Ctrl+C would stop working while a Burmese keyboard layout is selected.
fn latin(key: &Key, physical: PhysicalKey) -> Option<char> {
    if let Key::Character(s) = key {
        if let Some(c) = s.chars().next().filter(char::is_ascii) {
            return Some(c.to_ascii_lowercase());
        }
    }
    english_key(physical)
}

/// What a key types on an English keyboard.
fn english_key(physical: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = physical else { return None };
    use KeyCode::*;
    Some(match code {
        KeyA => 'a', KeyB => 'b', KeyC => 'c', KeyD => 'd', KeyE => 'e', KeyF => 'f', KeyG => 'g',
        KeyH => 'h', KeyI => 'i', KeyJ => 'j', KeyK => 'k', KeyL => 'l', KeyM => 'm', KeyN => 'n',
        KeyO => 'o', KeyP => 'p', KeyQ => 'q', KeyR => 'r', KeyS => 's', KeyT => 't', KeyU => 'u',
        KeyV => 'v', KeyW => 'w', KeyX => 'x', KeyY => 'y', KeyZ => 'z',
        Digit0 => '0', Digit1 => '1', Digit2 => '2', Digit3 => '3', Digit4 => '4',
        Digit5 => '5', Digit6 => '6', Digit7 => '7', Digit8 => '8', Digit9 => '9',
        BracketLeft => '[', BracketRight => ']', Backslash => '\\', Slash => '/', Minus => '-',
        Equal => '=', Comma => ',', Period => '.', Semicolon => ';', Quote => '\'', Backquote => '`',
        _ => return None,
    })
}

/// The number and last letter that name a key in an escape code.
fn code_name(key: &NamedKey) -> Option<(u8, char)> {
    Some(match key {
        NamedKey::ArrowUp => (1, 'A'),
        NamedKey::ArrowDown => (1, 'B'),
        NamedKey::ArrowRight => (1, 'C'),
        NamedKey::ArrowLeft => (1, 'D'),
        NamedKey::Home => (1, 'H'),
        NamedKey::End => (1, 'F'),
        NamedKey::Insert => (2, '~'),
        NamedKey::Delete => (3, '~'),
        NamedKey::PageUp => (5, '~'),
        NamedKey::PageDown => (6, '~'),
        NamedKey::F1 => (1, 'P'),
        NamedKey::F2 => (1, 'Q'),
        NamedKey::F3 => (13, '~'),
        NamedKey::F4 => (1, 'S'),
        NamedKey::F5 => (15, '~'),
        NamedKey::F6 => (17, '~'),
        NamedKey::F7 => (18, '~'),
        NamedKey::F8 => (19, '~'),
        NamedKey::F9 => (20, '~'),
        NamedKey::F10 => (21, '~'),
        NamedKey::F11 => (23, '~'),
        NamedKey::F12 => (24, '~'),
        _ => return None,
    })
}

/// Whether the program asked for the newer key codes.
fn newer(mode: TermMode) -> bool {
    mode.intersects(TermMode::DISAMBIGUATE_ESC_CODES | TermMode::REPORT_ALL_KEYS_AS_ESC)
}

/// The bytes for a key, in the style the program asked for.
pub fn encode(press: &Press, mode: TermMode) -> Option<Vec<u8>> {
    match press.action {
        Action::Release if !mode.contains(TermMode::REPORT_EVENT_TYPES) => None,
        Action::Press | Action::Repeat if !newer(mode) => older_codes(press, mode.contains(TermMode::APP_CURSOR)),
        _ => newer_codes(press, mode),
    }
}

/// The "kitty" key codes, which can tell Shift+Enter from Enter. Programs turn them on.
/// The rules: https://sw.kovidgoyal.net/kitty/keyboard-protocol/
fn newer_codes(press: &Press, mode: TermMode) -> Option<Vec<u8>> {
    let Press { key, mods, action, .. } = *press;
    let every_key = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    let released = action == Action::Release;
    let typing = matches!(key, Key::Character(_) | Key::Named(NamedKey::Space)) && (mods - ModifiersState::SHIFT).is_empty();
    let editing = matches!(key, Key::Named(NamedKey::Enter | NamedKey::Tab | NamedKey::Backspace));

    // Typing stays plain text. So do Enter, Tab and Backspace alone, so that you can still
    // type `reset` if a program crashes and leaves these codes on.
    if !every_key && (typing || editing && (released || mods.is_empty())) {
        return if released { None } else { older_codes(press, false) };
    }

    let (mut name, end) = match key {
        Key::Named(NamedKey::Escape) => ("27".into(), 'u'),
        Key::Named(NamedKey::Enter) => ("13".into(), 'u'),
        Key::Named(NamedKey::Tab) => ("9".into(), 'u'),
        Key::Named(NamedKey::Backspace) => ("127".into(), 'u'),
        Key::Named(NamedKey::Space) => ("32".into(), 'u'),
        Key::Named(named) => code_name(named).map(|(n, end)| (n.to_string(), end))?,
        Key::Character(typed) => (character_name(press, typed.chars().next()?, mode), 'u'),
        _ => return None,
    };

    let modifiers = 1 + u8::from(mods.shift_key()) + 2 * u8::from(mods.alt_key()) + 4 * u8::from(mods.control_key()) + 8 * u8::from(mods.super_key());
    let event = match action {
        Action::Repeat if mode.contains(TermMode::REPORT_EVENT_TYPES) => ":2",
        Action::Release => ":3",
        _ => "",
    };
    let text = press.text.filter(|t| {
        every_key && typing && !released && mode.contains(TermMode::REPORT_ASSOCIATED_TEXT) && !t.contains(char::is_control)
    });
    if modifiers > 1 || !event.is_empty() || text.is_some() {
        name += &format!(";{modifiers}{event}");
    } else if name == "1" {
        name.clear();
    }
    if let Some(text) = text {
        let codes: Vec<String> = text.chars().map(|c| u32::from(c).to_string()).collect();
        name += &format!(";{}", codes.join(":"));
    }
    Some(format!("\x1b[{name}{end}").into_bytes())
}

/// Names a letter key by its Unicode number. No program has shortcuts on Burmese letters, so
/// those also carry the English key in the same place, or Ctrl+C would stop working.
fn character_name(press: &Press, typed: char, mode: TermMode) -> String {
    let plain = match &press.unshifted {
        Key::Character(s) => s.chars().next().unwrap_or(typed),
        _ => typed,
    };
    let english = english_key(press.physical).filter(|_| !plain.is_ascii());
    let number = u32::from(plain);
    if !mode.contains(TermMode::REPORT_ALTERNATE_KEYS) {
        return english.map_or(number, u32::from).to_string();
    }
    let shifted = (press.mods.shift_key() && typed != plain).then(|| u32::from(typed).to_string());
    match (shifted, english.map(u32::from)) {
        (None, None) => number.to_string(),
        (Some(shifted), None) => format!("{number}:{shifted}"),
        (shifted, Some(english)) => format!("{number}:{}:{english}", shifted.unwrap_or_default()),
    }
}

fn older_codes(press: &Press, app_cursor: bool) -> Option<Vec<u8>> {
    let Press { key, physical, text, mods, .. } = *press;
    // These codes cannot say "Win". Win+T must not type a "t".
    if mods.super_key() {
        return None;
    }
    let (shift, alt, ctrl) = (mods.shift_key(), mods.alt_key(), mods.control_key());
    let code = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let letter = |c: char| match (code, app_cursor) {
        (1, true) if c != 'P' && c != 'Q' && c != 'R' && c != 'S' => format!("\x1bO{c}"),
        (1, _) if ('P'..='S').contains(&c) => format!("\x1bO{c}"),
        (1, _) => format!("\x1b[{c}"),
        _ => format!("\x1b[1;{code}{c}"),
    };
    let number = |n: u8| if code == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{code}~") };
    let escaped = |s: &str| if alt { format!("\x1b{s}") } else { s.to_owned() };

    if let Key::Named(named) = key {
        let s = match named {
            NamedKey::Enter => escaped("\r"),
            NamedKey::Tab if shift => "\x1b[Z".into(),
            NamedKey::Tab => escaped("\t"),
            NamedKey::Escape => escaped("\x1b"),
            NamedKey::Backspace => escaped(if ctrl { "\x08" } else { "\x7f" }),
            NamedKey::Space if ctrl => escaped("\0"),
            NamedKey::Space => escaped(" "),
            NamedKey::F3 => letter('R'),
            _ => match code_name(named) {
                Some((1, end)) => letter(end),
                Some((n, _)) => number(n),
                None => return text.map(|t| t.as_bytes().to_vec()),
            },
        };
        return Some(s.into_bytes());
    }

    if ctrl {
        let c = latin(key, physical)?;
        let byte = match c {
            'a'..='z' | '[' | '\\' | ']' | '^' | '_' | '@' => c.to_ascii_uppercase() as u8 & 0x1f,
            '/' | '-' => 0x1f,
            _ => return None,
        };
        return Some(if alt { vec![0x1b, byte] } else { vec![byte] });
    }
    text.map(|t| escaped(t).into_bytes())
}

/// Tells a program about the mouse. The button is 0 to 2 for left, middle and right, 3 for
/// none, and 64 or 65 for the wheel. Add 32 while the mouse is moving.
pub fn mouse(button: u8, pressed: bool, mods: ModifiersState, column: usize, row: usize) -> Vec<u8> {
    let button = button + 4 * u8::from(mods.shift_key()) + 8 * u8::from(mods.alt_key()) + 16 * u8::from(mods.control_key());
    let end = if pressed { 'M' } else { 'm' };
    format!("\x1b[<{button};{};{}{end}", column + 1, row + 1).into_bytes()
}

/// Make pasted text safe to hand to the shell.
///
/// Hidden control characters in copied text could otherwise press keys for you,
/// or end the "this is a paste" marker early and run commands.
pub fn clean_paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if bracketed { format!("\x1b[200~{text}\x1b[201~") } else { text.replace('\n', "\r") }.into_bytes()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();
    /// What Claude Code asks for.
    const NEWER: TermMode = TermMode::DISAMBIGUATE_ESC_CODES.union(TermMode::REPORT_ALTERNATE_KEYS);

    fn act(key: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState, action: Action, mode: TermMode) -> Option<String> {
        let press = Press { key: &key, unshifted: key.clone(), physical: PhysicalKey::Code(code), text, mods, action };
        encode(&press, mode).map(|b| String::from_utf8(b).unwrap())
    }
    fn press(key: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState) -> Vec<u8> {
        act(key, code, text, mods, Action::Press, TermMode::empty()).unwrap().into_bytes()
    }
    fn newer(key: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState) -> String {
        act(key, code, text, mods, Action::Press, NEWER).unwrap()
    }

    #[test]
    fn ctrl_c_works_with_a_burmese_layout() {
        let key = Key::Character("ခ".into());
        assert_eq!(press(key, KeyCode::KeyC, Some("ခ"), ModifiersState::CONTROL), [3]);
    }

    #[test]
    fn burmese_letters_are_sent_as_typed() {
        let key = Key::Character("မ".into());
        assert_eq!(press(key, KeyCode::KeyR, Some("မ"), ModifiersState::empty()), "မ".as_bytes());
    }

    #[test]
    fn arrows_follow_the_program() {
        let up = |mode| act(Key::Named(NamedKey::ArrowUp), KeyCode::ArrowUp, None, NONE, Action::Press, mode).unwrap();
        assert_eq!(up(TermMode::empty()), "\x1b[A");
        assert_eq!(up(TermMode::APP_CURSOR), "\x1bOA");
    }

    #[test]
    fn shift_enter_differs_from_enter_when_a_program_asks() {
        let enter = || Key::Named(NamedKey::Enter);
        assert_eq!(press(enter(), KeyCode::Enter, Some("\r"), ModifiersState::SHIFT), b"\r");
        assert_eq!(newer(enter(), KeyCode::Enter, Some("\r"), ModifiersState::SHIFT), "\x1b[13;2u");
        assert_eq!(newer(enter(), KeyCode::Enter, Some("\r"), NONE), "\r");
    }

    #[test]
    fn newer_codes_keep_ctrl_c_on_a_burmese_layout() {
        let key = || Key::Character("ခ".into());
        assert_eq!(newer(key(), KeyCode::KeyC, Some("ခ"), ModifiersState::CONTROL), "\x1b[4097::99;5u");
        let only_disambiguate = act(key(), KeyCode::KeyC, None, ModifiersState::CONTROL, Action::Press, TermMode::DISAMBIGUATE_ESC_CODES);
        assert_eq!(only_disambiguate.unwrap(), "\x1b[99;5u");
        assert_eq!(newer(Key::Character("c".into()), KeyCode::KeyC, Some("c"), ModifiersState::CONTROL), "\x1b[99;5u");
    }

    #[test]
    fn newer_codes_leave_typing_alone() {
        assert_eq!(newer(Key::Character("မ".into()), KeyCode::KeyR, Some("မ"), NONE), "မ");
        assert_eq!(newer(Key::Character("A".into()), KeyCode::KeyA, Some("A"), ModifiersState::SHIFT), "A");
        assert_eq!(newer(Key::Named(NamedKey::Space), KeyCode::Space, Some(" "), NONE), " ");
        assert_eq!(newer(Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, NONE), "\x7f");
    }

    #[test]
    fn newer_codes_for_other_keys() {
        assert_eq!(newer(Key::Named(NamedKey::Escape), KeyCode::Escape, None, NONE), "\x1b[27u");
        assert_eq!(newer(Key::Named(NamedKey::ArrowUp), KeyCode::ArrowUp, None, NONE), "\x1b[A");
        assert_eq!(newer(Key::Named(NamedKey::ArrowUp), KeyCode::ArrowUp, None, ModifiersState::SHIFT), "\x1b[1;2A");
        assert_eq!(newer(Key::Named(NamedKey::F3), KeyCode::F3, None, NONE), "\x1b[13~");
        assert_eq!(newer(Key::Named(NamedKey::Delete), KeyCode::Delete, None, ModifiersState::CONTROL), "\x1b[3;5~");
    }

    #[test]
    fn key_releases_are_sent_only_when_asked() {
        let ctrl_c = |mode| act(Key::Character("c".into()), KeyCode::KeyC, None, ModifiersState::CONTROL, Action::Release, mode);
        assert_eq!(ctrl_c(TermMode::empty()), None);
        assert_eq!(ctrl_c(NEWER), None);
        assert_eq!(ctrl_c(NEWER | TermMode::REPORT_EVENT_TYPES).unwrap(), "\x1b[99;5:3u");
        let enter = act(Key::Named(NamedKey::Enter), KeyCode::Enter, None, NONE, Action::Release, NEWER | TermMode::REPORT_EVENT_TYPES);
        assert_eq!(enter, None);
    }

    #[test]
    fn every_key_can_be_a_code() {
        let all = NEWER | TermMode::REPORT_ALL_KEYS_AS_ESC;
        let shift_1 = |mode| {
            let press = Press { key: &Key::Character("!".into()), unshifted: Key::Character("1".into()), physical: PhysicalKey::Code(KeyCode::Digit1), text: Some("!"), mods: ModifiersState::SHIFT, action: Action::Press };
            String::from_utf8(encode(&press, mode).unwrap()).unwrap()
        };
        assert_eq!(shift_1(all), "\x1b[49:33;2u");
        assert_eq!(shift_1(all | TermMode::REPORT_ASSOCIATED_TEXT), "\x1b[49:33;2;33u");
        let a = act(Key::Character("a".into()), KeyCode::KeyA, Some("a"), NONE, Action::Press, all | TermMode::REPORT_ASSOCIATED_TEXT);
        assert_eq!(a.unwrap(), "\x1b[97;1;97u");
    }

    const BOTH: ModifiersState = ModifiersState::CONTROL.union(ModifiersState::SHIFT);
    const WIN: ModifiersState = ModifiersState::SUPER;
    /// What mterm itself does for a key, or "" if the program gets it.
    fn own(key: Key, code: KeyCode, mods: ModifiersState, mode: TermMode, selected: bool) -> String {
        let press = Press { key: &key, unshifted: key.clone(), physical: PhysicalKey::Code(code), text: None, mods, action: Action::Press };
        shortcut(&press, mode, selected).map_or(String::new(), |s| format!("{s:?}"))
    }

    #[test]
    fn shortcuts_work_on_both_layouts() {
        use KeyCode::*;
        let keys = [
            ("c", "ခ", KeyC, "Copy"), ("v", "လ", KeyV, "Paste"), ("a", "ေ", KeyA, "SelectAll"), ("k", "ု", KeyK, "Clear"),
            ("n", "ည", KeyN, "NewWindow"), ("w", "တ", KeyW, "ClosePane"), ("=", "=", Equal, "BiggerText"), ("0", "၀", Digit0, "NormalText"),
            ("t", "အ", KeyT, "NewTab"), ("d", "ိ", KeyD, "Split { side_by_side: true }"),
            ("[", "ဟ", BracketLeft, "NextPane { forwards: false }"), ("]", "ဩ", BracketRight, "NextPane { forwards: true }"),
            ("f", "\u{103a}", KeyF, "Find"), ("e", "န", KeyE, "FindSelected"), ("g", "\u{102b}", KeyG, "FindNext { up: true }"), ("/", "။", Slash, "Help"),
        ];
        for mods in [WIN, BOTH] {
            for (english, burmese, code, does) in keys {
                assert_eq!(own(Key::Character(english.into()), code, mods, TermMode::empty(), false), does);
                assert_eq!(own(Key::Character(burmese.into()), code, mods, TermMode::empty(), false), does);
            }
            assert_eq!(own(Key::Named(NamedKey::Enter), Enter, mods, TermMode::ALT_SCREEN, false), "FullScreen");
        }
        for mods in [WIN, ModifiersState::CONTROL] {
            for (typed, code, does) in [("=", Equal, "BiggerText"), ("-", Minus, "SmallerText"), ("0", Digit0, "NormalText")] {
                assert_eq!(own(Key::Character(typed.into()), code, mods, TermMode::empty(), false), does);
            }
        }
        assert_eq!(own(Key::Character("=".into()), Equal, WIN | ModifiersState::SHIFT, TermMode::empty(), false), "BiggerText");
    }

    #[test]
    fn tabs_and_panes_have_the_keys_of_iterm2() {
        use KeyCode::*;
        let (win_shift, win_alt, win_ctrl) = (WIN | ModifiersState::SHIFT, WIN | ModifiersState::ALT, WIN | ModifiersState::CONTROL);
        for (english, burmese, code, mods, does) in [
            ("d", "ိ", KeyD, win_shift, "Split { side_by_side: false }"),
            ("w", "တ", KeyW, win_alt, "CloseTab"), ("w", "တ", KeyW, win_shift, "CloseWindow"),
            ("[", "ဟ", BracketLeft, win_shift, "NextTab { forwards: false }"), ("]", "ဩ", BracketRight, win_shift, "NextTab { forwards: true }"),
            ("g", "\u{102b}", KeyG, win_shift, "FindNext { up: false }"), ("/", "။", Slash, win_shift, "Help"),
            ("1", "၁", Digit1, WIN, "Tab(0)"), ("9", "၉", Digit9, WIN, "Tab(8)"),
        ] {
            for typed in [english, burmese] {
                assert_eq!(own(Key::Character(typed.into()), code, mods, TermMode::ALT_SCREEN, false), does);
            }
        }
        for (named, code, mods, does) in [
            (NamedKey::Tab, Tab, ModifiersState::CONTROL, "NextTab { forwards: true }"), (NamedKey::Tab, Tab, BOTH, "NextTab { forwards: false }"),
            (NamedKey::ArrowLeft, ArrowLeft, win_alt, "Pane(Left)"), (NamedKey::ArrowDown, ArrowDown, win_alt, "Pane(Down)"),
            (NamedKey::ArrowRight, ArrowRight, win_ctrl, "MoveLine(Right)"), (NamedKey::ArrowUp, ArrowUp, win_ctrl, "MoveLine(Up)"),
            (NamedKey::Enter, Enter, win_shift, "CoverPanes"),
            // These belong to programs, also when they fill the screen.
            (NamedKey::Tab, Tab, NONE, ""), (NamedKey::Tab, Tab, ModifiersState::SHIFT, ""),
            (NamedKey::ArrowLeft, ArrowLeft, ModifiersState::ALT, ""), (NamedKey::ArrowLeft, ArrowLeft, ModifiersState::CONTROL, ""),
            (NamedKey::ArrowLeft, ArrowLeft, BOTH, ""), (NamedKey::Enter, Enter, ModifiersState::ALT, ""),
        ] {
            assert_eq!(own(Key::Named(named), code, mods, TermMode::ALT_SCREEN, false), does);
        }
        assert_eq!(own(Key::Character("^".into()), Digit6, BOTH, TermMode::empty(), false), "", "this is vim's");
    }

    #[test]
    fn the_win_key_never_types() {
        let win_j = |mode| act(Key::Character("j".into()), KeyCode::KeyJ, Some("j"), WIN, Action::Press, mode);
        assert_eq!(own(Key::Character("j".into()), KeyCode::KeyJ, WIN, TermMode::empty(), false), "");
        assert_eq!(win_j(TermMode::empty()), None);
        assert_eq!(win_j(NEWER).unwrap(), "\x1b[106;9u", "Claude Code can still use it");
        assert_eq!(act(Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, WIN, Action::Press, TermMode::empty()), None);
    }

    #[test]
    fn programs_keep_the_keys_they_need() {
        use KeyCode::*;
        let ctrl = ModifiersState::CONTROL;
        for (typed, code) in [("c", KeyC), ("v", KeyV), ("a", KeyA), ("k", KeyK), ("n", KeyN), ("w", KeyW), ("t", KeyT), ("d", KeyD), ("[", BracketLeft), ("f", KeyF), ("e", KeyE), ("g", KeyG), ("/", Slash)] {
            assert_eq!(own(Key::Character(typed.into()), code, ctrl, TermMode::empty(), true), "");
            assert_eq!(own(Key::Character(typed.into()), code, BOTH | ModifiersState::ALT, TermMode::empty(), true), "");
        }
        assert_eq!(own(Key::Character("-".into()), Minus, BOTH, TermMode::empty(), false), "", "this is undo");
        for (named, code) in [(NamedKey::Enter, Enter), (NamedKey::Home, Home), (NamedKey::ArrowUp, ArrowUp)] {
            for mods in [NONE, ModifiersState::SHIFT, ctrl] {
                assert_eq!(own(Key::Named(named), code, mods, TermMode::empty(), false), "");
            }
        }
        assert_eq!(own(Key::Named(NamedKey::PageUp), PageUp, NONE, TermMode::empty(), false), "");
    }

    #[test]
    fn scrolling_keys_go_to_programs_that_fill_the_screen() {
        use KeyCode::*;
        let shift = ModifiersState::SHIFT;
        for (named, code, mods, does) in [
            (NamedKey::PageUp, PageUp, shift, "Scroll(PageUp)"), (NamedKey::PageDown, PageDown, shift, "Scroll(PageDown)"),
            (NamedKey::PageUp, PageUp, BOTH, "Scroll(PageUp)"), (NamedKey::PageDown, PageDown, BOTH, "Scroll(PageDown)"),
            (NamedKey::ArrowUp, ArrowUp, BOTH, "Scroll(Delta(1))"), (NamedKey::ArrowDown, ArrowDown, BOTH, "Scroll(Delta(-1))"),
            (NamedKey::Home, Home, BOTH, "Scroll(Top)"), (NamedKey::End, End, BOTH, "Scroll(Bottom)"),
            (NamedKey::ArrowUp, ArrowUp, WIN, "Scroll(Delta(1))"), (NamedKey::Home, Home, WIN, "Scroll(Top)"),
        ] {
            assert_eq!(own(Key::Named(named), code, mods, TermMode::empty(), false), does);
            assert_eq!(own(Key::Named(named), code, mods, TermMode::ALT_SCREEN, false), "");
        }
    }

    #[test]
    fn copying_nothing_never_stops_a_program() {
        for (mods, code) in [(BOTH, "\x1b[99;6u"), (WIN, "\x1b[99;9u")] {
            let copy = |mode, selected| own(Key::Character("c".into()), KeyCode::KeyC, mods, mode, selected);
            assert_eq!(copy(TermMode::empty(), false), "Copy", "the older codes would send Ctrl+C");
            assert_eq!(copy(NEWER, true), "Copy");
            assert_eq!(copy(NEWER, false), "", "Claude Code copies its own selection");
            assert_eq!(newer(Key::Character("c".into()), KeyCode::KeyC, None, mods), code);
        }
    }

    #[test]
    fn a_held_key_opens_or_closes_one_thing_only() {
        use Shortcut::*;
        for once in [ClosePane, CloseTab, CloseWindow, NewWindow, NewTab, Split { side_by_side: true }, NextTab { forwards: true }, CoverPanes, FullScreen] {
            assert!(!once.repeats(), "{once:?}");
        }
        assert!(Scroll(super::Scroll::PageUp).repeats() && BiggerText.repeats() && MoveLine(Direction::Up).repeats());
        assert!(FindNext { up: true }.repeats() && !Find.repeats() && !Help.repeats());
    }

    /// The names of what mterm does for a key in the help, such as `Win+Shift+D`.
    pub fn does(keys: &str) -> Vec<String> {
        let (mut mods, mut key) = (NONE, keys);
        for (name, one) in [("Win+", WIN), ("Ctrl+", ModifiersState::CONTROL), ("Shift+", ModifiersState::SHIFT), ("Alt+", ModifiersState::ALT)] {
            if let Some(rest) = key.strip_prefix(name) {
                (mods, key) = (mods | one, rest);
            }
        }
        let named = |keys: &[NamedKey]| keys.iter().map(|key| Key::Named(*key)).collect::<Vec<_>>();
        let keys = match key {
            "Enter" => named(&[NamedKey::Enter]),
            "PageUp" => named(&[NamedKey::PageUp]),
            "PageDown" => named(&[NamedKey::PageDown]),
            "Home" => named(&[NamedKey::Home]),
            "End" => named(&[NamedKey::End]),
            "↑" => named(&[NamedKey::ArrowUp]),
            "↓" => named(&[NamedKey::ArrowDown]),
            "arrows" => named(&[NamedKey::ArrowLeft, NamedKey::ArrowRight, NamedKey::ArrowUp, NamedKey::ArrowDown]),
            "1 to 9" => ('1'..='9').map(|number| Key::Character(number.to_string().into())).collect(),
            _ => vec![Key::Character(key.to_lowercase().into())],
        };
        keys.into_iter().map(|key| own(key, KeyCode::F13, mods, TermMode::empty(), true)).collect()
    }

    #[test]
    fn the_help_knows_every_shortcut() {
        let mut helped = std::collections::BTreeSet::new();
        for (keys, _) in HELP.iter().flat_map(|part| part.1).filter(|line| !line.0.contains("drag") && !line.0.contains("click")) {
            // After a slash comes a whole shortcut, or only another last key.
            let (first, second) = keys.split_once(" / ").unwrap_or((keys, ""));
            let start = first.rfind('+').map_or(0, |at| at + 1);
            let second = if second.contains('+') || second.is_empty() { second.to_owned() } else { format!("{}{second}", &first[..start]) };
            for keys in [first, &second].into_iter().filter(|keys| !keys.is_empty()) {
                let does = does(keys);
                assert!(does.iter().all(|name| !name.is_empty()), "{keys} does nothing");
                helped.extend(does);
            }
        }
        // Try all keys that there are.
        let letters = (' '..='~').map(|letter| Key::Character(letter.to_string().into()));
        let named = [NamedKey::Enter, NamedKey::Tab, NamedKey::PageUp, NamedKey::PageDown, NamedKey::Home, NamedKey::End, NamedKey::ArrowUp, NamedKey::ArrowDown, NamedKey::ArrowLeft, NamedKey::ArrowRight, NamedKey::Escape, NamedKey::Space, NamedKey::Backspace, NamedKey::Delete, NamedKey::F1];
        for key in letters.chain(named.map(Key::Named)) {
            for mods in (0..16).map(|bits| [WIN, ModifiersState::CONTROL, ModifiersState::SHIFT, ModifiersState::ALT].into_iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).fold(NONE, |all, (_, one)| all | one)) {
                let does = own(key.clone(), KeyCode::F13, mods, TermMode::empty(), true);
                assert!(does.is_empty() || helped.contains(&does), "the help does not have {does}: {key:?} {mods:?}");
            }
        }
    }

    #[test]
    fn programs_can_see_ctrl_click() {
        assert_eq!(mouse(0, true, NONE, 11, 4), b"\x1b[<0;12;5M");
        assert_eq!(mouse(0, true, ModifiersState::CONTROL, 11, 4), b"\x1b[<16;12;5M");
        assert_eq!(mouse(0, false, ModifiersState::CONTROL, 11, 4), b"\x1b[<16;12;5m");
        assert_eq!(mouse(32 + 3, true, NONE, 0, 0), b"\x1b[<35;1;1M");
    }

    #[test]
    fn a_paste_cannot_hide_key_presses() {
        assert_eq!(clean_paste("a\x1b[201~\x03rm\nb", true), b"\x1b[200~a[201~rm\nb\x1b[201~");
        assert_eq!(clean_paste("မာ\r\nb", false), "မာ\rb".as_bytes());
    }
}
