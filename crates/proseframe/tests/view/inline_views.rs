use crate::support::no_attrs;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::adapter::front_end::paint;
use proseframe::adapter::front_end::paint::Step;
use proseframe::document::Feature;
use proseframe::engine::{Command, Selection};
use proseframe::extension::inline::{
    InlineGeometry, InlineHit, InlineNodeInfo, InlineNodeView, InlinePart, InlineState,
};
use proseframe::extension::{
    AtomInfo, Extension, Frame, Handled, Host, InlineRenderer, MeasureText, Painter, PointerEvent,
    PointerInput,
};
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Document, InlineFragment, InlineRef, InlineSpec, InstanceId,
    MarkSpec, Payload, Schema, TokenBoundary, TokenRole, TokenSide, testing,
};
use proseframe::view::Rect;
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

const TINT: Color = Color {
    r: 0.9,
    g: 0.8,
    b: 0.2,
    a: 0.3,
};
const INK: Color = Color {
    r: 0.1,
    g: 0.2,
    b: 0.6,
    a: 1.0,
};
const LOOK: Color = Color {
    r: 0.2,
    g: 0.7,
    b: 0.3,
    a: 1.0,
};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("reference").atomic())
        .unwrap();
    schema.add_mark(MarkSpec::flag("tag").atomic()).unwrap();
    schema
        .add_inline(
            InlineSpec::container("footnote")
                .attr(AttrSpec::new("label", AttrKind::Str).with_default("")),
        )
        .unwrap();
    schema.add_inline(InlineSpec::container("mention")).unwrap();
    schema
        .add_inline(InlineSpec::container("member").boundaries(
            TokenBoundary::Merge {
                prefer: TokenSide::Outside,
            },
            TokenBoundary::Distinct,
        ))
        .unwrap();
    schema.add_inline(InlineSpec::container("group")).unwrap();
    schema.add_inline(InlineSpec::container("field")).unwrap();
    schema
        .add_inline(InlineSpec::container("note").atom(true))
        .unwrap();
    schema
}

fn reference(text: &str) -> Payload {
    Payload::new().with("text", text)
}

fn footnote_doc() -> (Document, InstanceId) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "See .").unwrap();
    let content = InlineFragment::new()
        .text("ab")
        .atom("reference", reference("R"))
        .text("cd");
    let id = doc
        .insert_inline_with(5, "footnote", &no_attrs(), &content)
        .unwrap();
    doc.take_changes();
    (doc, id)
}

#[derive(Clone, Debug)]
struct Painted {
    id: InstanceId,
    over: bool,
    state: InlineState,
    geometry: InlineGeometry,
    children: usize,
    siblings: usize,
    index_in_parent: Option<usize>,
    atom_selected: Option<bool>,
}

type Log = Rc<RefCell<Vec<Painted>>>;

#[derive(Clone)]
struct Brackets {
    open: f32,
    close: f32,
    paints_state: bool,
    shows_caret_inside: bool,
    draws_caret_look: bool,
    log: Log,
}

impl Brackets {
    fn new(open: f32, close: f32) -> Brackets {
        Brackets {
            open,
            close,
            paints_state: true,
            shows_caret_inside: false,
            draws_caret_look: true,
            log: Rc::default(),
        }
    }

    fn record(
        &self,
        node: &InlineNodeInfo<'_>,
        over: bool,
        state: &InlineState,
        g: &InlineGeometry,
    ) {
        self.log.borrow_mut().push(Painted {
            id: node.id.clone(),
            over,
            state: *state,
            geometry: g.clone(),
            children: node.children.len(),
            siblings: node.siblings.len(),
            index_in_parent: node.index_in_parent,
            atom_selected: node.atom().map(|atom| atom.selected),
        });
    }
}

impl InlineNodeView for Brackets {
    fn token_width(&self, node: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        if node.atom().is_some() {
            return 30.0;
        }
        match token {
            TokenRole::Open => self.open,
            TokenRole::Close => self.close,
        }
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        self.shows_caret_inside
    }

    fn paint_below(
        &self,
        node: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.record(node, false, state, geometry);
        for row in &geometry.rows {
            painter.fill_rect(row.line, 0.0, TINT);
        }
    }

    fn paint_over(
        &self,
        node: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.record(node, true, state, geometry);
        let family = node.typography.family.clone();
        if node.atom().is_some() {
            painter.draw_label(geometry.open.room, "*", &family, geometry.font_size, INK);
            return;
        }
        painter.draw_label(geometry.open.chrome, "[", &family, geometry.font_size, INK);
        painter.draw_label(geometry.close.chrome, "]", &family, geometry.font_size, INK);
        if self.draws_caret_look && state.caret_inside {
            painter.fill_rect(geometry.rows[0].ink, 2.0, LOOK);
        }
    }

    fn token_text(&self, _: &InlineNodeInfo<'_>, token: TokenRole) -> Option<String> {
        Some(match token {
            TokenRole::Open => "[".to_owned(),
            TokenRole::Close => "]".to_owned(),
        })
    }

