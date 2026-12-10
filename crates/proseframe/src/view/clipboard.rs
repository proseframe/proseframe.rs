use crate::engine::{ClipboardPayload, Outcome};
use crate::model::Fragment;

/// A paste a framework **delivered**, rather than one the view went and
/// read.
///
/// The same flavors [`Pasteboard`] would have been asked for, in the same
/// order of preference: the in-process fragment first (when
/// [`token`](Self::token) is the one this editor's copy wrote), then
/// [`html`](Self::html), then the text itself. A front end whose
/// clipboard carries one flavor leaves `html` and `token` `None`, which
/// is exactly what a `read_html` and a `read_token` answering `None`
/// would have meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PastePayload {
    /// The plain text flavor.
    pub text: String,
    /// The HTML flavor, when the framework carries one.
    pub html: Option<String>,
    /// The token the copy that put the text there wrote beside it
    /// ([`Pasteboard::read_token`]), when the framework carries one.
    pub token: Option<String>,
}

impl PastePayload {
    /// A paste of plain text and nothing else.
    pub fn text(text: impl Into<String>) -> PastePayload {
        PastePayload {
            text: text.into(),
            ..PastePayload::default()
        }
    }
}

/// The platform's pasteboard, for a platform that **lends** one: the
/// pull option, and the shape a native toolkit has.
///
/// It is a trait rather than a pair of values because *when* each call
/// happens is part of the behavior: the HTML flavor is read only when
/// the in-process fragment missed (on macOS a trip through
/// `NSPasteboard`), and a copy's text goes out before its HTML because a
/// platform's text writer may clear the pasteboard first.
///
/// A framework that delivers the clipboard as an **event** has nothing
/// to answer a `read_text` with outside that event, and cannot write
/// from inside a handler at all. Such a front end does not implement
/// this trait: it delivers [`crate::adapter::front_end::Event::Paste`],
/// [`crate::adapter::front_end::Event::Copy`] and
/// [`crate::adapter::front_end::Event::Cut`], which put the payload in and
/// take the payload out while running the same sequence.
pub trait Pasteboard {
    /// The plain text on the system clipboard, if any.
    fn read_text(&mut self) -> Option<String>;

    /// The HTML flavor. Called only when the fragment cache missed.
    fn read_html(&mut self) -> Option<String>;

    /// The token [`Pasteboard::write_text`] put beside the text on the
    /// clipboard, when the clipboard still holds what that write put
    /// there: `None` once anything else has written to it, and always on
    /// a platform that cannot carry one. What a paste reuses this
    /// editor's own copy by, so it must never answer a token for text
    /// another program wrote.
    fn read_token(&mut self) -> Option<String>;

    /// Put plain text on the system clipboard, replacing what was there,
    /// with `token` beside it when there is one and the platform can
    /// carry it (clipboard metadata, a private flavor).
    fn write_text(&mut self, text: &str, token: Option<&str>);

    /// Add the HTML flavor beside the text just written.
    fn write_html(&mut self, html: &str);
}

/// What a copy or cut asks the adapter to put on the system clipboard.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    /// The plain text, which every platform can carry.
    pub text: String,
    /// The same selection as HTML, for the applications that take it.
    /// `None` when the engine produced none or it was empty.
    pub html: Option<String>,
    /// What marks the clipboard as holding this copy, to go beside the
    /// text where the platform can carry it ([`Pasteboard::write_text`]).
    /// `None` for text an extension wrote.
    pub token: Option<String>,
}

/// The last copied payload, kept in process with the token and the text
/// its copy put on the clipboard.
#[derive(Clone, Debug, Default)]
pub struct ClipboardCache {
    entry: Option<CacheEntry>,
}

#[derive(Clone, Debug)]
struct CacheEntry {
    token: String,
    text: String,
    fragment: Fragment,
}

impl ClipboardCache {
    /// An empty cache.
    pub fn new() -> ClipboardCache {
        ClipboardCache::default()
    }

    /// A copy or cut has run: remember its fragment under a token of its
    /// own, and answer with what the adapter should write, the token
    /// included. `None` when the outcome carried no payload, or an empty
    /// one — a copy of nothing must not clear the clipboard.
    pub fn copied(&mut self, outcome: &Outcome) -> Option<Copied> {
        let payload = outcome.clipboard()?;
        if payload.text.is_empty() && payload.fragment.is_none() {
            return None;
        }
        let token = format!("proseframe-copy:{}", uuid::Uuid::new_v4());
        let copied = Copied {
            text: payload.text.clone(),
            html: payload.html.clone().filter(|html| !html.is_empty()),
            token: Some(token.clone()),
        };
        self.entry = payload.fragment.clone().map(|fragment| CacheEntry {
            token,
            text: payload.text.clone(),
            fragment,
        });
        Some(copied)
    }

    /// The payload to paste, given the token on the system clipboard
    /// ([`Pasteboard::read_token`]), its plain text and a way to read its
    /// HTML flavor. The in-process fragment is pasted only when the
    /// clipboard still holds the copy it was made with: its token and its
    /// text.
    ///
    /// `None` means there is nothing on the pasteboard this surface can
    /// take, and the command should run and do nothing rather than
    /// paste an empty string.
    pub fn to_paste(
        &self,
        token: Option<&str>,
        text: String,
        read_html: impl FnOnce() -> Option<String>,
    ) -> Option<ClipboardPayload> {
        let fragment = match &self.entry {
            Some(entry) if token == Some(entry.token.as_str()) && entry.text == text => {
                Some(entry.fragment.clone())
            }
            _ => None,
        };
        let html = if fragment.is_none() {
            read_html().filter(|h| !h.is_empty())
        } else {
            None
        };
        if text.is_empty() && fragment.is_none() && html.is_none() {
            return None;
        }
        Some(ClipboardPayload {
            text,
            fragment,
            html,
        })
    }

    /// Whether anything is cached (tests and diagnostics).
    pub fn is_empty(&self) -> bool {
        self.entry.is_none()
    }
}
