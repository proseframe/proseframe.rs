//! The platform input method's side of the editor: the coordinate space
//! it works in, and the composition sequence.
//!
//! Every desktop text input protocol this has met — AppKit's
//! `NSTextInputClient`, GPUI's `EntityInputHandler`, IBus, Wayland's
//! `text-input-v3` — asks the same questions in **UTF-16 code units**:
//! what text is in this range, what is selected, what is marked, replace
//! this range, and where on screen is this range. The answers are the same
//! whoever asks, so the view gives them: an adapter turns each call of its
//! toolkit's protocol into one [`super::ImeEvent`] for [`super::View::ime`]
//! or one [`super::ImeQuery`] for [`super::View::ime_query`].
//!
//! # The coordinate space
//!
//! The offsets are UTF-16 code units **within the block the caret is
//! in**, not within the document. A composition never spans blocks, and
//! offsets into the whole document would mean walking tens of thousands
//! of positions on every callback the input method makes, several per
//! keystroke. A selection that spans blocks reports its start clamped to
//! the caret's block ([`super::ImeQuery::Selected`] only; nothing else
//! depends on it). [`char_to_utf16`] converts a count of characters to
//! these units.
//!
//! # What every protocol that is not AppKit's also does
//!
//! AppKit states a composition as `setMarkedText:` repeatedly and then
//! `insertText:` *while* the marked text is there, and the events are
//! shaped for it. Every other desktop protocol this has met — IBus,
//! Wayland's `text-input-v3`, and the winit and browser event streams
//! built over them — phrases two of those steps differently, and an
//! adapter over any of them has to know both:
//!
//! - **a commit commonly arrives as an empty preedit immediately
//!   followed by the commit.** The preedit is cleared and *then* the
//!   final text is sent, as two events. Taken at face value the first
//!   closes the session and the second lands as an ordinary insertion,
//!   and a composed word becomes two presses of Undo instead of one.
//!   An adapter does not have to look ahead to avoid that:
//!   [`super::ImeEvent::Commit`] recognizes a commit that follows a
//!   session closed with nothing marked, with no command in between, and
//!   joins that session's undo entry.
//! - **dismissing a composition is an empty [`super::ImeEvent::Mark`],
//!   not [`super::ImeEvent::Accept`].** "The input method gave up and its
//!   text goes with it" is spelled by marking the empty string. `Accept`
//!   is AppKit's `unmarkText`, which does the opposite: it closes the
//!   session and **leaves** what was composed in the document. The
//!   symptom of confusing them is silent — a candidate the user escapes
//!   out of stays in the paragraph.
//!
//! [`super::ImeEvent::DeleteSurrounding`] is a step AppKit has no name
//! for and IBus and `text-input-v3` use as their ordinary way to correct
//! text.
//!
//! # The composition sequence
//!
//! Marked text arrives as [`super::ImeEvent::Mark`] (the first one begins
//! the session, later ones update it), and a **commit** arrives as
//! [`super::ImeEvent::Commit`] *while composing*, which closes the
//! session, so the whole composition is one Undo step and the commit's
//! change is drawn in the frame after it.

pub use crate::view::ime::char_to_utf16;
#[cfg(feature = "internals")]
pub use crate::view::ime::{
    bounds_for_range, caret_block, delete_surrounding, doc_range, end_composition, insert_text,
    marked_range_utf16, replace_and_mark, reported_selection, selected_range_utf16, text_for_range,
    utf16_of, utf16_to_char,
};
