use crate::support::no_attrs;
use crate::view::view_rig::SHAPER;
use crate::view::view_rig::typography;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::extension::MeasureText;
use proseframe::extension::inline::{InlineNodeInfo, InlineNodeView, Slack};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Contents, Document, InlineChild, InlineSpec, InstanceId,
    MarkSpec, Payload, Schema, TokenRole, testing,
};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("footnote")
                .attr(AttrSpec::new("label", AttrKind::Str).with_default("")),
        )
        .unwrap();
    schema.add_inline(InlineSpec::container("group")).unwrap();
    schema.add_inline(InlineSpec::container("member")).unwrap();
    schema.add_mark(MarkSpec::flag("ref").atomic()).unwrap();
    schema
}

fn doc_with(text: &str) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, text).unwrap();
    doc.take_changes();
    doc
}

fn layout_with(
    doc: &Document,
    width: f32,
    views: &[(&str, Rc<dyn InlineNodeView>)],
) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    for (name, view) in views {
        layout.set_inline_view(*name, view.clone());
    }
    layout.sync(doc);
    layout
}

#[derive(Clone)]
struct Fixed {
    open: f32,
    close: f32,
    slack: Slack,
    wrap_inside: bool,
    shows_caret_inside: bool,
    asked: Rc<Cell<usize>>,
}

impl Fixed {
    fn new(open: f32, close: f32) -> Fixed {
        Fixed {
            open,
            close,
            slack: Slack::Outer,
            wrap_inside: true,
            shows_caret_inside: false,
            asked: Rc::new(Cell::new(0)),
        }
    }

    fn rc(self) -> Rc<dyn InlineNodeView> {
        Rc::new(self)
    }
}

impl InlineNodeView for Fixed {
    fn token_width(&self, _: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        self.asked.set(self.asked.get() + 1);
        match token {
            TokenRole::Open => self.open,
            TokenRole::Close => self.close,
        }
    }

    fn slack(&self, _: &InlineNodeInfo<'_>, _: TokenRole) -> Slack {
        self.slack
    }

    fn wrap_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        self.wrap_inside
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        self.shows_caret_inside
    }
}

