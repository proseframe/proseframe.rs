use crate::view::view_rig::docs::{document_of, layout_for};
use proseframe::document::Feature;
use proseframe::engine::{Boundary, Command, Editor, NodeRef, Outcome, Platform, SurfaceConfig};
use proseframe::extension::layout::{BoundaryLine, DocumentLayout};
use proseframe::model::{Block, BlockSpec, Document, Schema, builtin};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced().isolating())
        .unwrap();
    schema
}

fn p(parents: &[&str]) -> Block {
    Block::new(builtin::PARAGRAPH).with_parents(parents.iter().copied())
}

fn edges(layout: &mut DocumentLayout, index: usize) -> (f32, f32) {
    let top = layout.block_top(index);
    let geometry = layout.block_bounds(index);
    (top, top + geometry.height - 10.0)
}

fn at(layout: &mut DocumentLayout, doc: &Document, x: f32, y: f32) -> BoundaryLine {
    layout.boundary_at(doc, x, y).expect("a place")
}

#[test]
fn the_nearer_edge_of_the_block_under_the_point_is_the_boundary() {
    let doc = document_of(
        schema(),
        &[(p(&[]), "one"), (p(&[]), "two"), (p(&[]), "three")],
    );
    let mut layout = layout_for(&doc, 400.0);
    let (top0, bottom0) = edges(&mut layout, 0);
    let (top1, bottom1) = edges(&mut layout, 1);
    let (_, bottom2) = edges(&mut layout, 2);
    assert_eq!((top0, bottom0, top1, bottom1), (0.0, 20.0, 30.0, 50.0));

    let line = at(&mut layout, &doc, 5.0, 2.0);
    assert_eq!(line.boundary, Boundary::new(0, 0));
    assert_eq!(line.y, 0.0);
    let line = at(&mut layout, &doc, 5.0, 18.0);
    assert_eq!(line.boundary, Boundary::new(1, 0));
    assert_eq!(line.y, 25.0);
    assert_eq!((line.x, line.width), (0.0, 400.0));
    assert_eq!(
        at(&mut layout, &doc, 5.0, 25.0).boundary,
        Boundary::new(1, 0)
    );
    assert_eq!(
        at(&mut layout, &doc, 5.0, 33.0).boundary,
        Boundary::new(1, 0)
    );
    assert_eq!(
        at(&mut layout, &doc, 5.0, -50.0).boundary,
        Boundary::new(0, 0)
    );
    let line = at(&mut layout, &doc, 5.0, 900.0);
    assert_eq!(line.boundary, Boundary::new(3, 0));
    assert_eq!(line.y, bottom2);
    assert!(layout.boundary_at(&doc, f32::NAN, 5.0).is_none());
}

#[test]
fn x_chooses_between_the_end_of_a_quote_and_the_place_after_it() {
    let q = builtin::BLOCKQUOTE;
    let doc = document_of(schema(), &[(p(&[q]), "quoted"), (p(&[]), "after")]);
    let mut layout = layout_for(&doc, 400.0);
    let line = at(&mut layout, &doc, 5.0, 18.0);
    assert_eq!(line.boundary, Boundary::new(1, 0));
    assert_eq!(line.x, 0.0);
    let line = at(&mut layout, &doc, 25.0, 18.0);
    assert_eq!(line.boundary, Boundary::new(1, 1));
    assert_eq!((line.x, line.width), (20.0, 380.0));
}

#[test]
fn a_container_that_draws_no_inset_offers_the_place_outside_it() {
    let doc = document_of(schema(), &[(p(&["aside:a"]), "inside"), (p(&[]), "after")]);
    let mut layout = layout_for(&doc, 400.0);
    for x in [0.0, 5.0, 200.0] {
        assert_eq!(at(&mut layout, &doc, x, 18.0).boundary, Boundary::new(1, 0));
    }
}

#[test]
fn a_list_item_offers_the_place_past_its_marker_and_a_table_only_its_edges() {
    let item = Block::new(builtin::BULLET_ITEM);
    let doc = document_of(schema(), &[(item.clone(), "one"), (item, "two")]);
    let mut layout = layout_for(&doc, 400.0);
    let line = at(&mut layout, &doc, 50.0, 18.0);
    assert_eq!(line.boundary, Boundary::new(1, 2));
    assert_eq!(line.x, 30.0);

    let mut doc = document_of(schema(), &[(p(&[]), "before")]);
    let end = doc.len();
    doc.insert_table(end, 2, 2).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 400.0);
    let count = doc.block_count();
    let table_top = layout.block_top(1);
    let line = at(&mut layout, &doc, 50.0, table_top + 1.0);
    assert_eq!(line.boundary, Boundary::new(1, 0));
    let total = layout.total_height();
    let line = at(&mut layout, &doc, 50.0, total - 1.0);
    assert_eq!(line.boundary, Boundary::new(count, 0));
}

#[test]
fn the_place_found_is_one_a_move_takes() {
    let doc = document_of(
        schema(),
        &[
            (p(&[]), "pp"),
            (p(&["aside:a"]), "aa"),
            (p(&[builtin::BLOCKQUOTE]), "qq"),
        ],
    );
    let mut layout = layout_for(&doc, 400.0);
    let line = at(&mut layout, &doc, 30.0, 1000.0);
    assert_eq!(line.boundary, Boundary::new(3, 1));
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    let mut ed = Editor::with_document(doc, config);
    let node = NodeRef {
        pos: ed.document().block(1).unwrap().range.start,
        level: Some(0),
    };
    let outcome = ed
        .execute(Command::MoveNode {
            node,
            to: line.boundary,
        })
        .unwrap();
    assert!(matches!(outcome, Outcome::Applied(_)), "{outcome:?}");
    let chains: Vec<Vec<String>> = (0..3)
        .map(|i| ed.document().block(i).unwrap().block.parents)
        .collect();
    assert_eq!(
        chains[2],
        vec![builtin::BLOCKQUOTE.to_owned(), "aside:a".to_owned()]
    );
}

struct Probe(std::rc::Rc<std::cell::RefCell<Option<BoundaryLine>>>);

impl proseframe::extension::Extension for Probe {
    fn key_down(
        &mut self,
        _key: &proseframe::engine::Keystroke,
        host: &mut proseframe::extension::Host<'_>,
    ) -> proseframe::extension::Handled {
        *self.0.borrow_mut() = host.boundary_at(5.0, 10_000.0);
        proseframe::extension::Handled::Consumed
    }
}

#[test]
fn an_extension_asks_its_host_for_the_place_under_a_point() {
    let doc = document_of(schema(), &[(p(&[]), "one"), (p(&[]), "two")]);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut host = proseframe::view::test_host::TestHost::new(doc);
    let probed = seen.clone();
    host.add_feature(Feature::new("probe").extension(move || Probe(probed.clone())))
        .unwrap();
    host.prepare();
    host.key("cmd-9");
    let line = seen.borrow().expect("the host answered");
    assert_eq!(line.boundary, Boundary::new(2, 0));
}
