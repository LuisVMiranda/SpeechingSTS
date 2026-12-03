use super::Shortcut;
use eframe::egui::Key;

#[derive(Default)]
pub(super) struct HoldGate {
    armed: bool,
}

impl HoldGate {
    pub fn update(&mut self, shortcut: Option<&Shortcut>) -> bool {
        self.sample(shortcut.map(read_key_state))
    }

    fn sample(&mut self, state: Option<(bool, bool)>) -> bool {
        let Some((key_down, chord_matches)) = state else {
            self.armed = false;
            return false;
        };
        if !key_down {
            self.armed = true;
        }
        self.armed && key_down && chord_matches
    }
}

#[cfg(windows)]
fn read_key_state(shortcut: &Shortcut) -> (bool, bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
    };
    // Sample the configured binding and its modifiers; no hooks or key history.
    let down = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 };
    let key_down = virtual_key(shortcut.key()).is_some_and(down);
    let chord = key_down
        && down(VK_CONTROL) == shortcut.ctrl
        && down(VK_MENU) == shortcut.alt
        && down(VK_SHIFT) == shortcut.shift
        && !down(VK_LWIN)
        && !down(VK_RWIN)
        // Windows can report AltGr as right Alt plus Ctrl.
        && !(shortcut.ctrl && shortcut.alt && down(VK_RMENU));
    (key_down, chord)
}

#[cfg(not(windows))]
fn read_key_state(_: &Shortcut) -> (bool, bool) {
    (false, false)
}

fn virtual_key(key: Key) -> Option<u16> {
    let name = key.name();
    if let [ascii @ (b'A'..=b'Z' | b'0'..=b'9')] = name.as_bytes() {
        return Some(u16::from(*ascii));
    }
    if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=24).contains(&number) {
            return Some(0x70 + number - 1);
        }
    }
    Some(match key {
        Key::Backspace => 0x08,
        Key::Tab => 0x09,
        Key::Enter => 0x0D,
        Key::Escape => 0x1B,
        Key::Space => 0x20,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::End => 0x23,
        Key::Home => 0x24,
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        _ => return punctuation_key(key),
    })
}

#[cfg(windows)]
fn punctuation_key(key: Key) -> Option<u16> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW;
    let value = match key {
        Key::Colon => ':',
        Key::Comma => ',',
        Key::Backslash => '\\',
        Key::Slash => '/',
        Key::Pipe => '|',
        Key::Questionmark => '?',
        Key::Exclamationmark => '!',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::OpenCurlyBracket => '{',
        Key::CloseCurlyBracket => '}',
        Key::Backtick => '`',
        Key::Minus => '-',
        Key::Period => '.',
        Key::Plus => '+',
        Key::Equals => '=',
        Key::Semicolon => ';',
        Key::Quote => '\'',
        _ => return None,
    };
    let mapping = unsafe { VkKeyScanW(value as u16) };
    (mapping != -1).then_some(mapping as u16 & 0xFF)
}

#[cfg(not(windows))]
fn punctuation_key(_: Key) -> Option<u16> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_mapping_supports_plain_space_and_modified_bindings() {
        assert_eq!(virtual_key(Shortcut::default().key()), Some(0x20));
        assert_eq!(virtual_key(Key::F8), Some(0x77));
        assert_eq!(virtual_key(Key::K), Some(0x4B));
    }

    #[test]
    fn holding_a_key_while_entering_or_rearming_cannot_open_the_mic() {
        let mut gate = HoldGate::default();
        assert!(!gate.sample(Some((true, true))));
        assert!(!gate.sample(Some((false, false))));
        assert!(!gate.sample(Some((true, false))));
        assert!(gate.sample(Some((true, true))));
        assert!(!gate.sample(Some((false, false))));
        assert!(gate.sample(Some((true, true))));
        assert!(!gate.sample(None));
        assert!(!gate.sample(Some((true, true))));
    }
}
