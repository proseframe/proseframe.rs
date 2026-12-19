//! A stack of note boxes and a chat input, each an editor view fitted to
//! its content.
//!
//! ```text
//! cargo run -p proseframe-examples --example note_boxes
//! cargo run -p proseframe-examples --example note_boxes -- --store memory
//! ```
//!
//! - **An empty note** shows its hint, one line tall.
//! - **A growing note** gets taller line by line as you type, up to 160
//!   pixels, and then scrolls inside, keeping the caret in view.
//! - **A read-only note** is measured and shown, and takes no typing.
//! - **A chat input** sends on Enter and starts a new line on
//!   Shift+Enter, through an extension that sees the key before the
//!   keymap; what it sent is listed above it.
//!
//! The notes are in a column that scrolls: while the caret moves in a
//! note shorter than its maximum, the column follows it
//! ([`EditorEvent::Reveal`]), and while a selection is dragged past its
//! edge the column scrolls ([`EditorEvent::AutoscrollRequested`]). The
//! notes take paragraphs and lists, bold, italic and links, and no tables
//! or headings: the application chooses what a note may hold.

use std::cell::RefCell;
use std::rc::Rc;
use std::{env, process};

use gpui::{
    App, Bounds, Context, Entity, Pixels, Render, ScrollHandle, SharedString, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{Access, Error, Feature, Initial, Kit, Session};
use proseframe::engine::{Command, Granularity, Keystroke, SurfaceConfig};
use proseframe::extension::{Extension, Handled, Host, ViewGeometry};
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::{Fragment, Schema, builtin};
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::typography::Typography;
use proseframe::{Automerge, Document, Memory};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut store = env::var("PROSEFRAME_STORE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "automerge".to_owned());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--store" => store = it.next().cloned().unwrap_or_default(),
            other => fail(&format!("unknown argument {other}")),
        }
    }
    if store != "automerge" && store != "memory" {
        fail(&format!("store {store}: expected memory or automerge"));
    }
    println!("store: {store}");

    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(160.0), px(100.0)),
            size: size(px(440.0), px(720.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("note boxes".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| Notes::new(&store, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn created(store: &str, e: Error) -> ! {
    fail(&format!("creating the note on the {store} store: {e}"))
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    process::exit(2)
}

/// What a note may hold: paragraphs and lists, with formatting, and no
/// tables or headings.
fn note_kit() -> Kit {
    let surface = SurfaceConfig::rich_text()
        .blocks([
            builtin::PARAGRAPH,
            builtin::BULLET_ITEM,
            builtin::ORDERED_ITEM,
        ])
        .tables(false);
    Kit::new(Schema::builtin(), surface)
}

/// The note a view shows: its paragraphs, what it may hold (`kit`), and
/// who reads it and whether they may write (`session`).
struct NoteDocument<'a> {
    paragraphs: &'a [&'a str],
    kit: Kit,
    session: Session,
}

impl<'a> NoteDocument<'a> {
    fn new(paragraphs: &'a [&'a str]) -> NoteDocument<'a> {
        NoteDocument {
            paragraphs,
            kit: note_kit(),
            session: Session::new("reader"),
        }
    }
}

/// A note box's sizes: the view's own defaults, tighter. The families
/// still come from the window.
fn note_typography() -> Typography {
    let mut t = Typography::default();
    t.body_size = 14.0;
    t.body_line_height = 20.0;
    t.block_gap = 8.0;
    t.padding = 10.0;
    t
}

/// A view over a new document of `note`, on the store asked for, fitted
/// to its content between `fit`'s bounds.
fn note(
    store: &str,
    note: NoteDocument<'_>,
    fit: FitContent,
    hint: &str,
    label: &str,
    cx: &mut App,
) -> Entity<EditorView> {
    let content = Fragment::build(|f| {
        for text in note.paragraphs {
            f.paragraph().text(text);
        }
    });
    let initial = Initial::new().content(content);
    let profile = note.kit.profile("note");
    cx.new(|cx| {
        let mut view = match store {
            "memory" => EditorView::new(
                Document::create(Memory, profile, note.session, initial)
                    .unwrap_or_else(|e| created(store, e)),
                cx,
            ),
            _ => EditorView::new(
                Document::create(Automerge, profile, note.session, initial)
                    .unwrap_or_else(|e| created(store, e)),
                cx,
            ),
        };
        // Through the layout, so the view keeps taking its families from
        // the window and only the sizes change.
        view.layout_mut().set_typography(note_typography());
        view.style_mut().set_sizing(Sizing::FitContent(fit));
        view.style_mut().set_empty_hint(Some(hint.to_owned()));
        view.set_a11y_label(label);
        view
    })
}

/// Sends the field's text on a plain Enter and empties it. While an input
/// method is composing, Enter is the input method's.
struct SubmitOnEnter {
    sent: Rc<RefCell<Vec<String>>>,
}

