use crate::support::paragraphs;
use crate::view::view_rig::SHAPER;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::clipboard::{ClipboardCache, Copied, PastePayload, Pasteboard};
use proseframe::adapter::front_end::control::Response;
use proseframe::engine::{Access, Command, Editor, Keystroke, Platform, Selection, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::{Extension, Handled, Host};
use proseframe::model::{Annotation, Mark, MarkSpec, Payload, Schema, builtin, testing};
use proseframe::view::test_host::TestHost;

type View = (Editor, DocumentLayout, FrontEnd);

fn editor_over(texts: &[&str]) -> Editor {
    Editor::with_document(paragraphs(texts), SurfaceConfig::rich_text())
}

fn view_over(texts: &[&str]) -> View {
    FrontEnd::open(
        paragraphs(texts),
        SurfaceConfig::rich_text_for(Platform::Mac),
        TestHost::typography(),
    )
}

fn block_text(view: &View, block: usize) -> String {
    view.0.document().block_text(block).unwrap_or_default()
}

#[test]
fn a_copy_is_restored_on_a_paste_of_the_clipboard_it_wrote() {
    let mut editor = editor_over(&["hello world"]);
    editor.set_selection(Selection::new(1, 6)).unwrap();
    let outcome = editor.execute(Command::Copy).unwrap();

    let mut cache = ClipboardCache::new();
    assert!(cache.is_empty());
    let copied = cache.copied(&outcome).expect("a copy writes something");
    assert_eq!(copied.text, "hello");
    assert!(
        copied.token.is_some(),
        "a copy marks the clipboard as its own"
    );
    assert!(!cache.is_empty());

    let mut read = false;
    let payload = cache
        .to_paste(copied.token.as_deref(), copied.text.clone(), || {
            read = true;
            Some("<p>hello</p>".to_owned())
        })
        .expect("something to paste");
    assert!(
        payload.fragment.is_some(),
        "formatting and annotations survive"
    );
    assert!(payload.html.is_none());
    assert!(!read, "the pasteboard's HTML is not read on a cache hit");
}

#[test]
fn the_same_text_without_the_copys_token_pastes_the_clipboards_own_flavors() {
    let mut doc = testing::fresh();
    doc.insert(1, "x").unwrap();
    doc.set_mark(1..2, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    editor.set_selection(Selection::new(1, 2)).unwrap();
    let outcome = editor.execute(Command::Copy).unwrap();
    let mut cache = ClipboardCache::new();
    let copied = cache.copied(&outcome).unwrap();

    for token in [None, Some("proseframe-copy:another")] {
        let read = Cell::new(false);
        let payload = cache
            .to_paste(token, "x".into(), || {
                read.set(true);
                Some("<p><em>x</em></p>".into())
            })
            .unwrap();
        assert!(payload.fragment.is_none(), "token {token:?}");
        assert!(read.get(), "the clipboard's HTML is read");
    }
    let payload = cache
        .to_paste(copied.token.as_deref(), "y".into(), || None)
        .unwrap();
    assert!(payload.fragment.is_none());
}

#[test]
fn different_text_falls_through_to_the_html_flavor_then_to_plain() {
    let mut editor = editor_over(&["hello world"]);
    editor.set_selection(Selection::new(1, 6)).unwrap();
    let outcome = editor.execute(Command::Copy).unwrap();
    let mut cache = ClipboardCache::new();
    cache.copied(&outcome).unwrap();

    let payload = cache
        .to_paste(None, "elsewhere".to_owned(), || {
            Some("<b>elsewhere</b>".to_owned())
        })
        .expect("something to paste");
    assert!(payload.fragment.is_none());
    assert_eq!(payload.html.as_deref(), Some("<b>elsewhere</b>"));
    assert_eq!(payload.text, "elsewhere");

    let payload = cache
        .to_paste(None, "elsewhere".to_owned(), || None)
        .expect("something to paste");
    assert!(payload.fragment.is_none() && payload.html.is_none());
    assert_eq!(payload.text, "elsewhere");
}

#[test]
fn an_empty_pasteboard_pastes_nothing_at_all() {
    let cache = ClipboardCache::new();
    assert!(cache.to_paste(None, String::new(), || None).is_none());
    assert!(
        cache
            .to_paste(None, String::new(), || Some(String::new()))
            .is_none()
    );
}

#[test]
fn a_copy_of_nothing_does_not_clear_the_clipboard() {
    let mut editor = editor_over(&["hello"]);
    editor.set_selection(Selection::caret(3)).unwrap();
    let outcome = editor.execute(Command::Copy).unwrap();
    let mut cache = ClipboardCache::new();
    assert!(cache.copied(&outcome).is_none());
    assert!(cache.is_empty());
}

#[derive(Default)]
struct Board {
    text: Option<String>,
    html: Option<String>,
    token: Option<String>,
    html_reads: usize,
}

impl Board {
    fn copied_elsewhere(&mut self, text: &str, html: &str) {
        self.text = Some(text.to_owned());
        self.html = Some(html.to_owned());
        self.token = None;
    }
}

impl Pasteboard for Board {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }
    fn read_html(&mut self) -> Option<String> {
        self.html_reads += 1;
        self.html.clone()
    }
    fn read_token(&mut self) -> Option<String> {
        self.token.clone()
    }
    fn write_text(&mut self, text: &str, token: Option<&str>) {
        self.text = Some(text.to_owned());
        self.token = token.map(str::to_owned);
        self.html = None;
    }
    fn write_html(&mut self, html: &str) {
        self.html = Some(html.to_owned());
    }
}

fn commented() -> View {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "see the report").unwrap();
    doc.set_mark(9..15, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    doc.annotate(
        9..15,
        &Annotation::new(
            "comment",
            Payload::new()
                .with("author", "ana")
                .with("body", "draft numbers, do not share"),
        ),
    )
    .unwrap();
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.annotations.insert("comment".into());
    FrontEnd::open(doc, config, TestHost::typography())
}

fn key((editor, layout, core): &mut View, key: &str, board: &mut Board) -> Response {
    let key = Keystroke::parse_for(key, Platform::Mac).unwrap();
    core.bind(editor, layout).key_down(&key, &SHAPER, board)
}

fn marks_at(editor: &Editor, pos: usize) -> Vec<String> {
    editor
        .document()
        .marks_at(pos)
        .iter()
        .map(|m| m.name.clone())
        .collect()
}

#[test]
fn a_copy_and_paste_inside_the_application_keeps_formatting_and_annotations() {
    let mut view = commented();
    let mut board = Board::default();
    view.0.set_selection(Selection::new(9, 15)).unwrap();
    key(&mut view, "cmd-c", &mut board);
    assert_eq!(board.text.as_deref(), Some("report"));
    let end = 1 + "see the report".chars().count();
    view.0.set_selection(Selection::caret(end)).unwrap();
    key(&mut view, "cmd-v", &mut board);
    assert_eq!(view.0.document().annotations().len(), 2);
    assert!(marks_at(&view.0, end).iter().any(|n| n == builtin::BOLD));
    assert_eq!(
        board.html_reads, 0,
        "the HTML is not read on an internal hit"
    );
}

#[test]
fn another_applications_copy_of_the_same_text_pastes_its_own_formatting() {
    let mut view = commented();
    let mut board = Board::default();
    view.0.set_selection(Selection::new(9, 15)).unwrap();
    key(&mut view, "cmd-c", &mut board);
    board.copied_elsewhere("report", "<p><em>report</em></p>");
    let start = 1;
    view.0.set_selection(Selection::caret(start)).unwrap();
    key(&mut view, "cmd-v", &mut board);
    let marks = marks_at(&view.0, start);
    assert_eq!(board.html_reads, 1);
    assert!(marks.iter().any(|n| n == builtin::ITALIC), "{marks:?}");
    assert!(!marks.iter().any(|n| n == builtin::BOLD), "{marks:?}");
    assert_eq!(
        view.0.document().annotations().len(),
        1,
        "no second comment"
    );
}

#[test]
fn a_pushed_paste_without_a_token_never_brings_back_the_copys_annotations() {
    let (mut editor, mut layout, mut core) = commented();
    editor.set_selection(Selection::new(9, 15)).unwrap();
    let (_, copied) = core.bind(&mut editor, &mut layout).copy(&SHAPER);
    assert!(copied.is_some_and(|c| c.token.is_some()));
    let start = 1;
    editor.set_selection(Selection::caret(start)).unwrap();
    core.bind(&mut editor, &mut layout)
        .paste(PastePayload::text("report"), &SHAPER);
    assert_eq!(
        editor.document().block_text(0).as_deref(),
        Some("reportsee the report")
    );
    assert!(marks_at(&editor, start).is_empty());
    assert_eq!(editor.document().annotations().len(), 1);
}

type PasteKeyCase = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    &'static str,
    bool,
);

