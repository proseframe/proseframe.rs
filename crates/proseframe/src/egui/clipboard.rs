//! What egui's clipboard can and cannot carry.
//!
//! egui's clipboard is a **push**: its integration reads the system
//! clipboard itself when it sees the paste shortcut and delivers the
//! result as [`egui::Event::Paste`]`(String)`; a copy or a cut arrives as
//! [`egui::Event::Copy`] / [`egui::Event::Cut`], which are requests with
//! no payload; and a write goes out as an [`egui::OutputCommand::CopyText`]
//! the integration executes after the pass. So the widget hands the view
//! a paste with its payload ([`crate::adapter::front_end::Event::Paste`]),
//! and a copy and a cut as requests ([`crate::adapter::front_end::Event::Copy`],
//! [`crate::adapter::front_end::Event::Cut`]); the clipboard it lends the view
//! ([`crate::adapter::front_end::Clipboard`]) holds nothing to read and takes
//! only writes.
//!
//! # The one flavor
//!
//! egui carries **plain text and nothing else**. So:
//!
//! - an incoming paste is plain text with no HTML, which is the truth: a
//!   paste out of a browser is plain text here and formatted text in a
//!   front end whose platform carries flavors.
//! - an outgoing copy's HTML is **dropped**, and
//!   [`crate::egui::EditorWidget::dropped_html`] counts how often so a test
//!   can say out loud that it happened
//!   (`tests/egui/input.rs::copy_then_paste_within_the_window_is_plain_text`
//!   asserts the count is not zero, so the loss is pinned rather than
//!   invisible).
//! - **a paste is plain text, even of this editor's own copy.**
//!   [`crate::adapter::front_end::clipboard::ClipboardCache`] reuses a copy's
//!   formatting, inline atoms and annotations only when the clipboard
//!   still carries the token the copy put beside its text
//!   ([`crate::adapter::front_end::ClipKinds::token`]), and egui's carries
//!   no token: the widget cannot tell its own copy from the same words
//!   copied in another application, so it never brings back content the
//!   user did not copy from it. A copy and paste inside the window keeps
//!   the text and loses the rest.
//!
//! # Writes outside a copy
//!
//! An **extension** may ask for the clipboard while handling any key or
//! pointer event ([`crate::extension::Host::write_clipboard`]). The view
//! writes it to the clipboard it was lent for that event, and the widget
//! passes the text to [`egui::Context::copy_text`] at the end of the pass.
//! Reads answer nothing, because outside a paste event this front end
//! genuinely does not know what is on the clipboard.
