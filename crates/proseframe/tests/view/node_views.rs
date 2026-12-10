use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::{layout_for, nested};
use crate::view::view_rig::rects_in;
use crate::view::view_rig::typography;
use std::cell::RefCell;
use std::rc::Rc;

use proseframe::adapter::front_end::paint::Step;
use proseframe::document::Feature;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::{Editor, Platform, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::node::{Insets, NodeInfo, NodeRef, NodeView, QuoteView};
use proseframe::extension::{Canvas, Extension, Layer, MeasureText, Painter, Slot};
use proseframe::model::{
    Block, BlockSpec, BlockType, Contents, Document, Range, Schema, builtin, testing,
};
use proseframe::view::Rect;
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside"))
        .unwrap()
        .add_block(BlockSpec::container("callout"))
        .unwrap()
        .add_block(BlockSpec::text("caption"))
        .unwrap();
    schema
}

fn doc(blocks: &[(&[&str], &str)]) -> Document {
    nested(
        schema(),
        blocks
            .iter()
            .map(|(chain, text)| ("paragraph", *chain, *text)),
    )
}

#[derive(Default)]
struct Card {
    insets: Insets,
    log: Rc<RefCell<Vec<String>>>,
}

impl Card {
    fn new(left: f32, right: f32, top: f32, bottom: f32) -> Card {
        Card {
            insets: Insets::new(left, right, top, bottom),
            log: Rc::default(),
        }
    }
}

impl NodeView for Card {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        self.insets
    }

    fn paint(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        self.log
            .borrow_mut()
            .push(format!("paint {} {:?}", node.type_name, frame));
        painter.fill_rect(frame, 0.0, Color::rgb(0x00ff00));
    }

    fn paint_over(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        self.log
            .borrow_mut()
            .push(format!("over {} {:?}", node.type_name, frame));
        painter.fill_rect(frame, 0.0, Color::rgb(0x0000ff));
    }
}

fn placed(layout: &mut DocumentLayout, doc: &Document, index: usize) -> (f32, f32, f32) {
    let block = layout.ensure_block(doc, index, &SHAPER);
    (
        layout.block_top(index),
        layout.block_left(index) + block.text_x,
        block.text_width,
    )
}

fn visible_bottom(layout: &mut DocumentLayout, doc: &Document, index: usize) -> f32 {
    let block = layout.ensure_block(doc, index, &SHAPER);
    layout.block_top(index) + block.height - block.style.gap_after
}

#[test]
fn a_containers_insets_move_its_text_narrow_its_wrap_and_push_what_follows_down() {
    let doc = doc(&[
        (&[], "before"),
        (&["aside"], "one"),
        (&["aside"], "two"),
        (&[], "after"),
    ]);
    let mut plain = layout_for(&doc, 300.0);
    plain.layout_all(&doc, &SHAPER);
    let mut framed = layout_for(&doc, 300.0);
    framed.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    framed.layout_all(&doc, &SHAPER);

    for index in [1, 2] {
        let (top, x, wrap) = placed(&mut plain, &doc, index);
        let (framed_top, framed_x, framed_wrap) = placed(&mut framed, &doc, index);
        assert_eq!(framed_x, x + 24.0, "block {index}'s text moves right");
        assert_eq!(framed_wrap, wrap - 32.0, "block {index} wraps narrower");
        assert_eq!(framed_top, top + 12.0, "the top inset is above it");
    }
    assert_eq!(placed(&mut framed, &doc, 0), placed(&mut plain, &doc, 0));
    assert_eq!(
        framed.block_top(3),
        plain.block_top(3) + 42.0,
        "the block after the node moves down by its top and bottom insets"
    );
    assert_eq!(framed.total_height(), plain.total_height() + 42.0);

    let frame = framed
        .node_frame(&NodeRef::container(doc.block(1).unwrap().range.start, 0))
        .expect("the aside has a frame");
    let extent = visible_bottom(&mut plain, &doc, 2) - plain.block_top(1);
    assert_eq!(frame.x, 0.0);
    assert_eq!(frame.width, 300.0);
    assert_eq!(frame.y, plain.block_top(1));
    assert_eq!(frame.height, extent + 42.0, "the node grows by 42");
    assert_eq!(
        framed.block_top(3) - frame.bottom(),
        plain.block_top(3) - visible_bottom(&mut plain, &doc, 2)
    );
}

#[test]
fn the_narrower_wrap_width_wraps_the_nodes_text_into_more_rows() {
    let doc = doc(&[(&["aside"], "abcdefghij abcdefghij abcdef")]);
    let mut plain = layout_for(&doc, 300.0);
    assert_eq!(plain.ensure_block(&doc, 0, &SHAPER).rows(), 1);
    let mut framed = layout_for(&doc, 300.0);
    framed.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 0.0, 0.0)));
    assert_eq!(framed.ensure_block(&doc, 0, &SHAPER).rows(), 2);
}

#[test]
fn a_point_in_the_left_inset_hits_the_nearest_position_as_a_margin_does() {
    let doc = doc(&[(&[], "before"), (&["aside"], "one"), (&[], "after")]);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    layout.layout_all(&doc, &SHAPER);
    let text_start = doc.block(1).unwrap().range.start + 1;
    let row_y = layout.block_top(1) + 10.0;
    assert_eq!(layout.hit_test(&doc, 5.0, row_y, &SHAPER).0, text_start);
    assert_eq!(
        layout.hit_test(&doc, 296.0, row_y, &SHAPER).0,
        text_start + 3
    );
    let in_top_inset = layout.block_top(1) - 6.0;
    assert_eq!(
        layout.hit_test(&doc, 34.0, in_top_inset, &SHAPER).0,
        text_start + 1
    );
    let in_bottom_inset = visible_bottom(&mut layout, &doc, 1) + 20.0;
    assert_eq!(
        layout.hit_test(&doc, 34.0, in_bottom_inset, &SHAPER).0,
        text_start + 1
    );
}