#[test]
fn a_paste_key_takes_what_the_pasteboard_holds_and_shift_takes_only_its_text() {
    let cases: &[PasteKeyCase] = &[
        ("cmd-v", None, None, "x", false),
        ("cmd-v", Some("bold"), None, "xbold", false),
        ("cmd-v", Some("bold"), Some("<b>bold</b>"), "xbold", true),
        (
            "cmd-shift-v",
            Some("bold"),
            Some("<b>bold</b>"),
            "xbold",
            false,
        ),
    ];
    for (keys, text, html, expected, bold) in cases {
        let mut view = view_over(&["x"]);
        view.0.set_selection(Selection::caret(2)).unwrap();
        let mut board = Board {
            text: text.map(str::to_owned),
            html: html.map(str::to_owned),
            ..Board::default()
        };
        let response = key(&mut view, keys, &mut board);
        assert!(response.consumed, "{keys} {text:?}");
        assert_eq!(block_text(&view, 0), *expected, "{keys} {text:?}");
        assert_eq!(
            marks_at(&view.0, 3).iter().any(|n| n == builtin::BOLD),
            *bold,
            "{keys} {html:?}"
        );
    }
}

#[test]
fn a_pushed_copy_answers_with_both_flavors_and_a_pushed_paste_prefers_its_fragment_then_its_html() {
    let (mut editor, mut layout, mut core) = view_over(&["hello", "x", "y"]);
    editor.set_selection(Selection::new(1, 6)).unwrap();
    let (response, copied) = core.bind(&mut editor, &mut layout).copy(&SHAPER);
    assert!(response.consumed && response.redraw);
    let copied = copied.expect("a copy of a selection writes something");
    assert_eq!(copied.text, "hello");
    assert!(copied.html.is_some(), "the same selection as HTML");
    assert_eq!(editor.document().block_text(0).as_deref(), Some("hello"));

    for (block, html, token, expected) in [
        (1, "<p>ZZZ</p>", copied.token.clone(), "xhello"),
        (2, "<b>zz</b>", None, "yzz"),
    ] {
        let end = editor.document().block(block).unwrap().range.end;
        editor.set_selection(Selection::caret(end)).unwrap();
        let payload = PastePayload {
            text: copied.text.clone(),
            html: Some(html.to_owned()),
            token,
        };
        let (response, outgoing) = core.bind(&mut editor, &mut layout).paste(payload, &SHAPER);
        assert!(response.consumed && response.redraw);
        assert_eq!(outgoing, None, "a paste puts nothing on the clipboard");
        assert_eq!(
            editor.document().block_text(block).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn a_pushed_cut_is_the_copy_and_the_deletion_in_one_undo_entry() {
    let (mut editor, mut layout, mut core) = view_over(&["hello"]);
    editor.set_selection(Selection::new(1, 6)).unwrap();
    let before = editor.document().undo_depth();
    let (response, copied) = core.bind(&mut editor, &mut layout).cut(&SHAPER);
    assert!(response.consumed);
    assert_eq!(copied.map(|c| c.text).as_deref(), Some("hello"));
    assert_eq!(editor.document().block_text(0).as_deref(), Some(""));
    assert_eq!(editor.document().undo_depth(), before + 1);
    editor.document_mut().undo().unwrap();
    assert_eq!(editor.document().block_text(0).as_deref(), Some("hello"));
}

#[test]
fn a_read_only_view_refuses_a_pushed_paste_and_a_pushed_cut() {
    let (mut editor, mut layout, mut core) = view_over(&["hello"]);
    editor.set_selection(Selection::new(1, 6)).unwrap();
    editor.set_access(Access::ReadOnly).unwrap();
    let mut bound = core.bind(&mut editor, &mut layout);
    let pasted = bound.paste(PastePayload::text("cd"), &SHAPER);
    let cut = bound.cut(&SHAPER);
    assert_eq!(pasted, (Response::ignored(), None));
    assert_eq!(cut, (Response::ignored(), None));
    assert_eq!(editor.document().block_text(0).as_deref(), Some("hello"));
}

struct Shortcuts {
    keys: Rc<RefCell<Vec<String>>>,
    writes: Option<&'static str>,
}

impl Extension for Shortcuts {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        self.keys.borrow_mut().push(key.key.clone());
        match self.writes {
            Some(text) => {
                host.write_clipboard(text);
                Handled::Consumed
            }
            None => Handled::Pass,
        }
    }
}

#[test]
fn an_extension_sees_a_pushed_event_as_its_shortcut_and_what_it_writes_comes_back() {
    let keys = Rc::new(RefCell::new(Vec::new()));
    let (mut editor, mut layout, mut core) = view_over(&["ab"]);
    editor.set_selection(Selection::caret(3)).unwrap();
    core.extensions_mut().push(Box::new(Shortcuts {
        keys: keys.clone(),
        writes: None,
    }));
    core.bind(&mut editor, &mut layout)
        .paste(PastePayload::text("cd"), &SHAPER);
    assert_eq!(*keys.borrow(), vec!["v".to_owned()]);
    assert_eq!(editor.document().block_text(0).as_deref(), Some("abcd"));

    core.extensions_mut().clear();
    core.extensions_mut().push(Box::new(Shortcuts {
        keys: keys.clone(),
        writes: Some("from the extension"),
    }));
    let (response, outgoing) = core.bind(&mut editor, &mut layout).copy(&SHAPER);
    assert!(response.consumed);
    assert_eq!(
        outgoing,
        Some(Copied {
            text: "from the extension".to_owned(),
            html: None,
            token: None,
        })
    );
}
