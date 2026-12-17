use std::any::Any;

use crate::engine::Keystroke;

use super::{
    Canvas, CursorIcon, Frame, GestureEvent, Handled, Host, InputOwner, PointerEvent, Slot,
};

/// An application's behavior and drawing on the view: input it sees
/// before the view does, measurement once a frame, and painting in
/// [`Layer`](super::Layer)s under and over the text. Every method has a
/// default that does nothing; implement what the feature needs.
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
    /// [`paint`](Extension::paint) was called for it.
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
    /// is, a synthetic move after each scroll, and Escape as a cancel.
    fn gesture(&mut self, _event: GestureEvent, _host: &mut Host<'_>) {}

    /// The range assistive technology is told is selected, in place of the
    /// engine's selection: for an extension that keeps a reading position
    /// of its own, one the keyboard moves while the engine's selection
    /// stays put.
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
