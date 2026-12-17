use crate::support::schema_with_aside;
use crate::view::common::Laid;
use crate::view::view_rig::docs::nested;
use crate::view::view_rig::rects_in;
use std::rc::Rc;

use proseframe::adapter::front_end::paint::ImageTransform;
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{BlockParts, MeasureText, Painter, Part, PartsBlock};
use proseframe::model::{Block, BlockSpec, Schema, builtin, testing};
use proseframe::view::Rect;
use proseframe::view::presentation::{Gap, GapHeight, NodeLook, Presentation};
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

fn schema() -> Schema {
    let mut schema = schema_with_aside();
    schema.add_block(BlockSpec::container("callout")).unwrap();
    schema
}

fn host(blocks: &[(&[&str], &str)]) -> TestHost {
    let mut host = TestHost::new(nested(
        schema(),
        blocks
            .iter()
            .map(|(chain, text)| ("paragraph", *chain, *text)),
    ));
    host.prepare();
    host
}

fn marker(host: &TestHost, index: usize) -> usize {
    host.editor.document().block(index).unwrap().range.start
}

fn block_node(host: &TestHost, index: usize) -> NodeRef {
    NodeRef::block(marker(host, index))
}

fn container_node(host: &TestHost, index: usize, level: usize) -> NodeRef {
    NodeRef {
        pos: marker(host, index),
        level: Some(level),
    }
}

struct Card(Insets);

impl NodeView for Card {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        self.0
    }

    fn paint(&self, _node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        painter.fill_rect(frame, 0.0, CARD);
    }
}

const CARD: Color = Color {
    r: 0.0,
    g: 1.0,
    b: 0.0,
    a: 1.0,
};

fn texts(drawn: &[Drawn]) -> Vec<(usize, (f32, f32), f32)> {
    drawn
        .iter()
        .filter_map(|d| match d {
            Drawn::Text {
                block,
                origin,
                opacity,
                ..
            } => Some((*block, *origin, *opacity)),
            _ => None,
        })
        .collect()
}

fn text_of(drawn: &[Drawn], block: usize) -> Option<(f32, f32)> {
    texts(drawn)
        .into_iter()
        .find(|(b, _, _)| *b == block)
        .map(|(_, origin, _)| origin)
}

#[test]
fn opacity_zero_keeps_the_nodes_room_and_paints_nothing() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let before = host.draw();
    let node = block_node(&host, 1);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::faded(0.0)));
    let after = host.draw();
    assert_eq!(text_of(&after, 1), None, "the node draws nothing");
    assert_eq!(text_of(&after, 0), text_of(&before, 0));
    assert_eq!(
        text_of(&after, 2),
        text_of(&before, 2),
        "the block after it has not moved: the node keeps its room"
    );
}

#[test]
fn opacity_paints_every_step_of_the_node_at_it() {
    let mut host = host(&[(&[], "one"), (&["aside:a1"], "card"), (&[], "three")]);
    host.layout
        .set_node_view("aside", Rc::new(Card(Insets::all(4.0))));
    let before = host.draw();
    let node = container_node(&host, 1, 0);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::faded(0.4)));
    let after = host.draw();
    let card_before: Vec<Rect> = rects_in(&before, CARD);
    let faded_card: Vec<&Drawn> = after
        .iter()
        .filter(|d| matches!(d.fill(), Some(fill) if fill.g == 1.0 && fill.r == 0.0))
        .collect();
    assert_eq!(faded_card.len(), 1);
    assert!((faded_card[0].fill().unwrap().a - 0.4).abs() < 1e-6);
    assert_eq!(faded_card[0].rect(), Some(card_before[0]));
    let texts = texts(&after);
    assert!(
        texts
            .iter()
            .any(|&(b, _, o)| b == 1 && (o - 0.4).abs() < 1e-6)
    );
    assert!(texts.iter().all(|&(b, _, o)| b == 1 || o == 1.0));
    let nodes = host.node_frames();
    assert!((nodes[0].opacity - 0.4).abs() < 1e-6);
    assert!((nodes[0].info(host.layout.typography()).opacity - 0.4).abs() < 1e-6);
}