    fn paints_state(&self) -> bool {
        self.paints_state
    }
}

fn names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|s| match s {
            Step::BeginLayer => "begin-layer".to_owned(),
            Step::EndLayer => "end-layer".to_owned(),
            Step::Quad(_) => "quad".to_owned(),
            Step::Polyline { .. } => "polyline".to_owned(),
            Step::Shadow { .. } => "shadow".to_owned(),
            Step::Caret(_) => "caret".to_owned(),
            Step::BlockRenderer { .. } => "block-renderer".to_owned(),
            Step::Marker { .. } => "marker".to_owned(),
            Step::Text { .. } => "text".to_owned(),
            Step::Atom { .. } => "atom".to_owned(),
            Step::Layer(layer) => format!("layer-{layer:?}"),
            Step::Node { .. } => "node".to_owned(),
            Step::Inline { over: false, .. } => "inline".to_owned(),
            Step::Inline { over: true, .. } => "inline-over".to_owned(),
            Step::Fade { steps, .. } => format!("fade{:?}", names(steps)),
            Step::Clip { steps, .. } => format!("clip{:?}", names(steps)),
            Step::Ellipsis(_) => "ellipsis".to_owned(),
        })
        .collect()
}

fn host_with(doc: Document, views: &[(&str, Rc<dyn InlineNodeView>)]) -> TestHost {
    let mut host = TestHost::new(doc);
    for (name, view) in views {
        host.layout.set_inline_view(*name, view.clone());
    }
    host
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn same_rect(a: Rect, b: Rect) -> bool {
    close(a.x, b.x) && close(a.y, b.y) && close(a.width, b.width) && close(a.height, b.height)
}

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

#[test]
fn a_view_paints_under_the_selection_and_over_the_text_and_atoms() {
    let (doc, id) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    host.select(2, 9);
    let prepared = host.prepare();
    assert_eq!(prepared.inline.len(), 1);
    assert_eq!(prepared.inline[0].id, id);
    assert_eq!(
        names(&prepared.steps),
        vec![
            "begin-layer",
            "end-layer",
            "begin-layer",
            "inline",
            "end-layer",
            "layer-BelowSelection",
            "quad",
            "layer-BelowText",
            "text",
            "atom",
            "begin-layer",
            "inline-over",
            "end-layer",
            "layer-AboveText",
            "layer-AboveCaret",
        ]
    );

    let drawn = host.draw();
    let tint = drawn
        .iter()
        .position(|d| d.fill() == Some(TINT))
        .expect("the tint");
    let selection = drawn
        .iter()
        .position(|d| d.fill() == Some(host.theme().selection))
        .expect("the selection");
    let text = drawn.iter().position(Drawn::is_text).expect("the text");
    let bracket = drawn
        .iter()
        .position(|d| matches!(d, Drawn::Label { text, .. } if text == "["))
        .expect("the open bracket");
    assert!(tint < selection && selection < text && text < bracket);
    let calls = view.log.borrow();
    assert_eq!(
        calls.iter().map(|c| c.over).collect::<Vec<_>>(),
        vec![false, true],
        "once under, once over, per frame"
    );
}

#[test]
fn chrome_is_set_in_a_row_tall_rectangle_so_it_sits_on_the_rows_line() {
    let (doc, _) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    let drawn = host.draw();
    let labels: Vec<(String, Rect, f32)> = drawn
        .iter()
        .filter_map(|d| match d {
            Drawn::Label {
                text, rect, size, ..
            } if text == "[" || text == "]" => Some((text.clone(), *rect, *size)),
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 2);
    let (_, open, size) = &labels[0];
    assert!(
        same_rect(*open, Rect::new(40.0, 0.0, 10.0, 20.0)),
        "{open:?}"
    );
    assert_eq!(*size, 10.0, "the text's own size");
    let (_, close_rect, _) = &labels[1];
    assert_eq!(close_rect.height, 20.0, "a row tall");
    assert_eq!(close_rect.y, 0.0);
}

#[test]
fn a_node_across_rows_has_one_row_each_with_its_tokens_on_the_first_and_last() {
    for (width, rows) in [(500.0, 1), (80.0 + 220.0, 2), (80.0 + 150.0, 3)] {
        let mut doc = testing::fresh_with_schema(schema());
        doc.insert(1, "a one two three four five b").unwrap();
        let id = doc.wrap_inline(3..26, "footnote", &no_attrs()).unwrap();
        doc.take_changes();
        let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
        host.size = (width, 600.0);
        host.prepare();
        let geometry = host.inline_geometry(&id).expect("a node");
        assert_eq!(geometry.rows.len(), rows, "at {width}: {geometry:?}");
        let opens: Vec<bool> = geometry.rows.iter().map(|r| r.opens).collect();
        let closes: Vec<bool> = geometry.rows.iter().map(|r| r.closes).collect();
        assert!(opens[0] && opens[1..].iter().all(|o| !o), "at {width}");
        assert!(
            closes[rows - 1] && closes[..rows - 1].iter().all(|c| !c),
            "at {width}"
        );
        let node = host.editor.document().inline(&id).unwrap();
        let shaper = proseframe::view::MonoShaper { advance: 10.0 };
        let range_rows = host
            .layout
            .range_rows(host.editor.document(), node.range(), &shaper);
        assert_eq!(range_rows.len(), rows);
        for (row, expected) in geometry.rows.iter().zip(&range_rows) {
            assert_eq!(row.row, expected.row);
            assert!(same_rect(row.line, expected.line), "{row:?} {expected:?}");
            assert!(same_rect(row.ink, expected.ink));
            assert!(close(row.baseline, expected.baseline));
        }
        assert_eq!(geometry.children.len(), 1);
        assert_eq!(geometry.children[0].len(), rows);
        let open = host
            .layout
            .token_room(host.editor.document(), node.open, &shaper)
            .unwrap();
        assert_eq!(geometry.open, open);
        assert_eq!(geometry.rows[0].line.x, open.room.x);
        let last = geometry.rows[rows - 1].line;
        let close_room = host
            .layout
            .token_room(host.editor.document(), node.close, &shaper)
            .unwrap();
        assert!(close(last.right(), close_room.room.right()));
        let bounds = geometry.bounds().unwrap();
        assert_eq!(bounds.height, 20.0 * rows as f32);
    }
}

#[test]
fn each_child_has_its_part_of_the_rows() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    host.prepare();
    let g = host.inline_geometry(&id).unwrap();
    assert_eq!(g.children.len(), 3, "ab, the reference, cd");
    let ab = g.children[0][0];
    let chip = g.children[1][0];
    let cd = g.children[2][0];
    assert!(same_rect(ab, Rect::new(50.0, 0.0, 20.0, 20.0)), "{ab:?}");
    assert_eq!(chip.x, 70.0);
    assert!(chip.width > 0.0);
    assert_eq!(cd.x, chip.right());
    assert_eq!(cd.width, 20.0);
    assert_eq!(g.close.room.x, cd.right());
    assert_eq!(g.rows[0].line.right(), g.close.room.right());
}

#[test]
fn a_change_to_a_nodes_attributes_reaches_its_paint() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    let label = |host: &mut TestHost| {
        host.prepare().inline[0]
            .attrs
            .get("label")
            .and_then(|v| v.as_str().map(str::to_owned))
    };
    assert_eq!(label(&mut host), Some(String::new()), "the default");
    let attrs = BTreeMap::from([("label".to_owned(), AttrValue::from("12"))]);
    host.editor
        .document_mut()
        .set_inline_attrs(&id, &attrs)
        .unwrap();
    host.editor.resync().unwrap();
    assert_eq!(label(&mut host), Some("12".to_owned()));
}

