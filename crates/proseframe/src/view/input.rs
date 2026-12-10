//! Key routing: which keystrokes the view handles itself, which the
//! engine's keymap handles, and which have to be left alone so the
//! platform's input method can have them.
//!
//! # The rule
//!
//! A platform normally delivers a key press twice: once as a key-down
//! event and once, if nobody stopped it, as *text* through whatever
//! carries composed characters (GPUI's `EntityInputHandler`, an IME
//! callback, a `TextInputClient`), which is also where dead keys and
//! marked text arrive. Handling the same key on both paths types it
//! twice, and stopping a key the input method needs breaks composition.
//! So:
//!
//! - **Typed text never goes through key-down.** A keystroke that
//!   produces a character (no `cmd` / `ctrl` / `alt`, or one the platform
//!   turns into a character such as `alt-e` on a US layout) is
//!   [`Routing::Unhandled`]: it is not handled and not stopped, and the
//!   text path inserts it. That covers plain letters, `space`, and every
//!   dead-key and IME sequence.
//! - **Rows are the view's.** `up`, `down`, `pageup`, `pagedown`, `home`,
//!   `end` and (on a Mac) `cmd-left` / `cmd-right`, `cmd-backspace`,
//!   `cmd-delete` and `ctrl-k` need the layout, so the view computes the
//!   target and issues `MoveTo` or selects the range and deletes it.
//!   `crate::adapter::front_end::editing::EditState` has each of them. The four arrow
//!   keys ask the engine's port of prosemirror-view's `captureKeyDown`
//!   first, `cmd-left` and `cmd-right` included: prosemirror-view's
//!   backdrop runs for an arrow whatever the modifier.
//! - **Paste is the view's**, because the payload comes from the OS.
//! - **Everything else the engine's keymap binds** (`backspace`,
//!   `enter`, `cmd-b`, `cmd-z`, `alt-left`, ...) goes to
//!   [`crate::engine::Editor::handle_key`], and only then is propagation
//!   stopped.
//! - **Anything unbound is left alone**, so it can reach the input
//!   method.
//!
//! An adapter turns its platform keystroke into a
//! [`crate::engine::Keystroke`] and hands it to
//! [`crate::adapter::front_end::control::Controller::key_down`], which asks [`route`]
//! and does what the answer says.

use crate::engine::Keystroke;

crate::model::pub_for_internals_item! {
    /// What the view does with a key press.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum Routing {
        /// The view moves the caret by rows.
        Vertical {
            /// Rows to move (negative is up).
            rows: isize,
            /// Keep the anchor.
            extend: bool,
        },
        /// The view moves the caret one viewport.
        Page {
            /// Down rather than up.
            down: bool,
            /// Keep the anchor.
            extend: bool,
        },
        /// The view moves to the start or end of the visual row.
        RowEdge {
            /// The end rather than the start.
            end: bool,
            /// Keep the anchor.
            extend: bool,
        },
        /// `Mod-Left` / `Mod-Right`: prosemirror-view's `captureKeyDown`
        /// arrow branch first (a rule or an image beside the caret is
        /// selected), the row's edge when that declines
        /// ([`crate::adapter::front_end::editing::EditState::move_mod_arrow`]).
        ModArrow {
            /// Right rather than Left.
            forward: bool,
            /// Keep the anchor.
            extend: bool,
        },
        /// The view deletes from the caret to the start or end of the visual
        /// row (`cmd-backspace`, `cmd-delete`, `ctrl-k` on a Mac).
        DeleteToRowEdge {
            /// The end rather than the start.
            end: bool,
        },
        /// The view pastes the system clipboard.
        Paste {
            /// Its plain text alone, with shift held (`mod-shift-v`, macOS's
            /// "Paste and Match Style"; prosemirror-view's `plain` is
            /// `shiftKey`): no formatting, no annotations, no HTML.
            plain: bool,
        },
        /// The engine's keymap handles it.
        Engine,
        /// Not ours: let it reach the platform input handler.
        Unhandled,
    }
}

crate::model::pub_for_internals_item! {
    /// Decide what to do with a keystroke. `mac` selects the `cmd-left` /
    /// `cmd-right` line-edge convention; `bound` says whether the engine's
    /// keymap has a binding for it.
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