#[cfg(feature = "reflow")]
#[test]
fn opacity_changes_no_layout_and_starts_no_motion() {
    let mut host = host(&[(&[], "one"), (&[], "two")]);
    host.set_reduced_motion(false);
    host.set_reflow(true);
    host.prepare();
    let laid_out = host.layout.layouts_performed();
    let changes = host.layout.presentation_changes();
    let node = block_node(&host, 0);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::faded(0.5)));
    let frame = host.prepare();
    assert!(frame.reflow.is_none(), "no motion");
    assert_eq!(host.layout.presentation_changes(), changes);
    assert_eq!(
        host.layout.layouts_performed(),
        laid_out,
        "nothing laid out"
    );
}

#[test]
fn a_collapsed_node_takes_no_room_and_what_follows_moves_up_by_its_height_and_spacing() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let before = host.draw();
    assert_eq!(
        text_of(&before, 2).unwrap().1 - text_of(&before, 1).unwrap().1,
        30.0
    );
    assert!((0..3).all(|block| !host.layout.block_collapsed(block)));
    let node = block_node(&host, 1);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    let after = host.draw();
    assert_eq!(text_of(&after, 1), None, "a collapsed node is not painted");
    assert_eq!(
        text_of(&after, 2),
        text_of(&before, 1),
        "the block after it moves up by 30"
    );
    assert_eq!(host.layout.total_height(), 60.0);
    let collapsed: Vec<bool> = (0..4).map(|b| host.layout.block_collapsed(b)).collect();
    assert_eq!(collapsed, [false, true, false, false], "past the end too");
    host.set_presentation(Presentation::new());
    host.draw();
    assert!(!host.layout.block_collapsed(1), "expanded again");
}

#[test]
fn a_collapsed_container_takes_its_insets_with_it_and_its_parent_closes_around_it() {
    let mut host = host(&[
        (&["callout"], "first"),
        (&["callout", "aside:a1"], "card"),
        (&["callout"], "last"),
        (&[], "after"),
    ]);
    host.layout
        .set_node_view("aside", Rc::new(Card(Insets::new(4.0, 4.0, 6.0, 8.0))));
    host.layout
        .set_node_view("callout", Rc::new(Card(Insets::new(2.0, 2.0, 3.0, 5.0))));
    host.prepare();
    let callout = NodeRef {
        pos: marker(&host, 0),
        level: Some(0),
    };
    let frame = |host: &mut TestHost| {
        host.layout
            .node_frame(&proseframe::extension::node::NodeRef::container(
                callout.pos,
                0,
            ))
            .unwrap()
    };
    let tall = frame(&mut host);
    let after_top = host.layout.block_top(3);
    let card = host
        .layout
        .node_frame(&proseframe::extension::node::NodeRef::container(
            marker(&host, 1),
            1,
        ))
        .unwrap();
    let room = card.height + 10.0;
    let node = container_node(&host, 1, 1);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    assert_eq!(
        frame(&mut host).height,
        tall.height - room,
        "the callout closes up"
    );
    assert_eq!(host.layout.block_top(3), after_top - room);
    assert!(
        host.layout
            .node_frame(&proseframe::extension::node::NodeRef::container(
                marker(&host, 1),
                1
            ))
            .is_none(),
        "a collapsed node has no frame"
    );
    assert!(host.node_frames().iter().all(|n| n.type_name != "aside"));
}

#[test]
fn a_collapsed_nodes_layouts_survive_and_expanding_it_lays_nothing_out() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let node = block_node(&host, 1);
    let layout = host.layout.block_layout(1).unwrap().clone();
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    assert!(Rc::ptr_eq(host.layout.block_layout(1).unwrap(), &layout));
    let laid_out = host.layout.layouts_performed();
    host.set_presentation(Presentation::new());
    host.prepare();
    assert_eq!(
        host.layout.layouts_performed(),
        laid_out,
        "no layout pass on expand"
    );
    assert!(Rc::ptr_eq(host.layout.block_layout(1).unwrap(), &layout));
}

#[test]
fn nothing_can_be_hit_in_a_collapsed_node() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let node = block_node(&host, 2);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    for y in [0.0, 25.0, 31.0, 45.0, 59.0, 80.0, 500.0] {
        let block = host.layout.block_at_y(y);
        assert_ne!(block, 2, "at y {y}");
        let shaper = proseframe::view::MonoShaper { advance: 10.0 };
        let (pos, _) = host
            .layout
            .hit_test(host.editor.document(), 5.0, y, &shaper);
        assert!(pos < marker(&host, 2), "at y {y}: {pos}");
    }
}

