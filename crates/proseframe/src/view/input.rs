//! Key routing: which keystrokes the view handles itself, which the
//! engine's keymap handles, and which have to be left alone so the
//! platform's input method can have them.

use crate::engine::Keystroke;

crate::model::pub_for_internals_item! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum Routing {
        Vertical {
            rows: isize,
            extend: bool,
        },
        Page {
            down: bool,
            extend: bool,
        },
        RowEdge {
            end: bool,
            extend: bool,
        },
        ModArrow {
            forward: bool,
            extend: bool,
        },
        DeleteToRowEdge {
            end: bool,
        },
        Paste {
            plain: bool,
        },
        Engine,
        Unhandled,
    }
}

crate::model::pub_for_internals_item! {
    pub fn route(key: &Keystroke, mac: bool, bound: bool) -> Routing {
        let extend = key.shift;
        let plain = !key.cmd && !key.ctrl && !key.alt;
        match key.key.as_str() {
            "up" if plain => Routing::Vertical { rows: -1, extend },
            "down" if plain => Routing::Vertical { rows: 1, extend },
            "pageup" if plain => Routing::Page {
                down: false,
                extend,
            },
            "pagedown" if plain => Routing::Page { down: true, extend },
            "home" if plain => Routing::RowEdge { end: false, extend },
            "end" if plain => Routing::RowEdge { end: true, extend },
            "left" if mac && key.cmd && !key.alt && !key.ctrl => Routing::ModArrow {
                forward: false,
                extend,
            },
            "right" if mac && key.cmd && !key.alt && !key.ctrl => Routing::ModArrow {
                forward: true,
                extend,
            },
            "backspace" if mac && key.cmd && !key.alt && !key.ctrl => {
                Routing::DeleteToRowEdge { end: false }
            }
            "delete" if mac && key.cmd && !key.alt && !key.ctrl => {
                Routing::DeleteToRowEdge { end: true }
            }
            "k" if mac && key.ctrl && !key.cmd && !key.alt => Routing::DeleteToRowEdge { end: true },
            "v" if key.cmd || key.ctrl => Routing::Paste { plain: key.shift },
            _ if key.printable().is_some() => Routing::Unhandled,
            _ if bound => Routing::Engine,
            _ => Routing::Unhandled,
        }
    }
}

pub(crate) fn copy_keystroke(mac: bool) -> Keystroke {
    clipboard_keystroke("c", mac)
}

pub(crate) fn cut_keystroke(mac: bool) -> Keystroke {
    clipboard_keystroke("x", mac)
}

pub(crate) fn paste_keystroke(mac: bool) -> Keystroke {
    clipboard_keystroke("v", mac)
}

fn clipboard_keystroke(key: &str, mac: bool) -> Keystroke {
    Keystroke {
        key: key.to_owned(),
        cmd: mac,
        ctrl: !mac,
        alt: false,
        shift: false,
    }
}
