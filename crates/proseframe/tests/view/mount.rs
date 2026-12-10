use proseframe::Document;
use proseframe::adapter::front_end::{FrontEnd, Mount};
use proseframe::document::testing::Chosen;
use proseframe::engine::{Command, Keystroke, Selection};
use proseframe::extension::frame::Prepared;
use proseframe::extension::layout::DocumentLayout;
use proseframe::view::MonoShaper;
use proseframe::view::typography::Typography;

use crate::document::{handle, texts};
use crate::view::view_rig::Board;

const SHAPER: MonoShaper = MonoShaper { advance: 10.0 };
const SIZE: (f32, f32) = (600.0, 400.0);

struct View {
    mount: Mount,
    layout: DocumentLayout,
    core: FrontEnd,
}

impl View {
    fn of(doc: &Document<Chosen>) -> View {
        let mount = Mount::new(doc);
        let (layout, core) = mount.open(Typography::with_family("Mono", None)).unwrap();
        View {
            mount,
            layout,
            core,
        }
    }

    fn frame(&mut self) -> Prepared {
        self.mount
            .bind(&mut self.core, &mut self.layout, |bound| {
                bound.prepare(&SHAPER, SIZE)
            })
            .unwrap()
    }

    fn key(&mut self, key: &str) {
        let key = Keystroke::parse(key).unwrap();
        self.mount
            .bind(&mut self.core, &mut self.layout, |bound| {
                bound.key_down(&key, &SHAPER, &mut Board::default())
            })
            .unwrap();
    }

    fn mark(&mut self, text: &str) {
        self.mount
            .bind(&mut self.core, &mut self.layout, |bound| {
                bound.replace_and_mark(None, text, None)
            })
            .unwrap();
    }

    fn type_text(&mut self, text: &str) {
        self.mount
            .bind(&mut self.core, &mut self.layout, |bound| {
                bound.insert_from_input(None, text)
            })
            .unwrap();
    }
}

fn at_start(paragraphs: &[&str]) -> Document<Chosen> {
    let (doc, _) = handle(paragraphs);
    doc.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    doc
}

fn composing(doc: &Document<Chosen>) -> bool {
    doc.read(|r| r.is_composing()).unwrap()
}

#[test]
fn views_of_one_document_share_its_selection() {
    let doc = at_start(&["hello world"]);
    let (mut left, mut right) = (View::of(&doc), View::of(&doc));
    left.frame();
    right.frame();

    left.key("shift-right");
    left.key("shift-right");
    left.key("shift-right");

    assert_eq!(doc.read(|r| r.selection()).unwrap(), Selection::new(1, 4));
    let drawn = left.frame().decorations.selection;
    assert!(!drawn.is_empty());
    assert_eq!(right.frame().decorations.selection, drawn);
}

#[test]
fn a_view_that_does_not_take_input_leaves_another_views_composition_open() {
    let doc = at_start(&["one"]);
    let (mut left, mut right) = (View::of(&doc), View::of(&doc));
    right
        .mount
        .bind(&mut right.core, &mut right.layout, |bound| {
            bound.set_input_owner(proseframe::extension::InputOwner::Extensions)
        })
        .unwrap();

    left.mark("ka");
    right.frame();

    assert!(composing(&doc));
}

#[test]
fn typing_in_another_window_keeps_the_text_composed_in_the_first() {
    let doc = at_start(&["one"]);
    let (mut left, mut right) = (View::of(&doc), View::of(&doc));

    left.mark("ka");
    right.type_text("x");

    assert!(!composing(&doc));
    assert_eq!(texts(&doc), ["kaxone"]);
}
