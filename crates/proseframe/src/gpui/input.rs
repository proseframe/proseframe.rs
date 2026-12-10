use crate::engine::Keystroke;

pub(crate) fn to_engine_keystroke(ks: &gpui::Keystroke) -> Option<Keystroke> {
    if ks.key.is_empty() {
        return None;
    }
    let key = match ks.key.as_str() {
        "return" => "enter",
        "esc" => "escape",
        other => other,
    };
    let known = matches!(
        key,
        "enter"
            | "backspace"
            | "delete"
            | "tab"
            | "space"
            | "escape"
            | "left"
            | "right"
            | "up"
            | "down"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
    );
    if !known && key.chars().count() != 1 {
        return None;
    }
    let m = ks.modifiers;
    Some(Keystroke {
        key: key.to_owned(),
        cmd: m.platform,
        ctrl: m.control,
        alt: m.alt,
        shift: m.shift,
    })
}
