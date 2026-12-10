//! Key and pointer sequencing: the order one event's steps happen in,
//! with no window in it.
//!
//! [`crate::extension::frame`] is what the view does between two events;
//! this is what it does *at* one. Every handler here has the same shape,
//! and the shape is the behavior:
//!
//! 1. **The extensions see it first**, whoever owns input, each
//!    with its own `Host`, stopping at the first that consumes it. The
//!    effects it asked for are applied *at that point in the sequence*,
//!    not at the end — an extension that writes the clipboard on a key
//!    writes before the engine's own copy does.
//! 2. A consumed event stops there: propagation stops and the view
//!    redraws.
//! 3. Otherwise the view's own handling runs while the view owns input
//!    — which is how `InputOwner::Extensions` turns typing and
//!    character selection off while the extensions keep seeing
//!    everything — and its edits only while it also accepts input
//!    ([`Posture::accepts_input`]): a view that is not editable selects,
//!    navigates and copies, as prosemirror-view's does.
//! 4. What is left over goes back to the adapter as a [`Response`]:
//!    stop propagating, redraw, take focus, ask for another frame.
//!
//! # What is the adapter's, and why
//!
//! - **Focus on a press.** The view is focused before anything else
//!   whoever owns input, so the platform's focus call has to happen
//!   *before*
//!   [`Controller::mouse_down`] rather than after it.
//! - **The pasteboard.** A paste reads the system clipboard *between*
//!   two neutral steps, and reads the HTML flavor only when the
//!   in-process fragment missed, which on macOS is a trip through
//!   `NSPasteboard`. So the adapter passes a [`Pasteboard`](crate::adapter::front_end::clipboard::Pasteboard) in and the
//!   controller calls it where the order requires, rather than being
//!   handed a string it may not need. A platform that will not be read
//!   from — a browser, where the clipboard exists only inside the paste
//!   event, or a framework that owns the input queue — uses
//!   [`Controller::paste`], [`Controller::copy`] and
//!   [`Controller::cut`] instead, which run the identical sequence with
//!   the payload passed in and out.
//! - **The autoscroll timer.** [`Controller::wants_autoscroll`] says
//!   whether a drag outside the viewport is still asking for steps; the
//!   timer that delivers them is the platform's.
//!
//! # The rules these handlers encode
//!
//! Each has a test in `tests/view/control.rs`:
//!
//! - **The event's time before anything else.** Every handler gives the
//!   engine [`Parts::now_ms`] first, so undo groups by when each change
//!   was made ([`crate::view::clock`]); an adapter reads its clock when it
//!   builds the parts.
//! - **Extension first, always.** Even while the view owns input, even for a key
//!   the keymap binds.
//! - **Escape drops a cell selection** to a caret in its *head* cell,
//!   before the keymap is consulted at all.
//! - **A press on a column edge starts a resize and never a selection**,
//!   and the resize takes the drag whole: no selection, no autoscroll,
//!   and the width is only previewed until the button comes up
//!   (prosemirror-tables' `columnresizing.ts`).
//! - **A non-dragging move is a hover** and only sets the cursor.
//! - **A drag that leaves the cell it started in becomes a cell
//!   selection** and never goes back (`EditState::drag_to`).
//! - **Handing input to the extensions ends the drag and cancels the
//!   composition**; taking it back resets the interaction state and
//!   reveals the caret.

pub use crate::view::control::{
    Controller, Parts, Posture, Response, Session, accept_marked_text, apply_prepared, cursor,
    delete_surrounding, insert_from_input, replace_and_mark, replace_from_a11y,
    set_selection_from_a11y, set_value_from_a11y,
};