#[test]
fn the_caret_inside_names_the_child_it_is_in_or_beside() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    let state = |host: &mut TestHost, at: usize| {
        host.select(at, at);
        let from_frame = host.prepare().inline[0].state;
        assert_eq!(host.inline_state(&id), Some(from_frame), "at {at}");
        from_frame
    };
    for at in [5, 12] {
        let s = state(&mut host, at);
        assert!(!s.caret_inside && s.caret_child.is_none(), "at {at}");
    }
    for (at, child) in [(6, 0), (7, 0), (8, 0), (9, 1), (10, 2), (11, 2)] {
        let s = state(&mut host, at);
        assert!(s.caret_inside, "at {at}");
        assert_eq!(s.caret_child, Some(child), "at {at}");
    }
    host.select(7, 7);
    host.set_focused(false);
    let s = host.prepare().inline[0].state;
    assert!(!s.focused && s.caret_inside);
    host.set_focused(true);
    assert!(host.prepare().inline[0].state.focused);
}

#[test]
fn a_node_selection_and_a_range_over_part_of_it_are_told_apart() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    host.prepare();
    host.editor
        .execute(Command::SelectNode {
            pos: 5,
            level: None,
        })
        .unwrap();
    assert!(matches!(
        host.editor.selection(),
        Selection::Node {
            pos: 5,
            end: 12,
            ..
        }
    ));
    let s = host.prepare().inline[0].state;
    assert!(s.selected && s.in_selection && !s.caret_inside);
    host.select(2, 7);
    let s = host.inline_state(&id).unwrap();
    assert!(!s.selected && s.in_selection);
    host.select(1, 4);
    let s = host.inline_state(&id).unwrap();
    assert!(!s.selected && !s.in_selection);
}

#[test]
fn state_changes_redraw_but_never_lay_anything_out_again() {
    let (doc, _) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    host.draw();
    let layouts = host.layout.layouts_performed();
    let rooms = host.layout.block_layout(0).unwrap().tokens.clone();
    for (from, to) in [(6, 6), (2, 9), (5, 12), (12, 12)] {
        host.select(from, to);
        host.hover((55.0, 10.0));
        host.draw();
        host.hover((5.0, 10.0));
        host.draw();
        assert_eq!(host.layout.layouts_performed(), layouts, "at {from}..{to}");
        assert_eq!(host.layout.block_layout(0).unwrap().tokens, rooms);
    }
}