#[test]
fn a_collapsed_node_stays_in_the_document_and_selected() {
    let mut host = host(&[(&[], "one"), (&["aside:a1"], "card"), (&[], "three")]);
    let node = container_node(&host, 1, 0);
    host.editor
        .execute(Command::SelectNode {
            pos: node.pos,
            level: node.level,
        })
        .unwrap();
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    assert_eq!(host.editor.document().block_count(), 3);
    assert_eq!(host.editor.selected_node(), Some(node));
}

#[test]
fn a_collapsed_nodes_text_stays_in_the_accessibility_tree_in_reading_order() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let node = block_node(&host, 1);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    let snapshot = host.a11y_snapshot();
    let values: Vec<&str> = snapshot.runs.iter().map(|run| run.value.as_str()).collect();
    assert_eq!(values, ["one\n", "two\n", "three"]);
}

#[test]
fn a_node_collapsed_for_a_drag_reads_at_its_original_position_until_dropped() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three"), (&[], "four")]);
    let node = block_node(&host, 1);
    let read = |host: &mut TestHost| -> Vec<(String, Rect)> {
        host.a11y_snapshot()
            .runs
            .into_iter()
            .map(|run| (run.laid().bounds, run.value))
            .map(|(bounds, value)| (value, bounds))
            .collect()
    };
    let before = read(&mut host);

    let to = Boundary::new(4, 0);
    host.set_presentation(
        Presentation::new()
            .with_node(node, NodeLook::collapsed())
            .with_gap(Gap::new(to, GapHeight::Node(node))),
    );
    let dragging = read(&mut host);
    let values: Vec<&str> = dragging.iter().map(|(value, _)| value.as_str()).collect();
    assert_eq!(
        values,
        ["one\n", "two\n", "three\n", "four"],
        "where it stood"
    );
    let gap = host.gap_frames()[0].1;
    let two = dragging[1].1;
    assert_eq!(two.y, before[1].1.y, "at its original position");
    assert!(
        two.bottom() <= dragging[2].1.bottom() && two.y >= dragging[0].1.y,
        "between its neighbors: {two:?} in {dragging:?}"
    );
    assert!(two.bottom() <= gap.y, "not at the gap {gap:?}: {two:?}");

    host.editor.execute(Command::MoveNode { node, to }).unwrap();
    host.set_presentation(Presentation::new());
    let dropped = read(&mut host);
    let values: Vec<&str> = dropped.iter().map(|(value, _)| value.as_str()).collect();
    assert_eq!(
        values,
        ["one\n", "three\n", "four\n", "two"],
        "read where it landed"
    );
}

#[test]
fn a_gap_of_pixels_moves_the_blocks_after_it_down() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let before = host.draw();
    let gap = Gap::new(Boundary::new(1, 0), GapHeight::Px(30.0));
    host.set_presentation(Presentation::new().with_gap(gap));
    let after = host.draw();
    assert_eq!(text_of(&after, 0), text_of(&before, 0));
    for b in [1, 2] {
        assert_eq!(
            text_of(&after, b).unwrap().1,
            text_of(&before, b).unwrap().1 + 30.0
        );
    }
    let frames = host.gap_frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].0, 0);
    assert_eq!(frames[0].1, Rect::new(0.0, 30.0, 420.0, 30.0));
    assert_eq!(host.prepare().gaps, frames);
}

#[test]
fn a_node_sized_gap_is_the_room_the_node_takes() {
    let long = "a long paragraph of more than forty-two characters";
    let mut host = host(&[(&[], "one"), (&[], long), (&[], "three"), (&[], "four")]);
    let two = block_node(&host, 1);
    let before = host.draw();
    let gap = Gap::new(Boundary::new(3, 0), GapHeight::Node(two));
    host.set_presentation(Presentation::new().with_gap(gap));
    let after = host.draw();
    assert_eq!(
        text_of(&after, 3).unwrap().1,
        text_of(&before, 3).unwrap().1 + 50.0,
        "the node's rows and the gap after it"
    );
    let frame = host.gap_frames()[0].1;
    assert_eq!(
        frame.height, 40.0,
        "the frame is the node's, the gap after it left out"
    );
}