impl Extension for SubmitOnEnter {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if *key != Keystroke::parse("enter").unwrap() || host.read().is_composing() {
            return Handled::Pass;
        }
        let doc = host.document();
        let text = (0..doc.block_count())
            .map(|i| doc.block_text(i).unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            return Handled::Consumed;
        }
        self.sent.borrow_mut().push(text);
        let _ = host.execute(Command::SelectAll);
        let _ = host.execute(Command::DeleteBackward(Granularity::Grapheme));
        Handled::Consumed
    }
}

/// The window: the notes in a scrolling column, the chat input under it.
struct Notes {
    notes: Vec<(SharedString, Entity<EditorView>)>,
    chat: Entity<EditorView>,
    sent: Rc<RefCell<Vec<String>>>,
    scroll: ScrollHandle,
}

impl Notes {
    fn new(store: &str, cx: &mut Context<Self>) -> Notes {
        let empty = note(
            store,
            NoteDocument::new(&[""]),
            FitContent::new(),
            "Add a note…",
            "Empty note",
            cx,
        );
        let growing = note(
            store,
            NoteDocument::new(&[
                "Type here: this note grows a line at a time, up to 160 pixels, and then scrolls inside.",
            ]),
            FitContent::new().max_height(160.0),
            "Add a note…",
            "Growing note",
            cx,
        );
        // Read-only is the session's: the document takes no typing, in
        // this view or any other.
        let read_only = note(
            store,
            NoteDocument {
                session: Session::new("reader").with_access(Access::ReadOnly),
                ..NoteDocument::new(&[
                    "A read-only note, measured and shown.",
                    "It can be selected and copied, not typed in.",
                ])
            },
            FitContent::new(),
            "",
            "Read-only note",
            cx,
        );
        let sent = Rc::new(RefCell::new(Vec::new()));
        // Enter sends: a feature of the chat's documents, whose extension
        // each view of one makes for itself.
        let sending = sent.clone();
        let submit = Feature::new("submit-on-enter").extension(move || SubmitOnEnter {
            sent: sending.clone(),
        });
        let chat = note(
            store,
            NoteDocument {
                kit: note_kit().with(submit).unwrap(),
                ..NoteDocument::new(&[""])
            },
            FitContent::new().max_height(120.0),
            "Message (Enter sends, Shift+Enter starts a new line)",
            "Message",
            cx,
        );

        let notes = vec![
            ("An empty note".into(), empty),
            ("Grows as you type, up to 160 px".into(), growing),
            ("Read-only".into(), read_only),
        ];
        for (_, view) in &notes {
            cx.subscribe(view, Notes::on_note_event).detach();
        }
        // A message sent is a change of the chat's document: list it.
        cx.subscribe(&chat, |_, _, event: &EditorEvent, cx| {
            if *event == EditorEvent::Changed {
                cx.notify();
            }
        })
        .detach();
        Notes {
            notes,
            chat,
            sent,
            scroll: ScrollHandle::new(),
        }
    }

    /// A note below its maximum does not scroll the caret into view
    /// itself: the column does.
    fn on_note_event(
        &mut self,
        view: Entity<EditorView>,
        event: &EditorEvent,
        cx: &mut Context<Self>,
    ) {
        if let EditorEvent::AutoscrollRequested { dy } = event {
            return self.scroll_by(*dy, cx);
        }
        let EditorEvent::Reveal(rect) = event else {
            return;
        };
        let Some(at) = view.read(cx).bounds() else {
            return;
        };
        let top = at.origin.y + rect.origin.y;
        let bottom = top + rect.size.height;
        let shown = self.scroll.bounds();
        if bottom > shown.bottom() {
            self.scroll_by(bottom - shown.bottom(), cx);
        } else if top < shown.top() {
            self.scroll_by(top - shown.top(), cx);
        }
    }

    fn scroll_by(&mut self, dy: Pixels, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - dy).clamp(-self.scroll.max_offset().y, px(0.0));
        self.scroll.set_offset(offset);
        cx.notify();
    }
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let card = |view: Entity<EditorView>| {
            div()
                .w_full()
                .rounded_md()
                .border_1()
                .border_color(rgb(0xd0d0d0))
                .overflow_hidden()
                .child(view)
        };
        let caption = |text: SharedString| div().text_sm().text_color(rgb(0x707070)).child(text);
        let mut column = div()
            .id("notes")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_4()
            .flex()
            .flex_col()
            .gap_2();
        for (label, view) in &self.notes {
            column = column
                .child(caption(label.clone()))
                .child(card(view.clone()));
        }
        column = column.child(caption("Sent".into()));
        for message in self.sent.borrow().iter() {
            column = column.child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(0xeef3ff))
                    .child(message.clone()),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xf6f6f6))
            .child(column)
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(rgb(0xd0d0d0))
                    .child(card(self.chat.clone())),
            )
    }
}