#[derive(Default)]
struct Moves {
    seen: Vec<Option<InlineHit>>,
}

impl Extension for Moves {
    fn mouse_move(&mut self, event: &PointerEvent, _: &mut Host<'_>) -> Handled {
        self.seen.push(event.inline);
        Handled::Pass
    }
}

#[test]
fn a_pointer_event_says_which_part_of_which_node_it_is_on() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    host.add_feature(Feature::new("probe").extension(Moves::default))
        .unwrap();
    host.prepare();
    let g = host.inline_geometry(&id).unwrap();
    let chip_at = g.children[1][0];
    for point in [
        (15.0, 10.0),
        center(g.open.room),
        (55.0, 10.0),
        center(chip_at),
        center(g.children[2][0]),
        center(g.close.room),
        (145.0, 10.0),
        (55.0, 30.0),
    ] {
        host.hover(point);
    }
    let seen = host.extension::<Moves>().unwrap().seen.clone();
    let parts: Vec<Option<(usize, InlinePart, Option<usize>)>> = seen
        .iter()
        .map(|hit| hit.map(|hit| (hit.pos, hit.part, hit.atom)))
        .collect();
    assert_eq!(
        parts,
        vec![
            None,
            Some((5, InlinePart::Open, None)),
            Some((5, InlinePart::Child(0), None)),
            Some((5, InlinePart::Child(1), Some(8))),
            Some((5, InlinePart::Child(2), None)),
            Some((5, InlinePart::Close, None)),
            None,
            None,
        ]
    );
    let doc = host.editor.document();
    let hit = seen[3].unwrap();
    assert_eq!(hit.node(doc).map(|n| n.id), Some(id));
    assert_eq!(
        hit.atom_id(doc).map(|a| a.family().to_owned()),
        Some("reference".to_owned())
    );
}

#[test]
fn an_atom_in_no_container_is_a_node_of_its_own_under_the_pointer() {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "ab").unwrap();
    doc.insert_atom(2, "reference", &reference("R")).unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.add_feature(Feature::new("probe").extension(Moves::default))
        .unwrap();
    host.prepare();
    host.hover((15.0, 10.0));
    let seen = host.extension::<Moves>().unwrap().seen.clone();
    let hit = seen[0].expect("on the atom");
    assert_eq!(
        (hit.pos, hit.part, hit.atom),
        (2, InlinePart::Open, Some(2))
    );
    assert!(hit.node(host.editor.document()).is_none());
}

#[test]
fn hover_is_followed_with_no_extension_and_redraws_only_a_view_that_paints_state() {
    let (doc, id) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    host.prepare();
    assert!(host.extensions().is_empty());
    let over = host.hover((55.0, 10.0));
    assert!(
        over.response.redraw,
        "the hover changed and the view paints state"
    );
    let hover = host.inline_hover().expect("on the footnote");
    assert_eq!(hover.nodes, vec![(id.clone(), InlinePart::Child(0))]);
    assert_eq!(
        host.inline_state(&id).unwrap().hovered,
        Some(InlinePart::Child(0))
    );
    assert_eq!(
        host.prepare().inline[0].state.hovered,
        Some(InlinePart::Child(0))
    );
    assert!(!host.hover((58.0, 12.0)).response.redraw);
    assert!(host.hover((15.0, 10.0)).response.redraw);
    assert_eq!(host.inline_hover(), None);
    host.hover((55.0, 10.0));
    let mut leave = PointerInput::moved((55.0, 10.0), false);
    leave.inside = false;
    assert!(host.pointer(leave).response.redraw);
    assert_eq!(host.inline_hover(), None);

    let mut quiet = Brackets::new(10.0, 10.0);
    quiet.paints_state = false;
    let mut host = host_with(footnote_doc().0, &[("footnote", Rc::new(quiet))]);
    host.prepare();
    assert!(!host.hover((55.0, 10.0)).response.redraw);
    assert!(host.inline_hover().is_some());

    let mut host = TestHost::new(footnote_doc().0);
    host.prepare();
    assert!(!host.hover((55.0, 10.0)).response.redraw);
    assert_eq!(host.inline_hover(), None);
}

fn group_doc() -> (Document, InstanceId, Vec<InstanceId>) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "xy").unwrap();
    let first = InlineFragment::new()
        .atom("reference", reference("A"))
        .text(", p. 4");
    let second = InlineFragment::new().atom("reference", reference("B"));
    let content = InlineFragment::new()
        .text("see ")
        .inline("member", no_attrs(), first)
        .inline("member", no_attrs(), second);
    let group = doc
        .insert_inline_with(2, "group", &no_attrs(), &content)
        .unwrap();
    let node = doc.inline(&group).unwrap();
    let members: Vec<InstanceId> = doc
        .inline_children(&node)
        .into_iter()
        .filter_map(|child| match child {
            proseframe::model::InlineChild::Inline(r) => Some(r.id),
            _ => None,
        })
        .collect();
    doc.take_changes();
    (doc, group, members)
}

