use std::any::Any;

use crate::engine::Keystroke;

use super::{
    Canvas, CursorIcon, Frame, GestureEvent, Handled, Host, InputOwner, PointerEvent, Slot,
};

/// An application's behavior and drawing on the view: input it sees
/// before the view does, measurement once a frame, and painting in
/// [`Layer`](super::Layer)s under and over the text. Every method has a
/// default that does nothing; implement what the feature needs.
///
/// A feature usually comes as a [`crate::document::Feature`]: this
/// extension, the renderers for the block types and atom families it
/// draws, the annotation kinds it draws, and its blocks, marks, commands
/// and keys, listed once in a [`crate::document::Kit`].
///
/// # When each method is called, and what it may do
///
/// - **Input** ([`mouse_down`](Extension::mouse_down),
///   [`mouse_move`](Extension::mouse_move),
///   [`mouse_up`](Extension::mouse_up),
///   [`key_down`](Extension::key_down)) reaches the extensions in
///   installation order before the view, and stops at the first that
///   answers [`Handled::Consumed`]. A pointer event arrives in document
///   space and is meant to be tested against what the user saw, which is
///   **last frame's** geometry: keep the rectangles you painted and test
///   against those. Consume only what is yours — a key only when it did
///   something, a pointer move almost never (the view's drag selection
///   needs the moves).
/// - **[`prepaint`](Extension::prepaint)** runs once a frame, after the
///   visible blocks are laid out and before the scroll position is
///   settled, so laying out more blocks through the [`Host`] cannot move
///   the page. Every [`Host`] geometry query lays out the blocks it
///   touches: measuring a range near the end of a long document lays out
///   everything before it is known, so measure what is on screen
///   ([`Frame::viewport`]) unless the whole range is needed. Ask for
///   another frame with [`Host::request_animation_frame`] while anything
///   moves.
/// - **[`paint`](Extension::paint)** runs once per [`Slot`] the extension
///   declared in [`slots`](Extension::slots), in layer order. The
///   [`Canvas`] carries this frame's annotations of the kinds any
///   installed bundle draws, already measured into rows, so drawing an
///   annotation needs no measurement of its own. Painting may update the
///   extension's own state (the rectangles an input handler tests
///   against, say); it cannot edit the document.
/// - **[`focus_changed`](Extension::focus_changed)** and
///   **[`input_owner_changed`](Extension::input_owner_changed)** reach
///   every extension; **[`cursor`](Extension::cursor)** takes the first
///   that has an opinion.
///
/// The effects asked for through a [`Host`] in one callback — a redraw,
/// another frame, the clipboard, focus, a range revealed — are merged
/// across the extensions that ran and applied by the view afterwards.
///
/// The view calls all of it on the UI thread and never re-entrantly. The
/// `Any` supertrait is how a host reaches its own extension again after
/// installing it ([`find`], `find_mut`).
pub trait Extension: Any {
    /// The slots this extension paints in; [`paint`](Extension::paint) is
    /// called once per frame for each. Asked once per layer per frame, so
    /// the answer may change, but it is usually a constant. The default
    /// is none: an extension that does not paint is never asked to.
    fn slots(&self) -> Vec<Slot> {
        Vec::new()
    }

