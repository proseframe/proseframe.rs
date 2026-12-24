use crate::view::failing;
use crate::view::view_rig::SHAPER;

use proseframe::adapter::front_end::clipboard::{PastePayload, Pasteboard};
use proseframe::adapter::front_end::control::Controller;
use proseframe::adapter::front_end::{Bound, FrontEnd};
use proseframe::document::{Plugin, PluginKey, Read, Request};
use proseframe::engine::{
    Command, Editor, Keystroke, Platform, Rejection, Selection, SurfaceConfig,
};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Document, Schema, testing};
use proseframe::view::test_host::TestHost;

#[derive(Default)]
struct Board {
    text: Option<String>,
}

impl Pasteboard for Board {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }
    fn read_html(&mut self) -> Option<String> {
        None
    }
    fn read_token(&mut self) -> Option<String> {
        None
    }
    fn write_text(&mut self, text: &str, _token: Option<&str>) {
        self.text = Some(text.to_owned());
    }
    fn write_html(&mut self, _html: &str) {}
}

struct Rig {
    editor: Editor,
    layout: DocumentLayout,
    core: FrontEnd,
}

impl Rig {
    fn new(doc: Document) -> Rig {
        let (editor, layout, core) = FrontEnd::open(
            doc,
            SurfaceConfig::rich_text_for(Platform::Mac),
            TestHost::typography(),
        );
        Rig {
            editor,
            layout,
            core,
        }
    }

    fn bound(&mut self) -> Bound<'_> {
        self.core.bind(&mut self.editor, &mut self.layout)
    }

    fn key(&mut self, key: &str, board: &mut Board) {
        let key = Keystroke::parse(key).unwrap();
        self.bound().key_down(&key, &SHAPER, board);
    }

    fn select(&mut self, from: usize, to: usize) {
        self.editor.set_selection(Selection::new(from, to)).unwrap();
    }

    fn text(&self) -> String {
        self.editor.document().block_text(0).unwrap_or_default()
    }
}

fn failing(text: &str) -> (Rig, failing::Switch) {
    let (store, switch) = failing::FailingStore::new(testing::fresh_store());
    let mut doc = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
    doc.insert(1, text).unwrap();
    (Rig::new(doc), switch)
}

struct RefuseEdits;

static REFUSE_EDITS: PluginKey<RefuseEdits> = PluginKey::new("refuse-edits");

impl Plugin for RefuseEdits {
    fn allows(&self, request: &Request<'_>, _doc: &Read<'_>) -> Result<(), Rejection> {
        match request {
            Request::Command(Command::MoveTo { .. } | Command::Copy | Command::SelectAll) => Ok(()),
            _ => Err(Rejection::Plugin("locked".into())),
        }
    }
}

fn refusing(text: &str) -> Rig {
    let mut doc = testing::fresh();
    doc.insert(1, text).unwrap();
    let mut rig = Rig::new(doc);
    rig.editor.install(&REFUSE_EDITS, RefuseEdits).unwrap();
    rig
}

#[test]
fn a_key_whose_edit_the_store_fails_is_reported_and_a_refused_one_is_not() {
    let (mut rig, switch) = failing("hello world");
    rig.select(1, 6);
    switch.fail_mark_after(0);
    rig.key("cmd-b", &mut Board::default());
    let failures = rig.core.take_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(rig.core.take_failures().is_empty(), "reported once");

    let mut rig = refusing("hello world");
    rig.select(1, 6);
    rig.key("cmd-b", &mut Board::default());
    assert!(rig.core.take_failures().is_empty(), "a refusal is quiet");
}

#[test]
fn typed_text_the_store_fails_is_taken_and_reported() {
    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    assert!(rig.bound().insert_from_input(None, "!"));
    assert_eq!(rig.core.take_failures().len(), 1);
    assert_eq!(rig.text(), "hello world");

    let mut rig = refusing("hello world");
    rig.select(12, 12);
    assert!(rig.bound().insert_from_input(None, "!"));
    assert!(rig.core.take_failures().is_empty());
}

#[test]
fn every_input_path_reports_a_store_failure() {
    let mut reported = Vec::new();

    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    rig.bound().replace_and_mark(None, "か", None);
    reported.push(("marked text", rig.core.take_failures().len()));

    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    rig.bound().paste(PastePayload::text("pasted"), &SHAPER);
    reported.push(("a pushed paste", rig.core.take_failures().len()));

    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    let mut board = Board {
        text: Some("pasted".into()),
    };
    rig.key("cmd-v", &mut board);
    reported.push(("the paste key", rig.core.take_failures().len()));

    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    rig.bound().a11y_request(
        &[],
        proseframe::adapter::front_end::a11y::A11yRequest::ReplaceSelection("spoken"),
    );
    reported.push(("assistive replacement", rig.core.take_failures().len()));

    let (mut rig, switch) = failing("hello world");
    rig.select(12, 12);
    switch.fail_insert_after(0);
    rig.bound().a11y_request(
        &[],
        proseframe::adapter::front_end::a11y::A11yRequest::SetValue("spoken"),
    );
    reported.push(("assistive value", rig.core.take_failures().len()));

    assert!(
        reported.iter().all(|(_, n)| *n == 1),
        "failures reported per path: {reported:?}"
    );
}

#[test]
fn failures_are_kept_until_taken_up_to_a_bound() {
    let (mut rig, switch) = failing("hello world");
    for _ in 0..Controller::KEPT_FAILURES + 5 {
        rig.select(12, 12);
        switch.fail_insert_after(0);
        rig.bound().insert_from_input(None, "!");
    }
    assert_eq!(rig.core.take_failures().len(), Controller::KEPT_FAILURES);
}