#[test]
fn every_node_around_the_pointer_hears_which_of_its_children_holds_it() {
    let (doc, group, members) = group_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(
        doc,
        &[
            ("group", Rc::new(view.clone()) as Rc<dyn InlineNodeView>),
            ("member", Rc::new(view.clone())),
        ],
    );
    host.prepare();
    let first = host.inline_geometry(&members[0]).unwrap();
    host.hover(center(first.children[1][0]));
    let hover = host.inline_hover().unwrap();
    assert_eq!(
        hover.nodes,
        vec![
            (members[0].clone(), InlinePart::Child(1)),
            (group.clone(), InlinePart::Child(1)),
        ]
    );
    let second = host.inline_geometry(&members[1]).unwrap();
    host.hover(center(second.children[0][0]));
    let hover = host.inline_hover().unwrap();
    assert_eq!(hover.nodes[0], (members[1].clone(), InlinePart::Child(0)));
    assert_eq!(hover.nodes[1], (group.clone(), InlinePart::Child(2)));
    assert_eq!(hover.atom.as_ref().map(|a| a.family()), Some("reference"));
    let prepared = host.prepare();
    let hovered: Vec<(InstanceId, Option<InlinePart>)> = prepared
        .inline
        .iter()
        .map(|node| (node.id.clone(), node.state.hovered))
        .collect();
    assert_eq!(
        hovered,
        vec![
            (group.clone(), Some(InlinePart::Child(2))),
            (members[0].clone(), None),
            (members[1].clone(), Some(InlinePart::Child(0))),
        ],
        "outer nodes first"
    );
    host.draw();
    let calls = view.log.borrow();
    let member = calls.iter().find(|c| c.id == members[1]).unwrap();
    assert_eq!((member.siblings, member.index_in_parent), (3, Some(2)));
    assert_eq!(member.children, 1);
}

#[derive(Default)]
struct Asks {
    id: Option<InstanceId>,
    answers: Vec<(Option<InlineGeometry>, Option<InlineState>)>,
}

impl Extension for Asks {
    fn prepaint(&mut self, _: &Frame, host: &mut Host<'_>) {
        if let Some(id) = self.id.clone() {
            let answer = (host.inline_geometry(&id), host.inline_state(&id));
            self.answers.push(answer);
        }
    }
}

#[test]
fn an_extension_reads_a_nodes_geometry_and_state_from_its_host() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    host.add_feature(Feature::new("probe").extension(move || Asks {
        id: Some(id.clone()),
        answers: Vec::new(),
    }))
    .unwrap();
    host.prepare();
    host.select(7, 7);
    host.hover((55.0, 10.0));
    let prepared = host.prepare();
    let (geometry, state) = host.extension::<Asks>().unwrap().answers[1].clone();
    assert_eq!(geometry.as_ref(), Some(&prepared.inline[0].geometry));
    assert_eq!(state, Some(prepared.inline[0].state));
    let state = state.unwrap();
    assert!(state.caret_inside && state.focused);
    assert_eq!(state.hovered, Some(InlinePart::Child(0)));
    let atom = host.editor.document().atoms_at(8)[0].clone();
    let g = host.inline_geometry(&atom).unwrap();
    assert_eq!(g.open.room, g.close.room);
    assert_eq!(g.open.pos, 8);
    assert!(same_rect(
        g.open.room,
        prepared.inline[0].geometry.children[1][0]
    ));
    assert!(
        host.inline_geometry(&InstanceId::from_parts("footnote", "none"))
            .is_none()
    );
}

struct Label;

impl InlineNodeView for Label {
    fn token_width(&self, _: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        match token {
            TokenRole::Open => 30.0,
            TokenRole::Close => 10.0,
        }
    }

    fn boundary_hit(&self, _: &InlineNodeInfo<'_>, token: TokenRole, _: f32, _: Rect) -> TokenSide {
        match token {
            TokenRole::Open => TokenSide::Inside,
            TokenRole::Close => TokenSide::Outside,
        }
    }
}

fn click(host: &mut TestHost, point: (f32, f32)) {
    host.pointer(PointerInput::down(point));
    host.pointer(PointerInput::up(point));
}

#[test]
fn a_press_in_a_tokens_room_lands_on_the_side_its_view_says() {
    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(20.0, 20.0)))]);
    host.prepare();
    let g = host.inline_geometry(&id).unwrap();
    let room = g.open.room;
    assert_eq!(room.width, 20.0);
    click(&mut host, (room.x + 4.0, 10.0));
    assert_eq!(host.selection(), (5, 5), "the left half: outside");
    click(&mut host, (room.right() - 4.0, 10.0));
    assert_eq!(host.selection(), (6, 6), "the right half: inside");
    let room = g.close.room;
    click(&mut host, (room.x + 4.0, 10.0));
    assert_eq!(host.selection(), (11, 11), "inside");
    click(&mut host, (room.right() - 4.0, 10.0));
    assert_eq!(host.selection(), (12, 12), "outside");

    let (doc, id) = footnote_doc();
    let mut host = host_with(doc, &[("footnote", Rc::new(Label))]);
    host.prepare();
    let g = host.inline_geometry(&id).unwrap();
    for x in [g.open.room.x + 1.0, g.open.room.right() - 1.0] {
        click(&mut host, (x, 10.0));
        assert_eq!(host.selection(), (6, 6), "at {x}");
    }
    click(&mut host, (g.close.room.x + 1.0, 10.0));
    assert_eq!(host.selection(), (12, 12));
}

