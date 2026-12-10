use crate::engine::Keystroke;
use crate::view::extension::{CursorIcon, Modifiers, PointerButton};

pub(crate) fn to_engine_keystroke(
    key: egui::Key,
    m: egui::Modifiers,
    mac: bool,
) -> Option<Keystroke> {
    let name = key_name(key)?;
    Some(Keystroke {
        key: name,
        cmd: m.mac_cmd || (mac && m.command),
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
    })
}

fn key_name(key: egui::Key) -> Option<String> {
    use egui::Key as K;
    let named = match key {
        K::ArrowLeft => "left",
        K::ArrowRight => "right",
        K::ArrowUp => "up",
        K::ArrowDown => "down",
        K::Escape => "escape",
        K::Tab => "tab",
        K::Backspace => "backspace",
        K::Enter => "enter",
        K::Space => "space",
        K::Delete => "delete",
        K::Home => "home",
        K::End => "end",
        K::PageUp => "pageup",
        K::PageDown => "pagedown",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    let punctuation = match key {
        egui::Key::Colon => ":",
        egui::Key::Comma => ",",
        egui::Key::Backslash => "\\",
        egui::Key::Slash => "/",
        egui::Key::Pipe => "|",
        egui::Key::Questionmark => "?",
        egui::Key::Exclamationmark => "!",
        egui::Key::OpenBracket => "[",
        egui::Key::CloseBracket => "]",
        egui::Key::OpenCurlyBracket => "{",
        egui::Key::CloseCurlyBracket => "}",
        egui::Key::Backtick => "`",
        egui::Key::Minus => "-",
        egui::Key::Period => ".",
        egui::Key::Plus => "+",
        egui::Key::Equals => "=",
        egui::Key::Semicolon => ";",
        egui::Key::Quote => "'",
        _ => "",
    };
    if !punctuation.is_empty() {
        return Some(punctuation.to_owned());
    }
    let name = key.name();
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(c.to_ascii_lowercase().to_string())
}

pub(crate) fn modifiers(m: egui::Modifiers, mac: bool) -> Modifiers {
    Modifiers {
        control: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        platform: m.mac_cmd || (mac && m.command),
        function: false,
    }
}

pub(crate) fn pointer_button(button: egui::PointerButton) -> Option<PointerButton> {
    match button {
        egui::PointerButton::Primary => Some(PointerButton::Left),
        egui::PointerButton::Middle => Some(PointerButton::Middle),
        egui::PointerButton::Secondary => Some(PointerButton::Right),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

pub(crate) fn cursor_icon(icon: CursorIcon) -> egui::CursorIcon {
    match icon {
        CursorIcon::Arrow => egui::CursorIcon::Default,
        CursorIcon::IBeam => egui::CursorIcon::Text,
        CursorIcon::PointingHand => egui::CursorIcon::PointingHand,
        CursorIcon::Crosshair => egui::CursorIcon::Crosshair,
        CursorIcon::ResizeLeftRight => egui::CursorIcon::ResizeHorizontal,
        CursorIcon::Grab => egui::CursorIcon::Grab,
        CursorIcon::Grabbing => egui::CursorIcon::Grabbing,
    }
}

pub(crate) fn is_typable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_mods() -> egui::Modifiers {
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..egui::Modifiers::NONE
        }
    }

    #[test]
    fn a_letter_key_is_the_lower_case_letter_the_keymap_binds() {
        let k = to_engine_keystroke(egui::Key::B, mac_mods(), true).expect("a letter");
        assert_eq!(
            k,
            Keystroke::parse_for("mod-b", crate::engine::Platform::Mac).unwrap()
        );

        let shifted = egui::Modifiers {
            shift: true,
            ..mac_mods()
        };
        let k = to_engine_keystroke(egui::Key::X, shifted, true).expect("a letter");
        assert_eq!(
            k,
            Keystroke::parse_for("mod-shift-x", crate::engine::Platform::Mac).unwrap()
        );
    }

    #[test]
    fn command_is_not_collapsed_twice() {
        let linux_mod = egui::Modifiers {
            ctrl: true,
            command: true,
            ..egui::Modifiers::NONE
        };
        let k = to_engine_keystroke(egui::Key::K, linux_mod, false).expect("a letter");
        assert_eq!(
            k,
            Keystroke::parse_for("mod-k", crate::engine::Platform::Linux).unwrap()
        );
        assert!(!k.cmd, "there is no command key on this platform");
    }

    #[test]
    fn the_named_keys_are_the_engine_s_names() {
        for (key, name) in [
            (egui::Key::ArrowUp, "up"),
            (egui::Key::PageDown, "pagedown"),
            (egui::Key::Escape, "escape"),
            (egui::Key::Enter, "enter"),
            (egui::Key::Space, "space"),
            (egui::Key::Backtick, "`"),
            (egui::Key::Num8, "8"),
        ] {
            let k = to_engine_keystroke(key, egui::Modifiers::NONE, true).expect("a known key");
            assert_eq!(k.key, name);
            assert_eq!(k, Keystroke::parse(name).unwrap(), "{name} parses the same");
        }
        for key in [
            egui::Key::F1,
            egui::Key::Insert,
            egui::Key::ShiftLeft,
            egui::Key::Copy,
            egui::Key::BrowserBack,
        ] {
            assert!(
                to_engine_keystroke(key, egui::Modifiers::NONE, true).is_none(),
                "{key:?} has no name in the engine"
            );
        }
    }

    #[test]
    fn control_characters_are_not_typed() {
        assert!(is_typable("a"));
        assert!(is_typable(" "));
        assert!(is_typable("é"));
        assert!(!is_typable("\t"));
        assert!(!is_typable("\r"));
        assert!(!is_typable(""));
    }
}