#[test]
fn the_caret_and_the_selection_sit_on_the_moved_text() {
    let doc = doc(&[(&[], "before"), (&["aside"], "one two"), (&[], "after")]);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    layout.layout_all(&doc, &SHAPER);
    let start = doc.block(1).unwrap().range.start + 1;
    let top = layout.block_top(1);
    assert_eq!(
        layout.bounds_for_position(&doc, start, &SHAPER),
        Rect::new(24.0, top, 0.0, 20.0)
    );
    assert_eq!(
        layout.bounds_for_position(&doc, start + 4, &SHAPER),
        Rect::new(64.0, top, 0.0, 20.0)
    );
    let rects = layout.rects_for_range(&doc, Range::new(start, start + 3), &SHAPER);
    assert_eq!(rects, vec![Rect::new(24.0, top, 30.0, 20.0)]);
}

#[test]
fn nested_containers_add_their_insets() {
    let doc = doc(&[
        (&[], "before"),
        (&["aside", "callout"], "inner"),
        (&[], "after"),
    ]);
    let mut plain = layout_for(&doc, 300.0);
    plain.layout_all(&doc, &SHAPER);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    layout.set_node_view("callout", Rc::new(Card::new(10.0, 6.0, 4.0, 5.0)));
    layout.layout_all(&doc, &SHAPER);
    let (top, x, wrap) = placed(&mut layout, &doc, 1);
    let (plain_top, _, plain_wrap) = placed(&mut plain, &doc, 1);
    assert_eq!(x, 34.0);
    assert_eq!(wrap, plain_wrap - 48.0);
    assert_eq!(top, plain_top + 16.0, "both top insets are above it");
    assert_eq!(layout.block_top(2), plain.block_top(2) + 51.0);

    let pos = doc.block(1).unwrap().range.start;
    let outer = layout.node_frame(&NodeRef::container(pos, 0)).unwrap();
    let inner = layout.node_frame(&NodeRef::container(pos, 1)).unwrap();
    assert_eq!((outer.x, outer.width), (0.0, 300.0));
    assert_eq!((inner.x, inner.width), (24.0, 300.0 - 32.0));
    assert_eq!(inner.y, outer.y + 12.0);
    assert_eq!(inner.bottom() + 30.0, outer.bottom());
    let text_bottom = visible_bottom(&mut layout, &doc, 1);
    assert_eq!(inner.bottom(), text_bottom + 5.0);
}

#[test]
fn a_view_registered_for_a_block_type_keeps_room_around_that_block() {
    let doc = nested(
        schema(),
        [
            ("paragraph", &[][..], "before"),
            ("caption", &[][..], "caption text"),
            ("paragraph", &[][..], "after"),
        ],
    );
    let mut plain = layout_for(&doc, 300.0);
    plain.layout_all(&doc, &SHAPER);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("caption", Rc::new(Card::new(16.0, 4.0, 6.0, 8.0)));
    layout.layout_all(&doc, &SHAPER);
    let (top, x, wrap) = placed(&mut layout, &doc, 1);
    let (plain_top, plain_x, plain_wrap) = placed(&mut plain, &doc, 1);
    assert_eq!(
        (top, x, wrap),
        (plain_top + 6.0, plain_x + 16.0, plain_wrap - 20.0)
    );
    assert_eq!(layout.block_top(2), plain.block_top(2) + 14.0);
    let frame = layout
        .node_frame(&NodeRef::block(doc.block(1).unwrap().range.start))
        .unwrap();
    assert_eq!(frame.y, plain_top);
    assert_eq!(
        frame.height,
        visible_bottom(&mut plain, &doc, 1) - plain_top + 14.0
    );
}

#[test]
fn insets_are_taken_as_the_layout_honors_them() {
    let sanitized = Insets::new(-4.0, f32::NAN, 1.0e9, 3.0).sanitized();
    assert_eq!(sanitized, Insets::new(0.0, 0.0, 100_000.0, 3.0));
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

#[test]
fn a_node_whose_blocks_are_all_hidden_has_no_frame_and_keeps_no_room() {
    let doc = doc(&[(&[], "before"), (&["aside"], "one"), (&[], "after")]);
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    let mut editor = Editor::with_document(doc, config);
    let mut plain = layout_for(editor.document(), 300.0);
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(300.0);
    layout.set_hiding(Some(editor.hiding().clone()));
    layout.set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let pos = editor.document().block(1).unwrap().range.start;
    assert!(layout.node_frame(&NodeRef::container(pos, 0)).is_some());

    let block = editor.document().block(1).unwrap().range;
    editor.set_hidden_text(
        "fold",
        Rc::new(Fixed(vec![HiddenRange::folded(Range::new(
            block.start,
            block.end,
        ))])),
    );
    assert_eq!(editor.hidden().hidden_blocks(), &[1]);
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.node_frame(&NodeRef::container(pos, 0)), None);
    plain.layout_all(editor.document(), &SHAPER);
    let removed = plain.block_top(2) - plain.block_top(1);
    assert_eq!(
        layout.block_top(2),
        plain.block_top(2) - removed,
        "the hidden node keeps no room for its insets"
    );
}

#[test]
fn the_quotation_keeps_its_inset_and_bar_through_its_node_view() {
    let doc = doc(&[
        (&[builtin::BLOCKQUOTE], "quoted"),
        (&[builtin::BLOCKQUOTE, builtin::BLOCKQUOTE], "nested"),
    ]);
    let mut layout = layout_for(&doc, 300.0);
    assert!(layout.node_view(builtin::BLOCKQUOTE).is_some());
    let quoted = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(quoted.text_x, 20.0);
    assert!(quoted.style.quote, "the bar is drawn");
    let nested = layout.ensure_block(&doc, 1, &SHAPER);
    assert_eq!(nested.text_x, 40.0, "nested quotes add their insets");
    let frame = layout
        .node_frame(&NodeRef::container(doc.block(0).unwrap().range.start, 0))
        .unwrap();
    assert_eq!(frame.y, 0.0);
    assert_eq!(frame.width, 300.0);
}

#[test]
fn a_quoted_list_item_keeps_its_marker_indent_and_gains_the_inset() {
    let mut doc = doc(&[(&[], "item")]);
    doc.set_block_type(0, BlockType::bullet(0)).unwrap();
    let item = doc.block(0).unwrap().block;
    doc.set_block_type(0, item.within(builtin::BLOCKQUOTE))
        .unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    let laid_out = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(laid_out.text_x, 30.0 + 20.0);
    assert!(laid_out.style.quote);
}