#[test]
fn a_click_on_a_note_its_type_makes_an_atom_selects_it_whole() {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "a b").unwrap();
    let note = doc.wrap_inline(3..4, "note", &no_attrs()).unwrap();
    let footnote = doc.wrap_inline(1..2, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.prepare();
    let n = host.editor.document().inline(&note).unwrap();
    let at = center(host.inline_geometry(&note).unwrap().children[0][0]);
    click(&mut host, at);
    assert!(
        matches!(host.editor.selection(), Selection::Node { pos, end, .. } if pos == n.open && end == n.close + 1),
        "{:?}",
        host.editor.selection()
    );
    let f = host.inline_geometry(&footnote).unwrap();
    click(&mut host, (f.children[0][0].x + 2.0, 10.0));
    assert!(matches!(host.editor.selection(), Selection::Text { .. }));
}

#[test]
fn tokens_read_as_their_views_text_and_content_stays_text() {
    let note = || {
        let mut doc = testing::fresh_with_schema(schema());
        doc.insert(1, "See the note.").unwrap();
        doc.wrap_inline(5..13, "footnote", &no_attrs()).unwrap();
        doc.take_changes();
        doc
    };
    let mut host = host_with(note(), &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    host.prepare();
    let runs = host.a11y_snapshot().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].value, "See [the note].");
    assert_eq!(runs[0].char_len, 15, "one character per position");
    assert_eq!(runs[0].character_lengths[4], 1);
    let mut host = TestHost::new(note());
    host.prepare();
    let runs = host.a11y_snapshot().runs;
    assert_eq!(runs[0].value, "See \u{fffc}the note\u{fffc}.");
}

#[derive(Clone, Default)]
struct Pill {
    painted: Rc<RefCell<Vec<(Rect, bool, f32)>>>,
}

impl InlineRenderer for Pill {
    fn measure(&self, atom: &AtomInfo<'_>, _: &dyn MeasureText) -> f32 {
        assert!(!atom.selected);
        25.0
    }

    fn paint(&self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        self.painted
            .borrow_mut()
            .push((bounds, atom.selected, atom.requested_width));
        painter.fill_rect(bounds, 3.0, INK);
    }
}

fn atoms_doc() -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "ab").unwrap();
    doc.insert_atom(2, "reference", &reference("R")).unwrap();
    doc.insert_atom(4, "tag", &reference("T")).unwrap();
    doc.take_changes();
    doc
}

#[test]
fn a_renderer_is_measured_and_painted_in_the_atoms_step_as_before() {
    let pill = Pill::default();
    let mut host = TestHost::new(atoms_doc());
    host.add_feature(Feature::new("probe").inline_renderer("reference", pill.clone()))
        .unwrap();
    let prepared = host.prepare();
    assert!(prepared.inline.is_empty(), "a renderer is no view");
    assert_eq!(
        names(&prepared.steps)
            .iter()
            .filter(|n| n.as_str() == "atom")
            .count(),
        2
    );
    let block = host.layout.block_layout(0).unwrap();
    let atom = &block.atoms[0];
    assert!(atom.renderer.is_some() && atom.view.is_some());
    assert_eq!(atom.requested_width, 25.0);
    assert_eq!(atom.placeholders, 3);
    let cell = paint::atom_cell(block, atom.offset, 0.0, 0.0).unwrap();
    host.draw();
    host.editor
        .execute(Command::SelectNode {
            pos: 2,
            level: None,
        })
        .unwrap();
    host.draw();
    let painted = pill.painted.borrow();
    assert_eq!(
        painted.as_slice(),
        &[(cell, false, 25.0), (cell, true, 25.0)]
    );
}