#[test]
fn a_node_sized_gap_inside_a_container_with_insets_is_the_node_laid_out_there() {
    let long = "abcdefghij abcdefghij abcdefghij abcdefghij abcdefg";
    let mut host = host(&[(&[], long), (&["aside:a1"], "in"), (&[], "after")]);
    host.layout
        .set_node_view("aside", Rc::new(Card(Insets::new(100.0, 100.0, 0.0, 0.0))));
    host.prepare();
    let node = block_node(&host, 0);
    let gap = Gap::new(Boundary::new(2, 1), GapHeight::Node(node));
    let after_top = host.layout.block_top(2);
    host.set_presentation(Presentation::new().with_gap(gap));
    host.prepare();
    let frame = host.gap_frames()[0].1;
    assert_eq!(frame.height, 60.0, "three rows at the aside's width");
    assert_eq!(
        (frame.x, frame.width),
        (100.0, 220.0),
        "the box it would have there"
    );
    assert_eq!(host.layout.block_top(2), after_top + 70.0);
}

#[test]
fn a_nodes_room_is_what_a_gap_of_its_room_holds_open() {
    let long = "a long paragraph of more than forty-two characters";
    let mut host = host(&[(&[], "one"), (&["aside:a1"], long), (&[], "three")]);
    host.layout
        .set_node_view("aside", Rc::new(Card(Insets::new(4.0, 4.0, 6.0, 8.0))));
    host.prepare();
    let node = container_node(&host, 1, 0);
    let room = host.node_room(node).expect("the card is found");
    assert_eq!(room, 64.0);
    let three = host.layout.block_top(2);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    assert_eq!(host.layout.block_top(2), three - room);
    assert_eq!(host.node_room(node), Some(room), "collapsed or not");
    let gap = Gap::new(Boundary::new(1, 0), GapHeight::Px(room));
    host.set_presentation(
        Presentation::new()
            .with_node(node, NodeLook::collapsed())
            .with_gap(gap),
    );
    host.prepare();
    assert_eq!(host.layout.block_top(2), three);
    assert_eq!(host.node_room(block_node(&host, 0)), Some(30.0));
    assert_eq!(host.node_room(NodeRef::block(9_999)), None);
}

#[test]
fn a_nodes_room_is_measured_not_estimated() {
    let long = "a long paragraph of more than forty-two characters";
    let mut blocks: Vec<(&[&str], &str)> = vec![(&[], "one"); 60];
    blocks.push((&[], long));
    blocks.push((&[], "last"));
    let mut host = host(&blocks);
    let node = block_node(&host, 60);
    assert!(host.layout.block_layout(60).is_none(), "not laid out yet");
    assert_eq!(
        host.node_room(node),
        Some(50.0),
        "two rows and the gap after"
    );
}

fn moved(i: usize, s: usize, n: usize, t: usize) -> usize {
    if t > s + n {
        if (s..s + n).contains(&i) {
            i - s + t - n
        } else if (s + n..t).contains(&i) {
            i - n
        } else {
            i
        }
    } else if t < s {
        if (s..s + n).contains(&i) {
            i - s + t
        } else if (t..s).contains(&i) {
            i + n
        } else {
            i
        }
    } else {
        i
    }
}

fn page(host: &mut TestHost, renumber: &dyn Fn(usize) -> usize) -> Vec<Drawn> {
    let theme = host.theme();
    host.draw()
        .into_iter()
        .filter(|d| d.fill() != Some(theme.selection) && d.fill() != Some(theme.caret))
        .map(|d| match d {
            Drawn::Text {
                block,
                origin,
                opacity,
                inks,
            } => Drawn::Text {
                block: renumber(block),
                origin,
                opacity,
                inks,
            },
            other => other,
        })
        .collect()
}

fn of_node(d: &Drawn, frame: Rect, blocks: &std::ops::Range<usize>) -> bool {
    match d {
        Drawn::Text { block, .. } => blocks.contains(block),
        other => other.rect().is_some_and(|r| frame.contains_rect(&r)),
    }
}