#[test]
fn a_quoted_blocks_estimate_takes_the_inset_before_anything_is_shaped() {
    let text = "x".repeat(76);
    let quoted = doc(&[(&[builtin::BLOCKQUOTE], &text)]);
    let layout = &mut layout_for(&quoted, 200.0);
    assert_eq!(layout.total_height(), 3.0 * 20.0 + 10.0);
    let plain = doc(&[(&[], &text)]);
    assert_eq!(layout_for(&plain, 200.0).total_height(), 2.0 * 20.0 + 10.0);
}

#[test]
fn removing_the_quotations_view_takes_its_inset_and_bar_away() {
    let doc = doc(&[(&[builtin::BLOCKQUOTE], "quoted")]);
    let mut layout = layout_for(&doc, 300.0);
    assert!(layout.remove_node_view(builtin::BLOCKQUOTE).is_some());
    let laid_out = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(laid_out.text_x, 0.0);
    assert!(!laid_out.style.quote);
}

#[test]
fn the_quotations_view_registered_for_another_container_gives_it_the_bar() {
    let doc = doc(&[(&["aside"], "aside text")]);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("aside", Rc::new(QuoteView));
    let laid_out = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(laid_out.text_x, 20.0);
    assert!(laid_out.style.quote);
}

#[test]
fn a_view_registered_for_blockquote_replaces_the_inset_and_the_bar() {
    let doc = doc(&[(&[builtin::BLOCKQUOTE], "quoted")]);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view(builtin::BLOCKQUOTE, Rc::new(Card::new(7.0, 0.0, 0.0, 0.0)));
    let laid_out = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(laid_out.text_x, 7.0);
    assert!(!laid_out.style.quote);
}

const UNDER: Color = Color::rgb(0x00ff00);
const OVER: Color = Color::rgb(0x0000ff);
const BELOW_SELECTION: Color = Color::rgb(0xffff00);
const ABOVE_TEXT: Color = Color::rgb(0xff0000);

struct Planes;

impl Extension for Planes {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowSelection.into(), Layer::AboveText.into()]
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        let color = match slot.layer {
            Layer::BelowSelection => BELOW_SELECTION,
            _ => ABOVE_TEXT,
        };
        canvas.fill_rect(Rect::new(0.0, 0.0, 1.0, 1.0), 0.0, color);
    }
}

fn position(drawn: &[Drawn], what: &str, f: impl Fn(&Drawn) -> bool) -> usize {
    drawn
        .iter()
        .position(f)
        .unwrap_or_else(|| panic!("{what} was not drawn: {drawn:#?}"))
}

#[test]
fn a_nodes_paint_is_under_its_text_and_the_selection_and_paint_over_is_over_the_text() {
    let doc = doc(&[(&[], "before"), (&["aside"], "inside"), (&[], "after")]);
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    host.add_feature(Feature::new("probe").extension(move || Planes))
        .unwrap();
    let start = host.block_start(1).unwrap() + 1;
    host.select(start, start + 3);
    let selection = host.theme().selection;
    let drawn = host.draw();
    let under = position(&drawn, "paint", |d| d.fill() == Some(UNDER));
    let plane = position(&drawn, "the plane below the selection", |d| {
        d.fill() == Some(BELOW_SELECTION)
    });
    let selected = position(&drawn, "the selection", |d| d.fill() == Some(selection));
    let text = position(&drawn, "the aside's text", |d| {
        matches!(d, Drawn::Text { block: 1, .. })
    });
    let over = position(&drawn, "paint_over", |d| d.fill() == Some(OVER));
    let above = position(&drawn, "the plane above the text", |d| {
        d.fill() == Some(ABOVE_TEXT)
    });
    assert!(under < plane, "paint is under every extension layer");
    assert!(plane < selected && selected < text);
    assert!(text < over, "paint_over is over the text");
    assert!(
        over < above,
        "and under the extensions' planes over the text"
    );
    assert_eq!(drawn.iter().filter(|d| d.fill() == Some(UNDER)).count(), 1);
    assert_eq!(drawn.iter().filter(|d| d.fill() == Some(OVER)).count(), 1);
}

#[test]
fn a_view_paints_with_its_whole_frame_and_is_told_its_text_frame_and_rows() {
    let doc = doc(&[(&[], "before"), (&["aside"], "inside"), (&[], "after")]);
    let mut host = TestHost::new(doc);
    let card = Card::new(24.0, 8.0, 12.0, 30.0);
    let log = card.log.clone();
    host.layout.set_node_view("aside", Rc::new(card));
    let nodes = host.node_frames();
    assert_eq!(nodes.len(), 1);
    let node = &nodes[0];
    assert_eq!(node.type_name, "aside");
    assert_eq!(node.insets, Insets::new(24.0, 8.0, 12.0, 30.0));
    assert_eq!(node.blocks, 1..2);
    assert_eq!(node.frame.x, 0.0);
    assert_eq!(node.frame.width, 420.0, "the column's width");
    assert_eq!(
        node.text_frame,
        Rect::new(
            24.0,
            node.frame.y + 12.0,
            420.0 - 32.0,
            node.frame.height - 42.0
        )
    );
    let first = node.first_row.expect("the first row is laid out");
    assert_eq!(first.line, Rect::new(24.0, node.text_frame.y, 60.0, 20.0));
    assert_eq!(node.last_row.map(|row| row.row), Some(first.row));
    let info = node.info(host.layout.typography());
    assert_eq!(info.id(), None, "an anonymous container has no id");
    host.draw();
    assert_eq!(
        log.borrow().as_slice(),
        [
            format!("paint aside {:?}", node.frame),
            format!("over aside {:?}", node.frame)
        ]
    );
}