#[test]
fn a_view_registered_for_an_atom_family_measures_and_paints_it_with_state() {
    let view = Brackets::new(0.0, 0.0);
    let mut host = TestHost::new(atoms_doc());
    host.add_feature(
        Feature::new("probe")
            .inline_renderer("reference", Pill::default())
            .inline_view("reference", view.clone()),
    )
    .unwrap();
    let prepared = host.prepare();
    assert_eq!(prepared.inline.len(), 1);
    assert_eq!(
        names(&prepared.steps)
            .iter()
            .filter(|n| n.as_str() == "atom")
            .count(),
        1,
        "only the tag is drawn in the atoms' step"
    );
    let block = host.layout.block_layout(0).unwrap();
    assert_eq!(block.atoms[0].requested_width, 30.0);
    assert_eq!(block.atoms[0].placeholders, 3);
    let cell = paint::atom_cell(block, block.atoms[0].offset, 0.0, 0.0).unwrap();
    host.hover(center(cell));
    host.editor
        .execute(Command::SelectNode {
            pos: 2,
            level: None,
        })
        .unwrap();
    let drawn = host.draw();
    assert!(
        drawn
            .iter()
            .any(|d| matches!(d, Drawn::Label { text, rect, .. } if text == "*" && *rect == cell))
    );
    let calls = view.log.borrow();
    let over = calls.iter().rev().find(|c| c.over).unwrap();
    assert!(over.state.selected && over.state.in_selection);
    assert_eq!(over.state.hovered, Some(InlinePart::Open));
    assert_eq!(over.atom_selected, Some(true));
    assert_eq!(over.geometry.open.room, cell);
    assert_eq!(over.geometry.open.pos, 2);
}

#[test]
fn a_nodes_image_paints_its_inline_views_at_rest() {
    let (doc, _) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    host.select(7, 7);
    let page = host.draw();
    let labels = |drawn: &[Drawn]| -> Vec<(String, Rect)> {
        drawn
            .iter()
            .filter_map(|d| match d {
                Drawn::Label { text, rect, .. } if text == "[" || text == "]" => {
                    Some((text.clone(), *rect))
                }
                _ => None,
            })
            .collect()
    };
    let node = proseframe::engine::NodeRef::block(0);
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let frame = host
        .layout
        .node_image(host.editor.document(), node, &shaper)
        .expect("an image")
        .frame();
    view.log.borrow_mut().clear();
    let image = host
        .draw_node_image(
            node,
            proseframe::adapter::front_end::paint::ImageTransform::at(frame.x, frame.y),
        )
        .unwrap();
    assert_eq!(
        labels(&image),
        labels(&page),
        "the chrome where the page has it"
    );
    let calls = view.log.borrow();
    assert_eq!(calls.len(), 2);
    assert!(
        calls.iter().all(|c| c.state == InlineState::default()),
        "no caret, selection, focus or hover in an image: {:?}",
        calls[0].state
    );
}

#[cfg(feature = "reflow")]
struct Switch {
    on: Rc<std::cell::Cell<bool>>,
    range: std::ops::Range<usize>,
}

#[cfg(feature = "reflow")]
impl proseframe::engine::hidden::HiddenText for Switch {
    fn hidden(
        &self,
        _: &proseframe::model::Contents,
    ) -> Vec<proseframe::engine::hidden::HiddenRange> {
        if self.on.get() {
            vec![proseframe::engine::hidden::HiddenRange::omitted(
                self.range.clone(),
            )]
        } else {
            Vec::new()
        }
    }
}

#[cfg(feature = "reflow")]
#[test]
fn while_text_moves_a_node_moves_with_its_block_and_waits_in_a_block_in_pieces() {
    let mut doc = testing::fresh_with_schema(schema());
    let first = "one two three four five six seven eight nine ten eleven twelve";
    doc.insert(1, first).unwrap();
    let pieces = doc.wrap_inline(1..4, "footnote", &no_attrs()).unwrap();
    doc.split_block(
        doc.len(),
        proseframe::model::Block::new(proseframe::model::builtin::PARAGRAPH),
    )
    .unwrap();
    let at = doc.len();
    doc.insert(at, "See .").unwrap();
    let moves = doc
        .insert_inline_with(
            at + 4,
            "footnote",
            &no_attrs(),
            &InlineFragment::new().text("ab"),
        )
        .unwrap();
    doc.take_changes();
    let hidden = {
        let text = doc.block_text(0).unwrap();
        let start = 1 + text.find("eight").unwrap();
        start..1 + text.chars().count()
    };
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    host.size = (500.0, 2000.0);
    let clock = proseframe::view::clock::ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    let on = Rc::new(std::cell::Cell::new(false));
    host.editor.set_hidden_text(
        "switch",
        Rc::new(Switch {
            on: on.clone(),
            range: hidden,
        }),
    );
    host.set_reflow(true);
    let open_y = |host: &mut TestHost, id: &InstanceId| {
        view.log.borrow_mut().clear();
        host.draw();
        let calls = view.log.borrow();
        calls
            .iter()
            .find(|c| &c.id == id && c.over)
            .map(|c| c.geometry.open.room.y)
    };
    let before = open_y(&mut host, &moves).unwrap();
    assert_eq!(host.layout.block_layout(0).unwrap().rows(), 2);
    on.set(true);
    host.editor.rehide();
    host.prepare();
    assert!(host.reflow().current().is_some(), "a motion runs");
    let length = host.reflow().length().unwrap().as_millis() as u64;
    clock.advance(length / 2);
    let middle = open_y(&mut host, &moves).expect("painted while it moves");
    assert!(
        open_y(&mut host, &pieces).is_none(),
        "the footnote in the block in pieces waits for the motion's end"
    );
    clock.advance(length);
    let after = open_y(&mut host, &moves).unwrap();
    assert_eq!(after, before - 20.0, "a row up");
    assert!(
        middle < before && middle > after,
        "{before} {middle} {after}"
    );
    assert!(open_y(&mut host, &pieces).is_some(), "back at rest");
}