fn land(
    host: &mut TestHost,
    node: NodeRef,
    (s, n): (usize, usize),
    to: Boundary,
    image_lands: Option<bool>,
) -> (Vec<Drawn>, Rect) {
    host.set_presentation(
        Presentation::new()
            .with_node(node, NodeLook::collapsed())
            .with_gap(Gap::new(to, GapHeight::Node(node))),
    );
    let t = to.index;
    let presented = page(host, &|i| moved(i, s, n, t));
    let gap = host.gap_frames()[0].1;
    let image: Vec<Drawn> = host
        .draw_node_image(node, ImageTransform::at(gap.x, gap.y))
        .unwrap()
        .into_iter()
        .map(|d| match d {
            Drawn::Text {
                block,
                origin,
                opacity,
                inks,
            } => Drawn::Text {
                block: moved(block, s, n, t),
                origin,
                opacity,
                inks,
            },
            other => other,
        })
        .collect();
    assert!(!image.is_empty());
    let outcome = host.editor.execute(Command::MoveNode { node, to }).unwrap();
    assert!(outcome.document_changed(), "the move was made");
    host.set_presentation(Presentation::new());
    let landed = page(host, &|i| i);
    let new_blocks = moved(s, s, n, t)..moved(s, s, n, t) + n;
    let (node_drawn, rest): (Vec<Drawn>, Vec<Drawn>) = landed
        .into_iter()
        .partition(|d| of_node(d, gap, &new_blocks));
    assert_eq!(
        rest, presented,
        "everything but the node is where it was presented"
    );
    assert!(
        !node_drawn.is_empty(),
        "the node is drawn in the gap's frame on the page after"
    );
    let frames = host.node_frames();
    match frames
        .iter()
        .find(|f| f.blocks == new_blocks && f.entry.is_some() == node.level.is_some())
    {
        Some(frame) => assert_eq!(frame.frame, gap, "the node's frame is the gap's"),
        None => {
            let place = host.layout.block_place(new_blocks.start);
            assert_eq!((place.x, place.y, place.width), (gap.x, gap.y, gap.width));
        }
    }
    match image_lands {
        Some(true) => assert_eq!(image, node_drawn, "the image lands exactly on the node"),
        Some(false) => assert_ne!(
            image, node_drawn,
            "laid out at the new width, not rewrapped"
        ),
        None => {}
    }
    (node_drawn, gap)
}

type Chain<'a> = (&'a [&'a str], &'a str);
type Landing<'a> = (
    &'a [Chain<'a>],
    &'a [(&'a str, Insets)],
    (usize, Option<usize>, usize),
    Boundary,
    Option<bool>,
);

