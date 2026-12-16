#![allow(dead_code, reason = "each suite uses its own part of the fixture")]

use crate::support::no_attrs;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::engine::drawn::{
    DrawnEdit, DrawnKind, DrawnRun, DrawnText, Materialized, Materializing, TextEnd,
};
use proseframe::engine::{ClipboardPayload, Command, Selection};
use proseframe::extension::MeasureText;
use proseframe::extension::inline::{InlineNodeInfo, InlineNodeView};
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Contents, DeleteFromOutside, Document, InlineFragment,
    InlineSpec, InnerEdge, OnSplit, Range, Schema, TokenBoundary, TokenRole, TokenSide, WhenEmpty,
    testing,
};
use proseframe::view::test_host::TestHost;

pub(crate) const GROUP: &str = "ref-group";
pub(crate) const ENTRY: &str = "ref-entry";
pub(crate) const SLOT: &str = "ref-slot";
pub(crate) const DRAWN: &str = "Desmond 2016";
pub(crate) const P: usize = 13;
pub(crate) const LEN: usize = 12;
pub(crate) const EDITED: &str = "edited";

pub(crate) fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container(SLOT)
                .attr(AttrSpec::new(EDITED, AttrKind::Bool).with_default(false))
                .content("text*")
                .unwrap()
                .boundaries(TokenBoundary::Distinct, TokenBoundary::Distinct)
                .caret_where_text_allowed(true)
                .selectable(false)
                .delete_from_outside(DeleteFromOutside::StepIn)
                .delete_at_inner_edge(InnerEdge::Nothing)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container(ENTRY)
                .content(&format!("{SLOT} text*"))
                .unwrap()
                .boundaries(
                    TokenBoundary::Merge {
                        prefer: TokenSide::Outside,
                    },
                    TokenBoundary::Distinct,
                )
                .caret_where_text_allowed(true)
                .when_empty(WhenEmpty::Remove)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container(GROUP)
                .content(&format!("(text* {ENTRY})+"))
                .unwrap()
                .boundaries(TokenBoundary::Distinct, TokenBoundary::Distinct)
                .caret_where_text_allowed(true)
                .selectable(true)
                .selection_covers_whole(false)
                .rules_inside(false)
                .marks("")
                .when_empty(WhenEmpty::Remove)
                .delete_from_outside(DeleteFromOutside::SelectNode)
                .delete_at_inner_edge(InnerEdge::SelectNode)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Drawn,
    Store,
    StoreMarked,
    Refuse,
}

#[derive(Clone, Debug)]
pub(crate) struct EmptySlots {
    pub(crate) text: Rc<RefCell<String>>,
    pub(crate) color: Rc<Cell<Option<u32>>>,
    pub(crate) kind: Rc<Cell<DrawnKind>>,
    pub(crate) calls: Rc<Cell<usize>>,
    pub(crate) answer: Rc<Cell<Answer>>,
    pub(crate) asked: Rc<RefCell<Vec<(DrawnRun, DrawnEdit)>>>,
}