#[test]
fn a_bundle_installs_an_inline_view_on_any_front_end() {
    let (doc, _) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = TestHost::new(doc);
    host.add_feature(Feature::new("probe").inline_view("footnote", view.clone()))
        .unwrap();
    assert!(host.layout.inline_view("footnote").is_some());
    host.draw();
    assert_eq!(view.log.borrow().len(), 2);
    assert_eq!(
        host.layout.block_layout(0).unwrap().tokens[0].placeholders,
        1
    );
}

#[test]
fn without_a_view_the_frame_is_the_one_it_always_was() {
    let (doc, _) = footnote_doc();
    let mut host = TestHost::new(doc);
    host.select(2, 9);
    let prepared = host.prepare();
    assert!(prepared.inline.is_empty());
    let exposed: Vec<paint::ExposedBlock<'_>> = prepared
        .blocks
        .iter()
        .map(|(index, origin, layout)| paint::ExposedBlock {
            index: *index,
            origin: *origin,
            layout,
        })
        .collect();
    let plain = paint::steps(
        &exposed,
        &prepared.decorations,
        &host.theme(),
        host.layout.typography(),
    );
    assert_eq!(prepared.steps, plain);
    assert!(
        !names(&prepared.steps)
            .iter()
            .any(|n| n.starts_with("inline"))
    );

    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "Plain text, nothing inline.").unwrap();
    doc.take_changes();
    let mut host = host_with(doc, &[("footnote", Rc::new(Brackets::new(10.0, 10.0)))]);
    let prepared = host.prepare();
    assert!(prepared.inline.is_empty());
    assert!(
        !names(&prepared.steps)
            .iter()
            .any(|n| n.starts_with("inline"))
    );
    assert!(!host.hover((15.0, 10.0)).response.redraw);
}

fn field_doc() -> (Document, InstanceId) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "abcd").unwrap();
    let id = doc.wrap_inline(2..4, "field", &no_attrs()).unwrap();
    doc.take_changes();
    (doc, id)
}

#[test]
fn a_view_that_claims_a_caret_inside_look_it_never_draws_is_counted() {
    let (doc, _) = field_doc();
    let mut liar = Brackets::new(0.0, 0.0);
    liar.shows_caret_inside = true;
    liar.draws_caret_look = false;
    let mut host = host_with(doc, &[("field", Rc::new(liar))]);
    host.select(1, 1);
    host.draw();
    assert_eq!(host.layout.invisible_stops(), 0, "trusted at layout");
    host.select(3, 3);
    host.draw();
    host.prepare();
    assert_eq!(host.layout.invisible_stops(), 2, "both tokens, once seen");
    host.select(1, 1);
    host.draw();
    host.prepare();
    assert_eq!(host.layout.invisible_stops(), 2, "counted once");

    let mut honest = Brackets::new(0.0, 0.0);
    honest.shows_caret_inside = true;
    let mut host = host_with(field_doc().0, &[("field", Rc::new(honest))]);
    for at in [1, 3, 1, 3] {
        host.select(at, at);
        host.draw();
    }
    host.prepare();
    assert_eq!(host.layout.invisible_stops(), 0);
}

#[test]
fn a_merge_token_is_never_held_to_a_look() {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "abcd").unwrap();
    let id = doc.wrap_inline(2..4, "member", &no_attrs()).unwrap();
    doc.take_changes();
    let mut liar = Brackets::new(0.0, 10.0);
    liar.shows_caret_inside = true;
    liar.draws_caret_look = false;
    let mut host = host_with(doc, &[("member", Rc::new(liar))]);
    let block = host.layout.block_layout(0);
    assert!(block.is_none());
    host.prepare();
    let tokens = host.layout.block_layout(0).unwrap().tokens.clone();
    assert!(tokens.iter().all(|t| !t.needs_caret_look), "{tokens:?}");
    for at in [1, 3, 1, 3] {
        host.select(at, at);
        host.draw();
    }
    host.prepare();
    assert_eq!(host.layout.invisible_stops(), 0);
    assert!(host.inline_state(&id).is_some());
}

#[test]
fn an_inline_ref_reads_the_same_through_the_view() {
    let (doc, id) = footnote_doc();
    let view = Brackets::new(10.0, 10.0);
    let mut host = host_with(doc, &[("footnote", Rc::new(view.clone()))]);
    let prepared = host.prepare();
    let node: &InlineRef = prepared.inline[0].node.as_ref().unwrap();
    assert_eq!((node.open, node.close), (5, 11));
    assert_eq!(node.id, id);
    assert!(prepared.inline[0].atom.is_none());
    assert_eq!(prepared.inline[0].children.len(), 3);
}