#[test]
fn outer_nodes_paint_before_the_nodes_inside_them() {
    let doc = doc(&[(&["aside", "callout"], "inner"), (&["aside"], "outer")]);
    let mut host = TestHost::new(doc);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    for name in ["aside", "callout"] {
        let mut card = Card::new(4.0, 4.0, 4.0, 4.0);
        card.log = log.clone();
        host.layout.set_node_view(name, Rc::new(card));
    }
    host.draw();
    let order: Vec<String> = log
        .borrow()
        .iter()
        .map(|line| line.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        order,
        ["paint aside", "paint callout", "over aside", "over callout"]
    );
    let nodes = host.node_frames();
    assert_eq!(nodes[0].blocks, 0..2);
    assert_eq!(nodes[1].blocks, 0..1);
    assert_eq!(nodes[1].level, 1);
}

#[test]
fn a_selected_block_atom_tells_its_view_that_it_is_selected() {
    let doc = nested(
        schema(),
        [
            ("paragraph", &[][..], "before"),
            (builtin::HORIZONTAL_RULE, &[][..], ""),
            ("paragraph", &[][..], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view(builtin::HORIZONTAL_RULE, Rc::new(Card::default()));
    assert!(!host.node_frames()[0].selected);
    let pos = host.block_start(1).unwrap() - 1;
    host.editor
        .execute(proseframe::engine::Command::SelectNode { pos, level: None })
        .unwrap();
    let nodes = host.node_frames();
    assert!(nodes[0].selected);
    assert!(nodes[0].info(host.layout.typography()).selected);
}

#[test]
fn only_the_nodes_on_screen_are_exposed() {
    let blocks: Vec<(&[&str], String)> = (0..200)
        .map(|i| {
            let chain: &[&str] = if i % 5 == 0 { &["aside"] } else { &[] };
            (chain, format!("block {i}"))
        })
        .collect();
    let doc = nested(
        schema(),
        blocks.iter().map(|(c, t)| ("paragraph", *c, t.as_str())),
    );
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view("aside", Rc::new(Card::new(8.0, 8.0, 4.0, 4.0)));
    let first = host.node_frames();
    assert_eq!(host.layout.node_count(), 40);
    assert!(!first.is_empty() && first.len() < 40);
    assert_eq!(first[0].blocks, 0..1);
    let bottom = host.layout.total_height();
    host.frame_state_mut().set_scroll_y(bottom);
    let last = host.node_frames();
    assert!(!last.is_empty() && last.len() < 40);
    assert_eq!(last.last().unwrap().blocks, 195..196);
    assert!(
        last.iter().all(|node| node.blocks.start > 100),
        "the nodes at the top are not exposed down here"
    );
}

#[test]
fn the_quotation_adds_no_node_steps_to_a_frame() {
    let doc = doc(&[(&[builtin::BLOCKQUOTE], "quoted"), (&[], "plain")]);
    let mut host = TestHost::new(doc);
    let prepared = host.prepare();
    assert_eq!(prepared.nodes.len(), 1, "the quotation is a node");
    assert!(
        !prepared
            .steps
            .iter()
            .any(|step| matches!(step, Step::Node { .. }))
    );
    assert!(prepared.decorations.nodes.is_empty());
}

#[cfg(feature = "reflow")]
struct Switch {
    on: Rc<std::cell::Cell<bool>>,
    ranges: Vec<HiddenRange>,
}

#[cfg(feature = "reflow")]
impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.clone()
        } else {
            Vec::new()
        }
    }
}

#[cfg(feature = "reflow")]
#[test]
fn a_nodes_frame_and_drawing_follow_the_motion_of_hiding_and_showing() {
    use proseframe::view::clock::ManualClock;
    let doc = doc(&[
        (&[], "a heading line"),
        (&[], "folded away"),
        (&["aside"], "inside the aside"),
        (&[], "below"),
    ]);
    let folded = {
        let blocks: Vec<_> = doc.blocks().collect();
        Range::new(blocks[0].range.end, blocks[1].range.end)
    };
    let mut host = TestHost::new(doc);
    host.size = (300.0, 2000.0);
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    let on = Rc::new(std::cell::Cell::new(false));
    host.editor.set_hidden_text(
        "switch",
        Rc::new(Switch {
            on: on.clone(),
            ranges: vec![HiddenRange::folded(folded)],
        }),
    );
    host.layout
        .set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    host.set_reflow(true);
    let before = host.node_frames()[0].frame;

    on.set(true);
    host.editor.rehide();
    let first = host.prepare();
    let after = first.nodes[0].frame;
    assert!(after.y < before.y, "the fold moves the aside up");
    let motion = first.reflow.expect("a motion runs");
    assert_eq!(motion.nodes.len(), 1);
    assert!(
        (motion.nodes[0].frame.y - before.y).abs() < 0.01,
        "the first frame draws the aside where it was"
    );

    let total = host.reflow().length().unwrap().as_millis() as u64 + 1;
    clock.advance(total / 2);
    let drawn = host.draw();
    let prepared = host.prepare();
    let between = prepared.reflow.as_ref().expect("still moving").nodes[0].clone();
    assert!(
        between.frame.y < before.y && between.frame.y > after.y,
        "{} is between {} and {}",
        between.frame.y,
        after.y,
        before.y
    );
    assert!(
        (between.frame.height - before.height).abs() < 0.01,
        "it slides whole"
    );
    assert_eq!(between.opacity, 1.0, "its text moves, so it does not fade");
    let painted = drawn
        .iter()
        .find(|d| d.fill() == Some(UNDER))
        .and_then(Drawn::rect)
        .expect("the aside's drawing");
    assert!(painted.y < before.y && painted.y > after.y);

    clock.advance(total);
    let settled = host.prepare();
    assert!(settled.reflow.is_none());
    assert_eq!(settled.nodes[0].frame, after);
}