impl EmptySlots {
    pub(crate) fn new() -> EmptySlots {
        EmptySlots {
            text: Rc::new(RefCell::new(DRAWN.to_owned())),
            color: Rc::new(Cell::new(None)),
            kind: Rc::new(Cell::new(DrawnKind::Chrome)),
            calls: Rc::new(Cell::new(0)),
            answer: Rc::new(Cell::new(Answer::Drawn)),
            asked: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub(crate) fn answering(answer: Answer) -> EmptySlots {
        let slots = EmptySlots::new();
        slots.answer.set(answer);
        slots
    }

    pub(crate) fn text() -> EmptySlots {
        let slots = EmptySlots::new();
        slots.kind.set(DrawnKind::Text);
        slots
    }

    pub(crate) fn rc(&self) -> Rc<dyn DrawnText> {
        Rc::new(self.clone())
    }
}

impl DrawnText for EmptySlots {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        self.calls.set(self.calls.get() + 1);
        let text = self.text.borrow().clone();
        doc.inline_nodes()
            .into_iter()
            .filter(|node| node.family() == SLOT && node.close == node.open + 1)
            .filter(|node| doc.inline_attrs(&node.id).get(EDITED) != Some(&AttrValue::Bool(true)))
            .map(|node| {
                let run = DrawnRun::new(node.open + 1, text.clone()).with_kind(self.kind.get());
                match self.color.get() {
                    Some(color) => run.with_color(color),
                    None => run,
                }
            })
            .collect()
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> proseframe::model::Result<Materialized> {
        self.asked.borrow_mut().push((run.clone(), *edit));
        match self.answer.get() {
            Answer::Drawn => Ok(Materialized::Drawn),
            Answer::Refuse => Ok(Materialized::Refused),
            Answer::Store => doc.store(run),
            Answer::StoreMarked => {
                let slot = doc
                    .inline_at(run.pos)
                    .into_iter()
                    .find(|node| node.family() == SLOT)
                    .expect("the run is drawn in a slot");
                let stored = doc.store(run)?;
                doc.set_inline_attrs(
                    &slot.id,
                    &BTreeMap::from([(EDITED.to_owned(), AttrValue::Bool(true))]),
                )?;
                Ok(stored)
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Brackets(pub(crate) f32);

impl InlineNodeView for Brackets {
    fn token_width(&self, _: &InlineNodeInfo<'_>, _: TokenRole, _: &dyn MeasureText) -> f32 {
        self.0
    }
}

pub(crate) fn host_drawing(
    doc: Document,
    column: f32,
    drawing: Option<Rc<dyn DrawnText>>,
) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    if let Some(drawing) = drawing {
        host.editor.set_drawn_text("slots", drawing);
    }
    host.prepare();
    host
}

pub(crate) fn host_over(doc: Document, column: f32, slots: &EmptySlots) -> TestHost {
    host_drawing(doc, column, Some(slots.rc()))
}

pub(crate) fn ends(host: &TestHost) -> (TextEnd, TextEnd) {
    host.editor.selection_ends()
}

pub(crate) fn caret_at(host: &mut TestHost, end: TextEnd) {
    host.editor.set_selection(Selection::caret_at(end)).unwrap();
    host.prepare();
}

pub(crate) fn copy(host: &mut TestHost) -> ClipboardPayload {
    let outcome = host.editor.execute(Command::Copy).unwrap();
    outcome.clipboard().cloned().expect("a copy")
}

pub(crate) fn painted_caret_x(host: &mut TestHost) -> Option<f32> {
    let caret = host.prepare().decorations.caret?;
    Some(caret.x + caret.width / 2.0)
}

pub(crate) fn slot_text(doc: &Document, p: usize) -> String {
    let slot = doc
        .inline_at(p)
        .into_iter()
        .find(|node| node.family() == SLOT)
        .expect("a slot there");
    doc.text_range(Range::new(slot.open + 1, slot.close))
}

pub(crate) fn head(host: &TestHost) -> TextEnd {
    host.editor.selection_ends().1
}

pub(crate) fn document_with(before: &str, slot: &str, after: &str) -> Document {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, &format!("{before}{after}")).unwrap();
    let inner = if slot.is_empty() {
        InlineFragment::new()
    } else {
        InlineFragment::new().text(slot)
    };
    let label = InlineFragment::new().inline(SLOT, no_attrs(), inner);
    let member = InlineFragment::new().inline(ENTRY, no_attrs(), label);
    let at = 1 + before.chars().count();
    d.insert_inline_with(at, GROUP, &no_attrs(), &member)
        .unwrap();
    testing::without_history(&mut d)
}

pub(crate) fn two_groups() -> Document {
    let mut d = document();
    let label = InlineFragment::new().inline(SLOT, no_attrs(), InlineFragment::new());
    let member = InlineFragment::new().inline(ENTRY, no_attrs(), label);
    d.insert(16, " and ").unwrap();
    d.insert_inline_with(21, GROUP, &no_attrs(), &member)
        .unwrap();
    let d = testing::without_history(&mut d);
    assert_eq!(d.len(), 28);
    d
}

pub(crate) const P2: usize = 24;

pub(crate) fn document() -> Document {
    let doc = document_with("As shown ", "", ".");
    assert_eq!(doc.len(), 17);
    doc
}