#[test]
fn a_moved_node_lands_exactly_in_its_gap() {
    let long = "a paragraph long enough to wrap onto a second row here";
    let wraps = "abcdefghij abcdefghij abcdefghij abcdefghij abcdefg";
    let aside = Insets::new(8.0, 8.0, 6.0, 12.0);
    let cases: [(&str, Landing<'_>); 5] = [
        (
            "a paragraph down the top level",
            (
                &[(&[], "one"), (&[], long), (&[], "three"), (&[], "four")],
                &[],
                (1, None, 1),
                Boundary::new(3, 0),
                Some(true),
            ),
        ),
        (
            "a paragraph up",
            (
                &[(&[], "one"), (&[], "two"), (&[], "three"), (&[], "four")],
                &[],
                (3, None, 1),
                Boundary::new(0, 0),
                Some(true),
            ),
        ),
        (
            "a container into a narrower container",
            (
                &[
                    (&[], "before"),
                    (&["aside:a1"], wraps),
                    (&["aside:a1"], "second"),
                    (&[], "between"),
                    (&["callout"], "first"),
                    (&["callout"], "last"),
                    (&[], "after"),
                ],
                &[
                    ("aside", aside),
                    ("callout", Insets::new(60.0, 60.0, 4.0, 4.0)),
                ],
                (1, Some(0), 2),
                Boundary::new(5, 1),
                Some(false),
            ),
        ),
        (
            "a container up to the end of another",
            (
                &[
                    (&["callout"], "first"),
                    (&["callout"], "last"),
                    (&[], "between"),
                    (&["aside:a1"], "card"),
                    (&[], "after"),
                ],
                &[
                    ("aside", aside),
                    ("callout", Insets::new(20.0, 20.0, 4.0, 9.0)),
                ],
                (3, Some(0), 1),
                Boundary::new(2, 1),
                None,
            ),
        ),
        (
            "a paragraph at the start of a container",
            (
                &[
                    (&[], "before"),
                    (&["callout"], "first"),
                    (&["callout"], "last"),
                    (&[], "moved"),
                ],
                &[("callout", Insets::new(20.0, 20.0, 7.0, 9.0))],
                (3, None, 1),
                Boundary::in_next(1, 1),
                None,
            ),
        ),
    ];
    for (name, (blocks, views, (index, level, span), to, image_lands)) in cases {
        let mut host = host(blocks);
        for (type_name, insets) in views {
            host.layout
                .set_node_view(*type_name, Rc::new(Card(*insets)));
        }
        host.prepare();
        let node = NodeRef {
            pos: marker(&host, index),
            level,
        };
        let (drawn, gap) = land(&mut host, node, (index, span), to, image_lands);
        if image_lands == Some(true) {
            let text = drawn.iter().find_map(|d| match d {
                Drawn::Text { origin, .. } => Some(*origin),
                _ => None,
            });
            assert_eq!(text, Some((gap.x, gap.y)), "{name}");
        }
    }
}

#[test]
fn a_point_inside_an_open_gap_answers_the_gaps_place() {
    let mut host = host(&[(&["callout"], "first"), (&[], "two"), (&[], "three")]);
    host.layout
        .set_node_view("callout", Rc::new(Card(Insets::new(30.0, 0.0, 0.0, 0.0))));
    let to = Boundary::new(1, 1);
    host.set_presentation(Presentation::new().with_gap(Gap::new(to, GapHeight::Px(40.0))));
    host.prepare();
    let gap = host.gap_frames()[0].1;
    for x in [0.0, 5.0, 100.0] {
        for y in [gap.y + 1.0, gap.y + 20.0, gap.bottom() - 1.0] {
            let line = host
                .layout
                .boundary_at(host.editor.document(), x, y)
                .unwrap();
            assert_eq!(line.boundary, to, "at ({x}, {y})");
        }
    }
}

#[test]
fn opening_a_gap_does_not_change_the_answer_at_the_point_that_opened_it() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    host.prepare();
    for (x, y) in [(5.0, 32.0), (5.0, 18.0), (5.0, 27.0)] {
        let first = host
            .layout
            .boundary_at(host.editor.document(), x, y)
            .unwrap()
            .boundary;
        host.set_presentation(Presentation::new().with_gap(Gap::new(first, GapHeight::Px(50.0))));
        host.prepare();
        let again = host
            .layout
            .boundary_at(host.editor.document(), x, y)
            .unwrap()
            .boundary;
        assert_eq!(again, first, "at ({x}, {y})");
        host.set_presentation(Presentation::new());
        host.prepare();
    }
}

#[test]
fn both_boundaries_around_a_collapsed_node_answer_no_move() {
    let mut host = host(&[(&[], "one"), (&["aside:a1"], "card"), (&[], "three")]);
    let node = container_node(&host, 1, 0);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    let below = host
        .layout
        .boundary_at(host.editor.document(), 5.0, 18.0)
        .unwrap();
    let above = host
        .layout
        .boundary_at(host.editor.document(), 5.0, 32.0)
        .unwrap();
    assert_eq!(below.boundary, above.boundary, "one place");
    assert_eq!(below.y, above.y);
    let to = below.boundary;
    assert_eq!(to.index, 1, "the node's own place");
    let doc_before = host.editor.document().block_count();
    let outcome = host.editor.execute(Command::MoveNode { node, to }).unwrap();
    assert!(!outcome.document_changed(), "no move");
    assert_eq!(host.editor.document().block_count(), doc_before);
}

#[test]
fn the_presentation_follows_its_node_and_its_gap_through_an_edit_above() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three"), (&[], "four")]);
    let node = block_node(&host, 2);
    let gap = Gap::new(Boundary::new(1, 0), GapHeight::Px(25.0));
    host.set_presentation(
        Presentation::new()
            .with_node(node, NodeLook::collapsed())
            .with_gap(gap),
    );
    host.prepare();
    host.editor
        .document_mut()
        .split_block(1, Block::new(builtin::PARAGRAPH))
        .unwrap();
    assert_eq!(host.editor.document().block_text(3).unwrap(), "three");
    host.prepare();
    assert!(host.layout.is_collapsed(3), "\"three\" is still collapsed");
    assert!(!host.layout.is_collapsed(2));
    let frame = host.gap_frames()[0].1;
    assert_eq!(
        frame.y,
        host.layout.block_top(2) - 25.0,
        "before \"two\" still"
    );
}