#[cfg(feature = "reflow")]
#[test]
fn a_node_shown_again_fades_in_with_its_blocks() {
    use proseframe::view::clock::ManualClock;
    let doc = doc(&[
        (&[], "above"),
        (&["aside"], "inside the aside"),
        (&[], "below"),
    ]);
    let hidden = {
        let blocks: Vec<_> = doc.blocks().collect();
        Range::new(blocks[0].range.end, blocks[1].range.end)
    };
    let mut host = TestHost::new(doc);
    host.size = (300.0, 2000.0);
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    let on = Rc::new(std::cell::Cell::new(true));
    host.editor.set_hidden_text(
        "switch",
        Rc::new(Switch {
            on: on.clone(),
            ranges: vec![HiddenRange::folded(hidden)],
        }),
    );
    host.layout
        .set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    host.set_reflow(true);
    assert!(
        host.node_frames().is_empty(),
        "hidden, the aside has no frame"
    );

    on.set(false);
    host.editor.rehide();
    host.prepare();
    let total = host.reflow().length().unwrap().as_millis() as u64 + 1;
    let mut seen = Vec::new();
    let mut faded = None;
    for _ in 0..20 {
        clock.advance(total / 20);
        let prepared = host.prepare();
        let Some(motion) = prepared.reflow.as_ref() else {
            break;
        };
        let opacity = motion.nodes[0].opacity;
        seen.push(opacity);
        if opacity > 0.0 && opacity < 1.0 && faded.is_none() {
            let drawn = host.draw();
            faded = drawn
                .iter()
                .filter_map(Drawn::fill)
                .find(|fill| fill.r == UNDER.r && fill.g == UNDER.g && fill.b == UNDER.b);
        }
    }
    assert!(
        seen.windows(2).all(|w| w[0] <= w[1] + 1e-6),
        "it only grows: {seen:?}"
    );
    let faded = faded.unwrap_or_else(|| panic!("no frame on its way in: {seen:?}"));
    assert!(faded.a > 0.0 && faded.a < UNDER.a, "drawn at its opacity");
}

struct Padded;

impl NodeView for Padded {
    fn insets(&self, node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        let pad = match node.attrs.and_then(|attrs| attrs.get("pad")) {
            Some(proseframe::model::AttrValue::Int(pad)) => *pad as f32,
            _ => 0.0,
        };
        Insets::new(pad, 0.0, 0.0, 0.0)
    }
}

fn instanced_schema() -> Schema {
    use proseframe::model::{AttrKind, AttrSpec, ListStyle};
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("note").instanced().attr(
                AttrSpec::new(
                    "pad",
                    AttrKind::Int {
                        min: Some(0),
                        max: None,
                    },
                )
                .with_default(0_i64),
            ),
        )
        .unwrap()
        .add_block(
            BlockSpec::container("checklist")
                .list(ListStyle::Bullet)
                .instanced(),
        )
        .unwrap()
        .add_block(BlockSpec::container("aside"))
        .unwrap();
    schema
}

