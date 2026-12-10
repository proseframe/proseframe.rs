//! Copy and paste policy: what goes on the system clipboard, what comes
//! back off it, and the in-process cache in between.
//!
//! The platform's pasteboard is the adapter's; what to put on it and
//! which of several flavors to prefer is not.
//!
//! # The cache, and how a paste knows it is ours
//!
//! A copied [`Fragment`](crate::model::Fragment) — formatting, inline atoms, annotations —
//! cannot go on a system pasteboard as itself. It is kept **in process**,
//! and the copy puts a **token** of its own on the clipboard beside the
//! text ([`Copied::token`], [`Pasteboard::write_text`]). A paste uses the
//! fragment only when the clipboard still holds that token and that text
//! ([`Pasteboard::read_token`]): the clipboard holds this copy and
//! nothing written since. So a paste inside the application keeps
//! everything, and the same words copied anywhere else — another
//! application, another window, an extension's write — paste as what
//! that clipboard holds and never bring back a fragment the user did not
//! copy.
//!
//! A platform whose clipboard cannot carry a token beside the text
//! answers no token, and every paste there comes from the clipboard's own
//! flavors: plain text, or HTML where there is any.
//!
//! # The preference order on paste
//!
//! 1. the in-process fragment, when the clipboard holds the copy it was
//!    made with;
//! 2. the pasteboard's **HTML** (`crate::engine::html` parses it), for
//!    a paste out of a browser or a word processor;
//! 3. plain text.
//!
//! HTML is read only when the fragment missed, which is why
//! [`ClipboardCache::to_paste`] takes a closure rather than a value: on
//! macOS reading it is a trip through `NSPasteboard`.
//!
//! # Two shapes of clipboard, one policy
//!
//! Platforms disagree about who starts a copy or a paste:
//!
//! - some **lend** the clipboard: it can be read at any moment, so the
//!   view reads it in the middle of handling the paste key and writes to
//!   it in the middle of handling the copy key. That is [`Pasteboard`],
//!   and it is what a native toolkit over `NSPasteboard`, X11 or the Win32
//!   clipboard gives an adapter.
//! - some **push**: the framework has already read the clipboard by the
//!   time the application hears about it and delivers the contents as an
//!   event, and a copy is a request the application answers with a
//!   payload afterwards. A web browser is the strict case — clipboard
//!   contents exist only for the duration of the paste event — and an
//!   immediate mode framework that owns the input queue is the same
//!   shape.
//!
//! The *policy* is the same either way and lives in one place: a pushed
//! paste arrives as [`crate::adapter::front_end::Event::Paste`] and a pushed
//! copy or cut as [`crate::adapter::front_end::Event::Copy`] /
//! [`crate::adapter::front_end::Event::Cut`], which run the identical sequence
//! the paste, copy and cut keystrokes run — extensions first, the
//! fragment cache before the pasteboard's own flavors, text out before
//! HTML. Nothing about which flavor wins is an adapter's to decide.

pub use crate::view::clipboard::{ClipboardCache, Copied, PastePayload, Pasteboard};
