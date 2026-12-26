//! Turns key presses into the bytes a shell expects.

use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

/// The English letter printed on a key, whatever layout is active. Without this
/// Ctrl+C would stop working while a Burmese keyboard layout is selected.
pub fn latin(key: &Key, physical: PhysicalKey) -> Option<char> {
    if let Key::Character(s) = key {
        if let Some(c) = s.chars().next().filter(char::is_ascii) {
            return Some(c.to_ascii_lowercase());
        }
    }
    let PhysicalKey::Code(code) = physical else { return None };
    use KeyCode::*;
    Some(match code {
        KeyA => 'a', KeyB => 'b', KeyC => 'c', KeyD => 'd', KeyE => 'e', KeyF => 'f', KeyG => 'g',
        KeyH => 'h', KeyI => 'i', KeyJ => 'j', KeyK => 'k', KeyL => 'l', KeyM => 'm', KeyN => 'n',
        KeyO => 'o', KeyP => 'p', KeyQ => 'q', KeyR => 'r', KeyS => 's', KeyT => 't', KeyU => 'u',
        KeyV => 'v', KeyW => 'w', KeyX => 'x', KeyY => 'y', KeyZ => 'z',
        BracketLeft => '[', BracketRight => ']', Backslash => '\\', Slash => '/', Minus => '-',
        _ => return None,
    })
}

pub fn encode(key: &Key, physical: PhysicalKey, text: Option<&str>, mods: ModifiersState, app_cursor: bool) -> Option<Vec<u8>> {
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
            NamedKey::ArrowUp => letter('A'),
            NamedKey::ArrowDown => letter('B'),
            NamedKey::ArrowRight => letter('C'),
            NamedKey::ArrowLeft => letter('D'),
            NamedKey::Home => letter('H'),
            NamedKey::End => letter('F'),
            NamedKey::Insert => number(2),
            NamedKey::Delete => number(3),
            NamedKey::PageUp => number(5),
            NamedKey::PageDown => number(6),
            NamedKey::F1 => letter('P'),
            NamedKey::F2 => letter('Q'),
            NamedKey::F3 => letter('R'),
            NamedKey::F4 => letter('S'),
            NamedKey::F5 => number(15),
            NamedKey::F6 => number(17),
            NamedKey::F7 => number(18),
            NamedKey::F8 => number(19),
            NamedKey::F9 => number(20),
            NamedKey::F10 => number(21),
            NamedKey::F11 => number(23),
            NamedKey::F12 => number(24),
            _ => return text.map(|t| t.as_bytes().to_vec()),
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
mod tests {
    use super::*;

    fn press(key: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState) -> Vec<u8> {
        encode(&key, PhysicalKey::Code(code), text, mods, false).unwrap()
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
        let up = |app| encode(&Key::Named(NamedKey::ArrowUp), PhysicalKey::Code(KeyCode::ArrowUp), None, ModifiersState::empty(), app).unwrap();
        assert_eq!(up(false), b"\x1b[A");
        assert_eq!(up(true), b"\x1bOA");
    }

    #[test]
    fn a_paste_cannot_hide_key_presses() {
        assert_eq!(clean_paste("a\x1b[201~\x03rm\nb", true), b"\x1b[200~a[201~rm\nb\x1b[201~");
        assert_eq!(clean_paste("မာ\r\nb", false), "မာ\rb".as_bytes());
    }
}