fn doc_in(schema: Schema, blocks: &[(&[&str], &str)]) -> Document {
    let mut doc = testing::fresh_with_schema(schema);
    for (i, (chain, text)) in blocks.iter().enumerate() {
        let block = Block::new("paragraph").with_parents(chain.iter().copied());
        if i == 0 {
            doc.set_block_type(0, block).unwrap();
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    doc
}

fn text_left(layout: &mut DocumentLayout, doc: &Document, index: usize) -> f32 {
    let block = layout.ensure_block(doc, index, &SHAPER);
    layout.block_left(index) + block.text_x
}

#[test]
fn a_change_of_an_instances_attributes_asks_its_view_again() {
    use proseframe::model::{AttrValue, ContainerId};
    let mut doc = doc_in(
        instanced_schema(),
        &[(&["note:n1"], "padded"), (&[], "after")],
    );
    let id = ContainerId::from_parts("note", "n1");
    let set = |doc: &mut Document, pad: i64| {
        let attrs = [("pad".to_owned(), AttrValue::Int(pad))]
            .into_iter()
            .collect();
        doc.set_container_attrs(&id, &attrs).unwrap();
    };
    set(&mut doc, 12);
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("note", Rc::new(Padded));
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(text_left(&mut layout, &doc, 0), 12.0);
    let node = &layout.nodes_in(0.0..1000.0)[0];
    assert_eq!(
        node.attrs.as_deref().and_then(|a| a.get("pad")),
        Some(&AttrValue::Int(12)),
        "the node carries its attributes"
    );

    set(&mut doc, 30);
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(
        text_left(&mut layout, &doc, 0),
        30.0,
        "the view was asked again with the new attributes"
    );
    assert_eq!(text_left(&mut layout, &doc, 1), 0.0);
}

struct Labelled;

impl NodeView for Labelled {
    fn insets(&self, node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        let label = node
            .attrs
            .and_then(|attrs| attrs.get("label"))
            .and_then(proseframe::model::AttrValue::as_str)
            .unwrap_or_default();
        Insets::new(label.chars().count() as f32, 0.0, 0.0, 0.0)
    }
}

#[test]
fn an_edit_of_one_instances_field_reads_only_that_instance_again() {
    use proseframe::model::{AttrKind, AttrRef, AttrSpec, AttrValue, ContainerId, Splice};
    type Attrs = std::collections::BTreeMap<String, AttrValue>;
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("card")
                .instanced()
                .attr(AttrSpec::new("label", AttrKind::Text).single_line()),
        )
        .unwrap();
    let mut doc = doc_in(schema, &[(&[], "one"), (&[], "two"), (&[], "three")]);
    let label = |text: &str| -> Attrs { [("label".to_owned(), AttrValue::from(text))].into() };
    let (first, second) = (ContainerId::new("card"), ContainerId::new("card"));
    doc.wrap_in_container(0..1, 0, &first, &label("ab"))
        .unwrap();
    doc.wrap_in_container(2..3, 0, &second, &label("abcd"))
        .unwrap();
    doc.close_history();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("card", Rc::new(Labelled));
    layout.layout_all(&doc, &SHAPER);
    let read = |layout: &mut DocumentLayout| -> Vec<Rc<Attrs>> {
        layout
            .nodes_in(0.0..1000.0)
            .iter()
            .filter_map(|node| node.attrs.clone())
            .collect()
    };
    let before = read(&mut layout);
    assert_eq!(before.len(), 2);
    assert_eq!(text_left(&mut layout, &doc, 2), 4.0);

    doc.edit_text_attr(
        &AttrRef::container(&second, "label"),
        &[Splice::insert(4, "ef")],
    )
    .unwrap();
    doc.close_history();
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let edited = read(&mut layout);
    assert!(
        Rc::ptr_eq(&before[0], &edited[0]),
        "the first card keeps the attributes it was read with"
    );
    assert_eq!(edited[1].get("label"), Some(&AttrValue::from("abcdef")));
    assert_eq!(
        text_left(&mut layout, &doc, 2),
        6.0,
        "the second card's view was asked again with its new label"
    );
    assert_eq!(text_left(&mut layout, &doc, 0), 2.0);

    let at = doc.block(1).unwrap().range.end;
    doc.split_block(at, Block::new("paragraph")).unwrap();
    doc.close_history();
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let split = read(&mut layout);
    assert!(Rc::ptr_eq(&edited[0], &split[0]));
    assert!(Rc::ptr_eq(&edited[1], &split[1]));
    assert_eq!(text_left(&mut layout, &doc, 3), 6.0);

    assert!(doc.undo().unwrap());
    assert!(doc.undo().unwrap());
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let undone = read(&mut layout);
    assert!(Rc::ptr_eq(&edited[0], &undone[0]));
    assert_eq!(undone[1].get("label"), Some(&AttrValue::from("abcd")));
    assert_eq!(text_left(&mut layout, &doc, 2), 4.0);
}

#[test]
fn a_list_named_by_an_instance_sets_the_frames_inside_it_in() {
    let doc = doc_in(
        instanced_schema(),
        &[
            (&["checklist:c1"], "item"),
            (&["checklist:c1", "aside"], "inner"),
        ],
    );
    let mut layout = layout_for(&doc, 300.0);
    layout.set_node_view("aside", Rc::new(Card::new(8.0, 0.0, 0.0, 0.0)));
    layout.layout_all(&doc, &SHAPER);
    let frame = layout
        .node_frame(&NodeRef::container(doc.block(1).unwrap().range.start, 1))
        .expect("the aside has a frame");
    let list_indent = typography().list_indent;
    assert_eq!(frame.x, list_indent, "set in by the list it is in");
    assert_eq!(text_left(&mut layout, &doc, 1), list_indent + 8.0);
}

#[test]
fn a_selected_container_tells_its_view_that_it_is_selected() {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap();
    let doc = doc_in(
        schema,
        &[
            (&[], "before"),
            (&["aside:a1"], "one"),
            (&["aside:a1"], "two"),
            (&[], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view("aside", Rc::new(Card::new(4.0, 4.0, 4.0, 4.0)));
    assert!(!host.node_frames()[0].selected);
    let pos = host.block_start(1).unwrap() - 1;
    host.editor
        .execute(proseframe::engine::Command::SelectNode {
            pos,
            level: Some(0),
        })
        .unwrap();
    let nodes = host.node_frames();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].blocks, 1..3);
    assert!(nodes[0].selected, "the node selection is the aside's");
    assert!(nodes[0].info(host.layout.typography()).selected);

    let inside = host.block_start(1).unwrap();
    host.select(inside, inside + 2);
    assert!(!host.node_frames()[0].selected);
}

fn padded_host() -> (TestHost, Rect) {
    let doc = nested(
        schema(),
        [
            ("paragraph", &[][..], "before"),
            (builtin::CODE_BLOCK, &["aside"][..], "let x;"),
            (builtin::HORIZONTAL_RULE, &["aside"][..], ""),
            ("paragraph", &["aside", builtin::BLOCKQUOTE][..], "quoted"),
            ("paragraph", &[][..], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 12.0, 30.0)));
    let node = host.node_frames()[0].clone();
    (host, node.text_frame)
}

#[test]
fn a_code_blocks_panel_inside_a_hosts_node_stands_in_its_text_frame() {
    let (mut host, text_frame) = padded_host();
    let theme = host.theme();
    let drawn = host.draw();
    let panels = rects_in(&drawn, theme.code_block_background);
    assert_eq!(panels.len(), 1);
    assert_eq!(
        panels[0].x, text_frame.x,
        "the panel starts at the text frame"
    );
    assert_eq!(
        panels[0].width, text_frame.width,
        "and ends at its right edge"
    );
    let code = host.layout.block_layout(1).unwrap().clone();
    assert_eq!(
        host.layout.block_left(1) + code.text_x,
        24.0 + code.style.indent
    );
    assert_eq!(
        code.style.indent,
        host.layout.typography().code_block_padding
    );
}

#[test]
fn a_block_atoms_box_inside_a_hosts_node_stands_in_its_text_frame() {
    let (mut host, text_frame) = padded_host();
    host.prepare();
    let place = host.layout.block_place(2);
    assert_eq!(place.x, text_frame.x);
    assert_eq!(place.width, text_frame.width);
    let rule = host.layout.block_bounds(2);
    assert_eq!((rule.x, rule.width), (text_frame.x, text_frame.width));
}

#[test]
fn a_quotation_inside_a_hosts_node_draws_its_bar_in_the_text_frame() {
    let (mut host, text_frame) = padded_host();
    let theme = host.theme();
    let drawn = host.draw();
    let bars = rects_in(&drawn, theme.quote_bar);
    assert_eq!(bars.len(), 1);
    assert_eq!(
        bars[0].x, text_frame.x,
        "beside the quoted text, in the card"
    );
    let quoted = host.layout.block_layout(3).unwrap().clone();
    assert_eq!(quoted.text_x, host.layout.typography().quote_inset);
}

#[test]
fn the_quotations_inset_stays_an_indent_so_its_code_panel_stays_under_its_bar() {
    let doc = nested(
        schema(),
        [
            (builtin::CODE_BLOCK, &[builtin::BLOCKQUOTE][..], "let x;"),
            ("paragraph", &[builtin::BLOCKQUOTE][..], "quoted"),
        ],
    );
    let mut host = TestHost::new(doc);
    let theme = host.theme();
    let drawn = host.draw();
    let panel = rects_in(&drawn, theme.code_block_background)[0];
    let bars = rects_in(&drawn, theme.quote_bar);
    assert_eq!(panel.x, 0.0, "the panel spans the quotation's inset");
    assert!(bars.iter().all(|bar| bar.x == 0.0));
    assert_eq!(host.layout.block_left(0), 0.0);
}

#[test]
fn a_hosts_node_inside_a_quotation_is_set_in_by_it_and_draws_no_bar_beside_its_blocks() {
    let doc = nested(
        schema(),
        [
            ("paragraph", &[builtin::BLOCKQUOTE][..], "quoted"),
            ("paragraph", &[builtin::BLOCKQUOTE, "aside"][..], "carded"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout
        .set_node_view("aside", Rc::new(Card::new(24.0, 8.0, 0.0, 0.0)));
    let theme = host.theme();
    let drawn = host.draw();
    let bars = rects_in(&drawn, theme.quote_bar);
    assert_eq!(bars.len(), 1, "beside the quoted paragraph only");
    let quote_inset = host.layout.typography().quote_inset;
    let nodes = host.node_frames();
    let node = nodes.iter().find(|n| n.type_name == "aside").unwrap();
    assert_eq!(
        node.frame.x, quote_inset,
        "the card is set in by the quotation"
    );
    assert_eq!(host.layout.block_left(1), quote_inset + 24.0);
    let carded = host.layout.block_layout(1).unwrap().clone();
    assert_eq!(carded.text_x, 0.0);
}

struct SelfSelecting;

const RING: Color = Color::rgb(0xff00ff);

impl NodeView for SelfSelecting {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::all(4.0)
    }

    fn paint(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        if node.selected {
            painter.fill_rect(frame, 0.0, RING);
        }
    }

    fn draws_selection(&self, node: &NodeInfo<'_>) -> bool {
        node.id() != Some("plain")
    }
}

fn self_selecting_host() -> TestHost {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap();
    let doc = doc_in(
        schema,
        &[
            (&[], "before"),
            (&["aside:a1"], "one"),
            (&["aside:a1"], "two"),
            (&["aside:plain"], "three"),
            (&[], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout.set_node_view("aside", Rc::new(SelfSelecting));
    host
}

fn select_node(host: &mut TestHost, block: usize, level: Option<usize>) {
    let pos = host.block_start(block).unwrap() - 1;
    host.editor
        .execute(proseframe::engine::Command::SelectNode { pos, level })
        .unwrap();
}

#[test]
fn a_view_that_draws_its_selection_gets_no_fill_over_its_node() {
    let mut host = self_selecting_host();
    let selection = host.theme().selection;
    select_node(&mut host, 1, Some(0));
    let nodes = host.node_frames();
    assert!(nodes[0].selected, "the view hears it");
    let drawn = host.draw();
    assert!(
        rects_in(&drawn, selection).is_empty(),
        "no selection fill: {drawn:#?}"
    );
    assert_eq!(rects_in(&drawn, RING), vec![nodes[0].frame], "its own look");
    let prepared = host.prepare();
    assert_eq!(prepared.decorations.node_selection, None);
}

#[test]
fn a_view_may_leave_one_nodes_selection_to_the_editor() {
    let mut host = self_selecting_host();
    let selection = host.theme().selection;
    select_node(&mut host, 3, Some(0));
    let nodes = host.node_frames();
    assert!(nodes[1].selected);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, selection).len(), 1, "the editor's fill");
}

#[test]
fn text_selections_in_a_self_selecting_node_stay_the_editors() {
    let mut host = self_selecting_host();
    let selection = host.theme().selection;
    let inside = host.block_start(1).unwrap() + 1;
    host.select(inside, inside + 2);
    assert!(!host.node_frames()[0].selected);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, selection).len(), 1, "inside the node");
    assert!(rects_in(&drawn, RING).is_empty());
    let before = host.block_start(0).unwrap() + 1;
    host.select(before, inside + 2);
    let drawn = host.draw();
    assert!(rects_in(&drawn, selection).len() >= 2, "through the node");
}

#[test]
fn a_block_atoms_view_that_draws_its_selection_gets_no_fill() {
    struct Rule;
    impl NodeView for Rule {
        fn draws_selection(&self, _node: &NodeInfo<'_>) -> bool {
            true
        }
    }
    let doc = nested(
        schema(),
        [
            ("paragraph", &[][..], "before"),
            (builtin::HORIZONTAL_RULE, &[][..], ""),
            ("paragraph", &[][..], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    let selection = host.theme().selection;
    select_node(&mut host, 1, None);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, selection).len(), 1, "the editor's fill");
    host.layout
        .set_node_view(builtin::HORIZONTAL_RULE, Rc::new(Rule));
    assert!(host.node_frames()[0].selected);
    let drawn = host.draw();
    assert!(rects_in(&drawn, selection).is_empty());
}

const TINT: Color = Color::rgb(0x00aa55);
const INNER_TINT: Color = Color::rgb(0x5500aa);

struct Tinted;

impl NodeView for Tinted {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::all(4.0)
    }

    fn selection_color(&self, node: &NodeInfo<'_>) -> Option<Color> {
        match node.id() {
            Some("plain") => None,
            Some("inner") => Some(INNER_TINT),
            _ => Some(TINT),
        }
    }
}

fn tinted_host() -> TestHost {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap();
    schema
        .add_block(BlockSpec::container("note").instanced())
        .unwrap();
    let doc = doc_in(
        schema,
        &[
            (&[], "before"),
            (&["aside:a1"], "one"),
            (&["aside:a1"], "two"),
            (&["aside:a1", "note:inner"], "deep"),
            (&["aside:plain"], "three"),
            (&[], "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.layout.set_node_view("aside", Rc::new(Tinted));
    host.layout.set_node_view("note", Rc::new(Tinted));
    host
}

#[test]
fn text_selected_inside_a_node_is_drawn_in_its_views_fill() {
    let mut host = tinted_host();
    let selection = host.theme().selection;
    let inside = host.block_start(1).unwrap();
    host.select(inside, inside + 2);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, TINT).len(), 1, "the view's fill");
    assert!(rects_in(&drawn, selection).is_empty(), "not the theme's");
    let prepared = host.prepare();
    assert_eq!(prepared.decorations.selection.len(), 1);
    assert_eq!(prepared.decorations.selection_tints, vec![(0, TINT)]);
}

#[test]
fn a_range_through_a_node_takes_its_fill_over_its_blocks_only() {
    let mut host = tinted_host();
    let selection = host.theme().selection;
    let before = host.block_start(0).unwrap() + 1;
    let after = host.block_start(5).unwrap() + 2;
    host.select(before, after);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, selection).len(), 3, "{drawn:#?}");
    assert_eq!(rects_in(&drawn, TINT).len(), 2);
    assert_eq!(rects_in(&drawn, INNER_TINT).len(), 1);
    let order: Vec<Color> = drawn
        .iter()
        .filter_map(|d| d.fill())
        .filter(|fill| [selection, TINT, INNER_TINT].contains(fill))
        .collect();
    assert_eq!(
        order,
        vec![selection, TINT, TINT, INNER_TINT, selection, selection]
    );
}

#[test]
fn the_innermost_node_with_a_fill_decides() {
    let mut host = tinted_host();
    let deep = host.block_start(3).unwrap();
    host.select(deep, deep + 3);
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, INNER_TINT).len(), 1);
    assert!(rects_in(&drawn, TINT).is_empty());
}

