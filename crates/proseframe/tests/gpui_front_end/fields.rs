use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px,
};
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::{
    AttrKind, AttrRef, AttrSpec, AttrValue, Block, BlockSpec, ContainerId, Document, Schema,
    builtin, testing,
};
use proseframe::view::clock::ManualClock;

use crate::focus::focus;
use crate::front_end_kit::FieldLink;
use crate::mounted::{self, Handle, typography};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("card")
                .instanced()
                .attr(AttrSpec::new("label", AttrKind::Text).single_line()),
        )
        .unwrap();
    schema
}

fn document() -> (Document, AttrRef) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "one").unwrap();
    doc.split_block(4, Block::new(builtin::PARAGRAPH)).unwrap();
    doc.insert(5, "two").unwrap();
    let card = ContainerId::new("card");
    let mut attrs = BTreeMap::new();
    attrs.insert("label".to_owned(), AttrValue::from("caption"));
    doc.wrap_in_container(1..2, 0, &card, &attrs).unwrap();
    let doc = testing::without_history(&mut doc);
    (doc, AttrRef::container(&card, "label"))
}

struct Root {
    outer: Entity<EditorView>,
    inner: Entity<EditorView>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w(px(400.0)).h(px(200.0)).child(self.outer.clone()))
            .child(div().w(px(400.0)).h(px(60.0)).child(self.inner.clone()))
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    outer_doc: Handle,
    outer: Entity<EditorView>,
    inner: Entity<EditorView>,
    attr: AttrRef,
    events: Rc<RefCell<Vec<&'static str>>>,
}

fn open(cx: &mut TestAppContext) -> Rig<'_> {
    let (document, attr) = document();
    let events: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let log = events.clone();
    let bound = attr.clone();
    let mut config = SurfaceConfig::rich_text();
    config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    let outer_doc = mounted::handle(document, config, &ManualClock::new(0));
    let inner_doc = mounted::handle(
        Document::in_memory(),
        SurfaceConfig::rich_text().formatting(false),
        &ManualClock::new(0),
    );
    let link = Rc::new(FieldLink::new(&outer_doc, &inner_doc, bound));
    let (outer_mount, inner_mount) = (outer_doc.clone(), inner_doc);
    let (root, cx) = cx.add_window_view(move |_, cx| {
        let outer = cx.new(|cx| mounted::view(&outer_mount, typography(), cx));
        let inner = cx.new(|cx| mounted::view(&inner_mount, typography(), cx));
        let inward = link.clone();
        cx.subscribe(&inner, move |_, _, event: &EditorEvent, _| match event {
            EditorEvent::Changed => link.sync(&[]),
            EditorEvent::ForwardUndo => {
                log.borrow_mut().push("undo");
                link.sync(&[Command::Undo]);
            }
            EditorEvent::ForwardRedo => {
                log.borrow_mut().push("redo");
                link.sync(&[Command::Redo]);
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&outer, move |_, _, event: &EditorEvent, _| {
            if matches!(event, EditorEvent::Changed) {
                inward.sync(&[]);
            }
        })
        .detach();
        Root { outer, inner }
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (outer, inner) = cx.update(|_, cx| {
        let root = root.read(cx);
        (root.outer.clone(), root.inner.clone())
    });
    Rig {
        cx,
        outer_doc,
        outer,
        inner,
        attr,
        events,
    }
}

impl Rig<'_> {
    fn focus(&mut self, view: &Entity<EditorView>) {
        let view = view.clone();
        self.cx.update(|window, cx| {
            let handle = view.focus_handle(cx);
            focus(&handle, window, cx);
        });
        self.cx.run_until_parked();
    }

    fn field(&mut self) -> String {
        mounted::model(&self.outer_doc, |d| d.text_attr(&self.attr))
    }

    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }
}

#[gpui::test]
fn a_field_announces_its_undo_and_redo_and_an_outer_undo_announces_nothing(
    cx: &mut TestAppContext,
) {
    let mut rig = open(cx);
    rig.focus(&rig.inner.clone());
    rig.cx.simulate_keystrokes("cmd-right");
    rig.cx.simulate_input("s");
    rig.frame();
    rig.cx.simulate_keystrokes(&crate::primary("z"));
    rig.cx.simulate_keystrokes(&crate::primary("shift-z"));
    rig.frame();
    assert_eq!(*rig.events.borrow(), ["undo", "redo"]);
    assert_eq!(rig.field(), "captions");

    rig.focus(&rig.outer.clone());
    rig.cx.simulate_keystrokes(&crate::primary("z"));
    rig.frame();
    assert_eq!(rig.field(), "caption");
    assert_eq!(rig.events.borrow().len(), 2, "nothing more was passed on");
}