    /// Paint one of the declared slots.
    fn paint(&mut self, _slot: Slot, _canvas: &mut Canvas<'_>) {}

    /// Whether what this extension would paint at `slot` this frame may
    /// differ from what it painted there the last time
    /// [`paint`](Extension::paint) was called for it. Asked after
    /// [`prepaint`](Extension::prepaint) and before the paint, and only
    /// by a front end that can draw a slot's last drawing again in place
    /// of painting it (the GPUI front end's
    /// [`ViewStyleMut::set_replay_unchanged`](crate::gpui::ViewStyleMut::set_replay_unchanged)).
    ///
    /// When every extension painting at a slot answers `false` and
    /// nothing the view draws has changed, none of them is called for
    /// that slot, and the front end draws what they painted there last.
    /// Answer `false` only when the drawing would be the same exactly:
    /// the same shapes in the same colors at the same opacity. Everything
    /// the view hands the paint (the page's place, the theme, the layout,
    /// the annotations) is the view's to compare, not the extension's.
    /// The default is `true`: painted every frame.
    fn repaints(&self, _slot: Slot) -> bool {
        true
    }

    /// Once a frame, before painting: measure and step animations by
    /// `frame.dt`.
    fn prepaint(&mut self, _frame: &Frame, _host: &mut Host<'_>) {}

    /// A button went down over the view. `Consumed` keeps the view from
    /// placing the caret or starting a selection there.
    fn mouse_down(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        Handled::Pass
    }

    /// The pointer moved anywhere in the window: `event.inside` tells a
    /// hover from a leave, `event.dragging` a held button. Pass it on:
    /// the view needs the moves of its own drag.
    fn mouse_move(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        Handled::Pass
    }

    /// A button came up, over the view or not.
    fn mouse_up(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        Handled::Pass
    }

    /// A key went down while the view is focused, before the view's
    /// keymap sees it. Typed text never arrives here: it goes through the
    /// platform's input method.
    fn key_down(&mut self, _key: &Keystroke, _host: &mut Host<'_>) -> Handled {
        Handled::Pass
    }

    /// Keyboard focus entered or left the view.
    fn focus_changed(&mut self, _focused: bool, _host: &mut Host<'_>) {}

    /// Input changed hands ([`InputOwner`]). The view has already ended
    /// any drag and canceled any composition.
    fn input_owner_changed(&mut self, _input: InputOwner) {}

    /// The pointer over the view. `None` leaves it to the next extension
    /// and then to the view: the I-beam while the view owns input, the
    /// arrow while the extensions do. The pointer is never hidden.
    fn cursor(&self, _input: InputOwner) -> Option<CursorIcon> {
        None
    }

    /// A gesture this extension began ([`Host::begin_gesture`], or a front
    /// end's `begin_gesture::<E>`) moved, ended or was canceled
    /// ([`GestureEvent`]): every move and the release wherever the pointer
    /// is, a synthetic move after each scroll, and Escape as a cancel. Only
    /// the owner hears it, and nobody else hears these events while it
    /// runs.
    fn gesture(&mut self, _event: GestureEvent, _host: &mut Host<'_>) {}

    /// The range assistive technology is told is selected, in place of the
    /// engine's selection: for an extension that keeps a reading position
    /// of its own, one the keyboard moves while the engine's selection
    /// stays put. A screen reader then reads the range at each move, as it
    /// reads a selection. `None`, the default, leaves the engine's
    /// selection reported.
    ///
    /// Asked only while the editor's accessibility node is built
    /// ([`crate::adapter::front_end::a11y`]), which a front end does only while
    /// assistive technology is connected, so an answer costs nothing
    /// otherwise. The first installed extension with an answer wins. The
    /// range is in the document as it is now, `start` reported as the
    /// anchor; one past the document's end is cut to it. Nothing else
    /// follows it: the view draws no selection there, the engine's
    /// selection, the input method's and what a copy or an edit acts on
    /// stay the engine's.
    fn accessible_selection(&self) -> Option<crate::model::Range> {
        None
    }
}

impl std::fmt::Debug for dyn Extension + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn Extension").finish_non_exhaustive()
    }
}

/// The first extension in `list` of the concrete type `E`: how a host
/// reaches an extension it installed, to drive its state from outside.
pub fn find<E: Extension>(list: &[Box<dyn Extension>]) -> Option<&E> {
    list.iter()
        .find_map(|ext| (ext.as_ref() as &dyn Any).downcast_ref::<E>())
}

pub(crate) fn find_mut<E: Extension>(list: &mut [Box<dyn Extension>]) -> Option<&mut E> {
    list.iter_mut()
        .find_map(|ext| (ext.as_mut() as &mut dyn Any).downcast_mut::<E>())
}