#[test]
fn a_node_selection_is_drawn_in_its_views_fill() {
    let mut host = tinted_host();
    let selection = host.theme().selection;
    select_node(&mut host, 1, Some(0));
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, TINT).len(), 1, "{drawn:#?}");
    assert!(rects_in(&drawn, selection).is_empty());
    assert_eq!(host.prepare().decorations.node_selection_tint, Some(TINT));

    select_node(&mut host, 4, Some(0));
    let drawn = host.draw();
    assert_eq!(rects_in(&drawn, selection).len(), 1, "the plain aside's");
    assert!(rects_in(&drawn, TINT).is_empty());
}

#[derive(Default)]
struct Footer {
    bottom: std::cell::Cell<f32>,
    left: std::cell::Cell<f32>,
    asked: RefCell<Vec<usize>>,
}

impl NodeView for Footer {
    fn insets(&self, node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        self.asked.borrow_mut().push(node.blocks.start);
        Insets::new(self.left.get(), 0.0, 0.0, self.bottom.get())
    }
}

fn footers() -> (Document, DocumentLayout, Rc<Footer>) {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap();
    let doc = doc_in(
        schema,
        &[
            (&["aside:a1"], "first aside"),
            (&[], "between"),
            (&["aside:a2"], "second aside"),
            (&[], "after"),
        ],
    );
    let mut layout = layout_for(&doc, 300.0);
    let footer = Rc::new(Footer::default());
    footer.bottom.set(10.0);
    layout.set_node_view("aside", footer.clone());
    layout.layout_all(&doc, &SHAPER);
    footer.asked.borrow_mut().clear();
    (doc, layout, footer)
}