fn footnote_doc() -> (Document, InstanceId) {
    let mut doc = doc_with("See the note.");
    let id = doc.wrap_inline(5..13, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    (doc, id)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn a_token_gets_the_smallest_whole_room_at_least_as_wide_as_asked() {
    for (advance, expect) in [(10.0, 2), (7.3, 2), (3.3, 5)] {
        let shaper = MonoShaper { advance };
        let (doc, id) = footnote_doc();
        let mut layout = layout_with(&doc, 1000.0, &[("footnote", Fixed::new(13.37, 13.37).rc())]);
        let block = layout.ensure_block(&doc, 0, &shaper);
        assert_eq!(block.tokens.len(), 2);
        for (token, offset, role) in [
            (&block.tokens[0], 4, TokenRole::Open),
            (&block.tokens[1], 13, TokenRole::Close),
        ] {
            assert_eq!((token.offset, token.role, &token.id), (offset, role, &id));
            assert_eq!(token.node, Some(4..14));
            assert_eq!(token.asked, 13.37);
            assert_eq!(token.unit, advance);
            assert_eq!(token.placeholders, expect, "at {advance} px");
            let room = expect as f32 * advance;
            assert!(room >= 13.37 && room - advance < 13.37);
            let (row, x0, x1) = block.token_room(offset).unwrap();
            assert_eq!(row, 0);
            assert!(close(x1 - x0, room), "{x0}..{x1} at {advance}");
            assert!(!token.invisible_stop);
        }
        let frag = block.fragment_at_row(0).unwrap();
        assert_eq!(frag.xs.len(), block.char_count + 1);
        assert!(frag.xs.windows(2).all(|w| w[1] >= w[0]));
        let room = expect as f32 * advance;
        assert!(close(frag.width(), 13.0 * advance + 2.0 * room));
    }
    let (doc, _) = footnote_doc();
    let mut layout = layout_with(
        &doc,
        1000.0,
        &[("footnote", Fixed::new(20.0, 3.0 * 3.3).rc())],
    );
    let block = layout.ensure_block(&doc, 0, &MonoShaper { advance: 3.3 });
    assert_eq!(
        (block.tokens[0].placeholders, block.tokens[1].placeholders),
        (7, 3),
        "an exact multiple is not rounded up past itself"
    );
}

#[test]
fn the_room_is_reported_in_document_space_with_the_chrome_placed_by_the_slack() {
    let (doc, id) = footnote_doc();
    for (slack, open_at, close_at) in [
        (Slack::Outer, 6.63, 0.0),
        (Slack::Inner, 0.0, 6.63),
        (Slack::Split, 3.315, 3.315),
    ] {
        let mut view = Fixed::new(13.37, 13.37);
        view.slack = slack;
        let mut layout = layout_with(&doc, 1000.0, &[("footnote", view.rc())]);
        let open = layout.token_room(&doc, 5, &SHAPER).unwrap();
        let close_room = layout.token_room(&doc, 14, &SHAPER).unwrap();
        let caret = layout.bounds_for_position(&doc, 5, &SHAPER);
        assert_eq!(
            (open.pos, &open.id, open.role, open.block),
            (5, &id, TokenRole::Open, 0)
        );
        assert_eq!(close_room.role, TokenRole::Close);
        assert_eq!(open.asked, 13.37);
        assert_eq!((open.room.x, open.room.y), (caret.x, caret.y));
        assert_eq!((open.room.width, open.room.height), (20.0, 20.0));
        assert!(close(open.chrome.width, 13.37));
        assert!(close(open.chrome.x - open.room.x, open_at), "{slack:?}");
        assert!(
            close(close_room.chrome.x - close_room.room.x, close_at),
            "{slack:?}"
        );
        assert_eq!(open.chrome.y, open.room.y);
        let first = layout.bounds_for_position(&doc, 6, &SHAPER);
        assert_eq!(first.x, open.room.x + open.room.width);
        assert!(layout.token_room(&doc, 6, &SHAPER).is_none());
    }
}

#[test]
fn a_type_with_no_view_and_a_token_that_asks_nothing_get_no_room() {
    let (doc, _) = footnote_doc();
    for views in [vec![], vec![("footnote", Fixed::new(0.0, f32::NAN).rc())]] {
        let mut layout = layout_with(&doc, 1000.0, &views);
        let block = layout.ensure_block(&doc, 0, &SHAPER);
        assert!(
            block
                .tokens
                .iter()
                .all(|t| t.placeholders == 0 && t.asked == 0.0)
        );
        let frag = block.fragment_at_row(0).unwrap();
        assert_eq!(frag.width(), 130.0);
        assert_eq!(block.token_room(4), Some((0, 40.0, 40.0)));
    }
}

#[test]
fn a_broken_token_gets_no_room_and_is_no_stop() {
    let (mut doc, id) = footnote_doc();
    doc.delete(14..15).unwrap();
    doc.take_changes();
    assert!(doc.inline(&id).is_none());
    let mut layout = layout_with(&doc, 1000.0, &[("footnote", Fixed::new(30.0, 30.0).rc())]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(block.tokens.len(), 1);
    let token = &block.tokens[0];
    assert!(!token.paired());
    assert_eq!((token.asked, token.placeholders), (0.0, 0));
    assert!(!token.invisible_stop);
    assert_eq!(block.fragment_at_row(0).unwrap().width(), 130.0);
    assert_eq!(layout.invisible_stops(), 0);
}

#[test]
fn an_atom_beside_and_inside_a_node_keeps_its_nearest_whole_number() {
    use proseframe::extension::{AtomInfo, InlineRenderer, Painter};
    use proseframe::view::Rect;
    struct Width(f32);
    impl InlineRenderer for Width {
        fn measure(&self, _: &AtomInfo<'_>, _: &dyn MeasureText) -> f32 {
            self.0
        }
        fn paint(&self, _: &AtomInfo<'_>, _: Rect, _: &mut dyn Painter) {}
    }
    let (mut doc, _) = footnote_doc();
    doc.insert_atom(9, "ref", &Payload::new().with("text", "x"))
        .unwrap();
    doc.insert_atom(2, "ref", &Payload::new().with("text", "y"))
        .unwrap();
    doc.take_changes();
    let mut layout = layout_with(&doc, 1000.0, &[("footnote", Fixed::new(13.37, 13.37).rc())]);
    layout.set_inline_renderer("ref", Rc::new(Width(34.0)));
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(block.atoms.len(), 2);
    assert!(block.atoms.iter().all(|a| a.placeholders == 3));
    assert!(block.tokens.iter().all(|t| t.placeholders == 2));
}

#[test]
fn an_open_token_is_kept_with_its_first_word_past_a_leading_space() {
    let mut doc = doc_with("ab  cd ef");
    doc.wrap_inline(4..7, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    for width in (40..=120).step_by(10) {
        let width = width as f32;
        let mut layout = layout_with(&doc, width, &[("footnote", Fixed::new(10.0, 10.0).rc())]);
        let block = layout.ensure_block(&doc, 0, &SHAPER);
        assert_eq!(layout.no_break_violations(), 0);
        let row = |offset| block.atom_box(offset).unwrap().0;
        assert_eq!(row(3), row(5), "at {width}: {:?}", block.fragments);
        assert_eq!(row(7), row(6));
    }
}

#[test]
fn a_node_that_may_not_wrap_inside_stays_on_one_row() {
    let mut doc = doc_with("aa bb cc dd ee ff");
    doc.wrap_inline(4..12, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    let mut view = Fixed::new(10.0, 10.0);
    view.wrap_inside = false;
    for width in (100..=200).step_by(10) {
        let width = width as f32;
        let mut layout = layout_with(&doc, width, &[("footnote", view.clone().rc())]);
        let block = layout.ensure_block(&doc, 0, &SHAPER);
        assert_eq!(layout.no_break_violations(), 0);
        let row = |offset| block.atom_box(offset).unwrap().0;
        assert!(
            (3..=12).all(|o| row(o) == row(3)),
            "at {width}: {:?}",
            block.fragments
        );
    }
    let mut layout = layout_with(&doc, 100.0, &[("footnote", Fixed::new(10.0, 10.0).rc())]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    let row = |offset| block.atom_box(offset).unwrap().0;
    assert_ne!(row(3), row(12));
}

#[test]
fn a_hard_break_inside_a_node_that_may_not_wrap_still_breaks() {
    let mut doc = doc_with("aa bb\ncc dd");
    doc.wrap_inline(1..12, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    let mut view = Fixed::new(10.0, 10.0);
    view.wrap_inside = false;
    let mut layout = layout_with(&doc, 1000.0, &[("footnote", view.rc())]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(layout.no_break_violations(), 0);
    assert_eq!(block.fragments.len(), 2);
    assert!(block.tokens.iter().all(|t| t.placeholders == 1));
}

#[test]
fn nested_and_empty_nodes_keep_their_tokens_together() {
    let mut doc = doc_with("x ab y  z");
    doc.wrap_inline(4..5, "footnote", &no_attrs()).unwrap();
    doc.wrap_inline(3..7, "footnote", &no_attrs()).unwrap();
    let empty = doc.insert_inline(11, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    for width in (30..=200).step_by(10) {
        let width = width as f32;
        let mut layout = layout_with(&doc, width, &[("footnote", Fixed::new(10.0, 10.0).rc())]);
        let block = layout.ensure_block(&doc, 0, &SHAPER);
        assert_eq!(layout.no_break_violations(), 0, "at {width}");
        assert_eq!(block.tokens.len(), 6);
        let row = |offset| block.atom_box(offset).unwrap().0;
        let node = doc.inline(&empty).unwrap();
        assert_eq!(
            row(node.open - 1),
            row(node.close - 1),
            "an empty node split at {width}"
        );
    }
}

struct Separator;

impl InlineNodeView for Separator {
    fn token_width(&self, node: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        let Some(index) = node.index_in_parent else {
            return 0.0;
        };
        let follows = node.siblings[index + 1..]
            .iter()
            .any(|child| matches!(child, InlineChild::Inline(r) if r.family() == "member"));
        if token == TokenRole::Close && follows {
            20.0
        } else {
            0.0
        }
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        true
    }
}

#[test]
fn a_view_can_size_a_token_by_the_nodes_siblings() {
    let mut doc = doc_with("A B");
    let b = doc.wrap_inline(3..4, "member", &no_attrs()).unwrap();
    let a = doc.wrap_inline(1..2, "member", &no_attrs()).unwrap();
    let group = doc.wrap_inline(1..8, "group", &no_attrs()).unwrap();
    doc.take_changes();
    assert_eq!(doc.inline(&group).unwrap().close, 9);
    let mut layout = layout_with(&doc, 1000.0, &[("member", Rc::new(Separator))]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    let close_of = |id: &InstanceId| {
        block
            .tokens
            .iter()
            .find(|t| &t.id == id && t.role == TokenRole::Close)
            .unwrap()
            .placeholders
    };
    assert_eq!(close_of(&a), 2, "a member follows A");
    assert_eq!(close_of(&b), 0, "B is the last");
    assert_eq!(close_of(&group), 0, "the group has no view");
}

struct Label;

impl InlineNodeView for Label {
    fn token_width(&self, node: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        let label = node
            .attrs
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match token {
            TokenRole::Open => 10.0 * label.chars().count() as f32,
            TokenRole::Close => 0.0,
        }
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        true
    }
}

#[test]
fn a_change_to_a_nodes_attributes_asks_its_room_again() {
    let (mut doc, id) = footnote_doc();
    let mut layout = layout_with(&doc, 1000.0, &[("footnote", Rc::new(Label))]);
    assert_eq!(
        layout.ensure_block(&doc, 0, &SHAPER).tokens[0].placeholders,
        0
    );
    let label = BTreeMap::from([("label".to_owned(), AttrValue::from("12"))]);
    doc.set_inline_attrs(&id, &label).unwrap();
    layout.sync(&doc);
    assert_eq!(
        layout.ensure_block(&doc, 0, &SHAPER).tokens[0].placeholders,
        2
    );
}

#[test]
fn moving_the_caret_or_the_selection_never_asks_or_lays_out_again() {
    let (doc, _) = footnote_doc();
    let view = Fixed::new(13.37, 13.37);
    let asked = view.asked.clone();
    let mut host = TestHost::new(doc);
    host.layout.set_inline_view("footnote", view.rc());
    host.prepare();
    let layouts = host.layout.layouts_performed();
    let asks = asked.get();
    assert_eq!(asks, 2, "one ask per token");
    let room = host.layout.block_layout(0).unwrap().tokens.clone();
    for (from, to) in [(1, 1), (6, 6), (14, 14), (15, 15), (3, 8), (5, 15), (2, 2)] {
        host.select(from, to);
        host.prepare();
        assert_eq!(host.layout.layouts_performed(), layouts, "at {from}..{to}");
        assert_eq!(asked.get(), asks);
        assert_eq!(host.layout.block_layout(0).unwrap().tokens, room);
    }
}

#[test]
fn a_hidden_token_is_given_nothing() {
    struct Hide;
    impl HiddenText for Hide {
        fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
            vec![HiddenRange::omitted(5..6)]
        }
    }
    let (doc, _) = footnote_doc();
    let mut host = TestHost::new(doc);
    host.layout
        .set_inline_view("footnote", Fixed::new(30.0, 30.0).rc());
    host.editor.set_hidden_text("open", Rc::new(Hide));
    host.prepare();
    let block = host.layout.block_layout(0).unwrap();
    assert_eq!(block.tokens.len(), 1, "only the close is laid out");
    assert_eq!(block.tokens[0].role, TokenRole::Close);
    assert_eq!(block.tokens[0].placeholders, 3);
    assert_eq!(host.layout.invisible_stops(), 0);
}

#[test]
fn a_token_a_press_crosses_without_showing_is_an_invisible_stop() {
    let (doc, _) = footnote_doc();
    let mut layout = layout_with(&doc, 1000.0, &[]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert!(block.tokens.iter().all(|t| t.invisible_stop));
    assert_eq!(layout.invisible_stops(), 2);

    let mut layout = layout_with(&doc, 1000.0, &[("footnote", Fixed::new(5.0, 0.0).rc())]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(
        block
            .tokens
            .iter()
            .map(|t| t.invisible_stop)
            .collect::<Vec<_>>(),
        vec![false, true]
    );
    assert_eq!(layout.invisible_stops(), 1);

    let mut view = Fixed::new(0.0, 0.0);
    view.shows_caret_inside = true;
    let mut layout = layout_with(&doc, 1000.0, &[("footnote", view.rc())]);
    layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(layout.invisible_stops(), 0);

    let mut layout = layout_with(&doc, 1000.0, &[("footnote", Fixed::new(1.0, 1.0).rc())]);
    layout.ensure_block(&doc, 0, &SHAPER);
    assert_eq!(layout.invisible_stops(), 0);
}

#[test]
fn a_document_without_inline_containers_lays_out_no_tokens() {
    let doc = doc_with("Plain text, nothing inline in it.");
    let mut layout = layout_with(&doc, 120.0, &[("footnote", Fixed::new(10.0, 10.0).rc())]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    assert!(block.tokens.is_empty());
    assert!(block.atoms.is_empty() && block.placeholders.is_empty());
    assert_eq!(layout.invisible_stops(), 0);
}

struct Brackets;

impl InlineNodeView for Brackets {
    fn token_width(&self, _: &InlineNodeInfo<'_>, _: TokenRole, _: &dyn MeasureText) -> f32 {
        10.0
    }
}

struct Semicolon {
    breaks: bool,
}

impl Semicolon {
    fn follows(node: &InlineNodeInfo<'_>) -> bool {
        node.index_in_parent.is_some_and(|index| {
            node.siblings[index + 1..]
                .iter()
                .any(|child| matches!(child, InlineChild::Inline(r) if r.family() == "member"))
        })
    }
}

impl InlineNodeView for Semicolon {
    fn token_width(&self, node: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        if token == TokenRole::Close && Self::follows(node) {
            20.0
        } else {
            0.0
        }
    }

    fn break_after(&self, node: &InlineNodeInfo<'_>, token: TokenRole) -> bool {
        self.breaks && token == TokenRole::Close && Self::follows(node)
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        true
    }
}

fn references(reps: usize) -> (Document, Vec<(InstanceId, InstanceId)>) {
    let mut doc = doc_with(&"lorem aaa bbbccc ddd ".repeat(reps));
    let mut groups = Vec::new();
    for k in (0..reps).rev() {
        let start = 1 + 21 * k;
        let b = doc
            .wrap_inline(start + 13..start + 20, "member", &no_attrs())
            .unwrap();
        let a = doc
            .wrap_inline(start + 6..start + 13, "member", &no_attrs())
            .unwrap();
        doc.wrap_inline(start + 6..start + 24, "group", &no_attrs())
            .unwrap();
        groups.push((a, b));
    }
    groups.reverse();
    doc.take_changes();
    (doc, groups)
}

fn reference_views(breaks: bool) -> Vec<(&'static str, Rc<dyn InlineNodeView>)> {
    vec![
        ("group", Rc::new(Brackets)),
        ("member", Rc::new(Semicolon { breaks })),
    ]
}

#[test]
fn a_room_that_breaks_after_lets_a_row_end_after_it_as_after_a_space() {
    let (doc, groups) = references(1);
    let (a, b) = &groups[0];
    let (a, b) = (doc.inline(a).unwrap(), doc.inline(b).unwrap());
    let mut layout = layout_with(&doc, 170.0, &reference_views(true));
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    let row = |offset| block.atom_box(offset).unwrap().0;
    let separator = a.close - 1;
    assert_eq!(row(separator), 0, "{:?}", block.fragments);
    assert_eq!(row(separator - 1), 0, "`; ` stays with `bbb`");
    assert_eq!(row(b.open), 1, "`ccc` starts the next row");
    assert_eq!(layout.no_break_violations(), 0);
    let token = block.token(separator).unwrap();
    assert!(token.break_after);
    assert_eq!(token.placeholders, 2);
    let (_, x0, x1) = block.token_room(separator).unwrap();
    assert!(close(x1 - x0, 20.0));

    let mut layout = layout_with(&doc, 170.0, &reference_views(false));
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    let row = |offset| block.atom_box(offset).unwrap().0;
    assert!(!block.token(separator).unwrap().break_after);
    assert_eq!(row(separator), 1);
    assert_eq!(row(b.open), 1);
}

#[test]
fn an_open_token_that_breaks_after_is_not_kept_with_its_content() {
    struct Speaker;
    impl InlineNodeView for Speaker {
        fn token_width(
            &self,
            _: &InlineNodeInfo<'_>,
            token: TokenRole,
            _: &dyn MeasureText,
        ) -> f32 {
            if token == TokenRole::Open { 60.0 } else { 0.0 }
        }
        fn break_after(&self, _: &InlineNodeInfo<'_>, token: TokenRole) -> bool {
            token == TokenRole::Open
        }
        fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
            true
        }
    }
    let mut doc = doc_with("x wordsmith here");
    doc.wrap_inline(3..17, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    let mut layout = layout_with(&doc, 100.0, &[("footnote", Rc::new(Speaker))]);
    let block = layout.ensure_block(&doc, 0, &SHAPER);
    let row = |offset| block.atom_box(offset).unwrap().0;
    assert_eq!(layout.no_break_violations(), 0);
    assert_eq!((row(2), row(3)), (0, 1), "{:?}", block.fragments);
}