fn two_cards() -> TestHost {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("card").instanced().isolating())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.set_block_type(0, Block::new(builtin::PARAGRAPH).with_parents(["card:c1"]))
        .unwrap();
    doc.insert(doc.len(), "one").unwrap();
    doc.split_block(
        doc.len(),
        Block::new(builtin::PARAGRAPH).with_parents(["card:c2"]),
    )
    .unwrap();
    doc.insert(doc.len(), "two").unwrap();
    doc.take_changes();
    let mut host = TestHost::new(testing::without_history(&mut doc));
    host.prepare();
    host
}

#[test]
fn a_gap_after_a_collapsed_node_hangs_above_what_follows_not_below_its_room() {
    let mut host = two_cards();
    let second = marker(&host, 1);
    host.editor
        .set_selection(proseframe::engine::Selection::gap(second, 0))
        .unwrap();
    let rise = host.layout.typography().gap_cursor.rise;
    let line = host
        .prepare()
        .decorations
        .gap_cursor
        .expect("the gap's line");
    assert_eq!(line.y, 30.0 - rise);
    host.set_presentation(
        Presentation::new().with_node(container_node(&host, 0, 0), NodeLook::collapsed()),
    );
    let drawn = host.draw();
    assert_eq!(text_of(&drawn, 1).unwrap().1, 0.0, "two moved up");
    let line = host
        .prepare()
        .decorations
        .gap_cursor
        .expect("the gap's line");
    assert_eq!(line.y, -rise, "the line {line:?} hangs above two");
}

struct HeaderOnThree(Rc<std::cell::Cell<usize>>);

impl BlockParts for HeaderOnThree {
    fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part> {
        self.0.set(self.0.get() + 1);
        if block.index == 2 {
            vec![Part::at(0, 20.0)]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn a_gap_placed_before_a_width_change_spans_the_new_width_without_an_edit() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    let asked = Rc::new(std::cell::Cell::new(0));
    host.layout
        .set_block_parts("headers", Rc::new(HeaderOnThree(asked.clone())));
    host.size = (680.0, 600.0);
    host.prepare();
    assert_eq!(host.layout.width(), 600.0);
    let gap = Gap::new(Boundary::new(1, 0), GapHeight::Px(30.0));
    host.set_presentation(Presentation::new().with_gap(gap));
    host.prepare();
    assert_eq!(host.gap_frames()[0].1.width, 600.0);
    let asked_before = asked.get();
    host.size = (980.0, 600.0);
    host.prepare();
    assert_eq!(asked.get(), asked_before, "a width change asks no parts");
    let headers = host.layout.headers_in(0.0..600.0);
    assert_eq!(headers.len(), 1);
    assert_eq!(
        headers[0].rect.width,
        host.layout.width(),
        "a part's header room"
    );
    let column = host.layout.width();
    assert_eq!(column, 900.0);
    let frame = host.gap_frames()[0].1;
    for x in [1.0, column - 160.0, column - 1.0] {
        assert!(
            x >= frame.x && x < frame.x + frame.width,
            "the header row at x {x} is the gap's: {frame:?}"
        );
    }
    assert_eq!(frame, Rect::new(0.0, 30.0, column, 30.0));
    assert_eq!(host.prepare().gaps, host.gap_frames());
}

#[test]
fn with_reduced_motion_an_undo_draws_a_gap_at_the_width_it_had() {
    let mut host = host(&[(&[], "one"), (&[], "two"), (&[], "three")]);
    host.size = (680.0, 600.0);
    host.prepare();
    let gap = Gap::new(Boundary::new(1, 0), GapHeight::Px(30.0));
    host.set_presentation(Presentation::new().with_gap(gap));
    host.prepare();
    host.size = (980.0, 600.0);
    host.prepare();
    let before = host.gap_frames();
    let end = host.editor.document().block(0).unwrap().range.end - 1;
    host.select(end, end);
    assert!(host.type_text("s"));
    host.prepare();
    assert_eq!(host.gap_frames(), before, "after the edit");
    host.key("cmd-z");
    host.prepare();
    assert_eq!(host.editor.document().block_text(0).unwrap(), "one");
    assert_eq!(host.gap_frames(), before, "after the undo");
    assert_eq!(before[0].1.width, host.layout.width());
}