#[test]
fn asking_one_node_again_asks_only_its_view_and_moves_what_follows() {
    let (doc, mut layout, footer) = footers();
    let tops: Vec<f32> = (0..4).map(|i| layout.block_top(i)).collect();
    let shaped = layout.layouts_performed();
    footer.bottom.set(26.0);
    let node = NodeRef::container(doc.block(2).unwrap().range.start, 0);
    assert!(layout.invalidate_node_insets(&node));
    layout.layout_visible(&doc, 0.0..1000.0, 0.0, &SHAPER);
    assert_eq!(
        *footer.asked.borrow(),
        [2],
        "only the second aside is asked"
    );
    assert_eq!(layout.layouts_performed(), shaped, "nothing is shaped");
    assert_eq!(layout.block_top(0), tops[0]);
    assert_eq!(layout.block_top(1), tops[1], "before the node: unmoved");
    assert_eq!(layout.block_top(2), tops[2]);
    assert_eq!(layout.block_top(3), tops[3] + 16.0, "after it: moved down");
    let frame = layout.node_frame(&node).unwrap();
    assert_eq!(frame.bottom(), layout.block_top(3) - typography().block_gap);
}

#[test]
fn a_new_side_inset_shapes_only_the_nodes_blocks_again() {
    let (doc, mut layout, footer) = footers();
    let generations: Vec<u64> = (0..4).map(|i| layout.block_layout_generation(i)).collect();
    footer.left.set(12.0);
    assert!(
        layout.invalidate_node_insets(&NodeRef::container(doc.block(0).unwrap().range.start, 0))
    );
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(*footer.asked.borrow(), [0]);
    assert_ne!(
        layout.block_layout_generation(0),
        generations[0],
        "shaped again"
    );
    for (i, generation) in generations.iter().enumerate().skip(1) {
        assert_eq!(layout.block_layout_generation(i), *generation, "block {i}");
    }
    assert_eq!(text_left(&mut layout, &doc, 0), 12.0);
    assert_eq!(
        text_left(&mut layout, &doc, 2),
        0.0,
        "the other aside kept its answer"
    );
}

#[test]
fn asking_again_for_the_same_room_changes_nothing() {
    let (doc, mut layout, footer) = footers();
    let tops: Vec<f32> = (0..4).map(|i| layout.block_top(i)).collect();
    let shaped = layout.layouts_performed();
    let generations: Vec<u64> = (0..4).map(|i| layout.block_layout_generation(i)).collect();
    let pos = doc.block(0).unwrap().range.start;
    assert!(layout.invalidate_node_insets(&NodeRef::container(pos, 0)));
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(*footer.asked.borrow(), [0]);
    assert_eq!(layout.layouts_performed(), shaped);
    for i in 0..4 {
        assert_eq!(layout.block_top(i), tops[i]);
        assert_eq!(layout.block_layout_generation(i), generations[i]);
    }
    let between = doc.block(1).unwrap().range.start;
    assert!(!layout.invalidate_node_insets(&NodeRef::container(between, 0)));
    assert!(!layout.invalidate_node_insets(&NodeRef::block(between)));
}

#[test]
fn the_invalidator_asks_at_the_next_layout_pass() {
    let (doc, mut layout, footer) = footers();
    let invalidator = layout.insets_invalidator();
    footer.bottom.set(30.0);
    invalidator.invalidate(NodeRef::container(doc.block(0).unwrap().range.start, 0));
    assert!(invalidator.is_pending());
    assert!(footer.asked.borrow().is_empty(), "not asked yet");
    let after = layout.block_top(1);
    layout.layout_visible(&doc, 0.0..1000.0, 0.0, &SHAPER);
    assert!(!invalidator.is_pending());
    assert_eq!(*footer.asked.borrow(), [0]);
    assert_eq!(layout.block_top(1), after + 20.0);
}
